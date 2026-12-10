//! The document model behind the viewer.
//!
//! A [`Doc`] holds one *unified* list of rows: every line of the new file,
//! with removed lines from the old file interleaved where they were deleted.
//! Diff view and full view are both *layouts* of the same rows:
//!
//! * **Diff**: changed rows plus [`CONTEXT`] rows around them; the rest is
//!   collapsed into fold markers that can be expanded in place.
//! * **Full**: the current file exactly as it is on disk (removed rows are
//!   hidden), with added lines and deletion points marked in the gutter.
//!
//! Switching layouts keeps the same rows, so the reader's position is kept.

use std::ops::Range;
use std::path::Path;

use imara_diff::{Algorithm, Diff, InternedInput};

use crate::syntax::{self, Lang, LineSpans};

/// Unchanged lines shown around each change in diff view.
pub const CONTEXT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub kind: RowKind,
    /// 1-based line number in the old file.
    pub old_no: Option<u32>,
    /// 1-based line number in the new file.
    pub new_no: Option<u32>,
    pub text: String,
    pub spans: LineSpans,
    /// Lines were removed directly above this row and nothing replaced
    /// them (a pure deletion; marked in full view).
    pub deleted_above: bool,
    /// An added row that replaced removed lines (a modification).
    pub modified: bool,
    /// Byte ranges that changed within a modified line (word-level diff).
    pub emph: Vec<Range<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardKind {
    /// What the whole file does (AI).
    Overview,
    /// What the block below does (AI).
    Summary,
    /// Why the agent made this edit (captured from the agent).
    Note,
}

/// An annotation shown above a row, a few lines tall.
#[derive(Clone, Debug)]
pub struct Card {
    pub row: usize,
    pub kind: CardKind,
    /// Pre-wrapped text lines.
    pub lines: Vec<String>,
    /// Lines from here on are details (data flow, where it's used), drawn
    /// quieter than the summary above them.
    pub detail_from: usize,
}

/// Wrap width for card text, in characters.
pub const CARD_WRAP: usize = 108;
const CARD_MAX_LINES: usize = 6;

impl Card {
    pub fn new(row: usize, kind: CardKind, text: &str) -> Card {
        Card {
            row,
            kind,
            lines: wrap(text, CARD_WRAP, CARD_MAX_LINES),
            detail_from: usize::MAX,
        }
    }

    /// A summary plus short detail lines, each wrapped on its own.
    pub fn with_details(row: usize, kind: CardKind, text: &str, details: &[String]) -> Card {
        let mut lines = wrap(text, CARD_WRAP, 3);
        let detail_from = lines.len();
        for d in details.iter().filter(|d| !d.trim().is_empty()) {
            lines.extend(wrap(d, CARD_WRAP, 2));
        }
        Card {
            row,
            kind,
            lines,
            detail_from,
        }
    }
}

/// Greedy word wrap; the last line gets an ellipsis if text is cut.
pub fn wrap(text: &str, width: usize, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut cut = false;
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
            if lines.len() == max_lines {
                cut = true;
                break;
            }
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !cut && !line.is_empty() {
        lines.push(line);
    }
    if cut && let Some(last) = lines.last_mut() {
        last.push_str(" …");
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Diff,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Row(usize),
    /// Collapsed run of unchanged rows.
    Fold(Range<usize>),
    /// One line of a card, shown above `row`.
    Card {
        card: usize,
        line: usize,
        row: usize,
    },
    /// Split view: an old row (left) beside a new row (right). Unchanged
    /// lines have the same row on both sides.
    Pair {
        left: Option<usize>,
        right: Option<usize>,
    },
}

impl Item {
    fn first_row(&self) -> usize {
        match self {
            Item::Row(r) => *r,
            Item::Fold(range) => range.start,
            Item::Card { row, .. } => *row,
            Item::Pair { left, right } => left.or(*right).unwrap_or(0),
        }
    }

    /// The last row this item shows.
    fn last_row(&self) -> usize {
        match self {
            Item::Pair { left, right } => left.max(right).unwrap_or(0),
            Item::Fold(range) => range.end.saturating_sub(1),
            other => other.first_row(),
        }
    }
}

/// Turns a unified layout into a split one: each run of removed rows is
/// paired line by line with the added rows that follow it.
pub fn split(items: Vec<Item>, rows: &[Row]) -> Vec<Item> {
    let mut out = Vec::with_capacity(items.len());
    let mut removed: Vec<usize> = Vec::new();
    let mut added: Vec<usize> = Vec::new();
    let flush = |out: &mut Vec<Item>, removed: &mut Vec<usize>, added: &mut Vec<usize>| {
        for k in 0..removed.len().max(added.len()) {
            out.push(Item::Pair {
                left: removed.get(k).copied(),
                right: added.get(k).copied(),
            });
        }
        removed.clear();
        added.clear();
    };
    for item in items {
        match item {
            Item::Row(r) => match rows[r].kind {
                RowKind::Removed => {
                    // A removed run after added lines starts a new block.
                    if !added.is_empty() {
                        flush(&mut out, &mut removed, &mut added);
                    }
                    removed.push(r);
                }
                RowKind::Added => added.push(r),
                RowKind::Context => {
                    flush(&mut out, &mut removed, &mut added);
                    out.push(Item::Pair {
                        left: Some(r),
                        right: Some(r),
                    });
                }
            },
            other => {
                flush(&mut out, &mut removed, &mut added);
                out.push(other);
            }
        }
    }
    flush(&mut out, &mut removed, &mut added);
    out
}

pub struct Doc {
    pub rows: Vec<Row>,
    pub lang: Option<Lang>,
    pub additions: usize,
    pub deletions: usize,
    /// Whether there is a baseline to diff against at all.
    pub has_diff: bool,
    /// First row of each contiguous change.
    pub hunk_starts: Vec<usize>,
    /// Rows within [`CONTEXT`] of a change.
    near_change: Vec<bool>,
    /// Shown in place of content, e.g. for binary files.
    pub notice: Option<String>,
    /// Annotations, sorted by row.
    pub cards: Vec<Card>,
}

/// Expands tabs and drops carriage returns so columns line up.
pub fn normalize(text: &str) -> String {
    let tab = " ".repeat(crate::settings::get().tab_size);
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\t' => out.push_str(&tab),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

const MAX_BYTES: usize = 8 * 1024 * 1024;

impl Doc {
    pub fn notice(message: impl Into<String>) -> Doc {
        Doc {
            rows: Vec::new(),
            lang: None,
            additions: 0,
            deletions: 0,
            has_diff: false,
            hunk_starts: Vec::new(),
            near_change: Vec::new(),
            notice: Some(message.into()),
            cards: Vec::new(),
        }
    }

    /// Builds a document from the current file bytes. `old` is the baseline
    /// (e.g. the file at HEAD, or `""` for a new file); `None` means there is
    /// nothing to compare against. A deleted file has empty `new` bytes.
    pub fn load(path: &Path, old: Option<&str>, new: &[u8]) -> Doc {
        if new.len() > MAX_BYTES {
            return Doc::notice(format!(
                "File is too large to display ({} MB)",
                new.len() / (1024 * 1024)
            ));
        }
        if new.contains(&0) {
            return Doc::notice("Binary file");
        }
        let new = String::from_utf8_lossy(new);
        Doc::build(Lang::detect(path), old, &new)
    }

    pub fn build(lang: Option<Lang>, old: Option<&str>, new: &str) -> Doc {
        let has_diff = old.is_some();
        let old = normalize(old.unwrap_or(""));
        let new = normalize(new);
        let old_lines: Vec<&str> = old.lines().collect();
        let new_lines: Vec<&str> = new.lines().collect();
        let old_spans = syntax::highlight(lang, &old);
        let new_spans = syntax::highlight(lang, &new);

        let mut rows = Vec::with_capacity(new_lines.len());
        let mut additions = 0;
        let mut deletions = 0;
        let mut hunk_starts = Vec::new();

        let push_new = |rows: &mut Vec<Row>, kind: RowKind, old_no: Option<u32>, i: usize| {
            rows.push(Row {
                kind,
                old_no,
                new_no: Some(i as u32 + 1),
                text: new_lines[i].to_owned(),
                spans: new_spans[i].clone(),
                deleted_above: false,
                modified: false,
                emph: Vec::new(),
            });
        };

        let (mut o, mut n) = (0usize, 0usize);
        if has_diff {
            let input = InternedInput::new(old.as_str(), new.as_str());
            let mut diff = Diff::compute(Algorithm::Histogram, &input);
            diff.postprocess_lines(&input);
            for hunk in diff.hunks() {
                let (bs, be) = (hunk.before.start as usize, hunk.before.end as usize);
                let (as_, ae) = (hunk.after.start as usize, hunk.after.end as usize);
                while n < as_ {
                    push_new(&mut rows, RowKind::Context, Some(o as u32 + 1), n);
                    o += 1;
                    n += 1;
                }
                hunk_starts.push(rows.len());
                for i in bs..be {
                    rows.push(Row {
                        kind: RowKind::Removed,
                        old_no: Some(i as u32 + 1),
                        new_no: None,
                        text: old_lines[i].to_owned(),
                        spans: old_spans[i].clone(),
                        deleted_above: false,
                        modified: false,
                        emph: Vec::new(),
                    });
                }
                deletions += be - bs;
                for i in as_..ae {
                    push_new(&mut rows, RowKind::Added, None, i);
                    rows.last_mut().unwrap().modified = be > bs;
                }
                additions += ae - as_;
                // Pair removed and added lines to show what changed within them.
                let removed_start = rows.len() - (ae - as_) - (be - bs);
                let added_start = rows.len() - (ae - as_);
                for k in 0..(be - bs).min(ae - as_) {
                    let (r, a) = (removed_start + k, added_start + k);
                    if let Some((re, ae_)) = word_diff(&rows[r].text, &rows[a].text) {
                        rows[r].emph = re;
                        rows[a].emph = ae_;
                    }
                }
                o = be;
                n = ae;
            }
        }
        while n < new_lines.len() {
            push_new(
                &mut rows,
                RowKind::Context,
                has_diff.then_some(o as u32 + 1),
                n,
            );
            o += 1;
            n += 1;
        }

        // An unchanged row right after removed rows marks a pure deletion.
        for i in 1..rows.len() {
            if rows[i].kind == RowKind::Context && rows[i - 1].kind == RowKind::Removed {
                rows[i].deleted_above = true;
            }
        }

        let near_change = near_change(&rows, CONTEXT);
        Doc {
            rows,
            lang,
            additions,
            deletions,
            has_diff,
            hunk_starts,
            near_change,
            notice: None,
            cards: Vec::new(),
        }
    }

    /// Replaces the annotations. Rows with notes stay visible in diff view.
    pub fn set_cards(&mut self, mut cards: Vec<Card>) {
        cards.retain(|c| c.row < self.rows.len().max(1));
        cards.sort_by_key(|c| {
            (
                c.row,
                c.kind != CardKind::Overview,
                c.kind != CardKind::Note,
            )
        });
        for card in &cards {
            if card.kind == CardKind::Note
                && let Some(near) = self.near_change.get_mut(card.row)
            {
                *near = true;
            }
        }
        self.cards = cards;
    }

    pub fn is_changed(&self) -> bool {
        self.additions + self.deletions > 0
    }

    /// Lays the rows out for `mode`. `revealed[row]` un-folds individual rows
    /// in diff view (the user expanded them).
    pub fn layout(&self, mode: Mode, revealed: &[bool], show_cards: bool) -> Vec<Item> {
        let mut items = Vec::with_capacity(self.rows.len());
        let diff_view = mode == Mode::Diff && self.has_diff && self.is_changed();
        let mut fold_start: Option<usize> = None;
        let mut next_card = 0;
        for (i, row) in self.rows.iter().enumerate() {
            if mode == Mode::Full && row.kind == RowKind::Removed && self.has_diff {
                continue;
            }
            let hidden =
                diff_view && !self.near_change[i] && !revealed.get(i).copied().unwrap_or(false);
            // Cards for this row (and for rows skipped above, e.g. removed
            // rows in full view). Summaries of folded code stay hidden.
            let start = next_card;
            while next_card < self.cards.len() && self.cards[next_card].row <= i {
                next_card += 1;
            }
            let shown: Vec<usize> = (start..next_card)
                .filter(|&c| show_cards && !(hidden && self.cards[c].kind == CardKind::Summary))
                .collect();
            if !shown.is_empty() {
                if let Some(start) = fold_start.take() {
                    items.push(Item::Fold(start..i));
                }
                for c in shown {
                    for line in 0..self.cards[c].lines.len() {
                        items.push(Item::Card {
                            card: c,
                            line,
                            row: i,
                        });
                    }
                }
            }
            if hidden {
                fold_start.get_or_insert(i);
            } else {
                if let Some(start) = fold_start.take() {
                    items.push(Item::Fold(start..i));
                }
                items.push(Item::Row(i));
            }
        }
        if let Some(start) = fold_start {
            items.push(Item::Fold(start..self.rows.len()));
        }
        items
    }
}

fn near_change(rows: &[Row], context: usize) -> Vec<bool> {
    let n = rows.len();
    let mut near = vec![false; n];
    // Distance to the closest changed row, forwards and backwards.
    let mut last: Option<usize> = None;
    for i in 0..n {
        if rows[i].kind != RowKind::Context {
            last = Some(i);
        }
        if let Some(l) = last {
            near[i] |= i - l <= context;
        }
    }
    let mut next: Option<usize> = None;
    for i in (0..n).rev() {
        if rows[i].kind != RowKind::Context {
            next = Some(i);
        }
        if let Some(x) = next {
            near[i] |= x - i <= context;
        }
    }
    near
}

/// Lines (added, removed) between two texts; cheap, no highlighting.
pub fn line_stats(old: &str, new: &str) -> (usize, usize) {
    let (old, new) = (normalize(old), normalize(new));
    let input = InternedInput::new(old.as_str(), new.as_str());
    let diff = Diff::compute(Algorithm::Histogram, &input);
    (
        diff.count_additions() as usize,
        diff.count_removals() as usize,
    )
}

/// Index of the item that shows `row`, or the closest one after it.
pub fn item_for_row(items: &[Item], row: usize) -> usize {
    // Split layouts aren't sorted by a single row; find the first item that
    // reaches the row.
    if items.iter().any(|i| matches!(i, Item::Pair { .. })) {
        let exact = items.iter().position(|item| match item {
            Item::Pair { left, right } => *left == Some(row) || *right == Some(row),
            Item::Row(r) => *r == row,
            Item::Fold(range) => range.contains(&row),
            Item::Card { .. } => false,
        });
        return exact
            .or_else(|| items.iter().position(|item| item.last_row() >= row))
            .unwrap_or(items.len().saturating_sub(1));
    }
    let ix = items.partition_point(|item| match item {
        Item::Row(r) => *r < row,
        Item::Fold(range) => range.end <= row,
        Item::Card { row: r, .. } => *r < row,
        Item::Pair { .. } => unreachable!(),
    });
    ix.min(items.len().saturating_sub(1))
}

/// Splits a line into diff tokens: words, runs of spaces, single symbols.
fn tokens(line: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut prev: Option<u8> = None;
    let class = |c: char| -> u8 {
        if c.is_alphanumeric() || c == '_' {
            0
        } else if c.is_whitespace() {
            1
        } else {
            2
        }
    };
    for (i, c) in line.char_indices() {
        let k = class(c);
        if let Some(p) = prev
            && (p != k || k == 2)
        {
            out.push((start, &line[start..i]));
            start = i;
        }
        prev = Some(k);
    }
    if start < line.len() {
        out.push((start, &line[start..]));
    }
    out
}

/// Changed byte ranges in each of two similar lines. `None` when the lines
/// are too different for word-level highlighting to help.
/// Changed byte ranges in the old and the new line.
pub type WordChanges = (Vec<Range<usize>>, Vec<Range<usize>>);

pub fn word_diff(old: &str, new: &str) -> Option<WordChanges> {
    let (a, b) = (tokens(old), tokens(new));
    let mut input: InternedInput<&str> = InternedInput::default();
    input.update_before(a.iter().map(|t| t.1));
    input.update_after(b.iter().map(|t| t.1));
    let diff = Diff::compute(Algorithm::Histogram, &input);

    let ranges = |toks: &[(usize, &str)], changed: &dyn Fn(u32) -> bool| {
        let mut out: Vec<Range<usize>> = Vec::new();
        for (i, (start, text)) in toks.iter().enumerate() {
            if changed(i as u32) {
                let r = *start..start + text.len();
                match out.last_mut() {
                    Some(last) if last.end == r.start => last.end = r.end,
                    _ => out.push(r),
                }
            }
        }
        out
    };
    let removed = ranges(&a, &|i| diff.is_removed(i));
    let added = ranges(&b, &|i| diff.is_added(i));
    let changed: usize = removed.iter().chain(&added).map(|r| r.len()).sum();
    let total = old.trim().len() + new.trim().len();
    // Mostly rewritten: the whole-line color already says it all.
    if total == 0 || changed * 10 > total * 6 {
        return None;
    }
    Some((removed, added))
}

/// First row shown by the item at `ix`.
pub fn row_for_item(items: &[Item], ix: usize) -> Option<usize> {
    items.get(ix).map(Item::first_row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_pairs_changes_side_by_side() {
        // a, b→B, removed c, added d+e, f
        let old = "a\nb\nc\nf\n";
        let new = "a\nB\nd\ne\nf\n";
        let doc = Doc::load(Path::new("x.txt"), Some(old), new.as_bytes());
        let items = split(doc.layout(Mode::Diff, &[], false), &doc.rows);
        let text = |r: Option<usize>| r.map_or("·", |r| doc.rows[r].text.as_str());
        let pairs: Vec<(String, String)> = items
            .iter()
            .filter_map(|i| match i {
                Item::Pair { left, right } => {
                    Some((text(*left).to_string(), text(*right).to_string()))
                }
                _ => None,
            })
            .collect();
        let expect = [("a", "a"), ("b", "B"), ("c", "d"), ("·", "e"), ("f", "f")];
        assert_eq!(
            pairs,
            expect.map(|(l, r)| (l.to_string(), r.to_string())).to_vec()
        );
        // Every row is reachable.
        for (r, row) in doc.rows.iter().enumerate() {
            let ix = item_for_row(&items, r);
            assert!(
                matches!(items[ix], Item::Pair { left, right } if left == Some(r) || right == Some(r)),
                "row {r} ({})",
                row.text
            );
        }
    }

    fn kinds(doc: &Doc) -> String {
        doc.rows
            .iter()
            .map(|r| match r.kind {
                RowKind::Context => ' ',
                RowKind::Added => '+',
                RowKind::Removed => '-',
            })
            .collect()
    }

    #[test]
    fn unified_rows_interleave_removed_and_added() {
        let doc = Doc::build(None, Some("a\nb\nc\n"), "a\nB\nc\nd\n");
        assert_eq!(kinds(&doc), " -+ +");
        assert_eq!((doc.additions, doc.deletions), (2, 1));
        assert_eq!(doc.hunk_starts, vec![1, 4]);
        let b = &doc.rows[2];
        assert_eq!((b.text.as_str(), b.new_no, b.old_no), ("B", Some(2), None));
        let c = &doc.rows[3];
        assert_eq!((c.old_no, c.new_no), (Some(3), Some(3)));
    }

    #[test]
    fn diff_layout_folds_distant_context_and_full_shows_file() {
        let old: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l10\n", "L10\n");
        let doc = Doc::build(None, Some(&old), &new);
        let revealed = vec![false; doc.rows.len()];

        let diff = doc.layout(Mode::Diff, &revealed, true);
        assert_eq!(diff.first(), Some(&Item::Fold(0..6)));
        assert_eq!(diff.last(), Some(&Item::Fold(14..21)));
        assert_eq!(diff.len(), 2 + 3 + 2 + 3);

        let full = doc.layout(Mode::Full, &revealed, true);
        assert_eq!(full.len(), 20, "full view is exactly the new file");
        let texts: Vec<_> = full
            .iter()
            .map(|i| match i {
                Item::Row(r) => doc.rows[*r].text.as_str(),
                _ => panic!("no folds in full view"),
            })
            .collect();
        assert_eq!(texts[9], "L10");
        assert!(doc.rows[10].modified && !doc.rows[11].deleted_above);
    }

    #[test]
    fn pure_deletion_marks_next_line() {
        let doc = Doc::build(None, Some("a\nb\nc\n"), "a\nc\n");
        assert_eq!(kinds(&doc), " - ");
        assert!(doc.rows[2].deleted_above);
        let added = Doc::build(None, Some("a\n"), "a\nb\n");
        assert!(!added.rows[1].modified);
    }

    #[test]
    fn revealing_rows_expands_a_fold() {
        let old: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l10\n", "L10\n");
        let doc = Doc::build(None, Some(&old), &new);
        let mut revealed = vec![false; doc.rows.len()];
        for r in &mut revealed[0..6] {
            *r = true;
        }
        let items = doc.layout(Mode::Diff, &revealed, true);
        assert_eq!(items[0], Item::Row(0));
    }

    #[test]
    fn position_is_kept_across_modes() {
        let old: String = (1..=50).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l25\n", "X\n");
        let doc = Doc::build(None, Some(&old), &new);
        let revealed = vec![false; doc.rows.len()];
        let full = doc.layout(Mode::Full, &revealed, true);
        let diff = doc.layout(Mode::Diff, &revealed, true);
        let row = row_for_item(&full, 24).unwrap();
        let ix = item_for_row(&diff, row);
        assert!(matches!(diff[ix], Item::Row(r) if doc.rows[r].text == "X"));
        // A row hidden in a fold maps to that fold.
        let ix = item_for_row(&diff, 3);
        assert!(matches!(diff[ix], Item::Fold(ref f) if f.contains(&3)));
    }

    #[test]
    fn word_diff_marks_only_changed_tokens() {
        let (old, new) = word_diff("let total = a + b;", "let total = a + c;").unwrap();
        assert_eq!(old, vec![16..17]);
        assert_eq!(new, vec![16..17]);
        assert!(word_diff("foo()", "completely different text here").is_none());
    }

    #[test]
    fn modified_lines_get_emphasis() {
        let doc = Doc::build(None, Some("fn a(x: i32) {}\n"), "fn a(x: i64) {}\n");
        assert_eq!(doc.rows[0].emph, vec![8..11]);
        assert_eq!(doc.rows[1].emph, vec![8..11]);
    }

    #[test]
    fn cards_sit_above_their_rows() {
        let old: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l10\n", "L10\n");
        let mut doc = Doc::build(None, Some(&old), &new);
        doc.set_cards(vec![
            Card::new(10, CardKind::Note, "why"),
            Card::new(0, CardKind::Summary, "folded away in diff view"),
        ]);
        let revealed = vec![false; doc.rows.len()];
        let diff = doc.layout(Mode::Diff, &revealed, true);
        let note_ix = diff
            .iter()
            .position(|i| matches!(i, Item::Card { .. }))
            .unwrap();
        assert_eq!(
            diff[note_ix],
            Item::Card {
                card: 1,
                line: 0,
                row: 10
            }
        );
        assert_eq!(diff[note_ix + 1], Item::Row(10));
        assert_eq!(
            diff.iter()
                .filter(|i| matches!(i, Item::Card { .. }))
                .count(),
            1
        );
        // Full view shows the summary too; hiding cards removes both.
        let full = doc.layout(Mode::Full, &revealed, true);
        assert_eq!(
            full.iter()
                .filter(|i| matches!(i, Item::Card { .. }))
                .count(),
            2
        );
        let none = doc.layout(Mode::Full, &revealed, false);
        assert!(none.iter().all(|i| !matches!(i, Item::Card { .. })));
    }

    #[test]
    fn wrapping() {
        assert_eq!(wrap("a b c", 3, 5), vec!["a b", "c"]);
        assert_eq!(wrap("aa bb cc dd", 2, 2), vec!["aa", "bb …"]);
    }

    #[test]
    fn stats_count_lines() {
        assert_eq!(line_stats("a\nb\n", "a\nB\nc\n"), (2, 1));
        assert_eq!(line_stats("", "x\n"), (1, 0));
    }

    #[test]
    fn new_and_deleted_files() {
        let added = Doc::build(None, Some(""), "x\ny\n");
        assert_eq!(kinds(&added), "++");
        let deleted = Doc::build(None, Some("x\n"), "");
        assert_eq!(kinds(&deleted), "-");
        let plain = Doc::build(None, None, "x\n");
        assert!(!plain.has_diff);
        assert_eq!(kinds(&plain), " ");
    }
}
