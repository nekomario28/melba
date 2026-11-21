// Melba-side file (no upstream counterpart): synchronous Apple Music
// (MusicKit) client for melba-tui, ported from crates/melba/src/mk.rs
// (async reqwest) onto blocking ureq — same endpoints, same shared session
// files, same Origin requirement.
//
// Session files are shared with `melbad`, ownership is not:
//   developer token   ~/.cache/melba/dev-token   (shared cache, atomic writes)
//   music-user-token  ~/.config/melba/music-user-token  (read-only here;
//   `melbad auth open` signs in; the GUI may delete it on 401 — we never do)
pub mod map;
pub mod ttml;

use std::{
    fmt,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::Value;

use crate::backend::SignInRequired;

const ORIGIN: &str = "https://music.apple.com";

/// Artwork used by the album-art pane: a public CDN thumbnail, bounded so a
/// hostile or broken response cannot fill memory.
const ARTWORK_CAP: usize = 8 * 1024 * 1024;

/// `/me/ratings/songs` accepts a comma-separated id list; 50 keeps the URL
/// well inside what the service answers.
const RATINGS_BATCH: usize = 50;

/// Lists follow `next` links at most this far (matches the daemon's cap).
pub(crate) const MAX_PAGES: usize = 50;

/// Endpoint bases. Every one is replaceable so tests run against a loopback
/// HTTP fake; production values come from [`Hosts::apple`].
#[derive(Debug, Clone)]
pub struct Hosts {
    /// `https://api.music.apple.com` — `next` links re-join under this root.
    pub api_root: String,
    /// Catalog reads: `{catalog}/{storefront}{path}`.
    pub catalog: String,
    /// Lyrics: `{amp_catalog}/{storefront}/songs/{id}/lyrics`.
    pub amp_catalog: String,
    /// `/v1/me` reads.
    pub me: String,
    /// `/v1/me` writes — the web player's own edge; api.music.apple.com
    /// refuses web-origin token writes.
    pub amp_me: String,
    /// Storefront page embedding the developer-token JS bundle.
    pub token_page: String,
    /// Scheme+authority the token page's JS bundle path re-joins under.
    pub js_base: String,
}

impl Hosts {
    pub(crate) fn apple() -> Self {
        Self {
            api_root: "https://api.music.apple.com".into(),
            catalog: "https://api.music.apple.com/v1/catalog".into(),
            amp_catalog: "https://amp-api-edge.music.apple.com/v1/catalog".into(),
            me: "https://api.music.apple.com/v1/me".into(),
            amp_me: "https://amp-api-edge.music.apple.com/v1/me".into(),
            token_page: "https://music.apple.com/us".into(),
            js_base: "https://music.apple.com".into(),
        }
    }
}

/// Where the shared session files live. Injectable so tests never touch the
/// user's real tokens.
#[derive(Debug, Clone)]
pub struct Session {
    pub user_token_path: PathBuf,
    pub dev_token_path: PathBuf,
}

impl Session {
    pub(crate) fn from_env() -> Self {
        Self {
            user_token_path: xdg_path("XDG_CONFIG_HOME", ".config", "music-user-token"),
            dev_token_path: xdg_path("XDG_CACHE_HOME", ".cache", "dev-token"),
        }
    }
}

/// `$XDG_*_HOME/melba/<name>` with `$HOME` fallback; a non-absolute XDG
/// value is ignored (that exact fallback bug bit a GUI test earlier).
fn xdg_path(var: &str, fallback: &str, name: &str) -> PathBuf {
    let dir = std::env::var(var)
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(fallback))
        })
        .unwrap_or_else(|| PathBuf::from(fallback));
    dir.join("melba").join(name)
}

/// Blocking Apple Music client. `dev` caches the developer token in memory;
/// the on-disk cache is shared with `melbad`.
pub struct MusicKit {
    http: ureq::Agent,
    hosts: Hosts,
    session: Session,
    dev: Mutex<Option<String>>,
    storefront: String,
    /// Live-smoke guard: when set, non-GET requests fail before the wire.
    read_only: bool,
}

impl fmt::Debug for MusicKit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MusicKit")
            .field("hosts", &self.hosts)
            .field("session", &self.session)
            .field("storefront", &self.storefront)
            .field("read_only", &self.read_only)
            .finish_non_exhaustive()
    }
}

type MResult<T> = anyhow::Result<T>;

fn err(path: &str, code: u16, body: &str) -> anyhow::Error {
    anyhow::anyhow!("{path}: HTTP {code} {}", &body[..body.len().min(200)])
}

fn http_err(e: ureq::Error) -> anyhow::Error {
    e.into()
}

impl MusicKit {
    /// Production client: env storefront (`MELBA_STORE`, default `jp`),
    /// env proxy, real session paths.
    pub fn from_env() -> Self {
        let storefront = std::env::var("MELBA_STORE").unwrap_or_else(|_| "jp".into());
        Self::new(Hosts::apple(), Session::from_env(), &storefront, false)
    }

    /// Crate-visible constructor for tests: explicit endpoints and session
    /// paths; `read_only` fails any non-GET request (live-smoke guard).
    pub(crate) fn new(hosts: Hosts, session: Session, storefront: &str, read_only: bool) -> Self {
        let config = ureq::config::Config::builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent(concat!(
                "melba-tui/",
                env!("CARGO_PKG_VERSION"),
                " (musickit)"
            ))
            .http_status_as_error(false)
            .proxy(ureq::Proxy::try_from_env())
            .build();
        Self {
            http: ureq::Agent::new_with_config(config),
            hosts,
            session,
            dev: Mutex::new(None),
            storefront: storefront.to_owned(),
            read_only,
        }
    }

    // ---- tokens -----------------------------------------------------------

    /// Trimmed music-user-token, re-read per request so `melbad auth open`
    /// takes effect without a restart. Never written or deleted here.
    fn user_token(&self) -> Option<String> {
        std::fs::read_to_string(&self.session.user_token_path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    fn dev_token(&self) -> MResult<String> {
        self.dev_token_inner(false)
    }

    /// `force` skips both caches — used by the 401 retry, which must
    /// actually refetch rather than re-trust the rejected token.
    fn dev_token_inner(&self, force: bool) -> MResult<String> {
        if !force && let Some(t) = self.dev.lock().ok().and_then(|d| d.clone()) {
            return Ok(t);
        }
        let cached = (!force)
            .then(|| {
                std::fs::read_to_string(&self.session.dev_token_path)
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| exp_of(s).is_some_and(|e| e > now() + 300))
            })
            .flatten();
        let t = if let Some(t) = cached {
            t
        } else {
            let t = self.dev_token_fetch()?;
            if let Err(e) = self.write_dev_cache(&t) {
                log::warn!(error:? = e; "Could not write the dev-token cache");
            }
            t
        };
        if let Ok(mut d) = self.dev.lock() {
            *d = Some(t.clone());
        }
        Ok(t)
    }

    /// Atomic dev-token cache write: same-dir temp file, 0600, rename.
    fn write_dev_cache(&self, token: &str) -> std::io::Result<()> {
        use std::io::Write as _;
        let path = &self.session.dev_token_path;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        {
            let mut f = std::fs::File::create(&tmp)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
            }
            f.write_all(token.as_bytes())?;
        }
        std::fs::rename(&tmp, path)
    }

    /// Drop the in-memory token only; the shared cache file is overwritten
    /// by the successful refetch, never deleted by us.
    fn invalidate_dev(&self) {
        if let Ok(mut d) = self.dev.lock() {
            *d = None;
        }
    }

    /// music.apple.com's storefront HTML links an app bundle embedding
    /// several JWTs; the catalog-valid one has `iss` == `AMPWebPlay`.
    fn dev_token_fetch(&self) -> MResult<String> {
        let html = self
            .http
            .get(&self.hosts.token_page)
            .call()
            .map_err(http_err)?
            .into_body()
            .read_to_string()
            .map_err(|e| anyhow::anyhow!("token page body: {e}"))?;
        let js_path = extract_js_path(&html)
            .ok_or_else(|| anyhow::anyhow!("no /assets/index~*.js on storefront"))?;
        let js = self
            .http
            .get(format!("{}{js_path}", self.hosts.js_base))
            .call()
            .map_err(http_err)?
            .into_body()
            .read_to_string()
            .map_err(|e| anyhow::anyhow!("js body: {e}"))?;
        let mut first_jwt = None;
        for m in js.match_indices("eyJ") {
            let cand: String = js[m.0..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
                .collect();
            if cand.matches('.').count() != 2 || cand.len() < 100 {
                continue;
            }
            if let Some(payload) = cand.split('.').nth(1)
                && let Ok(bytes) = b64url(payload)
                && let Ok(v) = serde_json::from_slice::<Value>(&bytes)
            {
                match v["iss"].as_str() {
                    Some("AMPWebPlay") => return Ok(cand),
                    Some(_) if first_jwt.is_none() => first_jwt = Some(cand),
                    _ => {}
                }
            }
        }
        first_jwt.ok_or_else(|| anyhow::anyhow!("no developer token found in app bundle"))
    }

    // ---- low-level requests ----------------------------------------------

    /// Catalog GET. Retries once on 401 with a refetched developer token.
    pub(crate) fn get(&self, path: &str, query: &[(&str, &str)]) -> MResult<Value> {
        let mut retried = false;
        let mut dt = self.dev_token()?;
        loop {
            let mut req = self
                .http
                .get(format!("{}/{}{path}", self.hosts.catalog, self.storefront))
                .header("Authorization", format!("Bearer {dt}"))
                .header("Origin", ORIGIN);
            if let Some(ut) = self.user_token() {
                req = req.header("Music-User-Token", ut);
            }
            let mut res = req
                .query_pairs(query.iter().copied())
                .call()
                .map_err(http_err)?;
            let status = res.status().as_u16();
            let body = res.body_mut().read_to_string().map_err(http_err)?;
            if status == 401 && !retried {
                retried = true;
                self.invalidate_dev();
                dt = self.dev_token_inner(true)?;
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(err(path, status, &body));
            }
            return serde_json::from_str(&body).map_err(|e| anyhow::anyhow!("{path}: json: {e}"));
        }
    }

    /// Absolute catalog GET for a `/v1/...` next path (same headers/401
    /// handling as [`get`](Self::get)).
    pub(crate) fn get_abs(&self, path_and_query: &str) -> MResult<Value> {
        // `next` paths carry their own query string; they are catalog reads.
        let mut retried = false;
        let mut dt = self.dev_token()?;
        loop {
            let mut req = self
                .http
                .get(format!("{}{path_and_query}", self.hosts.api_root))
                .header("Authorization", format!("Bearer {dt}"))
                .header("Origin", ORIGIN);
            if let Some(ut) = self.user_token() {
                req = req.header("Music-User-Token", ut);
            }
            let mut res = req.call().map_err(http_err)?;
            let status = res.status().as_u16();
            let body = res.body_mut().read_to_string().map_err(http_err)?;
            if status == 401 && !retried {
                retried = true;
                self.invalidate_dev();
                dt = self.dev_token_inner(true)?;
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(err(path_and_query, status, &body));
            }
            return serde_json::from_str(&body)
                .map_err(|e| anyhow::anyhow!("{path_and_query}: json: {e}"));
        }
    }

    /// `/v1/me/*` read; needs the music-user-token. Missing token and a 401
    /// answer are [`SignInRequired`], not generic errors; the token file is
    /// never touched by us.
    pub(crate) fn me_get(&self, path: &str, query: &[(&str, &str)]) -> MResult<Value> {
        let ut = self.user_token().ok_or(SignInRequired { expired: false })?;
        let dt = self.dev_token()?;
        let mut res = self
            .http
            .get(format!("{}{path}", self.hosts.me))
            .header("Authorization", format!("Bearer {dt}"))
            .header("Music-User-Token", ut)
            .header("Origin", ORIGIN)
            .query_pairs(query.iter().copied())
            .call()
            .map_err(http_err)?;
        let status = res.status().as_u16();
        let body = res.body_mut().read_to_string().map_err(http_err)?;
        if status == 401 {
            return Err(SignInRequired { expired: true }.into());
        }
        if !(200..300).contains(&status) {
            return Err(err(path, status, &body));
        }
        crate::backend::note_sign_in_ok();
        serde_json::from_str(&body).map_err(|e| anyhow::anyhow!("{path}: json: {e}"))
    }

    /// `next` following for `/v1/me` lists (the `next` path is absolute
    /// `/v1/me/...`; strip the `path` prefix and re-issue via [`me_get`]).
    pub(crate) fn me_get_all(&self, path: &str, query: &[(&str, &str)]) -> MResult<Vec<Value>> {
        let mut items = Vec::new();
        let mut next: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let v = match &next {
                Some(p) => self.me_get(p, &[])?,
                None => self.me_get(path, query)?,
            };
            items.extend(v["data"].as_array().into_iter().flatten().cloned());
            let n = v["next"]
                .as_str()
                .and_then(|s| s.strip_prefix("/v1/me").map(str::to_string));
            if n.is_none() {
                break;
            }
            next = n;
        }
        Ok(items)
    }

    /// POST/PUT/DELETE on `/v1/me` via amp-api-edge, with an optional JSON
    /// body; empty body sends `Content-Length: 0` like mk.rs.
    fn me_send(
        &self,
        method: &str,
        path: &str,
        query: &[(String, String)],
        body: Option<&Value>,
    ) -> MResult<Value> {
        if self.read_only && method != "GET" {
            anyhow::bail!("read-only client refuses {method} {path}");
        }
        let ut = self.user_token().ok_or(SignInRequired { expired: false })?;
        let dt = self.dev_token()?;
        let url = format!("{}{path}", self.hosts.amp_me);
        // ureq types bodied and bodiless builders differently, so the DELETE
        // (bodiless) and POST/PUT paths are assembled separately.
        let qp = query.iter().map(|(k, v)| (k.as_str(), v.as_str()));
        let mut res = if method == "DELETE" || method == "GET" {
            let r = match method {
                "DELETE" => self.http.delete(&url),
                _ => self.http.get(&url),
            };
            r.header("Authorization", format!("Bearer {dt}"))
                .header("Music-User-Token", ut)
                .header("Origin", ORIGIN)
                .query_pairs(qp)
                .call()
        } else {
            let r = if method == "PUT" {
                self.http.put(&url)
            } else {
                self.http.post(&url)
            };
            let r = r
                .header("Authorization", format!("Bearer {dt}"))
                .header("Music-User-Token", ut)
                .header("Origin", ORIGIN)
                .query_pairs(qp);
            match body {
                Some(b) => r.header("Content-Type", "application/json").send_json(b),
                None => r.send_empty(),
            }
        }
        .map_err(http_err)?;
        let status = res.status().as_u16();
        let text = res.body_mut().read_to_string().map_err(http_err)?;
        if (200..300).contains(&status) || status == 202 {
            crate::backend::note_sign_in_ok();
            return Ok(serde_json::from_str(&text).unwrap_or(Value::Null));
        }
        if status == 401 {
            return Err(SignInRequired { expired: true }.into());
        }
        Err(err(path, status, &text))
    }

    fn me_write(&self, method: &str, path: &str, query: &[(String, String)]) -> MResult<()> {
        self.me_send(method, path, query, None).map(|_| ())
    }

    // ---- library membership / favorites -----------------------------------

    /// Like/dislike value per song id, from `/me/ratings/songs`. Missing ids
    /// are unrated; a refused rating read only means the library answer
    /// stands alone.
    fn ratings(&self, ids: &[String]) -> std::collections::HashMap<String, i64> {
        let mut out = std::collections::HashMap::new();
        for chunk in ids.chunks(RATINGS_BATCH) {
            let joined = chunk.join(",");
            match self.me_get("/ratings/songs", &[("ids", joined.as_str())]) {
                Ok(v) => {
                    for item in v["data"].as_array().into_iter().flatten() {
                        if let (Some(id), Some(value)) =
                            (item["id"].as_str(), item["attributes"]["value"].as_i64())
                        {
                            out.insert(id.to_string(), value);
                        }
                    }
                }
                Err(error) => log::warn!("ratings read failed: {error}"),
            }
        }
        out
    }

    /// Per-uri saved flags (in library or rated 1), batched per kind.
    /// Unmapped uris report false.
    pub(crate) fn contains(&self, uris: &[String]) -> MResult<Vec<bool>> {
        let mut flags = vec![false; uris.len()];
        for kind in ["songs", "albums", "artists", "playlists"] {
            let idx: Vec<usize> = uris
                .iter()
                .enumerate()
                .filter(|(_, u)| apple_ref(u).map(|r| r.0) == Some(kind))
                .map(|(i, _)| i)
                .collect();
            if idx.is_empty() {
                continue;
            }
            let ids: Vec<String> = idx
                .iter()
                .filter_map(|&i| apple_ref(&uris[i]).map(|r| r.1.to_string()))
                .collect();
            let fields = format!("fields[{kind}]");
            let v = self.get(
                &format!("/{kind}"),
                &[
                    ("ids", ids.join(",").as_str()),
                    (fields.as_str(), "inLibrary"),
                ],
            )?;
            let mut by_id = std::collections::HashMap::new();
            for item in v["data"].as_array().into_iter().flatten() {
                if let (Some(id), Some(flag)) = (
                    item["id"].as_str(),
                    item["attributes"]["inLibrary"].as_bool(),
                ) {
                    by_id.insert(id.to_string(), flag);
                }
            }
            for (n, &i) in idx.iter().enumerate() {
                flags[i] = *by_id.get(&ids[n]).unwrap_or(&false);
            }
            if kind == "songs" {
                let ratings = self.ratings(&ids);
                for (n, &i) in idx.iter().enumerate() {
                    flags[i] = saved_flag(flags[i], ratings.get(&ids[n]).copied());
                }
            }
        }
        Ok(flags)
    }

    /// Record or clear the like/dislike rating for a song.
    fn set_rating(&self, id: &str, value: Option<i64>) -> MResult<()> {
        match value {
            Some(value) => {
                let body = rating_body(value);
                self.me_send("PUT", &format!("/ratings/songs/{id}"), &[], Some(&body))
                    .map(|_| ())
            }
            None => self.me_write("DELETE", &format!("/ratings/songs/{id}"), &[]),
        }
    }

    /// Save catalog uris to the user library — one POST per kind. A single
    /// song is also rated 1; a bulk save sends no ratings (mk.rs contract).
    pub(crate) fn save(&self, uris: &[String]) -> MResult<()> {
        for kind in ["songs", "albums", "artists", "playlists"] {
            let ids: Vec<String> = uris
                .iter()
                .filter_map(|u| apple_ref(u))
                .filter(|(k, _)| *k == kind)
                .map(|(_, id)| id.to_string())
                .collect();
            if ids.is_empty() {
                continue;
            }
            self.me_write(
                "POST",
                "/library",
                &[(format!("ids[{kind}]"), ids.join(","))],
            )?;
            if kind == "songs"
                && let [id] = ids.as_slice()
                && let Err(error) = self.set_rating(id, Some(1))
            {
                log::warn!("could not rate {id}: {error}");
            }
        }
        Ok(())
    }

    /// Remove catalog uris: clear the song rating first (a loved song may
    /// have no library copy), then DELETE the library copy resolved through
    /// the catalog `/library` relationship; absent copies are a no-op.
    pub(crate) fn unsave(&self, uris: &[String]) -> MResult<()> {
        for uri in uris {
            let Some((kind, id)) = apple_ref(uri) else {
                continue;
            };
            if kind == "songs"
                && let Err(error) = self.set_rating(id, None)
            {
                log::warn!("could not clear the rating for {id}: {error}");
            }
            let v = self.get(&format!("/{kind}/{id}/library"), &[])?;
            let Some(lib) = v["data"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|d| d["id"].as_str())
            else {
                continue;
            };
            self.me_write("DELETE", &format!("/library/{kind}/{lib}"), &[])?;
        }
        Ok(())
    }

    // ---- playlists ---------------------------------------------------------

    pub(crate) fn playlist_create(
        &self,
        name: &str,
        description: &str,
    ) -> MResult<crate::model::PlaylistSummary> {
        let body = serde_json::json!({
            "attributes": { "name": name, "description": description },
        });
        let v = self.me_send("POST", "/library/playlists", &[], Some(&body))?;
        Ok(map::playlist_summary(&v["data"][0]))
    }

    pub(crate) fn playlist_add(&self, playlist_id: &str, uris: &[String]) -> MResult<()> {
        let data: Vec<Value> = uris
            .iter()
            .filter_map(|u| apple_ref(u))
            .filter(|(kind, _)| *kind == "songs")
            .map(|(_, id)| serde_json::json!({"id": id, "type": "songs"}))
            .collect();
        if data.is_empty() {
            return Ok(());
        }
        let body = serde_json::json!({ "data": data });
        self.me_send(
            "POST",
            &format!("/library/playlists/{playlist_id}/tracks"),
            &[],
            Some(&body),
        )
        .map(|_| ())
    }

    /// DELETE {pid}?ids[library-songs]={i.*}&mode=all — each uri resolves
    /// its library-song `i.*` id through the catalog relationship first.
    pub(crate) fn playlist_remove(&self, playlist_id: &str, uris: &[String]) -> MResult<()> {
        let mut lib_ids = Vec::new();
        for uri in uris {
            let Some(("songs", id)) = apple_ref(uri) else {
                continue;
            };
            let v = self.get(&format!("/songs/{id}/library"), &[])?;
            if let Some(lib) = v["data"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|d| d["id"].as_str())
            {
                lib_ids.push(lib.to_string());
            }
        }
        if lib_ids.is_empty() {
            return Ok(());
        }
        self.me_write(
            "DELETE",
            &format!("/library/playlists/{playlist_id}"),
            &[
                ("ids[library-songs]".to_string(), lib_ids.join(",")),
                ("mode".to_string(), "all".to_string()),
            ],
        )
    }

    /// Which `uris` the playlist already contains, by catalog id.
    pub(crate) fn playlist_duplicates(
        &self,
        playlist_id: &str,
        uris: &[String],
    ) -> MResult<Vec<String>> {
        let v = self.me_get(
            &format!("/library/playlists/{playlist_id}/tracks"),
            &[("limit", "100")],
        )?;
        let have: std::collections::HashSet<String> = v["data"]
            .as_array()
            .map(|d| {
                d.iter()
                    .filter_map(|t| {
                        t["attributes"]["playParams"]["catalogId"]
                            .as_str()
                            .or_else(|| t["id"].as_str())
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(uris
            .iter()
            .filter(|u| apple_ref(u).is_some_and(|(_, id)| have.contains(id)))
            .cloned()
            .collect())
    }

    pub(crate) fn playlist_delete(&self, playlist_id: &str) -> MResult<()> {
        self.me_write("DELETE", &format!("/library/playlists/{playlist_id}"), &[])
    }

    // ---- lyrics / artwork --------------------------------------------------

    /// Synced lyrics, or `None` for instrumentals/unavailable. The amp edge
    /// serves the endpoint the public developer token cannot reach; a
    /// missing token is [`SignInRequired`].
    pub(crate) fn lyrics(&self, id: &str) -> MResult<Option<crate::model::Lyrics>> {
        let Some(ut) = self.user_token() else {
            return Err(SignInRequired { expired: false }.into());
        };
        let dt = self.dev_token()?;
        let mut res = self
            .http
            .get(format!(
                "{}/{}/songs/{id}/lyrics",
                self.hosts.amp_catalog, self.storefront
            ))
            .header("Authorization", format!("Bearer {dt}"))
            .header("Music-User-Token", ut)
            .header("Origin", ORIGIN)
            .call()
            .map_err(http_err)?;
        let status = res.status().as_u16();
        if status == 404 {
            return Ok(None);
        }
        let body = res.body_mut().read_to_string().map_err(http_err)?;
        if status == 401 {
            return Err(SignInRequired { expired: true }.into());
        }
        if !(200..300).contains(&status) {
            return Err(err("lyrics", status, &body));
        }
        let v: Value =
            serde_json::from_str(&body).map_err(|e| anyhow::anyhow!("lyrics: json: {e}"))?;
        let ttml = v["data"]
            .as_array()
            .and_then(|d| d[0]["attributes"]["ttml"].as_str())
            .or_else(|| v["data"][0]["attributes"]["ttml"].as_str())
            .or_else(|| v["data"][0]["attributes"]["ttmlLocalizations"].as_str());
        Ok(ttml.map(ttml::ttml_to_lyrics))
    }

    /// Artwork bytes for an `https` CDN URL the API itself produced: no
    /// auth headers, body bounded by [`ARTWORK_CAP`].
    pub(crate) fn artwork_bytes(&self, url: &str) -> MResult<Vec<u8>> {
        if !artwork_url_ok(url) {
            anyhow::bail!("artwork URL refused");
        }
        let mut res = self.http.get(url).call().map_err(http_err)?;
        if !res.status().is_success() {
            anyhow::bail!("artwork: HTTP {}", res.status().as_u16());
        }
        let bytes = res
            .body_mut()
            .with_config()
            .limit(ARTWORK_CAP as u64 + 1)
            .read_to_vec()
            .map_err(http_err)?;
        if bytes.len() > ARTWORK_CAP {
            anyhow::bail!("artwork larger than the cap");
        }
        Ok(bytes)
    }
}

// ---- shared helpers --------------------------------------------------------

/// A song counts as saved when it is in the library or has been loved —
/// Apple stores those as two independent signals.
pub(crate) fn saved_flag(in_library: bool, rating: Option<i64>) -> bool {
    in_library || rating == Some(1)
}

/// The body Apple accepts for a rating write (`{"value":1}` bare 400s).
pub(crate) fn rating_body(value: i64) -> Value {
    serde_json::json!({
        "type": "rating",
        "attributes": { "value": value },
    })
}

/// Only an https CDN URL may be fetched as artwork.
pub(crate) fn artwork_url_ok(url: &str) -> bool {
    url.starts_with("https://") && url.len() > 8 && !url.contains(char::is_whitespace)
}

/// `stream:<id>` is a song; `melba:{kind}:{id}`/legacy `spotify:` map like
/// mk.rs so saved state still resolves. Everything else is unmapped.
fn apple_ref(uri: &str) -> Option<(&'static str, &str)> {
    if let Some(id) = uri.strip_prefix("stream:") {
        return Some(("songs", id));
    }
    let rest = uri
        .strip_prefix("melba:")
        .or_else(|| uri.strip_prefix("spotify:"))?;
    let (kind, id) = rest.split_once(':')?;
    let kind = match kind {
        "track" => "songs",
        "album" => "albums",
        "artist" => "artists",
        "playlist" => "playlists",
        _ => return None,
    };
    Some((kind, id))
}

fn extract_js_path(html: &str) -> Option<String> {
    for needle in ["/assets/index~", "/assets/index."] {
        if let Some(i) = html.find(needle) {
            let rest = &html[i..];
            let end = rest.find('"').unwrap_or(rest.len());
            let p = &rest[..end];
            let is_js = std::path::Path::new(p)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("js"));
            if is_js {
                return Some(p.to_string());
            }
        }
    }
    None
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn exp_of(jwt: &str) -> Option<u64> {
    let payload = jwt.split('.').nth(1)?;
    let bytes = b64url(payload).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v["exp"].as_u64()
}

fn b64url(s: &str) -> Result<Vec<u8>, String> {
    let mut v = Vec::new();
    let mut acc = 0u32;
    let mut n = 0;
    for c in s.chars() {
        let d = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '-' => 62,
            '_' => 63,
            _ => return Err("b64".into()),
        };
        acc = (acc << 6) | d;
        n += 6;
        if n >= 8 {
            n -= 8;
            v.push((acc >> n) as u8);
        }
    }
    Ok(v)
}
