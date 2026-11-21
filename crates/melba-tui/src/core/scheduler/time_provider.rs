// Derived from rmpc rmpc/src/core/scheduler/time_provider.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
pub(crate) trait TimeProvider {
    fn now(&self) -> std::time::Instant;
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct DefaultTimeProvider;
impl TimeProvider for DefaultTimeProvider {
    fn now(&self) -> std::time::Instant {
        std::time::Instant::now()
    }
}
