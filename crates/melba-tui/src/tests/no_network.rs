//! Source guard: melba-tui in this tranche must not open sockets or pull HTTP
//! stacks (MPD transport lands in a later tranche). Scans every `.rs` under
//! `src/` for network symbols; this file is excluded from its own scan.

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
