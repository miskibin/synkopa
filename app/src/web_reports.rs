//! `POST /report` of the demo server: Help ▸ Report a bug, from the desktop app and the browser
//! demo, becomes an issue on Synkopa's GitHub repository.
//!
//! The GitHub token lives only here (`SYNKOPA_GITHUB_TOKEN`), never in the app: anything shipped
//! in a public program can be read out of it. The app sends the title, the user's words, the
//! system and project facts they left ticked, and a screenshot. GitHub's API takes no
//! attachments, so the picture is kept in `SYNKOPA_REPORTS_DIR` under an unguessable name (Caddy
//! serves the folder as `/reports/`) and the issue links to it.
//!
//! Anyone can reach this, so everything is bounded: the size of a request, how long it may take,
//! how many run at once, and how many issues a sender and everybody together may open. The
//! picture is decoded and written again as a JPEG, so nothing but pixels is ever served.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};

/// A request's head, and its whole body (a 1920 px JPEG is well under 1 MB; base64 adds a third).
const MAX_HEAD: usize = 16 << 10;
const MAX_BODY: usize = 8 << 20;
/// A sender that takes longer than this to send its request is dropped.
const MAX_TIME: Duration = Duration::from_secs(60);
/// The whole exchange with GitHub: the shared agent sets no limit on reading a body, and a stalled
/// answer would keep one of the few places.
const GITHUB_TIME: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 20 });
const MAX_AT_ONCE: usize = 4;
/// Issues in the window, from one address and from everybody.
const HOUR: Duration = Duration::from_secs(3600);
const DAY: Duration = Duration::from_secs(24 * 3600);
const PER_SENDER: usize = 5;
const PER_DAY: usize = 60;
const MAX_TITLE: usize = 120;
const MAX_TEXT: usize = 8_000;
const MAX_DETAILS: usize = 20_000;
const MAX_SIDE: u32 = 8192;

pub struct Config {
    /// Where to listen; Caddy passes `/report` here.
    pub addr: String,
    /// `None`: reports are refused and the app offers GitHub's own form instead.
    pub token: Option<String>,
    /// The repository's API address.
    pub api: String,
    pub dir: PathBuf,
    /// The address `dir` is served at.
    pub public: String,
}

impl Config {
    pub fn from_env() -> Self {
        let var = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        Self {
            addr: var("SYNKOPA_REPORT_ADDR").unwrap_or_else(|| "127.0.0.1:8788".into()),
            token: var("SYNKOPA_GITHUB_TOKEN"),
            api: "https://api.github.com/repos/miskibin/synkopa".into(),
            dir: var("SYNKOPA_REPORTS_DIR").map_or_else(|| std::env::temp_dir().join("synkopa-reports"), PathBuf::from),
            public: var("SYNKOPA_REPORTS_URL").unwrap_or_else(|| "https://synkopa.vps3.simafri.cloud/reports".into()),
        }
    }
}

#[derive(Deserialize)]
struct Report {
    title: String,
    text: String,
    #[serde(default)]
    details: String,
    /// The screenshot as a base64 JPEG or PNG.
    #[serde(default)]
    image: Option<String>,
}

/// What went wrong, as the HTTP status and a message the app shows.
type Fail = (u16, String);

/// When each recent issue was opened, and by whom (kept in memory only).
#[derive(Default)]
struct Recent(VecDeque<(Instant, String)>);

impl Recent {
    /// Counts one more issue from `who`, unless that is too many.
    fn take(&mut self, who: &str, now: Instant) -> bool {
        while self.0.front().is_some_and(|(at, _)| now.duration_since(*at) >= DAY) {
            self.0.pop_front();
        }
        let mine = self.0.iter().filter(|(at, w)| w == who && now.duration_since(*at) < HOUR).count();
        if mine >= PER_SENDER || self.0.len() >= PER_DAY {
            return false;
        }
        self.0.push_back((now, who.to_owned()));
        true
    }

    /// The issue was not opened after all.
    fn give_back(&mut self, who: &str) {
        if let Some(i) = self.0.iter().rposition(|(_, w)| w == who) {
            self.0.remove(i);
        }
    }
}

struct Server {
    cfg: Config,
    recent: Mutex<Recent>,
    running: AtomicUsize,
}

/// Listens on a thread of its own until the process ends; the address it listens on.
pub fn start(cfg: Config) -> std::io::Result<std::net::SocketAddr> {
    let listener = TcpListener::bind(&cfg.addr)?;
    let addr = listener.local_addr()?;
    let s = Arc::new(Server { cfg, recent: Default::default(), running: AtomicUsize::new(0) });
    std::thread::Builder::new().name("synkopa-reports".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let s = s.clone();
            if s.running.fetch_add(1, Ordering::SeqCst) >= MAX_AT_ONCE {
                s.running.fetch_sub(1, Ordering::SeqCst);
                let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                let _ = answer(&stream, 503, &json!({ "error": "busy: try again in a moment" }));
                continue;
            }
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                let (status, body) = match read_request(&stream).and_then(|(who, body)| s.report(&who, &body)) {
                    Ok(v) => (200, v),
                    Err((status, error)) => (status, json!({ "error": error })),
                };
                let _ = answer(&stream, status, &body);
                s.running.fetch_sub(1, Ordering::SeqCst);
            });
        }
    })?;
    Ok(addr)
}

/// Every answer may be read from any origin: the desktop app's page is not on this site. (It
/// posts plain text, which needs no preflight request.)
fn answer(mut s: &TcpStream, status: u16, body: &Value) -> std::io::Result<()> {
    let body = body.to_string();
    write!(
        s,
        "HTTP/1.1 {status} \r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    s.flush()
}

/// The sender's address and the body of a `POST`.
fn read_request(mut s: impl Read) -> Result<(String, Vec<u8>), Fail> {
    let bad = |m: &str| (400, m.to_owned());
    let began = Instant::now();
    let (mut got, mut buf) = (Vec::new(), [0u8; 16 << 10]);
    let mut more = |got: &mut Vec<u8>| -> Result<(), Fail> {
        if began.elapsed() > MAX_TIME {
            return Err((408, "too slow".into()));
        }
        match s.read(&mut buf) {
            Ok(n) if n > 0 => {
                got.extend_from_slice(&buf[..n]);
                Ok(())
            }
            _ => Err(bad("the request ended early")),
        }
    };
    let end = loop {
        if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if got.len() > MAX_HEAD {
            return Err(bad("the request's head is too long"));
        }
        more(&mut got)?;
    };
    let head = String::from_utf8_lossy(&got[..end]).into_owned();
    let mut lines = head.split("\r\n");
    if !lines.next().is_some_and(|l| l.starts_with("POST ")) {
        return Err((405, "send a report with POST".into()));
    }
    let header = |name: &str| {
        head.split("\r\n")
            .skip(1)
            .filter_map(|l| l.split_once(':'))
            .filter(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .last()
            .map(|(_, v)| v.trim())
    };
    let len: usize = header("content-length").and_then(|v| v.parse().ok()).ok_or((411, "no length".to_owned()))?;
    if len > MAX_BODY {
        return Err((413, "the report is too big: leave the screenshot out".into()));
    }
    // the last address is the one Caddy saw; what stands before it is whatever the sender claims
    let who = header("x-forwarded-for").and_then(|v| v.rsplit(',').next()).unwrap_or("").trim().to_owned();
    let mut body = got.split_off(end + 4);
    while body.len() < len {
        more(&mut body)?;
    }
    body.truncate(len);
    Ok((who, body))
}

/// `s` cut to `max` characters, without control characters, and naming nobody: an `@name` in an
/// issue notifies that person, whoever wrote it.
fn tame(s: &str, max: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect::<String>().replace('@', "@\u{200B}")
}

fn issue_body(text: &str, details: &str, picture: Option<&str>) -> String {
    let mut b = text.to_owned();
    if let Some(url) = picture {
        b += &format!("\n\n![Screenshot]({url})");
    }
    if !details.is_empty() {
        b += &format!("\n\n<details><summary>System and project</summary>\n\n{details}\n\n</details>");
    }
    b + "\n\n<sub>Sent from Synkopa with Help → Report a bug.</sub>"
}

/// The picture's pixels as a new JPEG in `dir`; its file name.
fn keep_picture(dir: &Path, base64: &str) -> Result<String, Fail> {
    let bad = || (400, "the screenshot is not a picture".to_owned());
    let bytes = base64::engine::general_purpose::STANDARD.decode(base64).map_err(|_| bad())?;
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|_| bad())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(256 << 20);
    r.limits(limits);
    let img = r.decode().map_err(|_| bad())?.into_rgb8();
    let io = |e: std::io::Error| (500, format!("the screenshot could not be stored: {e}"));
    std::fs::create_dir_all(dir).map_err(io)?;
    let mut f = tempfile::Builder::new().prefix("").suffix(".jpg").rand_bytes(24).tempfile_in(dir).map_err(io)?;
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, 85)
        .encode_image(&img)
        .map_err(|e| (500, format!("the screenshot could not be stored: {e}")))?;
    #[cfg(unix)]
    {
        // Caddy, another user, serves it
        use std::os::unix::fs::PermissionsExt as _;
        f.as_file().set_permissions(std::fs::Permissions::from_mode(0o644)).map_err(io)?;
    }
    let (_, path) = f.keep().map_err(|e| io(e.error))?;
    Ok(path.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

impl Server {
    fn report(&self, who: &str, body: &[u8]) -> Result<Value, Fail> {
        let Some(token) = &self.cfg.token else {
            return Err((503, "this server does not take reports right now".into()));
        };
        let r: Report = serde_json::from_slice(body).map_err(|_| (400, "not a report".to_owned()))?;
        let title = tame(&r.title.replace('\n', " "), MAX_TITLE);
        let text = tame(&r.text, MAX_TEXT);
        if title.is_empty() || text.is_empty() {
            return Err((400, "say what went wrong".into()));
        }
        if !self.recent.lock().take(who, Instant::now()) {
            return Err((429, "too many reports for now: try again later".into()));
        }
        let mut kept = None;
        let sent = (|| {
            if let Some(b64) = r.image.as_deref().filter(|i| !i.is_empty()) {
                kept = Some(keep_picture(&self.cfg.dir, b64)?);
            }
            let url = kept.as_ref().map(|n| format!("{}/{n}", self.cfg.public));
            self.open_issue(token, &title, &issue_body(&text, &tame(&r.details, MAX_DETAILS), url.as_deref()))
        })();
        if sent.is_err() {
            self.recent.lock().give_back(who);
            if let Some(n) = kept {
                let _ = std::fs::remove_file(self.cfg.dir.join(n));
            }
        }
        sent
    }

    fn open_issue(&self, token: &str, title: &str, body: &str) -> Result<Value, Fail> {
        // the log says why; the sender only that it did not work
        let fail = |why: String| {
            eprintln!("synkopa-web: a report was not filed: {why}");
            (502, "GitHub did not take the report".to_owned())
        };
        let mut res = crate::net::verified_agent()
            .post(format!("{}/issues", self.cfg.api))
            .header("Authorization", format!("Bearer {token}"))
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "synkopa-web")
            .config()
            .timeout_global(Some(GITHUB_TIME))
            .build()
            .send(json!({ "title": title, "body": body, "labels": ["bug"] }).to_string())
            .map_err(|e| fail(e.to_string()))?;
        let text = res.body_mut().read_to_string().map_err(|e| fail(e.to_string()))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| fail(e.to_string()))?;
        let number = v["number"].as_u64().ok_or_else(|| fail("no issue number in the answer".into()))?;
        Ok(json!({ "number": number }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn picture() -> String {
        let mut png = std::io::Cursor::new(vec![]);
        image::RgbImage::from_pixel(8, 4, image::Rgb([200, 10, 10])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        base64::engine::general_purpose::STANDARD.encode(png.into_inner())
    }

    /// A GitHub that answers every request with `reply` and hands over what it was sent.
    fn github(reply: &'static str) -> (String, mpsc::Receiver<(String, Value)>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/repos/x/y", l.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut seen = Vec::new();
                let tee = Tee(&s, &mut seen);
                let (_, body) = read_request(tee).unwrap();
                let head = String::from_utf8_lossy(&seen).split("\r\n\r\n").next().unwrap().to_owned();
                let _ = tx.send((head, serde_json::from_slice(&body).unwrap()));
                let _ = (&s).write_all(reply.as_bytes());
            }
        });
        (at, rx)
    }
    struct Tee<'a>(&'a TcpStream, &'a mut Vec<u8>);
    impl Read for Tee<'_> {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(b)?;
            self.1.extend_from_slice(&b[..n]);
            Ok(n)
        }
    }

    const STALLED: &str = "HTTP/1.1 201 Created\r\nContent-Length: 14\r\n\r\n{";
    const CREATED: &str = "HTTP/1.1 201 Created\r\nContent-Length: 14\r\nConnection: close\r\n\r\n{\"number\": 42}";
    const REFUSED: &str = "HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";

    fn server(api: String, token: Option<&str>, dir: &Path) -> String {
        let cfg = Config {
            addr: "127.0.0.1:0".into(),
            token: token.map(Into::into),
            api,
            dir: dir.into(),
            public: "https://demo.test/reports".into(),
        };
        start(cfg).unwrap().to_string()
    }

    fn post(at: &str, from: &str, body: &str) -> (u16, Value) {
        let mut s = TcpStream::connect(at).unwrap();
        write!(s, "POST /report HTTP/1.1\r\nX-Forwarded-For: 6.6.6.6, {from}\r\ncontent-length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        assert!(out.contains("Access-Control-Allow-Origin: *"), "{out}");
        let (head, body) = out.split_once("\r\n\r\n").unwrap();
        (head.split(' ').nth(1).unwrap().parse().unwrap(), serde_json::from_str(body).unwrap())
    }

    #[test]
    fn a_report_becomes_an_issue_with_its_picture() {
        let (api, seen) = github(CREATED);
        let dir = tempfile::tempdir().unwrap();
        let at = server(api, Some("secret"), dir.path());
        let body =
            json!({ "title": "Bass plays\nas a piano", "text": "It does, ask @someone", "details": "- Synkopa 1.0", "image": picture() });
        let (status, r) = post(&at, "1.1.1.1", &body.to_string());
        assert_eq!((status, r), (200, json!({ "number": 42 })), "the answer names the issue and nothing else");
        let (head, sent) = seen.recv().unwrap();
        assert!(head.starts_with("POST /repos/x/y/issues "), "{head}");
        assert!(head.to_lowercase().contains("authorization: bearer secret"), "{head}");
        assert_eq!(sent["title"], "Bass plays as a piano");
        let text = sent["body"].as_str().unwrap();
        assert!(!text.contains("@someone") && text.contains("- Synkopa 1.0"), "nobody is notified: {text}");
        let file = std::fs::read_dir(dir.path()).unwrap().next().unwrap().unwrap();
        let name = file.file_name().into_string().unwrap();
        assert!(text.contains(&format!("![Screenshot](https://demo.test/reports/{name})")), "{text}");
        assert!(name.len() > 20 && name.ends_with(".jpg"));
        assert_eq!(&std::fs::read(file.path()).unwrap()[..2], [0xFF, 0xD8], "written again as a JPEG");
    }

    #[test]
    fn what_is_not_a_report_or_a_picture_opens_nothing() {
        let (api, seen) = github(CREATED);
        let dir = tempfile::tempdir().unwrap();
        let at = server(api, Some("secret"), dir.path());
        assert_eq!(post(&at, "1.1.1.1", "hello").0, 400);
        assert_eq!(post(&at, "1.1.1.1", r#"{"title":"a","text":"  "}"#).0, 400);
        let script = base64::engine::general_purpose::STANDARD.encode("<script>");
        assert_eq!(post(&at, "1.1.1.1", &json!({ "title": "a", "text": "b", "image": script }).to_string()).0, 400);
        assert!(seen.try_recv().is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn github_refusing_leaves_no_picture_and_no_count() {
        let (api, _seen) = github(REFUSED);
        let dir = tempfile::tempdir().unwrap();
        let at = server(api, Some("old"), dir.path());
        let body = json!({ "title": "a", "text": "b", "image": picture() }).to_string();
        for _ in 0..PER_SENDER + 1 {
            assert_eq!(post(&at, "1.1.1.1", &body).0, 502);
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_github_that_stalls_mid_answer_does_not_keep_a_place() {
        // answers the head and holds the connection open
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}/repos/x/y", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut open = vec![];
            for mut s in l.incoming().flatten() {
                read_request(&s).unwrap();
                s.write_all(STALLED.as_bytes()).unwrap();
                open.push(s);
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let at = server(api, Some("secret"), dir.path());
        let t0 = Instant::now();
        assert_eq!(post(&at, "1.1.1.1", r#"{"title":"a","text":"b"}"#).0, 502);
        assert!(t0.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn without_a_token_reports_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let at = server("http://127.0.0.1:9".into(), None, dir.path());
        assert_eq!(post(&at, "1.1.1.1", r#"{"title":"a","text":"b"}"#).0, 503);
    }

    #[test]
    fn one_sender_and_everybody_have_a_limit() {
        let (mut r, t) = (Recent::default(), Instant::now());
        assert!((0..PER_SENDER).all(|_| r.take("a", t)));
        assert!(!r.take("a", t) && r.take("b", t));
        assert!(r.take("a", t + HOUR));
        for i in 0..PER_DAY {
            r.take(&i.to_string(), t + HOUR);
        }
        assert!(!r.take("new", t + HOUR));
        assert!(r.take("new", t + DAY + HOUR));
    }

    #[test]
    fn a_request_too_big_or_not_a_post_is_refused_from_its_head() {
        let ask = |s: &str| read_request(s.as_bytes()).unwrap_err().0;
        assert_eq!(ask("GET / HTTP/1.1\r\n\r\n"), 405);
        assert_eq!(ask("POST / HTTP/1.1\r\n\r\n"), 411);
        assert_eq!(ask(&format!("POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1)), 413);
        assert_eq!(ask(&"x".repeat(MAX_HEAD * 3)), 400);
        assert_eq!(ask("POST / HTTP/1.1\r\nContent-Length: 9\r\n\r\nabc"), 400);
    }
}
