// Melba-side file (no upstream counterpart): TTML → model::Lyrics adapter
// delegating parsing to the shared `melba-core` crate.
use crate::model::{LyricLine, Lyrics};

/// TTML → synced lyrics lines via `melba_core::parse_ttml`.
pub(crate) fn ttml_to_lyrics(ttml: &str) -> Lyrics {
    let lines: Vec<LyricLine> = melba_core::parse_ttml(ttml)
        .into_iter()
        .map(|line| LyricLine {
            at_ms: line.at_ms,
            text: line.text,
        })
        .collect();
    let synced = !lines.is_empty() && lines.iter().all(|l: &LyricLine| l.at_ms.is_some());
    Lyrics {
        lines,
        synced,
        instrumental: false,
    }
}
