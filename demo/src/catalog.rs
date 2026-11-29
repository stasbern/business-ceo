//! Auto Parts Catalog on RapidAPI (unofficial, TecDoc-style data) for the parts agent.
//! The free plan allows about 100 requests a month, so every response is cached on disk for
//! good, a question may make only a few new requests, and the monthly budget is checked
//! before each one. The car is found by make, model and engine: the VIN is never sent.
//! A catalog OEM number counts only if it is a value in the OEM-parts response for a vehicle
//! this question looked up, and the answer shows that vehicle variant beside it.
use anyhow::{Context, Result, bail, ensure};
use rig::tool::{Tool, ToolContext};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    convert::Infallible,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use url::Url;

const BASE: &str = "https://auto-parts-catalog.p.rapidapi.com";
const HOST: &str = "auto-parts-catalog.p.rapidapi.com";
const TYPE_CAR: &str = "1";
const LANG_EN: &str = "4";
/// The listing's documented default (Germany); set CATALOG_COUNTRY_ID for another market.
const COUNTRY_DE: &str = "62";
/// New (uncached) requests one question may make: a brand's first question needs its
/// manufacturer list, up to three model pages, the engines and the OEM numbers.
pub const MAX_NEW_REQUESTS: usize = 6;
/// Model calls the catalog adds to a question: four lookups plus repeats served from cache.
pub const TURNS: usize = 8;
const MAX_BODY: usize = 4 * 1024 * 1024;
const SHOWN: usize = 10_000;
const ROWS: usize = 60;
const REMAINING: &str = "x-ratelimit-requests-remaining";
/// Lists come 100 rows a page at most (VW has 291 models, 3 pages); pages are read in turn,
/// up to this many, and each is cached on its own.
const PER_PAGE: &str = "100";
const MAX_PAGES: u64 = 4;

// The listing marks the OEM endpoints deprecated in favour of POST variants it does not show;
// these GET paths are the ones its playground serves. Paths only, so they are easy to swap.
fn manufacturers() -> Vec<String> {
    seg(&["manufacturers", "list", "type-id", TYPE_CAR])
}
fn models(manufacturer: &str, country: &str) -> Vec<String> {
    seg(&[
        "models",
        "list",
        "type-id",
        TYPE_CAR,
        "manufacturer-id",
        manufacturer,
        "lang-id",
        LANG_EN,
        "country-filter-id",
        country,
    ])
}
fn engines(model: &str, country: &str) -> Vec<String> {
    seg(&[
        "types",
        "type-id",
        TYPE_CAR,
        "list-vehicles-types",
        model,
        "lang-id",
        LANG_EN,
        "country-filter-id",
        country,
    ])
}
fn oem_parts(vehicle: &str, part: &str) -> Vec<String> {
    seg(&[
        "articles-oem",
        "selecting-oem-parts-vehicle-modification-description-product-group",
        "type-id",
        TYPE_CAR,
        "vehicle-id",
        vehicle,
        "lang-id",
        LANG_EN,
        "search-param",
        part,
    ])
}
fn seg(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| (*s).to_owned()).collect()
}

/// The catalog client with its on-disk cache, shared by every question.
pub struct Catalog {
    key: String,
    base: Url,
    country: String,
    dir: PathBuf,
    reserve: u64,
    limit: u64,
    client: reqwest::Client,
    usage: tokio::sync::Mutex<()>,
}

#[derive(Default, Serialize, Deserialize)]
struct Usage {
    month: String,
    used: u64,
    remaining: Option<u64>,
}

impl Catalog {
    /// On when `RAPIDAPI_KEY` is set; otherwise the parts agent has no catalog.
    pub fn configured() -> Result<Option<Arc<Self>>> {
        let Some(key) = crate::ai::setting("RAPIDAPI_KEY") else {
            return Ok(None);
        };
        let num = |name: &str, default: u64| -> Result<u64> {
            crate::ai::setting(name).map_or(Ok(default), |v| {
                v.parse()
                    .with_context(|| format!("{name} must be a whole number"))
            })
        };
        Ok(Some(Arc::new(Self::new(
            key,
            Url::parse(BASE).unwrap(),
            crate::ai::setting("CATALOG_COUNTRY_ID").unwrap_or_else(|| COUNTRY_DE.into()),
            crate::ai::setting("CATALOG_CACHE_DIR")
                .unwrap_or_else(|| "data/catalog-cache".into())
                .into(),
            num("CATALOG_MONTHLY_LIMIT", 100)?,
            num("CATALOG_RESERVE", 5)?,
        ))))
    }
    fn new(
        key: String,
        base: Url,
        country: String,
        dir: PathBuf,
        limit: u64,
        reserve: u64,
    ) -> Self {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(45))
            .user_agent("CarBuyingAgentAT/0.2 (one buyer's part lookup)")
            .build()
            .expect("static HTTP client configuration");
        Self {
            key,
            base,
            country,
            dir,
            reserve,
            limit,
            client,
            usage: tokio::sync::Mutex::default(),
        }
    }
    #[cfg(test)]
    pub fn for_test(base: &str, dir: &std::path::Path, limit: u64) -> Arc<Self> {
        Arc::new(Self::new(
            "test-key".into(),
            Url::parse(base).unwrap(),
            COUNTRY_DE.into(),
            dir.to_owned(),
            limit,
            1,
        ))
    }
    pub fn describe(&self) -> String {
        format!(
            "Parts catalog: Auto Parts Catalog on RapidAPI (unofficial TecDoc-style data), country filter {}, cached in {}.",
            self.country,
            self.dir.display()
        )
    }

    fn url(&self, path: &[String]) -> Url {
        let mut u = self.base.clone();
        u.path_segments_mut()
            .expect("http base URL")
            .pop_if_empty()
            .extend(path);
        u
    }
    fn cache_file(&self, url: &Url) -> PathBuf {
        let hex: String = Sha256::digest(format!("{}?{}", url.path(), url.query().unwrap_or("")))
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        self.dir.join(format!("{hex}.json"))
    }
    fn cached(&self, url: &Url) -> Option<Value> {
        let text = std::fs::read_to_string(self.cache_file(url)).ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        Some(v["body"].clone())
    }
    fn usage_file(&self) -> PathBuf {
        self.dir.join("usage.json")
    }
    fn read_usage(&self) -> Usage {
        let month = chrono::Utc::now().format("%Y-%m").to_string();
        let u: Usage = std::fs::read_to_string(self.usage_file())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if u.month == month {
            u
        } else {
            Usage {
                month,
                ..Usage::default()
            }
        }
    }
    /// Requests left this month: RapidAPI's own count when it sent one, else the local count.
    pub fn left(&self) -> u64 {
        let u = self.read_usage();
        u.remaining
            .unwrap_or_else(|| self.limit.saturating_sub(u.used))
    }

    /// One GET, from the disk cache when possible. Returns the body and whether it was new.
    async fn get(&self, path: &[String], query: &[(&str, &str)]) -> Result<(Value, bool)> {
        let mut url = self.url(path);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        if let Some(body) = self.cached(&url) {
            return Ok((body, false));
        }
        // Held across the request so two questions cannot both spend the last request.
        let _one = self.usage.lock().await;
        if let Some(body) = self.cached(&url) {
            return Ok((body, false));
        }
        let mut usage = self.read_usage();
        let left = usage
            .remaining
            .unwrap_or_else(|| self.limit.saturating_sub(usage.used));
        ensure!(
            left > self.reserve,
            "the catalog's monthly request budget is used up ({left} left, {} kept in reserve)",
            self.reserve
        );
        let r = self
            .client
            .get(url.clone())
            .header("x-rapidapi-key", &self.key)
            .header("x-rapidapi-host", HOST)
            .header("Accept", "application/json")
            .send()
            .await
            .context("the catalog did not answer")?;
        usage.used += 1;
        if let Some(n) = r
            .headers()
            .get(REMAINING)
            .and_then(|h| h.to_str().ok())
            .and_then(|s| s.trim().parse().ok())
        {
            usage.remaining = Some(n);
        }
        std::fs::create_dir_all(&self.dir).context("cannot create the catalog cache folder")?;
        std::fs::write(self.usage_file(), serde_json::to_vec(&usage)?)?;
        let status = r.status();
        // "Nothing for this" is an answer too, and cached so it is never paid for twice.
        let body = if status.as_u16() == 404 {
            Value::Null
        } else {
            ensure!(status.is_success(), "the catalog answered HTTP {status}");
            let mut bytes = Vec::new();
            let mut r = r;
            while let Some(chunk) = r.chunk().await.context("the catalog answer was cut off")? {
                ensure!(
                    bytes.len() + chunk.len() <= MAX_BODY,
                    "the catalog answer is too large"
                );
                bytes.extend_from_slice(&chunk);
            }
            serde_json::from_slice(&bytes).context("the catalog sent no JSON")?
        };
        std::fs::write(
            self.cache_file(&url),
            serde_json::to_vec(&json!({"url": url.path(), "body": body}))?,
        )?;
        Ok((body, true))
    }
}

/// Every JSON object in `v`, depth first.
fn objects(v: &Value) -> Vec<&Map<String, Value>> {
    let mut out = vec![];
    let mut stack = vec![v];
    while let Some(v) = stack.pop() {
        match v {
            Value::Object(o) => {
                out.push(o);
                stack.extend(o.values().rev());
            }
            Value::Array(a) => stack.extend(a.iter().rev()),
            _ => {}
        }
    }
    out
}
fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}
/// One object as "key: value · key: value", without media and links.
fn row(o: &Map<String, Value>) -> String {
    let parts: Vec<String> = o
        .iter()
        .filter(|(k, _)| {
            let k = k.to_lowercase();
            !(k.contains("image")
                || k.contains("url")
                || k.contains("media")
                || k.starts_with("s3"))
        })
        .filter_map(|(k, v)| scalar(v).map(|s| format!("{k}: {s}")))
        .collect();
    parts.join(" · ").chars().take(400).collect()
}
/// The leaf rows of a response (objects without nested objects), as text for the model.
fn rows(v: &Value) -> Vec<(String, &Map<String, Value>)> {
    objects(v)
        .into_iter()
        .filter(|o| !o.values().any(|x| x.is_object() || x.is_array()))
        .map(|o| (row(o), o))
        .filter(|(r, _)| !r.is_empty())
        .collect()
}
fn shown(lines: &[String], total: usize) -> String {
    let mut out = String::new();
    for l in lines {
        if out.len() + l.len() > SHOWN {
            break;
        }
        out.push_str(l);
        out.push('\n');
    }
    if total > lines.len() {
        out.push_str(&format!("[{} more rows not shown]\n", total - lines.len()));
    }
    if out.is_empty() {
        out.push_str("No rows.\n");
    }
    out
}
/// The value of the first key in `keys` (case-insensitive), else of any key ending in "id"
/// that is not one of `not`.
fn id_of(o: &Map<String, Value>, keys: &[&str], not: &[&str]) -> Option<String> {
    let lower: Vec<(String, &Value)> = o.iter().map(|(k, v)| (k.to_lowercase(), v)).collect();
    keys.iter()
        .find_map(|key| {
            lower
                .iter()
                .find(|(k, _)| k == key)
                .and_then(|(_, v)| scalar(v))
        })
        .or_else(|| {
            lower
                .iter()
                .filter(|(k, _)| k.ends_with("id") && !not.contains(&k.as_str()))
                .find_map(|(_, v)| scalar(v).filter(|s| s.chars().all(|c| c.is_ascii_digit())))
        })
}
/// A field as tidy text: "110.0000" → "110", "2012-08-01" → "2012-08".
fn field(o: &Map<String, Value>, key: &str) -> Option<String> {
    let v = scalar(o.get(key)?)?;
    let v = match v.split_once('.') {
        Some((int, frac))
            if frac.chars().all(|c| c == '0') && int.chars().all(|c| c.is_ascii_digit()) =>
        {
            int.to_owned()
        }
        _ => v,
    };
    Some(match v.len() {
        10 if v.as_bytes()[4] == b'-' && v.ends_with("-01") => v[..7].to_owned(),
        _ => v,
    })
}
/// One line per vehicle id, engine codes merged: what the model needs to pick a variant.
fn variants(list: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String, Vec<String>)> = vec![];
    for o in objects(list) {
        let Some(id) = o.get("vehicleId").and_then(scalar) else {
            continue;
        };
        let code = field(o, "engineCodes");
        if let Some(v) = out.iter_mut().find(|v| v.0 == id) {
            v.2.extend(code.filter(|c| !v.2.contains(c)));
            continue;
        }
        let f = |k: &str| field(o, k).unwrap_or_default();
        let power = match (field(o, "powerKw"), field(o, "powerPs")) {
            (Some(kw), Some(ps)) => format!("{kw} kW / {ps} PS"),
            (Some(kw), None) => format!("{kw} kW"),
            _ => String::new(),
        };
        let years = format!(
            "{}–{}",
            f("constructionIntervalStart"),
            f("constructionIntervalEnd")
        );
        let line = [
            f("typeEngineName"),
            power,
            f("fuelType"),
            f("bodyType"),
            years,
        ]
        .into_iter()
        .filter(|x| !x.is_empty() && x != "–")
        .collect::<Vec<_>>()
        .join(" · ");
        out.push((id, line, code.into_iter().collect()));
    }
    out.into_iter()
        .map(|(id, line, codes)| {
            let codes = if codes.is_empty() {
                String::new()
            } else {
                format!(" · engine codes {}", codes.join(", "))
            };
            (id.clone(), format!("vehicle id {id}: {line}{codes}"))
        })
        .collect()
}
fn digits(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty() && s.len() <= 12 && s.chars().all(|c| c.is_ascii_digit())).then(|| s.to_owned())
}
fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// A catalog number for this question's answer: an exact value in the OEM response for a
/// vehicle this question looked up.
#[derive(Clone, Debug, Serialize)]
pub struct Found {
    pub vehicle_id: String,
    pub vehicle: String,
    pub product: String,
}
/// What the catalog was asked for one answer.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Trail {
    pub lookups: Vec<String>,
    pub new_requests: usize,
    pub left_this_month: u64,
}

/// One question's catalog lookups: the vehicles seen and their OEM responses.
pub struct Session {
    catalog: Arc<Catalog>,
    vin: Option<String>,
    state: Mutex<State>,
}
#[derive(Default)]
struct State {
    new_requests: usize,
    lookups: Vec<String>,
    /// Vehicle id → its row from an engines response.
    vehicles: HashMap<String, String>,
    /// Vehicle id → normalized OEM numbers with their rows.
    oem: HashMap<String, Vec<(String, String)>>,
}

impl Session {
    pub fn new(catalog: Arc<Catalog>, vin: Option<String>) -> Arc<Self> {
        Arc::new(Self {
            catalog,
            vin: vin
                .map(|v| v.to_ascii_uppercase())
                .filter(|v| v.len() >= 11),
            state: Mutex::default(),
        })
    }
    fn refuse(&self, args: &[&str]) -> Option<String> {
        if self.vin.as_ref().is_some_and(|v| {
            args.iter()
                .any(|a| a.to_ascii_uppercase().contains(v.as_str()))
        }) {
            return Some(
                "Not looked up: the VIN never leaves this machine. Use make, model and engine."
                    .into(),
            );
        }
        None
    }
    async fn get(&self, what: String, path: Vec<String>, query: &[(&str, &str)]) -> Result<Value> {
        {
            let s = self.state.lock().unwrap();
            if s.new_requests >= MAX_NEW_REQUESTS
                && self
                    .catalog
                    .cached(&{
                        let mut u = self.catalog.url(&path);
                        if !query.is_empty() {
                            u.query_pairs_mut().extend_pairs(query);
                        }
                        u
                    })
                    .is_none()
            {
                bail!(
                    "this question has used its {MAX_NEW_REQUESTS} new catalog requests; answer with what you have"
                );
            }
        }
        let (body, new) = self.catalog.get(&path, query).await?;
        let mut s = self.state.lock().unwrap();
        s.new_requests += usize::from(new);
        s.lookups
            .push(format!("{what}{}", if new { "" } else { " (cached)" }));
        Ok(body)
    }

    /// Every page of a paginated list (up to `MAX_PAGES`), each fetched and cached on its own.
    async fn pages(&self, what: String, path: Vec<String>) -> Result<Vec<Value>> {
        let mut out = vec![];
        let mut page = 1;
        loop {
            let p = page.to_string();
            let label = if page == 1 {
                what.clone()
            } else {
                format!("{what}, page {page}")
            };
            let body = self
                .get(
                    label,
                    path.clone(),
                    &[("page", p.as_str()), ("perPage", PER_PAGE)],
                )
                .await?;
            let total = body["totalPages"].as_u64().unwrap_or(1);
            out.push(body);
            if page >= total.min(MAX_PAGES) {
                return Ok(out);
            }
            page += 1;
        }
    }

    async fn models(&self, make: &str, model: &str) -> String {
        if let Some(r) = self.refuse(&[make, model]) {
            return r;
        }
        let list = match self.get("manufacturers".into(), manufacturers(), &[]).await {
            Ok(v) => v,
            Err(e) => return format!("Catalog lookup failed: {e:#}."),
        };
        // TecDoc writes VW and MERCEDES-BENZ; buyers write either.
        let make_l = make.trim().to_lowercase();
        let wanted: Vec<&str> = match make_l.as_str() {
            "vw" | "volkswagen" => vec!["vw", "volkswagen"],
            "mercedes" | "benz" | "mercedes-benz" => vec!["mercedes-benz", "mercedes"],
            m => vec![m],
        };
        let Some((id, name)) = objects(&list).into_iter().find_map(|o| {
            let name = o
                .values()
                .filter_map(Value::as_str)
                .find(|s| wanted.contains(&s.trim().to_lowercase().as_str()))?;
            Some((
                id_of(o, &["manufacturerid", "mfaid", "id"], &[])?,
                name.to_owned(),
            ))
        }) else {
            return format!("The catalog has no manufacturer named {make}.");
        };
        let country = self.catalog.country.clone();
        let list = match self
            .pages(format!("models of {name}"), models(&id, &country))
            .await
        {
            Ok(v) => Value::Array(v),
            Err(e) => return format!("Catalog lookup failed: {e:#}."),
        };
        let all = rows(&list);
        let want = words(model);
        let hits: Vec<String> = all
            .iter()
            .filter(|(r, _)| {
                let have = words(r);
                want.iter().any(|w| have.contains(w))
            })
            .map(|(r, _)| r.clone())
            .collect();
        let (lines, total) = if hits.is_empty() {
            (
                all.iter()
                    .map(|(r, _)| r.clone())
                    .take(ROWS)
                    .collect::<Vec<_>>(),
                all.len(),
            )
        } else {
            let n = hits.len();
            (hits.into_iter().take(ROWS).collect(), n)
        };
        format!(
            "Models of {name} (manufacturer id {id}). Pick the model id whose name and years match this car, then call catalog_engines.\n{}",
            shown(&lines, total)
        )
    }

    async fn engines(&self, model_id: &str, engine: &str) -> String {
        let Some(id) = digits(model_id) else {
            return "Not looked up: give the numeric model id from catalog_models.".into();
        };
        let country = self.catalog.country.clone();
        let list = match self
            .pages(format!("engines of model {id}"), engines(&id, &country))
            .await
        {
            Ok(v) => Value::Array(v),
            Err(e) => return format!("Catalog lookup failed: {e:#}."),
        };
        let mut all = variants(&list);
        if all.is_empty() {
            // Unknown shape: fall back to plain rows with any id-like field.
            all = rows(&list)
                .into_iter()
                .filter_map(|(r, o)| {
                    id_of(
                        o,
                        &["vehicleid", "carid", "typeid", "ktypnr"],
                        &["modelid", "modelseriesid", "manufacturerid"],
                    )
                    .map(|id| (id, r))
                })
                .collect();
        }
        let mut s = self.state.lock().unwrap();
        for (id, line) in &all {
            s.vehicles.insert(id.clone(), line.clone());
        }
        let want = words(engine);
        let picked: Vec<String> = all
            .iter()
            .filter(|(_, l)| {
                let have = words(l);
                want.iter().all(|w| have.contains(w))
            })
            .map(|(_, l)| l.clone())
            .collect();
        let (lines, total, note) = if want.is_empty() || picked.is_empty() {
            let note = if want.is_empty() {
                ""
            } else {
                " None matched the engine filter, so all are listed."
            };
            (
                all.iter()
                    .map(|(_, l)| l.clone())
                    .take(ROWS)
                    .collect::<Vec<_>>(),
                all.len(),
                note,
            )
        } else {
            let n = picked.len();
            (picked.into_iter().take(ROWS).collect(), n, "")
        };
        format!(
            "Engine variants of model {id}.{note} Pick the vehicle id matching this car's engine, power, fuel and years, then call catalog_oem_numbers.\n{}",
            shown(&lines, total)
        )
    }

    async fn oem_numbers(&self, vehicle_id: &str, part: &str) -> String {
        if let Some(r) = self.refuse(&[part]) {
            return r;
        }
        let Some(id) = digits(vehicle_id) else {
            return "Not looked up: give the numeric vehicle id from catalog_engines.".into();
        };
        if !self.state.lock().unwrap().vehicles.contains_key(&id) {
            return "Not looked up: use a vehicle id listed by catalog_engines for this car."
                .into();
        }
        let part = part
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if !(2..=60).contains(&part.chars().count()) {
            return "Not looked up: name the part in 2–60 characters of English catalogue words."
                .into();
        }
        let list = match self
            .pages(
                format!("OEM numbers for vehicle {id}: {part}"),
                oem_parts(&id, &part),
            )
            .await
        {
            Ok(v) => Value::Array(v),
            Err(e) => return format!("Catalog lookup failed: {e:#}."),
        };
        // Group by product name, the group named like the part first:
        // "Oil Filter: 03N115562B, 03N115562" before "Cap, oil filter housing: …".
        let mut groups: Vec<(String, Vec<String>)> = vec![];
        let mut numbers = vec![];
        for (r, o) in rows(&list) {
            let product = field(o, "articleProductName").unwrap_or_else(|| r.clone());
            for v in o.values().filter_map(scalar) {
                let n = crate::kb::normalize_oem(&v);
                if n.len() >= 5 && n.chars().any(|c| c.is_ascii_digit()) && v != product {
                    numbers.push((n, product.clone()));
                    match groups.iter_mut().find(|g| g.0 == product) {
                        Some(g) if !g.1.contains(&v) => g.1.push(v),
                        Some(_) => {}
                        None => groups.push((product.clone(), vec![v])),
                    }
                }
            }
        }
        let exact = |p: &str| p.to_lowercase() == part;
        groups.sort_by_key(|(p, _)| (!exact(p), !p.to_lowercase().starts_with(&part)));
        let count: usize = groups.iter().map(|g| g.1.len()).sum();
        self.state
            .lock()
            .unwrap()
            .oem
            .entry(id.clone())
            .or_default()
            .extend(numbers);
        let lines: Vec<String> = groups
            .iter()
            .map(|(p, ns)| format!("{p}: {}", ns.join(", ")))
            .collect();
        format!(
            "{count} OEM numbers for vehicle {id} matching \"{part}\", by product. Copy a number exactly into catalog_candidates with this vehicle id; several numbers in one group are usually revisions or supersessions.\n{}",
            shown(&lines, lines.len())
        )
    }

    async fn aftermarket(&self, oem: &str) -> String {
        if let Some(r) = self.refuse(&[oem]) {
            return r;
        }
        let number = oem.trim();
        if !(4..=30).contains(&number.chars().count()) {
            return "Not looked up: give one OEM number.".into();
        }
        let list = match self
            .get(
                format!("aftermarket parts for {number}"),
                seg(&["articles-oem", "search-by-article-oem-no"]),
                &[
                    ("langId", LANG_EN),
                    ("articleOemNo", number),
                    ("page", "1"),
                    ("perPage", "50"),
                ],
            )
            .await
        {
            Ok(v) => v,
            Err(e) => return format!("Catalog lookup failed: {e:#}."),
        };
        let all = rows(&list);
        let lines: Vec<String> = all.iter().map(|(r, _)| r.clone()).take(ROWS).collect();
        format!(
            "Aftermarket parts listed for OEM {number}. These are equivalents from other brands, not OEM numbers.\n{}",
            shown(&lines, all.len())
        )
    }

    /// The vehicle and product rows behind a number, if it is in that vehicle's OEM response.
    pub fn verify(&self, vehicle_id: &str, oem: &str) -> Option<Found> {
        let id = digits(vehicle_id)?;
        let n = crate::kb::normalize_oem(oem);
        let s = self.state.lock().unwrap();
        let vehicle = s.vehicles.get(&id)?.clone();
        let (_, product) = s.oem.get(&id)?.iter().find(|(x, _)| *x == n)?;
        Some(Found {
            vehicle_id: id,
            vehicle,
            product: product.clone(),
        })
    }
    pub fn trail(&self) -> Trail {
        let s = self.state.lock().unwrap();
        Trail {
            lookups: s.lookups.clone(),
            new_requests: s.new_requests,
            left_this_month: self.catalog.left(),
        }
    }
}

#[derive(Deserialize)]
pub struct ModelsArgs {
    make: String,
    model: String,
}
#[derive(Deserialize)]
pub struct EnginesArgs {
    model_id: Value,
    #[serde(default)]
    engine: String,
}
#[derive(Deserialize)]
pub struct OemArgs {
    vehicle_id: Value,
    part: String,
}
#[derive(Deserialize)]
pub struct AftermarketArgs {
    oem: String,
}
fn text(v: &Value) -> String {
    scalar(v).unwrap_or_default()
}
pub struct ModelsTool(pub Arc<Session>);
pub struct EnginesTool(pub Arc<Session>);
pub struct OemTool(pub Arc<Session>);
pub struct AftermarketTool(pub Arc<Session>);

impl Tool for ModelsTool {
    const NAME: &'static str = "catalog_models";
    type Args = ModelsArgs;
    type Output = String;
    type Error = Infallible;
    fn description(&self) -> String {
        "Parts catalog step 1: list the catalog's models for this car's make, filtered by the model name (e.g. make 'VW', model 'Golf'). Returns model ids with names and years.".into()
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "additionalProperties": false, "required": ["make", "model"],
               "properties": {"make": {"type": "string"}, "model": {"type": "string"}}})
    }
    async fn call(&self, _: &mut ToolContext, a: ModelsArgs) -> Result<String, Infallible> {
        Ok(self.0.models(&a.make, &a.model).await)
    }
}
impl Tool for EnginesTool {
    const NAME: &'static str = "catalog_engines";
    type Args = EnginesArgs;
    type Output = String;
    type Error = Infallible;
    fn description(&self) -> String {
        "Parts catalog step 2: list the engine variants (vehicle ids with engine, power, fuel, body, years and engine codes) of one catalog model id, optionally filtered by engine words such as '2.0 TDI'.".into()
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "additionalProperties": false, "required": ["model_id"],
               "properties": {"model_id": {"type": "string", "description": "Model id from catalog_models"},
                              "engine": {"type": "string", "description": "Optional engine words, e.g. '2.0 TDI'"}}})
    }
    async fn call(&self, _: &mut ToolContext, a: EnginesArgs) -> Result<String, Infallible> {
        Ok(self.0.engines(&text(&a.model_id), &a.engine).await)
    }
}
impl Tool for OemTool {
    const NAME: &'static str = "catalog_oem_numbers";
    type Args = OemArgs;
    type Output = String;
    type Error = Infallible;
    fn description(&self) -> String {
        "Parts catalog step 3: OEM part numbers for one vehicle id, filtered by the part in English catalogue words (e.g. 'oil filter', 'control arm', 'thermostat').".into()
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "additionalProperties": false, "required": ["vehicle_id", "part"],
               "properties": {"vehicle_id": {"type": "string", "description": "Vehicle id from catalog_engines"},
                              "part": {"type": "string", "description": "Part in English catalogue words"}}})
    }
    async fn call(&self, _: &mut ToolContext, a: OemArgs) -> Result<String, Infallible> {
        Ok(self.0.oem_numbers(&text(&a.vehicle_id), &a.part).await)
    }
}
impl Tool for AftermarketTool {
    const NAME: &'static str = "catalog_aftermarket";
    type Args = AftermarketArgs;
    type Output = String;
    type Error = Infallible;
    fn description(&self) -> String {
        "Optional: aftermarket parts (other brands' article numbers) listed for one OEM number. These are equivalents, never OEM candidates.".into()
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "additionalProperties": false, "required": ["oem"],
               "properties": {"oem": {"type": "string"}}})
    }
    async fn call(&self, _: &mut ToolContext, a: AftermarketArgs) -> Result<String, Infallible> {
        Ok(self.0.aftermarket(&a.oem).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        http::{HeaderMap, Uri},
        routing::post,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    async fn serve(router: Router) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
        url
    }
    /// The catalog's real shapes (from live responses), cut down to two Golf VII variants.
    async fn catalog(hits: Arc<AtomicUsize>, header: bool) -> String {
        serve(Router::new().fallback(move |uri: Uri, h: HeaderMap| {
            let hits = hits.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                assert_eq!(h["x-rapidapi-key"], "test-key");
                let p = uri.path();
                let body = if p.starts_with("/manufacturers/") {
                    json!({"countManufactures": 2, "manufacturers": [
                        {"manufacturerId": 2, "manufacturerName": "ALFA ROMEO"},
                        {"manufacturerId": 121, "manufacturerName": "VW"}]})
                } else if p.starts_with("/models/list/type-id/1/manufacturer-id/121/") {
                    json!({"countModels": 2, "page": 1, "totalPages": 1, "models": [
                        {"modelId": 7873, "modelName": "GOLF VI (5K1)", "modelYearFrom": "2008-10-01", "modelYearTo": "2014-12-01"},
                        {"modelId": 10585, "modelName": "GOLF VII (5G1, BQ1, BE1, BE2)", "modelYearFrom": "2012-08-01", "modelYearTo": "2021-10-01"}]})
                } else if p.starts_with("/types/type-id/1/list-vehicles-types/10585/") {
                    let v = |id: u32, kw: &str, ps: &str, code: &str| json!({"vehicleId": id, "typeEngineName": "2.0 TDI",
                        "powerKw": kw, "powerPs": ps, "fuelType": "Diesel", "bodyType": "Hatchback", "engineCodes": code,
                        "constructionIntervalStart": "2012-08-01", "constructionIntervalEnd": "2020-08-01"});
                    json!({"countModelTypes": 3, "page": 1, "totalPages": 1, "modelTypes": [
                        v(56147, "110.0000", "150.0000", "CRBC"), v(56147, "110.0000", "150.0000", "CRLB"),
                        v(59070, "105.0000", "143.0000", "CRBB")]})
                } else if p.contains("/vehicle-id/56147/") && p.ends_with("/search-param/oil%20filter") {
                    json!({"countOemNumbers": 2, "page": 1, "totalPages": 1, "oemNumbers": [
                        {"articleOemNo": "03N115433A", "articleProductName": "Cap, oil filter housing"},
                        {"articleOemNo": "03N115562B", "articleProductName": "Oil Filter"}]})
                } else if p.contains("/vehicle-id/59070/") {
                    json!({"countOemNumbers": 1, "oemNumbers": [{"articleOemNo": "03L115562", "articleProductName": "Oil Filter"}]})
                } else {
                    panic!("unexpected catalog request {uri}");
                };
                let mut headers = HeaderMap::new();
                if header {
                    headers.insert(REMAINING, "50".parse().unwrap());
                }
                (headers, Json(body))
            }
        }))
        .await
    }

    /// The model's side of one catalog-backed parts question, by tool results seen so far.
    async fn chat(Json(body): Json<Value>) -> Json<Value> {
        let names: Vec<&str> = body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["function"]["name"].as_str())
            .collect();
        assert_eq!(
            names,
            [
                "catalog_models",
                "catalog_engines",
                "catalog_oem_numbers",
                "catalog_aftermarket"
            ]
        );
        let system = body["messages"].to_string();
        assert!(system.contains("You have no web access") && system.contains("catalog_candidates"));
        let seen: Vec<String> = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "tool")
            .map(|m| m["content"].to_string())
            .collect();
        let call = |name: &str, args: Value| {
            json!({"role": "assistant", "content": null, "tool_calls": [{
            "id": format!("call-{}", seen.len()), "type": "function",
            "function": {"name": name, "arguments": args.to_string()}}]})
        };
        let message = match seen.len() {
            0 => call("catalog_models", json!({"make": "VW", "model": "Golf VII"})),
            1 => {
                assert!(seen[0].contains("modelId: 10585"), "{}", seen[0]);
                call(
                    "catalog_engines",
                    json!({"model_id": 10585, "engine": "2.0 TDI"}),
                )
            }
            2 => {
                assert!(
                    seen[1].contains("vehicle id 56147: 2.0 TDI · 110 kW / 150 PS")
                        && seen[1].contains("CRBC, CRLB"),
                    "{}",
                    seen[1]
                );
                call(
                    "catalog_oem_numbers",
                    json!({"vehicle_id": "99999", "part": "oil filter"}),
                )
            }
            3 => {
                assert!(seen[2].contains("Not looked up"), "{}", seen[2]);
                call(
                    "catalog_oem_numbers",
                    json!({"vehicle_id": "56147", "part": "Oil  Filter"}),
                )
            }
            _ => {
                assert!(seen[3].contains("Oil Filter: 03N115562B"), "{}", seen[3]);
                let answer = json!({"part": "oil filter", "candidates": [], "catalog_candidates": [
                    {"vehicle_id": "56147", "oem": "03N 115 562 B", "note": "Oil Filter, EA288"},
                    {"vehicle_id": "56147", "oem": "03L115562", "note": "from the 105 kW variant"},
                    {"vehicle_id": 56147, "oem": "5Q0999111"}],
                    "search_queries": ["VW Golf 7 2.0 TDI oil filter"]});
                json!({"role": "assistant", "content": format!("```json\n{answer}\n```")})
            }
        };
        let reason = if message["tool_calls"].is_null() {
            "stop"
        } else {
            "tool_calls"
        };
        Json(
            json!({"id": "t", "object": "chat.completion", "created": 1, "model": "test-chat",
            "choices": [{"index": 0, "finish_reason": reason, "message": message}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}}),
        )
    }

    #[tokio::test]
    async fn catalog_numbers_count_only_for_the_variant_looked_up_and_repeat_questions_are_free() {
        let hits = Arc::new(AtomicUsize::new(0));
        let base = catalog(hits.clone(), true).await;
        let dir = tempfile::tempdir().unwrap();
        let chat_url = serve(Router::new().route("/v1/chat/completions", post(chat))).await;
        let provider = crate::ai::connect(&format!("{chat_url}/v1"), "llamacpp", "").unwrap();
        let agents = crate::ai::Agents::new(&provider, "test-chat", "json")
            .unwrap()
            .with_catalog(Some(Catalog::for_test(&base, dir.path(), 100)));
        let car = json!({"make": "VW", "model": "Golf VII", "vin": "WVWZZZAUZGW123456"});
        let ask = || {
            agents.part_answer(
                &car,
                None,
                "oil filter",
                "Find candidate part numbers.",
                &[],
            )
        };
        let a = ask().await.unwrap();
        assert_eq!(a.catalog_candidates.len(), 1, "{:?}", a.catalog_candidates);
        let c = &a.catalog_candidates[0];
        assert_eq!(
            (c.oem.as_str(), c.product.as_str(), c.vehicle_id.as_str()),
            ("03N 115 562 B", "Oil Filter", "56147")
        );
        assert!(
            c.vehicle.contains("110 kW / 150 PS") && c.vehicle.contains("CRBC"),
            "{}",
            c.vehicle
        );
        assert_eq!(
            a.catalog_rejected, 2,
            "another variant's number and an invented one"
        );
        let trail = a.catalog.unwrap();
        assert_eq!(
            (trail.new_requests, trail.left_this_month),
            (4, 50),
            "{:?}",
            trail.lookups
        );
        assert_eq!(hits.load(Ordering::SeqCst), 4);

        let again = ask().await.unwrap();
        assert_eq!(again.catalog_candidates.len(), 1);
        assert_eq!(
            hits.load(Ordering::SeqCst),
            4,
            "the same question again is served from the cache"
        );
        assert!(
            again
                .catalog
                .unwrap()
                .lookups
                .iter()
                .all(|l| l.ends_with("(cached)"))
        );
    }

    #[tokio::test]
    async fn the_monthly_reserve_and_the_vin_stop_requests() {
        let hits = Arc::new(AtomicUsize::new(0));
        let base = catalog(hits.clone(), false).await;
        let dir = tempfile::tempdir().unwrap();
        // Two a month with one in reserve: the manufacturer list is the only request allowed.
        let s = Session::new(
            Catalog::for_test(&base, dir.path(), 2),
            Some("WVWZZZAUZGW123456".into()),
        );
        let out = s.models("VW", "Golf").await;
        assert!(out.contains("budget is used up"), "{out}");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(s.catalog.left(), 1);
        let out = s.models("VW", "WVWZZZAUZGW123456").await;
        assert!(out.contains("VIN never leaves"), "{out}");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
}
