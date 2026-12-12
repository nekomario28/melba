// Melba-side file: ignored live smoke against the real Apple Music
// session. Run with:
//   MELBA_TUI_LIVE=1 cargo test musickit_live -- --ignored --nocapture
// Read-only by construction: the client refuses non-GET requests, the real
// user-token path is only read, and the dev-token cache points into the
// crate's target/ so the shared cache is untouched. Only endpoint, HTTP
// outcome and counts are printed — never names, ids or tokens.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use crate::{
    backend::Backend,
    backend::Melbad,
    model::{SearchKind, SearchScope},
    musickit::{Hosts, MusicKit, Session},
};

fn sha256(path: &std::path::Path) -> Option<String> {
    if std::fs::read(path).is_err() {
        return None;
    }
    // SHA-256 without a new dep: use the platform tool (test-only).
    let out = std::process::Command::new("sha256sum")
        .arg(path)
        .output()
        .ok()?;
    String::from_utf8(out.stdout)
        .ok()
        .and_then(|s| s.split_whitespace().next().map(str::to_string))
}

fn report(name: &str, r: &anyhow::Result<usize>) {
    match r {
        Ok(n) => println!("{name}: ok n={n}"),
        Err(e) => println!("{name}: err {e}"),
    }
}

#[test]
#[ignore = "live Apple Music smoke: MELBA_TUI_LIVE=1 cargo test musickit_live -- --ignored --nocapture"]
fn musickit_live() {
    assert_eq!(
        std::env::var("MELBA_TUI_LIVE").ok().as_deref(),
        Some("1"),
        "set MELBA_TUI_LIVE=1 to run the live smoke"
    );
    let session = Session::from_env();
    let real_dev_cache = PathBuf::from(std::env::var("XDG_CACHE_HOME").map_or_else(
        |_| {
            format!(
                "{}/.cache/melba/dev-token",
                std::env::var("HOME").unwrap_or_default()
            )
        },
        |p| format!("{p}/melba/dev-token"),
    ));
    let tmp = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/tmp")
        .join("live-smoke");
    std::fs::create_dir_all(&tmp).unwrap();
    // Never touch the real dev-token cache.
    let live_session = Session {
        user_token_path: session.user_token_path.clone(),
        dev_token_path: tmp.join("dev-token"),
    };
    let storefront_override = std::env::var("MELBA_STORE")
        .ok()
        .and_then(|s| crate::musickit::normalize_storefront(&s));
    // read_only: any non-GET request fails before the wire.
    let mk = MusicKit::new_auto(Hosts::apple(), live_session, storefront_override, true);
    println!("storefront (resolved): {}", mk.storefront());
    let mut backend = Melbad::with_musickit(None, mk);

    let user_hash = sha256(&session.user_token_path);
    let dev_hash = sha256(&real_dev_cache);

    macro_rules! count {
        ($r:expr) => {
            $r.map(|v: Vec<_>| v.len())
        };
    }

    // --- catalog reads (no user token needed) ---
    let catalog = backend.search("a", SearchScope::Catalog, SearchKind::Songs);
    report(
        "catalog search songs",
        &catalog
            .as_ref()
            .map(|r| r.songs.len())
            .map_err(|e| anyhow::anyhow!("{e}")),
    );
    let songs = catalog.map(|r| r.songs).unwrap_or_default();
    for kind in [
        SearchKind::Albums,
        SearchKind::Artists,
        SearchKind::Playlists,
    ] {
        let r = backend.search("a", SearchScope::Catalog, kind);
        let n = r
            .as_ref()
            .map(|r| r.albums.len() + r.artists.len() + r.playlists.len());
        report(
            &format!("catalog search {kind:?}"),
            &n.map_err(|e| anyhow::anyhow!("{e}")),
        );
    }
    let artists = backend
        .search("a", SearchScope::Catalog, SearchKind::Artists)
        .map(|r| r.artists)
        .unwrap_or_default();
    if let Some(a) = artists.first() {
        let id = a.id.clone();
        report("artist top songs", &count!(backend.artist_top_songs(&id)));
        report("artist albums", &count!(backend.artist_albums(&id)));
        report("similar artists", &count!(backend.similar_artists(&id)));
    }
    let albums = backend
        .search("a", SearchScope::Catalog, SearchKind::Albums)
        .map(|r| r.albums)
        .unwrap_or_default();
    if let Some(al) = albums.first() {
        report(
            "catalog album tracks",
            &count!(backend.album_songs(&al.id.clone())),
        );
    }

    // --- /v1/me reads (need a user token) ---
    report("library artists", &count!(backend.library_artists()));
    report("library albums", &count!(backend.library_albums()));
    report("liked songs", &count!(backend.liked_songs()));
    if let Some(a) = backend.library_artists().unwrap_or_default().first() {
        report(
            "library artist albums (hypothesis)",
            &count!(backend.library_artist_albums(a)),
        );
    }
    let lib_search = backend.search("a", SearchScope::Library, SearchKind::Songs);
    report(
        "library search (hypothesis)",
        &lib_search
            .as_ref()
            .map(|r| r.songs.len())
            .map_err(|e| anyhow::anyhow!("{e}")),
    );
    let playlists = backend.library_playlists().unwrap_or_default();
    println!("library playlists: ok n={}", playlists.len());
    if let Some(p) = playlists.first() {
        let pid = p.id.clone();
        report(
            "first playlist songs",
            &count!(backend.playlist_songs(&pid)),
        );
    }
    report("recently played", &count!(backend.recently_played(10)));
    report("made for you", &count!(backend.made_for_you()));
    report("top songs", &count!(backend.top_songs()));
    report("top artists", &count!(backend.top_artists()));
    report("recommendations", &count!(backend.recommendations()));
    let uris: Vec<String> = songs.iter().take(3).map(|s| s.file.clone()).collect();
    if !uris.is_empty() {
        report("is_favorite", &backend.is_favorite(&uris).map(|f| f.len()));
        report(
            "lyrics of a result",
            &backend
                .lyrics(&songs[0])
                .map(|l| l.map_or(0, |l| l.lines.len())),
        );
        report(
            "artwork fetch",
            &backend
                .album_art(&songs[0])
                .map(|b| b.map_or(0, |b| b.len())),
        );
    }

    // Session files untouched.
    assert_eq!(
        sha256(&session.user_token_path),
        user_hash,
        "user token file changed"
    );
    assert_eq!(
        sha256(&real_dev_cache),
        dev_hash,
        "shared dev-token cache changed"
    );
}
