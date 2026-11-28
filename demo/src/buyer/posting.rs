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
const NO_ACCESS: &str = "This installation has no permission configured for this posting. No marketplace request was made.";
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

#[derive(Clone, Debug, Serialize)]
pub(super) struct Fields(pub BTreeMap<&'static str, String>);
impl Fields {
    pub fn text(&self) -> String {
        self.0
            .iter()
            .map(|(k, v)| match *k {
                "registration" => format!("Erstzulassung: {v}"),
                "km" => format!("{} km", v.trim_end_matches(" km")),
                "price" => format!("Preis: {v}"),
                _ => v.clone(),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn simple(v: &Value) -> Option<&str> {
    let s = v.as_str()?.trim();
    (!s.is_empty()
        && s.len() <= 120
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | '@' | '+')))
    .then_some(s)
}
pub(super) fn parse(bytes: &[u8], id: &str) -> Result<Fields, Failure> {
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
    vehicle_fields(ad, id)
}
fn vehicle_fields(ad: &Value, id: &str) -> Result<Fields, Failure> {
    let err = || failure(StatusCode::UNPROCESSABLE_ENTITY, UNREADABLE);
    if ad["id"].as_str() != Some(id)
        && ad["id"].as_u64().map(|n| n.to_string()).as_deref() != Some(id)
    {
        return Err(err());
    }
    if ad["verticalId"] != 3 && ad["verticalId"] != "3" {
        return Err(err());
    }
    let mut vals: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut insert = |k, v: &str| {
        vals.entry(k).or_default().insert(v.to_owned());
    };
    // Omit free-form descriptions, organizations, contacts, addresses, media, tracking and recommendation widgets.
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[0-9][0-9., ]{0,12}(?: km)?$").unwrap());
    static EUR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:(?:€|EUR)\s*[0-9][0-9., ]*|[0-9][0-9., ]*\s*(?:€|EUR))(?:,-)?$")
            .unwrap()
    });
    static DATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:(?:(?:0?[1-9]|[12]\d|3[01])[./-])?(?:0?[1-9]|1[0-2])[./-])?(?:19|20)\d\d$")
            .unwrap()
    });
    static TITLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:(?:VW|Volkswagen)[ -]+Golf(?:[ -]+(?:Sportsvan|Plus|Cabriolet|Cabrio|VIII|VII|VI|V|MK\s*[5678]|[5678])(?:\.5)?)?\b(?:[ -]+(?:Variant|Sportsvan|Plus|Cabriolet|Cabrio))?|Audi\s+A[46](?:\s+(?:Avant|Limousine|allroad))?\s+[BC][6-9](?:\s+(?:e-tron|allroad))?|BMW\s+(?:(?:3er|3[0-9]{2}[a-z]{0,2})\s+)?(?:E9[0-3]|F3[01]|G2[01]))\b").unwrap()
    });
    static ENGINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b[1-6][.,]\d\s*(?:TDI|TSI|TFSI|FSI)\b").unwrap());
    static EXPLICIT_EZ: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:EZ|Erstzulassung)\s*[:.]?\s*((?:[01]?\d[./-])?(?:19|20)\d\d)\b")
            .unwrap()
    });
    static BODY_KM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:Kilometerstand|Laufleistung)\s*:\s*([0-9][0-9., ]{0,12}?)\s*km\b")
            .unwrap()
    });
    static BODY_GEAR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\bGetriebe\s*:\s*(Schaltgetriebe|Automatikgetriebe|DSG|DQ[ -]?200)\b")
            .unwrap()
    });
    static BODY_ENGINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\bMotor\s*:\s*([1-6][.,]\d\s*(?:TDI|TSI|TFSI|FSI))\b").unwrap()
    });
    if let Some(title) = ad["description"].as_str() {
        if let Some((_, quote)) = super::models::matched(title) {
            insert("vehicle", quote);
        }
        static VARIANT: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\b(?:e[ -]?tron|RS[46]|S[46]|CrossGolf|Sportsvan|Plus|Jetta|M3|i4|Cabriolet|Cabrio)\b").unwrap()
        });
        if let Some(m) = VARIANT.find(title) {
            insert("version", m.as_str());
        }
        for m in TITLE.find_iter(title) {
            insert("vehicle", m.as_str());
        }
        for m in ENGINE.find_iter(title) {
            insert("engine", m.as_str());
        }
    }
    let mut finance_only = false;
    for a in ad
        .pointer("/attributes/attribute")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        // The MCP and direct transports both read the description, but retain only bounded vehicle quotes,
        // not arbitrary prose, embedded instructions, addresses or contact information.
        if matches!(a["name"].as_str(), Some("DESCRIPTION" | "BODY_DYN")) {
            for body in a["values"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|s| s.len() <= 16_384)
            {
                let html = Html::parse_fragment(body);
                let text = html.root_element().text().collect::<Vec<_>>().join(" ");
                for (field, pattern) in [
                    ("km", &*BODY_KM),
                    ("gearbox", &*BODY_GEAR),
                    ("engine", &*BODY_ENGINE),
                ] {
                    for m in pattern.captures_iter(&text) {
                        insert(field, m[1].trim());
                    }
                }
                for m in EXPLICIT_EZ.captures_iter(&text) {
                    if DATE.is_match(&m[1]) {
                        insert("registration", &m[1]);
                    }
                }
            }
        }
        for v in a["values"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(simple)
        {
            match a["name"].as_str().unwrap_or("") {
                "PRICE_FOR_DISPLAY" if !EUR.is_match(v) => finance_only = true,
                "CAR_MODEL/MAKE" | "MAKE" if !v.chars().all(char::is_numeric) => insert("make", v),
                "CAR_MODEL/MODEL" | "MODEL" if !v.chars().all(char::is_numeric) => {
                    insert("model", v)
                }
                "TRANSMISSION" => insert("gearbox", v),
                "ENGINE/FUEL" => insert("fuel", v),
                "MILEAGE" if NUMBER.is_match(v) => insert("km", v),
                "FIRST_REGISTRATION" | "FIRST_REGISTRATION_DATE" if DATE.is_match(v) => {
                    insert("registration", v)
                }
                "PRICE_FOR_DISPLAY" if EUR.is_match(v) => insert("price", v),
                "ISPRIVATE" if matches!(v, "0" | "1") => insert(
                    "seller_type",
                    if v == "1" {
                        "Privatverkauf"
                    } else {
                        "Händler"
                    },
                ),
                _ => (),
            }
        }
    }
    // Display labels are evidence of first registration; YEAR_MODEL by itself isn't.
    for t in ad["teaserAttributes"].as_array().into_iter().flatten() {
        let Some(v) = simple(&t["value"]) else {
            continue;
        };
        let labels = format!(
            "{} {}",
            t["prefix"].as_str().unwrap_or(""),
            t["postfix"].as_str().unwrap_or("")
        )
        .to_lowercase();
        if labels
            .split_whitespace()
            .map(|l| l.trim_matches([':', '.']))
            .any(|l| matches!(l, "ez" | "erstzulassung"))
            && DATE.is_match(v)
        {
            insert("registration", v);
        }
    }
    if finance_only {
        vals.remove("price");
    }
    if let Some(date) = ad["publishedDate"].as_str().and_then(|s| {
        chrono::DateTime::parse_from_rfc3339(s)
            .map(|d| d.date_naive())
            .or_else(|_| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d"))
            .ok()
    }) {
        vals.insert("published", BTreeSet::from([date.to_string()]));
    }
    let fields = Fields(
        vals.into_iter()
            .filter_map(|(k, mut v)| (v.len() == 1).then(|| (k, v.pop_first().unwrap())))
            .collect(),
    );
    if !["vehicle", "make", "model", "km", "registration", "price"]
        .iter()
        .any(|k| fields.0.contains_key(k))
    {
        return Err(err());
    }
    Ok(fields)
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Imported {
    pub fields: Fields,
    pub url: String,
    pub method: &'static str,
    pub read_at: String,
    pub possibly_stale: Option<bool>,
}
impl Imported {
    pub fn new(link: &Link, fields: Fields, method: &'static str) -> Self {
        let now = chrono::DateTime::<chrono::Utc>::from(SystemTime::now());
        let possibly_stale = fields
            .0
            .get("published")
            .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            .map(|d| (now.date_naive() - d).num_days() > 30);
        Self {
            fields,
            url: link.url.to_string(),
            method,
            read_at: now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            possibly_stale,
        }
    }
}
#[derive(Default)]
struct Cache {
    entries: BTreeMap<String, (Instant, Imported)>,
    last: Option<Instant>,
    blocked: Option<Instant>,
}
pub(super) struct Importer {
    authorized: BTreeSet<String>,
    permitted_links: bool,
    mcp: mcp::Server,
    cache: Mutex<Cache>,
}
impl Importer {
    pub fn configured() -> Self {
        let mut i = Self::new(&crate::ai::setting("WILLHABEN_AUTHORIZED_IDS").unwrap_or_default());
        i.permitted_links = crate::ai::setting("WILLHABEN_ACCESS").as_deref()
            == Some("publisher-permitted-single-links");
        i.mcp = mcp::Server::configured();
        i
    }
    pub fn new(ids: &str) -> Self {
        Self {
            permitted_links: false,
            mcp: mcp::Server::default(),
            authorized: ids
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 16 && s.bytes().all(|b| b.is_ascii_digit()))
                .map(str::to_owned)
                .collect(),
            cache: Mutex::default(),
        }
    }
    pub async fn fetch(&self, link: &Link) -> Result<Imported, Failure> {
        self.fetch_with(link, || async {
            if let Some(fields) = self.mcp.lookup(link).await? {
                return Ok((fields, "willhaben MCP"));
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
                .user_agent("CarBuyingAgentAT/0.1 (single authorized posting)")
                .build()
                .map_err(|_| unavailable())?;
            let response = client
                .get(link.url.clone())
                .header("Accept", "text/html")
                .send()
                .await
                .map_err(|_| unavailable())?;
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
        Fut: std::future::Future<Output = Result<(Fields, &'static str), Failure>>,
    {
        if !self.permitted_links && !self.authorized.contains(&link.id) {
            return Err(failure(StatusCode::FORBIDDEN, NO_ACCESS));
        }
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
        let (fields, method) = match get().await {
            Err(e) if e.0 == StatusCode::FORBIDDEN => {
                c.blocked = Some(Instant::now());
                return Err(e);
            }
            other => other?,
        };
        let v = Imported::new(link, fields, method);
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
        assert_eq!(f.0["registration"], "04/2016");
        assert_eq!(f.0["price"], "€ 9.750");
        assert_eq!(f.0["engine"], "2.0 TDI");
        for no in ["10/10", "this seller", "not-a-phone", "99 EUR"] {
            assert!(!f.text().contains(no));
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
    #[tokio::test]
    async fn permission_cache_expiry_rate_and_block_gates_precede_transport() {
        let link = Link::parse(LINK).unwrap();
        let other = Link::parse(&LINK.replace(&link.id, "2")).unwrap();
        let no_get = || async { panic!("unexpected network call") };
        assert_eq!(
            Importer::new("*")
                .fetch_with(&link, no_get)
                .await
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );
        let i = Importer::new(&format!("{},2", link.id));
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
