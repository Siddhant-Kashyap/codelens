//! Merges overlapping highlight layers (syntax colors, changed words,
//! search matches, selection) into the sorted, non-overlapping runs that
//! GPUI's styled text needs.

use std::ops::Range;

use gpui::{HighlightStyle, Hsla};

use crate::syntax::Class;
use crate::theme;

/// `layers` are painted in order; later backgrounds win.
pub fn compose(
    len: usize,
    syntax: &[(Range<usize>, Class)],
    layers: &[(Range<usize>, Hsla)],
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut cuts: Vec<usize> = vec![0, len];
    for (r, _) in syntax {
        cuts.extend([r.start.min(len), r.end.min(len)]);
    }
    for (r, _) in layers {
        cuts.extend([r.start.min(len), r.end.min(len)]);
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut out: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if a >= b {
            continue;
        }
        let mut style = syntax
            .iter()
            .find(|(r, _)| r.start <= a && b <= r.end)
            .map(|(_, class)| theme::syntax_style(*class))
            .unwrap_or_default();
        if let Some((_, bg)) = layers
            .iter()
            .rev()
            .find(|(r, _)| r.start <= a && b <= r.end)
        {
            style.background_color = Some(*bg);
        }
        if style == HighlightStyle::default() {
            continue;
        }
        // Merge with the previous run when identical and adjacent.
        match out.last_mut() {
            Some((r, s)) if r.end == a && *s == style => r.end = b,
            _ => out.push((a..b, style)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_split_syntax_runs() {
        let red: Hsla = gpui::red();
        let runs = compose(10, &[(0..6, 0)], &[(4..8, red)]);
        let ranges: Vec<_> = runs.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, vec![0..4, 4..6, 6..8]);
        assert!(runs[0].1.background_color.is_none());
        assert_eq!(runs[1].1.background_color, Some(red));
        assert!(
            runs[1].1.color.is_some(),
            "syntax color kept under the layer"
        );
        assert!(runs[2].1.color.is_none());
    }

    #[test]
    fn later_layer_wins_and_ranges_clamp() {
        let (a, b): (Hsla, Hsla) = (gpui::red(), gpui::blue());
        let runs = compose(5, &[], &[(0..5, a), (2..99, b)]);
        assert_eq!(
            runs[0],
            (
                0..2,
                HighlightStyle {
                    background_color: Some(a),
                    ..Default::default()
                }
            )
        );
        assert_eq!(runs[1].0, 2..5);
        assert_eq!(runs[1].1.background_color, Some(b));
    }
}
