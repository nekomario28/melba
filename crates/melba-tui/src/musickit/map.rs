// Melba-side file (no upstream counterpart): Apple Music JSON → melba-tui
// model mapping, ported from crates/melba/src/mk.rs's song/album/artist/
// playlist mappers onto the TUI's own model types.
use std::time::Duration;

use serde_json::Value;

use crate::model::{AlbumSummary, ArtistSummary, PlaylistSummary, Song};

fn str_of(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

fn u32_of(v: &Value, key: &str) -> u32 {
    v[key].as_u64().unwrap_or(0) as u32
}

/// Apple artwork `{w}x{h}` templates; incomplete templates 400, so every
/// placeholder is filled.
pub(crate) fn artwork_url(template: &str, width: u32, height: u32) -> String {
    template
        .replace("{w}", &width.to_string())
        .replace("{h}", &height.to_string())
        .replace("{c}", "bb")
        .replace("{f}", "jpg")
}

/// Format Apple Music `attributes.audioTraits` into a concise display badge.
pub(crate) fn format_audio_traits(traits: &Value) -> Option<String> {
    let arr = traits.as_array()?;
    let mut has_hires = false;
    let mut has_lossless = false;
    let mut has_atmos = false;
    for t in arr.iter().filter_map(Value::as_str) {
        match t {
            "hi-res-lossless" => has_hires = true,
            "lossless" => has_lossless = true,
            "atmos" | "spatial" => has_atmos = true,
            _ => {}
        }
    }
    let mut parts = Vec::new();
    if has_hires {
        parts.push("Hi-Res Lossless");
    } else if has_lossless {
        parts.push("Lossless");
    }
    if has_atmos {
        parts.push("Dolby Atmos");
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

/// Catalog song/library-song object → `Song` (`file = "stream:<id>"`).
///
/// library-songs carry `i.*` ids nothing else resolves; the playable catalog
/// id is `playParams.reportingId`, then `playParams.catalogId` (`mk::song`).
pub(crate) fn song(d: &Value) -> Song {
    let attrs = &d["attributes"];
    let pp = &attrs["playParams"];
    let id = pp["reportingId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| pp["catalogId"].as_str().filter(|s| !s.is_empty()))
        .map_or_else(|| str_of(d, "id"), str::to_string);
    let mut s = Song {
        file: format!("stream:{id}"),
        duration: (u32_of(attrs, "durationInMillis") > 0)
            .then(|| Duration::from_millis(u64::from(u32_of(attrs, "durationInMillis")))),
        ..Default::default()
    };
    let name = str_of(attrs, "name");
    if !name.is_empty() {
        s.metadata.insert("title".to_owned(), name.into());
    }
    let artist = str_of(attrs, "artistName");
    if !artist.is_empty() {
        s.metadata.insert("artist".to_owned(), artist.into());
    }
    let album = str_of(attrs, "albumName");
    if !album.is_empty() {
        s.metadata.insert("album".to_owned(), album.into());
    }
    let track = u32_of(attrs, "trackNumber");
    if track > 0 {
        s.metadata
            .insert("track".to_owned(), track.to_string().into());
    }
    let disc = u32_of(attrs, "discNumber");
    if disc > 0 {
        s.metadata
            .insert("disc".to_owned(), disc.to_string().into());
    }
    if let Some(date) = attrs["releaseDate"].as_str().filter(|v| !v.is_empty()) {
        s.metadata.insert("date".to_owned(), date.to_owned().into());
    }
    if let Some(genre) = attrs["genreNames"]
        .as_array()
        .and_then(|g| g.first())
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
    {
        s.metadata
            .insert("genre".to_owned(), genre.to_owned().into());
    }
    if attrs["contentRating"].as_str() == Some("explicit") {
        s.metadata
            .insert("explicit".to_owned(), "Explicit".to_owned().into());
    }
    if let Some(traits) = format_audio_traits(&attrs["audioTraits"]) {
        s.metadata.insert("audio_traits".to_owned(), traits.into());
    }
    if let Some(artist_id) = d["relationships"]["artists"]["data"][0]["id"]
        .as_str()
        .filter(|v| !v.is_empty())
    {
        s.metadata
            .insert("artist_id".to_owned(), artist_id.to_owned().into());
    }
    if let Some(album_id) = d["relationships"]["albums"]["data"][0]["id"]
        .as_str()
        .filter(|v| !v.is_empty())
    {
        s.metadata
            .insert("album_id".to_owned(), album_id.to_owned().into());
    }
    // Prefer the album relationship's artwork when supplied (mk.rs); the
    // `art_url` key is the same one the melbad queue mapping writes.
    let rel_art = &d["relationships"]["albums"]["data"][0]["attributes"]["artwork"]["url"];
    let art = rel_art
        .as_str()
        .filter(|u| !u.is_empty())
        .or_else(|| attrs["artwork"]["url"].as_str().filter(|u| !u.is_empty()));
    if let Some(url) = art {
        s.metadata
            .insert("art_url".to_owned(), artwork_url(url, 600, 600).into());
    }
    s
}

/// `data` array → songs.
pub(crate) fn songs(data: &[Value]) -> Vec<Song> {
    data.iter().map(song).collect()
}

/// Artist object → `ArtistSummary` (`r.` library ids and bare catalog ids
/// both carry through as-is; catalog id is captured when present).
pub(crate) fn artist_summary(d: &Value) -> ArtistSummary {
    let id = str_of(d, "id");
    let catalog_id = d["relationships"]["catalog"]["data"][0]["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| (!id.is_empty() && !id.starts_with("r.")).then(|| id.clone()));
    ArtistSummary {
        id,
        name: str_of(&d["attributes"], "name"),
        catalog_id,
    }
}

/// Album object → `AlbumSummary`. `l.` = library album, bare = catalog.
pub(crate) fn album_summary(d: &Value) -> AlbumSummary {
    album_summary_with_kind(d, None)
}

/// Album object → `AlbumSummary` with an optional discography release kind badge.
pub(crate) fn album_summary_with_kind(d: &Value, release_kind: Option<&str>) -> AlbumSummary {
    let id = str_of(d, "id");
    let attrs = &d["attributes"];
    let year = attrs["releaseDate"]
        .as_str()
        .and_then(|d| d.split('-').next())
        .and_then(|y| y.parse::<u16>().ok())
        .filter(|&y| y > 0);
    let catalog_id = d["relationships"]["catalog"]["data"][0]["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            attrs["playParams"]["catalogId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .or_else(|| (!id.is_empty() && !id.starts_with("l.")).then(|| id.clone()));
    AlbumSummary {
        id,
        name: str_of(attrs, "name"),
        artist: str_of(attrs, "artistName"),
        year,
        track_count: u32_of(attrs, "trackCount") as usize,
        catalog_id,
        release_kind: release_kind.map(str::to_string),
    }
}

/// Playlist object → `PlaylistSummary` (`p.*` library / `pl.*` catalog).
pub(crate) fn playlist_summary(d: &Value) -> PlaylistSummary {
    let id = str_of(d, "id");
    let attrs = &d["attributes"];
    let can_edit = attrs["canEdit"]
        .as_bool()
        .unwrap_or_else(|| id.starts_with("p."));
    let curator = attrs["curatorName"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    PlaylistSummary {
        id,
        name: str_of(attrs, "name"),
        can_edit,
        curator,
    }
}
