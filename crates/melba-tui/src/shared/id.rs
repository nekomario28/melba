// Derived from rmpc rmpc/src/shared/id.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
use std::sync::atomic::{AtomicUsize, Ordering};

static LAST_ID: AtomicUsize = AtomicUsize::new(1);

#[derive(Debug, derive_more::Deref, Clone, Copy, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct Id(usize);

pub fn new() -> Id {
    Id(LAST_ID.fetch_add(1, Ordering::Relaxed))
}
