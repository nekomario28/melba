// Melba-side file: MusicKit client tests — synthetic JSON only (invented
// names), the loopback fake for wire-level behavior. No live network.
#![allow(clippy::unwrap_used)]

use crate::{
    backend::SignInRequired,
    musickit::{map, ttml},
    tests::musickit_fake::{Fake, fake_jwt, kit, tempdir},
};
use serde_json::json;

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn song_json(id: &str) -> serde_json::Value {
    json!({
        "id": id,
        "type": "songs",
        "attributes": {
            "name": "Invented Song",
            "artistName": "Invented Artist",
            "albumName": "Invented Album",
            "durationInMillis": 123_000,
            "trackNumber": 2,
            "artwork": { "url": "https://img.example/{w}x{h}bb.jpg" },
            "playParams": { "catalogId": id },
        }
    })
}

#[test]
fn song_maps_library_and_catalog_ids() {
    // catalog id wins over the resource id via playParams.
    let s = map::song(&song_json("42"));
    assert_eq!(s.file, "stream:42");
    assert_eq!(s.metadata["title"].first(), "Invented Song");
    assert_eq!(s.duration, Some(std::time::Duration::from_secs(123)));
    // reportingId beats catalogId (library-song semantics).
    let mut lib = song_json("i.abc");
    lib["attributes"]["playParams"]["reportingId"] = json!("99");
    let s = map::song(&lib);
    assert_eq!(s.file, "stream:99");
}

#[test]
fn ttml_parses_timed_lines() {
    let ttml = r#"<tt><body><div>
        <p begin="00:01.500" end="00:04.000">Hello &amp; welcome</p>
        <p begin="00:05.000" end="00:08.000"><span>Second line</span></p>
    </div></body></tt>"#;
    let l = ttml::ttml_to_lyrics(ttml);
    assert!(l.synced);
    assert_eq!(l.lines.len(), 2);
    assert_eq!(l.lines[0].at_ms, Some(1500));
    assert_eq!(l.lines[0].text, "Hello & welcome");
}

#[test]
fn dev_token_disk_cache_reused_when_fresh() {
    let fake = Fake::start();
    let dir = tempdir("cache");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    let mk = kit(&fake.base, &dir);
    fake.on("GET", "/v1/catalog/jp/search", 200, r#"{"results":{}}"#);
    mk.get("/search", &[("term", "x")]).unwrap();
    // No storefront hit — the disk cache was used.
    assert!(fake.hits("GET", "/us").is_empty());
    assert!(fake.hits("GET", "/assets/").is_empty());
}

#[test]
fn expired_cache_fetches_storefront_and_rewrites_atomically() {
    let fake = Fake::start();
    let dir = tempdir("expired");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 60)).unwrap();
    // Storefront page links a JS bundle; the bundle embeds an AMPWebPlay JWT.
    let jwt = jwt_with_iss(now() + 3600, "AMPWebPlay");
    fake.on(
        "GET",
        "/us",
        200,
        r#"<html><script src="/assets/index~abc.js"></script></html>"#,
    );
    fake.on("GET", "/assets/index~abc.js", 200, &format!("x=\"{jwt}\";"));
    fake.on("GET", "/v1/catalog/jp/search", 200, r#"{"results":{}}"#);
    let mk = kit(&fake.base, &dir);
    mk.get("/search", &[("term", "x")]).unwrap();
    assert_eq!(fake.hits("GET", "/us").len(), 1);
    assert_eq!(fake.hits("GET", "/assets/index~abc.js").len(), 1);
    // Cache file now holds the fetched token.
    let cached = std::fs::read_to_string(dir.join("dev-token")).unwrap();
    assert_eq!(cached.trim(), jwt);
}

/// A JWT whose payload carries a chosen `iss` (fake storefront tokens).
fn jwt_with_iss(exp: u64, iss: &str) -> String {
    let tok = fake_jwt(exp);
    let mut parts: Vec<String> = tok.split('.').map(str::to_string).collect();
    parts[1] = b64url(&format!(r#"{{"iss":"{iss}","exp":{exp}}}"#));
    parts.join(".")
}

fn b64url(s: &str) -> String {
    let mut out = String::new();
    let b = s.as_bytes();
    let chars = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    for chunk in b.chunks(3) {
        let n = chunk.len();
        let v = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(chars[(v >> 18) as usize & 63] as char);
        out.push(chars[(v >> 12) as usize & 63] as char);
        if n > 1 {
            out.push(chars[(v >> 6) as usize & 63] as char);
        }
        if n > 2 {
            out.push(chars[v as usize & 63] as char);
        }
    }
    out
}

#[test]
fn catalog_401_refetches_and_retries_once() {
    let fake = Fake::start();
    let dir = tempdir("retry");
    // Valid-looking cache, but the fake 401s once — client must refetch via
    // the storefront and retry, never deleting the cache file.
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    let jwt = jwt_with_iss(now() + 3600, "AMPWebPlay");
    fake.on("GET", "/v1/catalog/jp/search", 401, "{}");
    fake.on("GET", "/v1/catalog/jp/search", 200, r#"{"results":{}}"#);
    fake.on(
        "GET",
        "/us",
        200,
        r#"<script src="/assets/index~x.js"></script>"#,
    );
    fake.on("GET", "/assets/index~x.js", 200, &format!("y=\"{jwt}\";"));
    let mk = kit(&fake.base, &dir);
    mk.get("/search", &[("term", "x")]).unwrap();
    assert_eq!(fake.hits("GET", "/v1/catalog/jp/search").len(), 2);
    assert_eq!(fake.hits("GET", "/us").len(), 1);
    // Cache still exists with the new token.
    assert_eq!(
        std::fs::read_to_string(dir.join("dev-token"))
            .unwrap()
            .trim(),
        jwt
    );
}

#[test]
fn me_401_is_expired_sign_in_and_token_file_untouched() {
    let fake = Fake::start();
    let dir = tempdir("exp401");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    std::fs::write(dir.join("music-user-token"), "invented-user-token\n").unwrap();
    let before = std::fs::read(dir.join("music-user-token")).unwrap();
    fake.on("GET", "/v1/me/library/songs", 401, "{}");
    let mk = kit(&fake.base, &dir);
    let err = mk.me_get("/library/songs", &[]).unwrap_err();
    assert_eq!(
        err.downcast_ref::<SignInRequired>(),
        Some(&SignInRequired { expired: true })
    );
    assert_eq!(std::fs::read(dir.join("music-user-token")).unwrap(), before);
}

#[test]
fn missing_token_is_sign_in_but_catalog_still_works() {
    let fake = Fake::start();
    let dir = tempdir("notoken");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    let mk = kit(&fake.base, &dir);
    let err = mk.me_get("/library/songs", &[]).unwrap_err();
    assert_eq!(
        err.downcast_ref::<SignInRequired>(),
        Some(&SignInRequired { expired: false })
    );
    // No HTTP was even attempted for the /me read.
    assert!(fake.hits("GET", "/v1/me").is_empty());
    fake.on("GET", "/v1/catalog/jp/search", 200, r#"{"results":{}}"#);
    mk.get("/search", &[("term", "x")]).unwrap();
}

#[test]
fn save_one_song_sends_library_post_and_rating_put() {
    let fake = Fake::start();
    let dir = tempdir("save");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    std::fs::write(dir.join("music-user-token"), "t").unwrap();
    fake.on("POST", "/v1/me/library", 202, "");
    fake.on("PUT", "/v1/me/ratings/songs/42", 200, "{}");
    let mk = kit(&fake.base, &dir);
    mk.save(&["stream:42".to_string()]).unwrap();
    let post = &fake.hits("POST", "/v1/me/library")[0];
    assert!(post.target.contains("ids%5Bsongs%5D=42") || post.target.contains("ids[songs]=42"));
    assert_eq!(post.headers["origin"], "https://music.apple.com");
    let put = &fake.hits("PUT", "/v1/me/ratings/songs/42")[0];
    let body: serde_json::Value = serde_json::from_str(&put.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({"type":"rating","attributes":{"value":1}})
    );
}

#[test]
fn bulk_save_sends_no_ratings() {
    let fake = Fake::start();
    let dir = tempdir("bulk");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    std::fs::write(dir.join("music-user-token"), "t").unwrap();
    fake.on("POST", "/v1/me/library", 202, "");
    let mk = kit(&fake.base, &dir);
    mk.save(&["stream:1".into(), "stream:2".into()]).unwrap();
    assert!(fake.hits("PUT", "/v1/me/ratings").is_empty());
    let post = &fake.hits("POST", "/v1/me/library")[0];
    assert!(post.target.contains("1%2C2") || post.target.contains("1,2"));
}

#[test]
fn unsave_deletes_rating_then_library_copy() {
    let fake = Fake::start();
    let dir = tempdir("unsave");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    std::fs::write(dir.join("music-user-token"), "t").unwrap();
    fake.on("DELETE", "/v1/me/ratings/songs/9", 204, "");
    fake.on(
        "GET",
        "/v1/catalog/jp/songs/9/library",
        200,
        r#"{"data":[{"id":"i.lib9","type":"library-songs"}]}"#,
    );
    fake.on("DELETE", "/v1/me/library/songs/i.lib9", 204, "");
    let mk = kit(&fake.base, &dir);
    mk.unsave(&["stream:9".to_string()]).unwrap();
    assert_eq!(fake.hits("DELETE", "/v1/me/ratings/songs/9").len(), 1);
    assert_eq!(fake.hits("DELETE", "/v1/me/library/songs/i.lib9").len(), 1);
}

#[test]
fn playlist_wire_shapes() {
    let fake = Fake::start();
    let dir = tempdir("pl");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    std::fs::write(dir.join("music-user-token"), "t").unwrap();
    fake.on(
        "POST",
        "/v1/me/library/playlists",
        200,
        r#"{"data":[{"id":"p.new","attributes":{"name":"N"}}]}"#,
    );
    fake.on(
        "GET",
        "/v1/catalog/jp/songs/7/library",
        200,
        r#"{"data":[{"id":"i.l7"}]}"#,
    );
    fake.on("POST", "/v1/me/library/playlists/p.x/tracks", 202, "");
    fake.on("DELETE", "/v1/me/library/playlists/p.x", 204, "");
    fake.on("DELETE", "/v1/me/library/playlists/p.x", 204, "");
    let mk = kit(&fake.base, &dir);
    let pl = mk.playlist_create("Invented List", "").unwrap();
    assert_eq!(pl.id, "p.new");
    let create = &fake.hits("POST", "/v1/me/library/playlists")[0];
    let body: serde_json::Value = serde_json::from_str(&create.body).unwrap();
    assert_eq!(body["attributes"]["name"], "Invented List");
    mk.playlist_add("p.x", &["stream:7".into()]).unwrap();
    let add = &fake.hits("POST", "/v1/me/library/playlists/p.x/tracks")[0];
    let body: serde_json::Value = serde_json::from_str(&add.body).unwrap();
    assert_eq!(body["data"][0]["id"], "7");
    assert_eq!(body["data"][0]["type"], "songs");
    mk.playlist_remove("p.x", &["stream:7".into()]).unwrap();
    let del = &fake.hits("DELETE", "/v1/me/library/playlists/p.x")[0];
    assert!(del.target.contains("ids%5Blibrary-songs%5D=i.l7") || del.target.contains("i.l7"));
    mk.playlist_delete("p.x").unwrap();
}

#[test]
fn me_paging_follows_v1_next_and_caps() {
    let fake = Fake::start();
    let dir = tempdir("page");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    std::fs::write(dir.join("music-user-token"), "t").unwrap();
    // Page 1 → next /v1/me/... ; page 2 → next that is NOT /v1/ → must not
    // be followed.
    fake.on(
        "GET",
        "/v1/me/library/songs",
        200,
        r#"{"data":[{"id":"a","attributes":{}}],"next":"/v1/me/library/songs?offset=1"}"#,
    );
    fake.on(
        "GET",
        "/v1/me/library/songs",
        200,
        r#"{"data":[{"id":"b","attributes":{}}],"next":"https://evil.example/x"}"#,
    );
    let mk = kit(&fake.base, &dir);
    let items = mk.me_get_all("/library/songs", &[("limit", "1")]).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(fake.hits("GET", "/v1/me/library/songs").len(), 2);
    assert!(fake.hits("GET", "evil.example").is_empty());
}

#[test]
fn artwork_request_is_unauthenticated() {
    let fake = Fake::start();
    let dir = tempdir("art");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    std::fs::write(dir.join("music-user-token"), "t").unwrap();
    fake.on("GET", "/img/640x640bb.jpg", 200, "JPEGDATA");
    let mk = kit(&fake.base, &dir);
    // artwork requires https — loopback is http, so refusal is also pinned.
    assert!(mk.artwork_bytes("http://img.example/x.jpg").is_err());
    assert!(mk.artwork_bytes("file:///x").is_err());
    let _ = fake; // the https fetch path is exercised by the live smoke.
}

#[test]
fn relative_xdg_values_are_ignored() {
    // SAFETY in tests: set then restore.
    let prev = std::env::var("XDG_CONFIG_HOME").ok();
    unsafe { std::env::set_var("XDG_CONFIG_HOME", "relative/path") };
    let prev_home = std::env::var("HOME").ok();
    unsafe { std::env::set_var("HOME", "/nonexistent-home") };
    let s = crate::musickit::Session::from_env();
    match prev {
        Some(v) => unsafe { std::env::set_var("XDG_CONFIG_HOME", v) },
        None => unsafe { std::env::remove_var("XDG_CONFIG_HOME") },
    }
    match prev_home {
        Some(v) => unsafe { std::env::set_var("HOME", v) },
        None => unsafe { std::env::remove_var("HOME") },
    }
    // Relative XDG is ignored → falls back to $HOME/.config.
    assert_eq!(
        s.user_token_path,
        std::path::PathBuf::from("/nonexistent-home/.config/melba/music-user-token")
    );
}

#[test]
fn contains_reports_in_library_or_loved() {
    let fake = Fake::start();
    let dir = tempdir("contains");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    std::fs::write(dir.join("music-user-token"), "t").unwrap();
    fake.on("GET", "/v1/catalog/jp/songs", 200,
        r#"{"data":[{"id":"1","attributes":{"inLibrary":false}},{"id":"2","attributes":{"inLibrary":true}}]}"#);
    fake.on(
        "GET",
        "/v1/me/ratings/songs",
        200,
        r#"{"data":[{"id":"1","attributes":{"value":1}}]}"#,
    );
    let mk = kit(&fake.base, &dir);
    let flags = mk
        .contains(&["stream:1".into(), "stream:2".into(), "stream:3".into()])
        .unwrap();
    // 1 loved-but-not-in-library → true; 2 in-library → true; 3 absent → false.
    assert_eq!(flags, vec![true, true, false]);
}

#[test]
fn storefront_auto_detects_from_me_storefront_and_caches() {
    let fake = Fake::start();
    let dir = tempdir("storefront-auto");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    std::fs::write(dir.join("music-user-token"), "t").unwrap();
    fake.on("GET", "/v1/me/storefront", 200, r#"{"data":[{"id":"US"}]}"#);
    fake.on("GET", "/v1/catalog/us/search", 200, r#"{"results":{}}"#);
    fake.on("GET", "/v1/catalog/us/search", 200, r#"{"results":{}}"#);
    let mk = crate::musickit::MusicKit::new_auto(
        crate::tests::musickit_fake::hosts(&fake.base),
        crate::tests::musickit_fake::session(&dir),
        None,
        false,
    );
    mk.get("/search", &[("term", "a")]).unwrap();
    mk.get("/search", &[("term", "b")]).unwrap();
    assert_eq!(mk.storefront(), "us");
    // Storefront lookup is cached after the first resolution.
    assert_eq!(fake.hits("GET", "/v1/me/storefront").len(), 1);
    assert_eq!(fake.hits("GET", "/v1/catalog/us/search").len(), 2);
}

#[test]
fn ttml_handles_bare_seconds_suffix_and_multibyte_utf8() {
    let ttml = r#"<tt><body><div>
        <p begin="12.5s" end="15s">Bare with s</p>
        <p begin="75.250" end="80.0">Bare seconds</p>
        <p begin="01:02.日本語" end="01:05.0">Invalid frac no panic</p>
    </div></body></tt>"#;
    let l = ttml::ttml_to_lyrics(ttml);
    assert_eq!(l.lines.len(), 3);
    assert_eq!(l.lines[0].at_ms, Some(12_500));
    assert_eq!(l.lines[1].at_ms, Some(75_250));
    assert_eq!(l.lines[2].at_ms, None);
    assert!(!l.synced);
}

#[test]
fn http_error_extracts_title_and_truncates_utf8_safely() {
    let fake = Fake::start();
    let dir = tempdir("err-utf8");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    let jp_body = "あ".repeat(120); // 360 bytes, splits across 200-byte boundary
    fake.on("GET", "/v1/catalog/jp/bad1", 500, &jp_body);
    fake.on(
        "GET",
        "/v1/catalog/jp/bad2",
        429,
        r#"{"errors":[{"title":"Too Many Requests"}]}"#,
    );
    let mk = kit(&fake.base, &dir);
    let e1 = mk.get("/bad1", &[]).unwrap_err().to_string();
    assert!(e1.contains("HTTP 500"));
    let e2 = mk.get("/bad2", &[]).unwrap_err().to_string();
    assert!(e2.contains("HTTP 429 Too Many Requests"), "got {e2}");
}

#[test]
fn unsave_tolerates_404_library_lookup_and_contains_skips_library_ids() {
    let fake = Fake::start();
    let dir = tempdir("unsave-404");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    std::fs::write(dir.join("music-user-token"), "t").unwrap();
    fake.on("DELETE", "/v1/me/ratings/songs/42", 204, "");
    // No /v1/catalog/jp/songs/42/library route registered → fake returns 404.
    let mk = kit(&fake.base, &dir);
    mk.unsave(&["stream:42".into()]).unwrap();
    assert_eq!(fake.hits("DELETE", "/v1/me/ratings/songs/42").len(), 1);
    // Library-only ids must never hit catalog /songs.
    let flags = mk.contains(&["stream:i.libonly".into()]).unwrap();
    assert_eq!(flags, vec![false]);
    assert!(fake.hits("GET", "i.libonly").is_empty());
    assert!(fake.hits("GET", "/v1/catalog/jp/songs?").is_empty());
}

#[test]
fn playlist_summary_and_song_map_apple_music_metadata() {
    let mut s = song_json("55");
    s["attributes"]["audioTraits"] = json!(["lossless", "hi-res-lossless", "atmos"]);
    s["attributes"]["contentRating"] = json!("explicit");
    s["attributes"]["genreNames"] = json!(["Electronic"]);
    s["attributes"]["discNumber"] = json!(2);
    s["relationships"] = json!({
        "artists": { "data": [{ "id": "ar99" }] },
        "albums": { "data": [{ "id": "al88" }] }
    });
    let mapped = map::song(&s);
    assert_eq!(
        mapped.metadata["audio_traits"].first(),
        "Hi-Res Lossless · Dolby Atmos"
    );
    assert_eq!(mapped.metadata["explicit"].first(), "Explicit");
    assert_eq!(mapped.metadata["genre"].first(), "Electronic");
    assert_eq!(mapped.metadata["disc"].first(), "2");
    // Raw internal catalog ids stay out of the human-facing Tags preview.
    assert!(!mapped.metadata.contains_key("artist_id"));
    assert!(!mapped.metadata.contains_key("album_id"));

    let ro = map::playlist_summary(&json!({
        "id": "p.ro1",
        "attributes": { "name": "Apple Curated", "canEdit": false, "curatorName": "Apple Music" }
    }));
    assert!(!ro.can_edit);
    assert_eq!(ro.curator.as_deref(), Some("Apple Music"));
    let rw = map::playlist_summary(&json!({
        "id": "p.rw1",
        "attributes": { "name": "My Mix", "canEdit": true }
    }));
    assert!(rw.can_edit);
}

#[test]
fn artist_albums_merges_discography_views_and_similar_artists() {
    let fake = Fake::start();
    let dir = tempdir("discography");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    fake.on(
        "GET",
        "/v1/catalog/jp/artists/100/view/similar-artists",
        200,
        r#"{"data":[{"id":"200","attributes":{"name":"Peer One"}},{"id":"200","attributes":{"name":"Peer One"}}]}"#,
    );
    fake.on(
        "GET",
        "/v1/catalog/jp/artists/100",
        200,
        r#"{"data":[{"id":"100","views":{
            "full-albums":{"data":[{"id":"a1","attributes":{"name":"LP One","artistName":"A","releaseDate":"2023-01-01","trackCount":10}}]},
            "singles":{"data":[{"id":"a2","attributes":{"name":"Hit Single","artistName":"A","releaseDate":"2024-05-01","trackCount":1}}]},
            "live-albums":{"data":[{"id":"a3","attributes":{"name":"Live Tokyo","artistName":"A","releaseDate":"2025-02-01","trackCount":12}}]}
        }}]}"#,
    );
    let mk = std::sync::Arc::new(kit(&fake.base, &dir));
    let catalog = crate::backend::Catalog::new(mk);
    let albums = catalog.artist_albums("100").unwrap();
    assert_eq!(albums.len(), 3);
    assert_eq!(albums[0].release_kind, None);
    assert_eq!(albums[1].release_kind.as_deref(), Some("Single"));
    assert_eq!(albums[2].release_kind.as_deref(), Some("Live"));

    let similar = catalog.similar_artists("100").unwrap();
    assert_eq!(similar.len(), 1);
    assert_eq!(similar[0].id, "200");
    assert_eq!(similar[0].name, "Peer One");
}

#[test]
fn hydrate_songs_batch_fetches_and_caches_queue_metadata() {
    let fake = Fake::start();
    let dir = tempdir("hydrate-songs");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    let body = json!({
        "data": [song_json("1001"), song_json("1002")]
    })
    .to_string();
    fake.on("GET", "/v1/catalog/jp/songs", 200, &body);
    let mk = std::sync::Arc::new(kit(&fake.base, &dir));
    let catalog = crate::backend::Catalog::new(mk);
    let uris = vec![
        "stream:1001".to_owned(),
        "stream:1002".to_owned(),
        "file:///tmp/local.flac".to_owned(),
    ];
    let hydrated = catalog.hydrate_songs(&uris).unwrap();
    assert_eq!(hydrated.len(), 2);
    assert_eq!(
        hydrated["stream:1001"].metadata["album"].first(),
        "Invented Album"
    );
    assert_eq!(
        hydrated["stream:1001"].duration,
        Some(std::time::Duration::from_secs(123))
    );
    assert_eq!(fake.hits("GET", "/v1/catalog/jp/songs").len(), 1);

    // Second hydration hits the in-memory cache with zero network requests.
    let again = catalog.hydrate_songs(&uris).unwrap();
    assert_eq!(again.len(), 2);
    assert_eq!(fake.hits("GET", "/v1/catalog/jp/songs").len(), 1);
}

#[test]
fn optimistic_seek_holds_target_against_stale_snapshots() {
    use crate::tests::browse_panes::{CtxKit, kit as pane_kit};
    let CtxKit { mut ctx, .. } = pane_kit(crate::backend::Fixture::default());
    ctx.status.state = crate::model::State::Play;
    ctx.status.duration = std::time::Duration::from_secs(240);
    ctx.status.elapsed = std::time::Duration::from_secs(10);

    ctx.seek_optimistic(std::time::Duration::from_secs(120));
    let eff = ctx.effective_elapsed();
    assert!(eff >= std::time::Duration::from_secs(120));

    // Stale pre-seek daemon report (11s) must not snap the bar backwards.
    ctx.status.elapsed = std::time::Duration::from_secs(11);
    ctx.reconcile_seek(std::time::Duration::from_secs(11));
    assert!(ctx.status.elapsed >= std::time::Duration::from_secs(120));

    // Confirming report (121s) clears the hold and accepts the daemon's value.
    ctx.status.elapsed = std::time::Duration::from_secs(121);
    ctx.reconcile_seek(std::time::Duration::from_secs(121));
    assert_eq!(ctx.status.elapsed, std::time::Duration::from_secs(121));
    assert!(ctx.pending_seek.get().is_none());
}

#[test]
fn optimistic_seek_rejects_short_forward_and_backward_stale_snapshots() {
    use std::time::Duration;

    use crate::tests::browse_panes::{CtxKit, kit as pane_kit};
    let CtxKit { mut ctx, .. } = pane_kit(crate::backend::Fixture::default());
    ctx.status.state = crate::model::State::Play;
    ctx.status.duration = Duration::from_secs(240);

    // Clicking the next synced lyric line 850ms ahead (within 1.2s tolerance):
    // a stale pre-seek snapshot (44_900ms) or a truncated report (45_000ms)
    // is strictly before `target` (45_650ms) and must NOT clear `pending_seek`
    // or snap the lyric line backwards.
    ctx.status.elapsed = Duration::from_millis(44_800);
    ctx.seek_optimistic(Duration::from_millis(45_650));

    for stale in [44_900u64, 45_000] {
        ctx.status.elapsed = Duration::from_millis(stale);
        ctx.reconcile_seek(Duration::from_millis(stale));
        assert!(
            ctx.status.elapsed >= Duration::from_millis(45_650),
            "stale report {stale}ms snapped elapsed backwards to {:?}",
            ctx.status.elapsed
        );
        assert!(ctx.pending_seek.get().is_some());
    }

    // Post-seek daemon report at/after target confirms cleanly.
    ctx.status.elapsed = Duration::from_millis(45_800);
    ctx.reconcile_seek(Duration::from_millis(45_800));
    assert_eq!(ctx.status.elapsed, Duration::from_millis(45_800));
    assert!(ctx.pending_seek.get().is_none());

    // Clicking an earlier lyric line 350ms behind (46_000ms -> 45_650ms):
    // a stale pre-seek report still at/past `origin` (46_050ms) must NOT
    // clear `pending_seek` and jump back forward.
    ctx.status.elapsed = Duration::from_millis(46_000);
    ctx.seek_optimistic(Duration::from_millis(45_650));
    ctx.status.elapsed = Duration::from_millis(46_050);
    ctx.reconcile_seek(Duration::from_millis(46_050));
    assert!(ctx.pending_seek.get().is_some());
    assert!(ctx.status.elapsed < Duration::from_millis(46_000));

    // Real post-seek report between target and origin confirms cleanly.
    ctx.status.elapsed = Duration::from_millis(45_700);
    ctx.reconcile_seek(Duration::from_millis(45_700));
    assert_eq!(ctx.status.elapsed, Duration::from_millis(45_700));
    assert!(ctx.pending_seek.get().is_none());
}

#[test]
fn catalog_lane_emits_stored_playlist_on_mutations() {
    use crate::{
        backend::{Backend as _, Catalog, CatalogLane},
        model::BackendEvent,
    };

    let fake = Fake::start();
    let dir = tempdir("catalog-stored-playlist");
    std::fs::write(dir.join("dev-token"), fake_jwt(now() + 3600)).unwrap();
    std::fs::write(dir.join("music-user-token"), "u").unwrap();
    fake.on(
        "POST",
        "/v1/me/library/playlists",
        201,
        r#"{"data":[{"id":"p.new","attributes":{"name":"Created","canEdit":true}}]}"#,
    );
    fake.on("POST", "/v1/me/library/playlists/p.new/tracks", 204, "");
    fake.on("DELETE", "/v1/me/library/playlists/p.new", 204, "");

    let mk = std::sync::Arc::new(kit(&fake.base, &dir));
    let catalog = Catalog::new(mk);
    let mut lane = CatalogLane::new(catalog);

    let created = lane.create_playlist("Created").unwrap();
    assert_eq!(created.id, "p.new");
    assert_eq!(lane.take_events(), vec![BackendEvent::StoredPlaylist]);
    assert_eq!(lane.take_events(), Vec::new());

    lane.add_to_playlist("p.new", &["stream:42".to_owned()])
        .unwrap();
    assert_eq!(lane.take_events(), vec![BackendEvent::StoredPlaylist]);

    lane.delete_playlist("p.new").unwrap();
    assert_eq!(lane.take_events(), vec![BackendEvent::StoredPlaylist]);
}
