// Derived from rmpc rmpc/src/ui/input/buffer_id.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
use crate::shared::id::{self, Id};

#[derive(Debug, derive_more::Deref, Clone, Copy, Eq, PartialEq, Hash)]
pub struct BufferId(Id);

impl BufferId {
    pub fn new() -> Self {
        BufferId(id::new())
    }
}
