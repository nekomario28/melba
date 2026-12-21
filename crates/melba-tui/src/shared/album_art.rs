// Derived from rmpc rmpc/src/shared/album_art.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: MPD `find_album_art`/order and external `custom_loader` removed (no
// Apple Music equivalent); the query reads `Backend::album_art` (slice 4:
// `mk.artwork_bytes` Apple artwork URL). `disabled_protocols` is kept.
use crate::{
    backend::QueryResult,
    config::{album_art::ImageMethod, tabs::PaneType},
    ctx::Ctx,
};

pub const ALBUM_ART: &str = "album_art";

/// Issues the album-art backend query for the current song. Returns `None`
/// when album art is disabled or there is nothing playing.
pub fn fetch_album_art(ctx: &Ctx) -> Option<()> {
    if matches!(ctx.config.album_art.method, ImageMethod::None) {
        return None;
    }

    let song = ctx.current_song()?.clone();

    let disabled_protos = &ctx.config.album_art.disabled_protocols;
    if disabled_protos
        .iter()
        .any(|proto| song.file.starts_with(proto))
    {
        log::debug!(uri = song.file.as_str(); "Not fetching album art because the protocol is disabled");
        return None;
    }

    ctx.query()
        .id(ALBUM_ART)
        .replace_id(ALBUM_ART)
        .target(PaneType::AlbumArt)
        .lane(crate::backend::Lane::Catalog)
        .query(move |client| {
            let start = std::time::Instant::now();
            log::debug!(uri = song.file.as_str(); "Fetching album art");
            let uri = song.file.clone();
            match client.album_art(&song) {
                Ok(result) => {
                    log::debug!(elapsed:? = start.elapsed(), size = result.as_ref().map(Vec::len); "Fetched album art");
                    Ok(QueryResult::AlbumArt { uri, data: result })
                }
                Err(err) => {
                    log::warn!(err:?, uri = uri.as_str(); "Failed to fetch album art");
                    Ok(QueryResult::AlbumArtFailed { uri })
                }
            }
        });

    Some(())
}
