// Melba-side file: loopback HTTP fake driving the real `MusicKit` client.
// `std::net::TcpListener` on 127.0.0.1:0, one thread, canned responses keyed
// on method+path-prefix, and every request recorded (method, path, query,
// headers, body) for assertions. No live network in `cargo test`.
#![allow(clippy::unwrap_used)]

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use crate::musickit::{Hosts, MusicKit, Session};

/// Hosts where every base is the same loopback root; `base` like
/// `http://127.0.0.1:PORT`.
pub(crate) fn hosts(base: &str) -> Hosts {
    Hosts {
        api_root: base.to_owned(),
        catalog: format!("{base}/v1/catalog"),
        amp_catalog: format!("{base}/v1/catalog"),
        me: format!("{base}/v1/me"),
        amp_me: format!("{base}/v1/me"),
        token_page: format!("{base}/us"),
        js_base: base.to_owned(),
    }
}

pub(crate) fn session(dir: &std::path::Path) -> Session {
    Session {
        user_token_path: dir.join("music-user-token"),
        dev_token_path: dir.join("dev-token"),
    }
}

pub(crate) fn kit(base: &str, dir: &std::path::Path) -> MusicKit {
    MusicKit::new(hosts(base), session(dir), "jp", false)
}

#[derive(Debug, Clone)]
pub(crate) struct Recorded {
    pub method: String,
    /// Path including the query string, exactly as sent.
    pub target: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

struct Canned {
    status: u16,
    body: String,
}

/// Routes: `(METHOD, path-prefix)` → canned answer, FIFO per key. A request
/// with no canned answer gets 404.
pub(crate) struct Fake {
    pub base: String,
    routes: Arc<Mutex<HashMap<(String, String), Vec<Canned>>>>,
    pub recorded: Arc<Mutex<Vec<Recorded>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Fake {
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let routes: Arc<Mutex<HashMap<(String, String), Vec<Canned>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let r2 = routes.clone();
        let rec2 = recorded.clone();
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).is_err() || request_line.is_empty() {
                    continue;
                }
                let mut headers = HashMap::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() {
                        break;
                    }
                    let line = line.trim_end();
                    if line.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                    }
                }
                let len: usize = headers
                    .get("content-length")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let mut body = vec![0u8; len];
                let _ = reader.read_exact(&mut body);
                let mut it = request_line.split_whitespace();
                let method = it.next().unwrap_or("").to_string();
                let target = it.next().unwrap_or("").to_string();
                let recorded_req = Recorded {
                    method: method.clone(),
                    target: target.clone(),
                    headers,
                    body: String::from_utf8_lossy(&body).to_string(),
                };
                rec2.lock().unwrap().push(recorded_req);
                let path = target.split('?').next().unwrap_or("");
                // Longest matching path-prefix wins; consume its oldest
                // queued answer.
                let canned = {
                    let mut routes = r2.lock().unwrap();
                    let key = routes
                        .keys()
                        .filter(|(m, p)| *m == method && path.starts_with(p.as_str()))
                        .max_by_key(|(_, p)| p.len())
                        .cloned();
                    key.and_then(|k| {
                        routes.get_mut(&k).and_then(|v| {
                            if v.is_empty() {
                                None
                            } else {
                                Some(v.remove(0))
                            }
                        })
                    })
                };
                let (status, body) =
                    canned.map_or((404, "not found".to_string()), |c| (c.status, c.body));
                let resp = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        Self {
            base,
            routes,
            recorded,
            handle: Some(handle),
        }
    }

    /// Queue a canned answer for `METHOD path-prefix` (each call enqueues
    /// one response; sequential hits consume them in order).
    pub(crate) fn on(&self, method: &str, path_prefix: &str, status: u16, body: &str) {
        self.routes
            .lock()
            .unwrap()
            .entry((method.to_string(), path_prefix.to_string()))
            .or_default()
            .push(Canned {
                status,
                body: body.to_string(),
            });
    }

    pub(crate) fn requests(&self) -> Vec<Recorded> {
        self.recorded.lock().unwrap().clone()
    }

    /// Recorded requests matching a method and path substring.
    pub(crate) fn hits(&self, method: &str, target_contains: &str) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|r| r.method == method && r.target.contains(target_contains))
            .collect()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        // The accept loop is blocking; drop the listener side by exiting the
        // test — the thread ends with the process (leak, bounded by test
        // count, same approach as the dbus fakes).
        let _ = self.handle.take();
    }
}

pub(crate) fn tempdir(tag: &str) -> PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/tmp")
        .join(format!("mk-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A structurally valid JWT with a far-future `exp` (invented claims).
pub(crate) fn fake_jwt(exp: u64) -> String {
    let b64 = |s: &str| {
        // minimal b64url encode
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
    };
    let mut head = b64(r#"{"alg":"ES256","kid":"fake"}"#);
    // pad the header so the token looks like a real developer token (>100)
    head.push_str(&"a".repeat(80));
    format!(
        "{}.{}.{}",
        head,
        b64(&format!(r#"{{"iss":"x","exp":{exp}}}"#)),
        b64("sig")
    )
}
