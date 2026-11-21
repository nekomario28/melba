//! Source guard: only `src/musickit/` (the Apple Music client) and test
//! support may touch the network; everything else — including the fixture
//! backend — stays transport-free. Scans every `.rs` under `src/` for
//! network symbols; this file is excluded from its own scan.

use std::path::{Path, PathBuf};

const FORBIDDEN: &[&str] = &[
    "std::net",
    "TcpStream",
    "UdpSocket",
    "TcpListener",
    "UnixStream",
    "UnixListener",
    "reqwest",
    "ureq",
    "hyper",
];

#[allow(clippy::unwrap_used)]
fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
#[allow(clippy::unwrap_used)]
fn no_network_symbols_in_sources() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs(&src, &mut files);
    assert!(!files.is_empty(), "no .rs files found under src/");

    let this_file = src.join("tests/no_network.rs").canonicalize().unwrap();
    let mut hits = Vec::new();
    for path in &files {
        if path.canonicalize().unwrap() == this_file {
            continue;
        }
        // The MusicKit client and the loopback fake are the only files
        // allowed to name network symbols.
        if path.starts_with(src.join("musickit")) || path.ends_with("musickit_fake.rs") {
            continue;
        }
        let content = std::fs::read_to_string(path).unwrap();
        for (line_no, line) in content.lines().enumerate() {
            for needle in FORBIDDEN {
                if line.contains(needle) {
                    hits.push(format!(
                        "{}:{}: contains '{needle}': {}",
                        path.display(),
                        line_no + 1,
                        line.trim()
                    ));
                }
            }
        }
    }

    assert!(
        hits.is_empty(),
        "network references found:\n{}",
        hits.join("\n")
    );
}

#[test]
#[allow(clippy::unwrap_used)]
fn fixture_never_references_musickit() {
    let fixture = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/backend/fixture.rs"),
    )
    .unwrap();
    assert!(
        !fixture.contains("musickit") && !fixture.contains("MusicKit"),
        "the fixture backend must not reference MusicKit"
    );
}

/// `query_sync` blocks the UI thread until the backend answers — it must
/// never appear under src/ui/ (it is `#[cfg(test)]` in ctx.rs, this pins
/// the intent at the source level too).
#[test]
#[allow(clippy::unwrap_used)]
fn no_query_sync_under_ui() {
    let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
    let mut files = Vec::new();
    collect_rs(&ui, &mut files);
    for path in &files {
        let content = std::fs::read_to_string(path).unwrap();
        for (line_no, line) in content.lines().enumerate() {
            assert!(
                !line.contains("query_sync("),
                "{}:{}: query_sync blocks the UI thread",
                path.display(),
                line_no + 1
            );
        }
    }
}
