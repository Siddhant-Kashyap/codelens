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
}

impl Item {
    fn first_row(&self) -> usize {
        match self {
            Item::Row(r) => *r,
            Item::Fold(range) => range.start,
        }
    }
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
}

/// Expands tabs and drops carriage returns so columns line up.
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\t' => out.push_str("    "),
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
                    });
                }
                deletions += be - bs;
                for i in as_..ae {
                    push_new(&mut rows, RowKind::Added, None, i);
                    rows.last_mut().unwrap().modified = be > bs;
                }
                additions += ae - as_;
                o = be;
                n = ae;
            }
        }
        while n < new_lines.len() {
            push_new(&mut rows, RowKind::Context, has_diff.then_some(o as u32 + 1), n);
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
        }
    }

    pub fn is_changed(&self) -> bool {
        self.additions + self.deletions > 0
    }

    /// Lays the rows out for `mode`. `revealed[row]` un-folds individual rows
    /// in diff view (the user expanded them).
    pub fn layout(&self, mode: Mode, revealed: &[bool]) -> Vec<Item> {
        let mut items = Vec::with_capacity(self.rows.len());
        let diff_view = mode == Mode::Diff && self.has_diff && self.is_changed();
        let mut fold_start: Option<usize> = None;
        for (i, row) in self.rows.iter().enumerate() {
            if mode == Mode::Full && row.kind == RowKind::Removed && self.has_diff {
                continue;
            }
            let hidden = diff_view
                && !self.near_change[i]
                && !revealed.get(i).copied().unwrap_or(false);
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

/// Index of the item that shows `row`, or the closest one after it.
pub fn item_for_row(items: &[Item], row: usize) -> usize {
    let ix = items.partition_point(|item| match item {
        Item::Row(r) => *r < row,
        Item::Fold(range) => range.end <= row,
    });
    ix.min(items.len().saturating_sub(1))
}

/// First row shown by the item at `ix`.
pub fn row_for_item(items: &[Item], ix: usize) -> Option<usize> {
    items.get(ix).map(Item::first_row)
}

#[cfg(test)]
mod tests {
    use super::*;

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

        let diff = doc.layout(Mode::Diff, &revealed);
        assert_eq!(diff.first(), Some(&Item::Fold(0..6)));
        assert_eq!(diff.last(), Some(&Item::Fold(14..21)));
        assert_eq!(diff.len(), 2 + 3 + 2 + 3);

        let full = doc.layout(Mode::Full, &revealed);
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
        let items = doc.layout(Mode::Diff, &revealed);
        assert_eq!(items[0], Item::Row(0));
    }

    #[test]
    fn position_is_kept_across_modes() {
        let old: String = (1..=50).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l25\n", "X\n");
        let doc = Doc::build(None, Some(&old), &new);
        let revealed = vec![false; doc.rows.len()];
        let full = doc.layout(Mode::Full, &revealed);
        let diff = doc.layout(Mode::Diff, &revealed);
        let row = row_for_item(&full, 24).unwrap();
        let ix = item_for_row(&diff, row);
        assert!(matches!(diff[ix], Item::Row(r) if doc.rows[r].text == "X"));
        // A row hidden in a fold maps to that fold.
        let ix = item_for_row(&diff, 3);
        assert!(matches!(diff[ix], Item::Fold(ref f) if f.contains(&3)));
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
