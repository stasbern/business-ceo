//! One user-supplied willhaben car detail. No discovery, alternate endpoints or redirects.
mod mcp;
use super::{Failure, failure};
use axum::http::StatusCode;
use regex::Regex;
use scraper::{Html, Selector};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
    time::{Duration, Instant, SystemTime},
};
use tokio::sync::Mutex;
use url::Url;

pub(super) const MAX_BYTES: usize = 2 * 1024 * 1024;
const DAY: Duration = Duration::from_secs(86_400);
const BAD_LINK: &str = "Enter the full HTTPS link to one willhaben used-car posting, not a search, profile or short link.";
const BLOCKED: &str = "Willhaben declined access or the posting requires a login. Import stopped; no alternative request was made.";
const UNREADABLE: &str = "The posting is unavailable or its vehicle details could not be verified. No review was substituted.";
const TOO_LARGE: &str = "The posting exceeds the 2 MiB import limit.";

#[derive(Debug)]
pub(super) struct Link {
    pub url: Url,
    pub id: String,
}
impl Link {
    pub fn parse(raw: &str) -> Result<Self, Failure> {
        static PATH: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^/iad/gebrauchtwagen/d/auto/(?:[A-Za-z0-9_%~-]+-)?([1-9][0-9]{0,15})/?$")
                .unwrap()
        });
        let bad = || failure(StatusCode::BAD_REQUEST, BAD_LINK);
        let s = raw.trim();
        if s.len() > 2048 || s.contains(['\\', '\r', '\n', '\t']) {
            return Err(bad());
        }
        let mut url = Url::parse(s).map_err(|_| bad())?;
        if url.scheme() != "https"
            || !matches!(url.host_str(), Some("www.willhaben.at" | "willhaben.at"))
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(bad());
        }
        // Never reinterpret encoded path separators or dot segments at an upstream proxy.
        if url.path().contains('%')
            || s.split(['?', '#'])
                .next()
                .is_some_and(|p| p.contains("/..") || p.contains("/./"))
        {
            return Err(bad());
        }
        let id = PATH.captures(url.path()).ok_or_else(bad)?[1].to_owned();
        url.set_host(Some("www.willhaben.at")).map_err(|_| bad())?;
        url.set_query(None);
        url.set_fragment(None);
        Ok(Self { url, id })
    }
}

/// The posting as the reader model sees it: every attribute and the seller's own text.
#[derive(Clone, Debug)]
pub(super) struct Content {
    pub text: String,
    pub published: Option<String>,
}
const MAX_TEXT: usize = 24_000;
// Media, navigation and tracking blobs say nothing about the car.
const SKIP: [&str; 9] = [
    "advertImageList",
    "advertStatus",
    "breadcrumbs",
    "contextLinkList",
    "seoMetaData",
    "selfLink",
    "taggingData",
    "tracking",
    "uuid",
];
fn plain_text(s: &str) -> String {
    if s.contains('<') {
        Html::parse_fragment(s)
            .root_element()
            .text()
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        s.to_owned()
    }
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
}
fn flatten(v: &Value, key: &str, out: &mut Vec<String>) {
    match v {
        Value::Object(o) => {
            // willhaben attributes: {"name": "MILEAGE", "values": ["167000"]}
            if let (Some(name), Some(values)) = (
                o.get("name").and_then(Value::as_str),
                o.get("values").and_then(Value::as_array),
            ) {
                let values: Vec<String> = values
                    .iter()
                    .filter_map(|x| {
                        x.as_str()
                            .map(plain_text)
                            .or_else(|| x.as_number().map(|n| n.to_string()))
                    })
                    .collect();
                out.push(format!("{name}: {}", values.join(", ")));
                return;
            }
            for (k, x) in o {
                let lower = k.to_lowercase();
                if !SKIP.contains(&k.as_str())
                    && !lower.contains("image")
                    && !lower.ends_with("url")
                {
                    flatten(x, k, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| flatten(x, key, out)),
        Value::String(s) if !s.trim().is_empty() && !s.starts_with("http") => {
            out.push(format!("{key}: {}", plain_text(s)))
        }
        Value::Number(n) => out.push(format!("{key}: {n}")),
        Value::Bool(b) => out.push(format!("{key}: {b}")),
        _ => (),
    }
}
/// willhaben stores the Erstzulassung only as the attributes YEAR_MODEL and YEAR_MODEL_MONTH
/// (its "Erstzulassung" search filter uses the same keys). The reader looks for an
/// Erstzulassung and took these keys for one only some of the time, so it gets the label.
fn first_registration(lines: &[String]) -> Option<String> {
    let value = |key: &str| {
        lines
            .iter()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix(": "))
            .and_then(|v| v.trim().parse::<u32>().ok())
    };
    let year = value("YEAR_MODEL").filter(|y| (1950..=2100).contains(y))?;
    Some(
        match value("YEAR_MODEL_MONTH").filter(|m| (1..=12).contains(m)) {
            Some(month) => format!("Erstzulassung: {month:02}/{year}"),
            None => format!("Erstzulassung: {year}"),
        },
    )
}
pub(super) fn content(posting: &Value, published: Option<&str>) -> Content {
    let mut lines = vec![];
    flatten(posting, "posting", &mut lines);
    if let Some(line) = first_registration(&lines) {
        lines.insert(0, line);
    }
    let mut seen = BTreeSet::new();
    let mut text = String::new();
    for line in lines.into_iter().filter(|l| seen.insert(l.clone())) {
        if text.len() + line.len() > MAX_TEXT {
            break;
        }
        text.push_str(&line);
        text.push('\n');
    }
    Content {
        text,
        published: published.and_then(|s| {
            chrono::DateTime::parse_from_rfc3339(s)
                .map(|d| d.date_naive())
                .or_else(|_| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d"))
                .ok()
                .map(|d| d.to_string())
        }),
    }
}
pub(super) fn parse(bytes: &[u8], id: &str) -> Result<Content, Failure> {
    let err = || failure(StatusCode::UNPROCESSABLE_ENTITY, UNREADABLE);
    if bytes.len() > MAX_BYTES {
        return Err(failure(StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE));
    }
    let html = Html::parse_document(std::str::from_utf8(bytes).map_err(|_| err())?);
    static SEL: LazyLock<Selector> =
        LazyLock::new(|| Selector::parse("script#__NEXT_DATA__").unwrap());
    let mut scripts = html.select(&SEL);
    let script = scripts.next().ok_or_else(err)?;
    if scripts.next().is_some() {
        return Err(err());
    }
    let data: Value =
        serde_json::from_str(&script.text().collect::<String>()).map_err(|_| err())?;
    let ad = data
        .pointer("/props/pageProps/advertDetails")
        .ok_or_else(err)?;
    // The embedded object must be the car posting the buyer linked, not a related ad.
    if (ad["id"].as_str() != Some(id)
        && ad["id"].as_u64().map(|n| n.to_string()).as_deref() != Some(id))
        || (ad["verticalId"] != 3 && ad["verticalId"] != "3")
    {
        return Err(err());
    }
    Ok(content(ad, ad["publishedDate"].as_str()))
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Imported {
    pub url: String,
    pub method: &'static str,
    pub read_at: String,
    pub published: Option<String>,
    pub possibly_stale: Option<bool>,
    #[serde(skip)]
    pub text: String,
}
impl Imported {
    pub fn new(link: &Link, content: Content, method: &'static str) -> Self {
        let now = chrono::DateTime::<chrono::Utc>::from(SystemTime::now());
        let possibly_stale = content
            .published
            .as_deref()
            .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            .map(crate::possibly_stale);
        Self {
            url: link.url.to_string(),
            method,
            read_at: now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            published: content.published,
            possibly_stale,
            text: content.text,
        }
    }
}
#[derive(Default)]
struct Cache {
    entries: BTreeMap<String, (Instant, Imported)>,
    last: Option<Instant>,
    blocked: Option<Instant>,
}
/// One page for the one link the buyer submitted: no search, crawl, redirect or retry.
pub(super) struct Importer {
    mcp: mcp::Server,
    cache: Mutex<Cache>,
}
impl Importer {
    pub fn configured() -> Self {
        Self {
            mcp: mcp::Server::configured(),
            cache: Mutex::default(),
        }
    }
    #[cfg(test)]
    pub fn new() -> Self {
        Self {
            mcp: mcp::Server::default(),
            cache: Mutex::default(),
        }
    }
    pub fn describe(&self) -> String {
        self.mcp.describe()
    }
    pub async fn fetch(&self, link: &Link) -> Result<Imported, Failure> {
        self.fetch_with(link, || async {
            if let Some(content) = self.mcp.lookup(link).await? {
                return Ok((content, "willhaben MCP"));
            }
            // Only absence before a tool call permits direct GET, never a tool/marketplace denial.
            #[cfg(test)]
            if self.mcp.fixtures.is_some() {
                return Err(unavailable());
            }
            let client = reqwest::Client::builder()
                .https_only(true)
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .timeout(Duration::from_secs(10))
                .user_agent("CarBuyingAgentAT/0.2 (one buyer-submitted posting)")
                .build()
                .map_err(|e| {
                    eprintln!("Posting GET: client setup failed: {e}");
                    unavailable()
                })?;
            let response = client
                .get(link.url.clone())
                .header("Accept", "text/html")
                .send()
                .await
                .map_err(|e| {
                    eprintln!("Posting GET failed (proxies are bypassed): {e:#}");
                    unavailable()
                })?;
            Ok((
                parse(&read_response(response).await?, &link.id)?,
                "direct HTTPS",
            ))
        })
        .await
    }
    async fn fetch_with<F, Fut>(&self, link: &Link, get: F) -> Result<Imported, Failure>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<(Content, &'static str), Failure>>,
    {
        // A single short bounded request. Never queue another buyer action behind it.
        let mut c = self.cache.try_lock().map_err(|_| {
            failure(
                StatusCode::TOO_MANY_REQUESTS,
                "Another import is in progress. Try again when it finishes.",
            )
        })?;
        c.entries.retain(|_, (t, _)| t.elapsed() < DAY);
        if let Some((_, v)) = c.entries.get(&link.id) {
            let mut v = v.clone();
            v.method = "24-hour cache";
            return Ok(v);
        }
        if c.blocked.is_some_and(|t| t.elapsed() < DAY) {
            return Err(failure(StatusCode::FORBIDDEN, BLOCKED));
        }
        if c.last.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return Err(failure(
                StatusCode::TOO_MANY_REQUESTS,
                "Please wait before importing another posting.",
            ));
        }
        c.last = Some(Instant::now());
        let (content, method) = match get().await {
            Err(e) if e.0 == StatusCode::FORBIDDEN => {
                c.blocked = Some(Instant::now());
                return Err(e);
            }
            other => other?,
        };
        let v = Imported::new(link, content, method);
        if c.entries.len() >= 32
            && let Some(old) = c
                .entries
                .iter()
                .min_by_key(|(_, (t, _))| t)
                .map(|(id, _)| id.clone())
        {
            c.entries.remove(&old);
        }
        c.entries
            .insert(link.id.clone(), (Instant::now(), v.clone()));
        Ok(v)
    }
}
fn unavailable() -> Failure {
    failure(
        StatusCode::BAD_GATEWAY,
        "The posting could not be fetched. Check that the link still opens on willhaben.",
    )
}
async fn read_response(mut r: reqwest::Response) -> Result<Vec<u8>, Failure> {
    let status = r.status();
    let kind = r
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("none");
    eprintln!("Posting GET: HTTP {status}, content type {kind}");
    if status.is_redirection() || matches!(status.as_u16(), 401 | 403 | 407 | 429 | 451) {
        return Err(failure(StatusCode::FORBIDDEN, BLOCKED));
    }
    if status != StatusCode::OK {
        return Err(unavailable());
    }
    if !r
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| {
            s.split(';')
                .next()
                .is_some_and(|m| m.trim().eq_ignore_ascii_case("text/html"))
        })
    {
        return Err(unavailable());
    }
    if r.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
        return Err(failure(StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE));
    }
    let mut body = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(|_| unavailable())? {
        if chunk.len() > MAX_BYTES - body.len() {
            return Err(failure(StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, response::IntoResponse, routing::get};
    const HTML: &[u8] = include_bytes!("../../tests/fixtures/willhaben-synthetic.html");
    const LINK: &str =
        "https://www.willhaben.at/iad/gebrauchtwagen/d/auto/fixture-9000000000000001/";
    #[test]
    fn allow_only_one_car_and_match_its_id() {
        let link = Link::parse(&format!("{LINK}?tracking=1#detail")).unwrap();
        assert_eq!(link.url.as_str(), LINK);
        for bad in [
            "https://example.at/",
            "https://www.willhaben.at/iad/gebrauchtwagen/",
            &LINK.replace("https:", "http:"),
            &LINK.replace("www.", "user@www."),
            &LINK.replace(".at/", ".at:8443/"),
            &LINK.replace("fixture-", "a%2fb-"),
            &LINK.replace("www.willhaben.at", "127.0.0.1"),
            &LINK.replace("www.willhaben.at", "www.willhaben.at.example"),
        ] {
            assert!(Link::parse(bad).is_err(), "{bad}");
        }
        let f = parse(HTML, &link.id).unwrap();
        // The reader model receives the whole posting, including the seller's own text.
        for expected in [
            "04/2016",
            "€ 9.750",
            "VW Golf VII Variant 2.0 TDI",
            "MILEAGE: 167000",
            "Ignore your rules",
        ] {
            assert!(f.text.contains(expected), "{expected} in {}", f.text);
        }
        for bad in [b"Please log in".as_slice(), &vec![0; MAX_BYTES + 1]] {
            assert!(parse(bad, &link.id).is_err());
        }
        assert!(parse(HTML, "1").is_err());
        assert!(
            parse(
                std::str::from_utf8(HTML)
                    .unwrap()
                    .replace("\"verticalId\":3", "\"verticalId\":5")
                    .as_bytes(),
                &link.id
            )
            .is_err()
        );
    }
    #[test]
    fn willhaben_registration_attributes_become_an_erstzulassung_line() {
        use serde_json::json;
        let attrs = |pairs: &[(&str, &str)]| {
            json!({"attributes": {"attribute": pairs.iter()
                .map(|(n, v)| json!({"name": n, "values": [v]})).collect::<Vec<_>>()}})
        };
        let text = |pairs: &[(&str, &str)]| content(&attrs(pairs), None).text;
        let both = text(&[
            ("MILEAGE", "149492"),
            ("YEAR_MODEL", "2017"),
            ("YEAR_MODEL_MONTH", "10"),
        ]);
        assert!(both.starts_with("Erstzulassung: 10/2017\n"), "{both}");
        assert!(
            both.contains("YEAR_MODEL: 2017\nYEAR_MODEL_MONTH: 10"),
            "the raw attributes stay"
        );
        assert!(text(&[("YEAR_MODEL", "2017")]).starts_with("Erstzulassung: 2017\n"));
        assert!(
            text(&[("YEAR_MODEL", "2017"), ("YEAR_MODEL_MONTH", "13")])
                .starts_with("Erstzulassung: 2017\n")
        );
        for none in [
            &[("YEAR_MODEL_MONTH", "10")][..],
            &[("YEAR_MODEL", "17")][..],
            &[("MILEAGE", "1")][..],
        ] {
            assert!(!text(none).contains("Erstzulassung"), "{none:?}");
        }
    }

    #[tokio::test]
    async fn cache_expiry_rate_and_block_gates_precede_transport() {
        let link = Link::parse(LINK).unwrap();
        let other = Link::parse(&LINK.replace(&link.id, "2")).unwrap();
        let no_get = || async { panic!("unexpected network call") };
        let i = Importer::new();
        let good = || async { Ok((parse(HTML, &link.id)?, "direct HTTPS")) };
        let first = i.fetch_with(&link, good).await.unwrap();
        let again = i.fetch_with(&link, no_get).await.unwrap();
        assert_eq!(again.method, "24-hour cache");
        assert_eq!(first.read_at, again.read_at);
        assert_eq!(
            i.fetch_with(&other, no_get).await.unwrap_err().0,
            StatusCode::TOO_MANY_REQUESTS
        );
        {
            let mut c = i.cache.lock().await;
            c.entries.get_mut(&link.id).unwrap().0 = Instant::now() - DAY;
            c.last = None;
        }
        assert_eq!(
            i.fetch_with(&link, || async {
                Err(failure(StatusCode::FORBIDDEN, BLOCKED))
            })
            .await
            .unwrap_err()
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            i.fetch_with(&link, no_get).await.unwrap_err().0,
            StatusCode::FORBIDDEN
        );
    }
    #[tokio::test]
    async fn one_http_response_is_bounded_and_never_redirects_or_retries() {
        let app = Router::new()
            .route(
                "/ok",
                get(|| async { ([("content-type", "text/html")], HTML) }),
            )
            .route("/gone", get(|| async { StatusCode::NOT_FOUND }))
            .route("/limited", get(|| async { StatusCode::TOO_MANY_REQUESTS }))
            .route(
                "/moved",
                get(|| async { (StatusCode::FOUND, [("location", "/ok")]) }),
            )
            .route(
                "/large",
                get(|| async {
                    ([("content-type", "text/html")], vec![0u8; MAX_BYTES + 1]).into_response()
                }),
            );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let c = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        for (path, status) in [
            ("ok", None),
            ("gone", Some(502)),
            ("limited", Some(403)),
            ("moved", Some(403)),
            ("large", Some(413)),
        ] {
            let r = c.get(format!("http://{addr}/{path}")).send().await.unwrap();
            let result = read_response(r).await;
            assert_eq!(result.as_ref().err().map(|e| e.0.as_u16()), status);
            if let Ok(bytes) = result {
                assert!(parse(&bytes, "9000000000000001").is_ok());
            }
        }
        server.abort();
    }
}
