//! Guard: every `// Derived from rmpc <path> @ <pin>` header under `src/` must
//! have a matching row in PROVENANCE.md, and every ledger row must point at a
//! real file whose header names the same upstream path. Reports all
//! mismatches in one assertion message.

use std::{collections::BTreeMap, path::Path};

const PIN: &str = "3f5bb1e5d47ad16caff0f43960a9319e0d209a58";
const HEADER_MARKER: &str = "// Derived from rmpc ";

/// Files carrying a `// Derived from rmpc <path> @ <sha>` header. Headers that
/// fail to parse or name a different SHA are returned as error strings
/// instead of being silently skipped.
#[allow(clippy::unwrap_used)]
fn derived_files(root: &Path) -> (BTreeMap<String, String>, Vec<String>) {
    let mut out = BTreeMap::new();
    let mut errors = Vec::new();
    let mut stack = vec![root.join("src")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("read_dir {dir:?}: {e}")) {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let head: String = std::fs::read_to_string(&path)
                    .unwrap()
                    .lines()
                    .take(5)
                    .collect::<Vec<_>>()
                    .join("\n");
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if let Some(rest) = head
                    .lines()
                    .find_map(|line| line.strip_prefix(HEADER_MARKER))
                {
                    match rest.split_once(" @ ") {
                        Some((upstream, sha)) if sha.trim_end_matches('.') == PIN => {
                            out.insert(rel, upstream.to_string());
                        }
                        Some((_, sha)) => errors.push(format!(
                            "{rel}: header present but pin mismatch (found `{sha}`)"
                        )),
                        None => errors.push(format!(
                            "{rel}: header present but `path @ sha` failed to parse"
                        )),
                    }
                }
            }
        }
    }
    (out, errors)
}

/// Parses `| `cell` | `cell` | ... |` rows of the ledger table.
fn ledger_rows(provenance: &str) -> Vec<(String, String)> {
    provenance
        .lines()
        .filter(|line| line.starts_with("| `"))
        .filter_map(|line| {
            let cells: Vec<_> = line.split('|').collect();
            if cells.len() >= 4 {
                let melba = cells[1].trim().trim_matches('`');
                let upstream = cells[2].trim().trim_matches('`');
                if melba != "Melba file" {
                    return Some((melba.to_string(), upstream.to_string()));
                }
            }
            None
        })
        .collect()
}

#[test]
#[allow(clippy::unwrap_used)]
fn provenance_ledger_matches_derived_headers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let provenance =
        std::fs::read_to_string(root.join("PROVENANCE.md")).expect("PROVENANCE.md readable");
    let (derived, mut errors) = derived_files(root);
    let rows = ledger_rows(&provenance);

    let row_map: BTreeMap<_, _> = rows.iter().cloned().collect();
    for (file, upstream) in &derived {
        match row_map.get(file) {
            None => errors.push(format!(
                "{file}: header names {upstream} but has no ledger row"
            )),
            Some(u) if u != upstream => errors.push(format!(
                "{file}: ledger upstream {u} does not match header {upstream}"
            )),
            _ => {}
        }
    }

    for (file, upstream) in &rows {
        let path = root.join(file);
        if !path.exists() {
            errors.push(format!("ledger row {file}: file does not exist"));
            continue;
        }
        let head: String = std::fs::read_to_string(&path)
            .unwrap()
            .lines()
            .take(5)
            .collect::<Vec<_>>()
            .join("\n");
        let marker = format!("{HEADER_MARKER}{upstream} @ {PIN}");
        if !head.contains(&marker) {
            errors.push(format!(
                "ledger row {file}: header does not name {upstream}"
            ));
        }
        if !derived.contains_key(file) {
            errors.push(format!("ledger row {file}: no derived header found"));
        }
    }

    assert!(
        errors.is_empty(),
        "provenance ledger mismatches:\n{}",
        errors.join("\n")
    );
}
