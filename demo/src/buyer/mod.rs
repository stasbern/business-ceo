//! Buyer entry point: one posting in, one plain-language brief out. The chat model reads
//! the posting and picks the research guide; prices, checks and rules come from the knowledge base.
mod blank;
mod garage;
mod posting;
mod service;
#[cfg(test)]
pub(crate) mod tests;
mod toolkit;

use super::{Failure, failure};
use crate::{
    ai::{Agents, Fact, Finding, GuideOption},
    kb::{self, Band, GuideRow, Kb},
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode, header},
    middleware,
    response::Html,
    routing::{get, post},
};
use car_buying_agent_at::{
    Comparables, ListingSignals, MIN_COMPARABLES, MaybeReason, Mode, NoReason, PricePosition,
    VisitVerdict, screen_comparables,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock, Mutex},
};

const SAMPLE: &str = "VW Golf VII 2.0 TDI, Schaltgetriebe. Erstzulassung 2016, 165.000 km. Preis: 9.500 EUR. Standort Graz, Privatverkauf.";
const SAMPLE_GUIDE: &str = "vw-golf-mk7";
const MAX_TEXT: usize = 24_000;
const NO_MODEL: &str = "Reading a posting needs the chat model. Set LLM_BASE_URL and BASE_MODEL in the repository-root .env and restart. The illustrative example works without it.";
/// Recent reviews kept in memory so Save stores exactly what the buyer saw, without another model call.
const RECENT: usize = 16;

struct Buyer {
    kb: Arc<Kb>,
    agents: Option<Arc<Agents>>,
    postings: posting::Importer,
    blank: blank::Blank,
    recent: Mutex<VecDeque<(String, Value)>>,
    manuals: crate::manual::Site,
    vision: Option<toolkit::Vision>,
}
impl Buyer {
    fn remember(&self, id: String, review: Value) {
        let mut recent = self.recent.lock().unwrap();
        if recent.len() >= RECENT {
            recent.pop_front();
        }
        recent.push_back((id, review));
    }
    fn recalled(&self, id: &str) -> Option<Value> {
        let recent = self.recent.lock().unwrap();
        recent.iter().find(|(k, _)| k == id).map(|(_, r)| r.clone())
    }
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Sample,
    Listing { text: String },
    Link { url: String },
    PastedPosting { url: String, text: String },
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Topic {
    Viewing,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tip {
    topic: Topic,
    guide: Option<String>,
    car: Option<String>,
}

pub fn routes(kb: Arc<Kb>, agents: Option<Arc<Agents>>) -> Router {
    routes_with(kb, agents, crate::manual::Site::configured())
}
pub fn routes_with(
    kb: Arc<Kb>,
    agents: Option<Arc<Agents>>,
    manuals: crate::manual::Site,
) -> Router {
    let postings = posting::Importer::configured();
    eprintln!("{}", postings.describe());
    let vision = toolkit::Vision::configured().unwrap_or_else(|e| {
        eprintln!("Toolkit photos: off ({e:#})");
        None
    });
    eprintln!(
        "{}",
        vision.as_ref().map_or_else(
            || "Toolkit photos: off (set VISION_MODEL, e.g. deepseek-flash, to recognise tools in a photo).".to_owned(),
            toolkit::Vision::describe
        )
    );
    let b = Arc::new(Buyer {
        kb,
        agents,
        postings,
        blank: blank::Blank::default(),
        recent: Mutex::default(),
        manuals,
        vision,
    });
    Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../../web/buyer.html")) }),
        )
        .route(
            "/buyer.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../../web/buyer.js"),
                )
            }),
        )
        .route(
            "/buyer.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css")],
                    include_str!("../../web/buyer.css"),
                )
            }),
        )
        .route("/api/buyer/review", post(review))
        .route(
            "/api/buyer/contract-blank",
            post(
                |State(b): State<Arc<Buyer>>, Json(_): Json<crate::Empty>| async move {
                    Ok::<_, Failure>((
                        [(header::CONTENT_TYPE, "application/pdf")],
                        b.blank.get().await?,
                    ))
                },
            ),
        )
        .route(
            "/draft.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../../web/draft.js"),
                )
            }),
        )
        .route(
            "/vendor/pdf-lib.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../../web/vendor/pdf-lib/pdf-lib.min.js"),
                )
            }),
        )
        .route("/api/buyer/tip", post(tip))
        .route("/api/buyer/cars", get(garage::list).post(garage::save))
        .route(
            "/api/buyer/cars/{id}",
            get(garage::open).delete(garage::remove),
        )
        .route("/api/buyer/cars/{id}/parts", post(garage::fit))
        .route("/api/buyer/cars/{id}/parts/ask", post(garage::ask))
        .route("/api/buyer/cars/{id}/repair", post(garage::repair))
        .route("/api/buyer/cars/{id}/repair/check", post(garage::check))
        .route("/api/buyer/cars/{id}/service", post(service::answer))
        .route("/api/buyer/cars/{id}/vin", post(garage::set_vin))
        .route("/research/{doc}/{section}", get(passage))
        .route("/api/buyer/toolkit", get(toolkit::get).put(toolkit::put))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .route(
            "/api/buyer/toolkit/photo",
            post(toolkit::photo).layer(DefaultBodyLimit::max(toolkit::MAX_PHOTO)),
        )
        .route(
            "/api/buyer/posting-copy",
            post(posting_copy).layer(DefaultBodyLimit::max(posting::MAX_BYTES)),
        )
        .layer(middleware::from_fn(super::local_only))
        .with_state(b)
}
// The illustrative listing's facts are fixed, so the example works without a model.
fn sample_facts() -> Vec<Fact> {
    [
        ("make", "VW", "VW"),
        ("model", "Golf VII", "Golf VII"),
        ("engine", "2.0 TDI", "2.0 TDI"),
        ("gearbox", "manual", "Schaltgetriebe"),
        ("first_registration", "2016", "Erstzulassung 2016"),
        ("km", "165000", "165.000 km"),
        ("price", "9500", "Preis: 9.500 EUR"),
        ("location", "Graz", "Graz"),
        ("seller_type", "private", "Privatverkauf"),
    ]
    .into_iter()
    .map(|(field, value, quote)| Fact {
        field,
        value: Some(value.into()),
        quote: Some(quote.into()),
        label: "sourced",
    })
    .collect()
}
/// Sourced facts as the model's view of the car: single fields as values, lists as arrays.
fn car_json<'a>(facts: impl IntoIterator<Item = (&'a str, &'a str)>) -> Value {
    let mut car = Map::new();
    for (field, v) in facts {
        match car.get_mut(field) {
            Some(Value::Array(items)) => items.push(json!(v)),
            Some(single) => *single = json!([single.take(), v]),
            None => {
                car.insert(field.into(), json!(v));
            }
        }
    }
    Value::Object(car)
}
fn sourced(facts: &[Fact]) -> impl Iterator<Item = (&str, &str)> {
    facts
        .iter()
        .filter(|f| f.label == "sourced")
        .filter_map(|f| Some((f.field, f.value.as_deref()?)))
}
fn same_make(a: &str, b: &str) -> bool {
    let norm = |s: &str| match s.trim().to_lowercase().as_str() {
        "vw" => "volkswagen".to_owned(),
        other => other.to_owned(),
    };
    norm(a) == norm(b)
}

#[derive(Serialize)]
struct Check {
    title: String,
    action: String,
    bad_result: Option<String>,
    question: &'static str,
    source: String,
}
/// A known fault or walk-away row the model judged relevant to this car.
#[derive(Serialize)]
struct Applies {
    kind: &'static str,
    title: String,
    detail: String,
    label: Option<String>,
    source: String,
    /// Verbatim posting text saying the issue was already dealt with.
    addressed: Option<String>,
}
/// Price group as the buyer page shows it (EUR, p25–p75 and median).
#[derive(Serialize)]
struct Cell {
    basis: &'static str,
    n: i64,
    low: Option<i64>,
    high: Option<i64>,
    median: Option<i64>,
    year_group: String,
    km_group: String,
    source: String,
    date: String,
    stale: bool,
}
impl Cell {
    fn new(guide: &GuideRow, band: Band) -> Self {
        let date = guide.market_observed.clone().unwrap_or_default();
        Self {
            basis: if band.basis == "year_and_mileage" {
                "year_and_mileage"
            } else {
                "registration_year"
            },
            n: band.n,
            low: band.low_eur,
            high: band.high_eur,
            median: band.median_eur,
            year_group: band.group_label,
            km_group: band.mileage_band,
            source: kb::source(&guide.id, "market-in-austria", band.line),
            stale: date
                .parse::<chrono::NaiveDate>()
                .is_ok_and(crate::possibly_stale),
            date,
        }
    }
}
fn model_failure(step: &str, e: &anyhow::Error) -> Failure {
    eprintln!("Buyer review: the chat model failed while {step}.");
    crate::agent_failure(
        e,
        "The chat model could not read this posting. Check the endpoint, model ID and key. Nothing was guessed.",
    )
}
fn storage_failure(_: anyhow::Error) -> Failure {
    failure(
        StatusCode::INTERNAL_SERVER_ERROR,
        "The knowledge base could not be read. Check the startup log.",
    )
}

#[derive(Serialize)]
#[serde(untagged)]
enum Posting {
    Imported(posting::Imported),
    Pasted { url: String, method: &'static str },
}
/// Everything the buyer page (buyer.js, draft.js) reads from one review.
#[derive(Serialize)]
struct Review {
    sample: bool,
    posting: Option<Posting>,
    listing: String,
    reader: &'static str,
    facts: Vec<Fact>,
    title: String,
    /// Short car description for research questions, e.g. "VW Golf VII 2.0 TDI manual 2016".
    car: String,
    guide: Option<String>,
    match_reason: Option<String>,
    year: Option<i64>,
    km: Option<i64>,
    ask_cents: Option<i64>,
    market: Option<Cell>,
    difference_cents: Option<i64>,
    price_note: &'static str,
    next: &'static str,
    checks: Vec<Check>,
    applies: Vec<Applies>,
    applies_note: Option<&'static str>,
    seller_message: String,
    focus: Option<&'static str>,
    ai: bool,
    /// Parts-table rows for the matched guide's vehicle.
    parts: usize,
    /// The model's workshop manual (all topics), from the parts table.
    manual: Option<String>,
    /// The posting's VIN with its decode, if the posting shows one.
    vin: Option<Value>,
    /// Handle for saving this review.
    id: String,
}

async fn review(
    State(b): State<Arc<Buyer>>,
    Json(input): Json<Input>,
) -> Result<Json<Review>, Failure> {
    let (sample, text, provenance) = match input {
        Input::Sample => (true, SAMPLE.into(), None),
        Input::Listing { text } => (false, text, None),
        Input::Link { url } => {
            let link = posting::Link::parse(&url)?;
            let import = b.postings.fetch(&link).await.inspect_err(|e| {
                eprintln!(
                    "Buyer review: posting {} not imported ({}): {}",
                    link.id, e.0, e.1.0["error"]
                );
            })?;
            (false, import.text.clone(), Some(Posting::Imported(import)))
        }
        Input::PastedPosting { url, text } => {
            let link = posting::Link::parse(&url)?;
            let pasted = Posting::Pasted {
                url: link.url.to_string(),
                method: "buyer-pasted text · link not verified",
            };
            (false, text, Some(pasted))
        }
    };
    build_review(&b, sample, text, provenance).await
}

async fn posting_copy(
    State(b): State<Arc<Buyer>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Review>, Failure> {
    let link = posting::Link::parse(
        headers
            .get("x-posting-url")
            .and_then(|h| h.to_str().ok())
            .unwrap_or(""),
    )?;
    let import = posting::Imported::new(
        &link,
        posting::parse(&body, &link.id)?,
        "buyer-supplied HTML · not fetched",
    );
    build_review(
        &b,
        false,
        import.text.clone(),
        Some(Posting::Imported(import)),
    )
    .await
}

fn years_label(g: &GuideRow) -> String {
    let last = g.last_year.map_or("present".into(), |y| y.to_string());
    format!("{}–{last}", g.first_year.unwrap_or_default())
}

/// The model picks a guide among those of the posting's make; code checks the year range.
async fn match_guide(
    b: &Buyer,
    agents: &Agents,
    facts: &[Fact],
    car: &Value,
    guides: &[GuideRow],
) -> Result<(Option<GuideRow>, Option<String>), Failure> {
    let make = Fact::get(facts, "make");
    let candidates: Vec<&GuideRow> = guides
        .iter()
        .filter(|g| g.kind == "generation")
        .filter(|g| make.is_none_or(|m| g.make.as_deref().is_some_and(|gm| same_make(gm, m))))
        .collect();
    let mut options = vec![];
    for g in &candidates {
        let notes =
            b.kb.facts(&g.id)
                .await
                .map_err(storage_failure)?
                .into_iter()
                .map(|f| format!("{}: {}", f.fact, f.value))
                .collect();
        options.push(GuideOption {
            id: g.id.clone(),
            vehicle: g.vehicle(),
            years: years_label(g),
            notes,
        });
    }
    let (id, reason) = agents
        .identify(car, &options)
        .await
        .map_err(|e| model_failure("matching the research guide", &e))?;
    let chosen = id.and_then(|id| candidates.iter().find(|g| g.id == id).map(|g| (*g).clone()));
    Ok(match (chosen, Fact::registration_year(facts)) {
        (Some(g), Some(y)) if !g.covers(y) => {
            let why = format!("{} covers {}, not {y}.", g.vehicle(), years_label(&g));
            (None, Some(why))
        }
        (g, _) => (g, Some(reason)),
    })
}

async fn applicable(
    b: &Buyer,
    agents: &Agents,
    guide: &GuideRow,
    car: &Value,
    text: &str,
) -> anyhow::Result<Vec<Applies>> {
    let faults = b.kb.faults(&guide.id).await?;
    let verdicts = b.kb.verdicts(&guide.id).await?;
    let mut findings = vec![];
    for f in &faults {
        findings.push(Finding {
            id: format!("fault-{}", f.line),
            text: format!(
                "{}: {}. Applies to: {}. Symptoms: {}",
                f.system, f.fault, f.applies_to, f.symptoms
            ),
        });
    }
    for v in &verdicts {
        findings.push(Finding {
            id: format!("verdict-{}", v.line),
            text: format!(
                "Finding: {}. Verdict: {}. Cost: {}",
                v.finding, v.verdict, v.cost
            ),
        });
    }
    let r = agents.relevant(car, text, &findings).await?;
    let addressed = |id: &str| {
        r.addressed
            .iter()
            .find(|(a, _)| a == id)
            .map(|(_, q)| q.clone())
    };
    let mut out = vec![];
    for f in &faults {
        let id = format!("fault-{}", f.line);
        if r.apply.contains(&id) {
            out.push(Applies {
                kind: "fault",
                title: format!("{}: {}", f.system, f.fault),
                detail: format!("{} Symptoms: {}", f.applies_to, f.symptoms),
                label: f.label.clone(),
                source: kb::source(&guide.id, "known-faults", f.line),
                addressed: addressed(&id),
            });
        }
    }
    for v in &verdicts {
        let id = format!("verdict-{}", v.line);
        if r.apply.contains(&id) {
            out.push(Applies {
                kind: "verdict",
                title: v.finding.clone(),
                detail: format!("{} · {}", v.verdict, v.cost),
                label: v.label.clone(),
                source: kb::source(&guide.id, "walk-away-deduct-or-ignore", v.line),
                addressed: addressed(&id),
            });
        }
    }
    Ok(out)
}

async fn build_review(
    b: &Buyer,
    sample: bool,
    text: String,
    provenance: Option<Posting>,
) -> Result<Json<Review>, Failure> {
    if text.trim().is_empty() || text.chars().count() > MAX_TEXT {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            "Paste 1–24,000 characters of listing text, or try the example.",
        ));
    }
    if text.split_whitespace().count() == 1
        && (text.trim().starts_with("http://") || text.trim().starts_with("https://"))
    {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            "Use the willhaben link input, or paste the vehicle details rather than just a URL.",
        ));
    }
    let agents = if sample {
        None
    } else {
        Some(
            b.agents
                .as_deref()
                .ok_or_else(|| failure(StatusCode::SERVICE_UNAVAILABLE, NO_MODEL))?,
        )
    };
    let (facts, reader) = match agents {
        None => (
            sample_facts(),
            "Illustrative listing · facts prepared in advance",
        ),
        Some(a) => {
            let size = text.chars().count();
            eprintln!("Buyer review: the chat model is reading the posting ({size} characters)...");
            let started = std::time::Instant::now();
            let facts = a.read_posting(&text).await.map_err(|e| {
                model_failure(&format!("reading the posting ({size} characters)"), &e)
            })?;
            let sourced = facts.iter().filter(|f| f.label == "sourced").count();
            eprintln!(
                "Buyer review: {sourced} quoted facts in {:.0?}.",
                started.elapsed()
            );
            (
                facts,
                "Read by the chat model; each value is checked against a quote from the posting",
            )
        }
    };
    let car = car_json(sourced(&facts));
    let year = Fact::registration_year(&facts);
    let km = Fact::number(&facts, "km");
    let ask = Fact::number(&facts, "price").map(|eur| eur * 100);
    let guides = b.kb.guides().await.map_err(storage_failure)?;
    let (guide, match_reason) = match agents {
        None => (guides.iter().find(|g| g.id == SAMPLE_GUIDE).cloned(), None),
        Some(a) => match_guide(b, a, &facts, &car, &guides).await?,
    };
    let needs_km = match &guide {
        Some(g) => b.kb.needs_mileage(&g.id).await.map_err(storage_failure)?,
        None => false,
    };
    let market = match (&guide, year) {
        (Some(g), Some(y)) => {
            b.kb.price_band(&g.id, y, km)
                .await
                .map_err(storage_failure)?
                .map(|band| Cell::new(g, band))
        }
        _ => None,
    };
    let diff = market
        .as_ref()
        .and_then(|c| c.median)
        .zip(ask)
        .map(|(m, a)| a - 100 * m);
    // The guide publishes the middle half of asking prices; the library's S1 rules judge against it.
    let screen = screen_comparables(
        Mode::Daily,
        ListingSignals {
            asking_cents: ask.and_then(|a| u64::try_from(a).ok()),
            other_key_facts_missing: year.is_none() || (needs_km && km.is_none()),
            // The review does not decide walk-away faults or premium explanations from free text.
            visible_walk_away: false,
            premium_explained_in_listing: false,
        },
        Comparables {
            sample_size: market.as_ref().map_or(0, |c| c.n as usize),
            range_cents: market.as_ref().and_then(|c| {
                Some((
                    u64::try_from(c.low?).ok()? * 100,
                    u64::try_from(c.high?).ok()? * 100,
                ))
            }),
        },
        || (),
    );
    let price_note = if guide.is_none() {
        "No applicable guide for this make, generation and registration. The year alone does not establish a generation."
    } else if year.is_none() || (needs_km && km.is_none()) {
        "The guide needs a clear first-registration year and mileage to choose a comparison group."
    } else if market
        .as_ref()
        .is_some_and(|c| (c.n as usize) < MIN_COMPARABLES)
    {
        "The guide recorded fewer than five cars in this group. That is too few to judge the price."
    } else if market.is_none() {
        "The research contains no usable price group for this registration year and mileage."
    } else if ask.is_none() {
        "There is no unambiguous EUR asking price to compare with the guide."
    } else {
        "These are asking prices from a dated guide, not sale prices or a recommended offer."
    };
    let checks = match &guide {
        Some(g) => b
            .kb
            .checks(&g.id)
            .await
            .map_err(storage_failure)?
            .into_iter()
            .map(|c| Check {
                title: c.title,
                action: c.steps.join(" "),
                bad_result: c.bad_result,
                question: "Könnten Sie mir bitte die vorhandenen Servicebelege und den letzten §57a-Prüfbericht zeigen?",
                source: kb::source(&g.id, "top-3-checks-at-a-viewing", c.line),
            })
            .collect(),
        None => vec![],
    };
    let (applies, applies_note) = match (agents, &guide) {
        (Some(a), Some(g)) => match applicable(b, a, g, &car, &text).await {
            Ok(found) => (found, None),
            Err(e) => {
                eprintln!("Buyer review: known-fault relevance failed: {e:#}");
                (
                    vec![],
                    Some(
                        "The chat model could not judge which known faults apply. The guide's checks are still shown.",
                    ),
                )
            }
        },
        (None, Some(_)) => (
            vec![],
            Some(
                "The chat model judges which known faults apply to a submitted car; the illustrative example shows the guide's checks.",
            ),
        ),
        _ => (vec![], None),
    };
    let above = screen.price_position == PricePosition::AboveRange;
    let next = match (&guide, screen.visit) {
        (None, _) if !guides.iter().any(|g| g.kind == "generation") => {
            "The buying guide isn’t available on this workbench yet."
        }
        (None, _) => "This car is outside the guide’s coverage.",
        (_, VisitVerdict::No(NoReason::VisibleWalkAway)) => {
            "The listing shows a walk-away fault. Do not arrange a visit."
        }
        (_, VisitVerdict::No(NoReason::UnexplainedPremium)) => {
            "Ask what justifies the higher asking price before arranging a visit."
        }
        (_, VisitVerdict::Maybe(MaybeReason::MissingKeyFacts)) => {
            "Ask for the missing evidence before making an offer."
        }
        (_, VisitVerdict::Maybe(MaybeReason::TooFewComparables)) if market.is_some() => {
            "Too few ads to judge this price. Get another comparison before offering."
        }
        (_, VisitVerdict::Maybe(MaybeReason::TooFewComparables)) => {
            "The guide has no comparison group for this car. Get another comparison before offering."
        }
        (_, VisitVerdict::Yes) if screen.price_position == PricePosition::BelowRange => {
            "The ask is low for this group. Check the condition before travelling."
        }
        (_, VisitVerdict::Yes) => {
            "The price fits the guide’s range. Ask for the records before travelling."
        }
    };
    let missing = |field| Fact::get(&facts, field).is_none();
    let mut questions = vec![];
    for (gap, question) in [
        (year.is_none(), "Wann war die Erstzulassung?"),
        (km.is_none(), "Wie hoch ist der aktuelle Kilometerstand?"),
        (ask.is_none(), "Wie hoch ist der Angebotspreis in Euro?"),
        (
            guide.is_none(),
            "Um welche Modellgeneration handelt es sich genau?",
        ),
        (
            above,
            "Welche Ausstattung oder belegten Arbeiten erklären den höheren Preis?",
        ),
        (
            missing("service_history"),
            "Gibt es ein Serviceheft oder Rechnungen zu den letzten Services?",
        ),
        (
            missing("pickerl_until"),
            "Bis wann ist das §57a-Pickerl gültig, und darf ich das letzte Gutachten sehen?",
        ),
        (missing("accident_free"), "Ist das Fahrzeug unfallfrei?"),
    ] {
        if gap {
            questions.push(question);
        }
    }
    if questions.is_empty() {
        questions.push("Könnten Sie mir bitte die vorhandenen Servicebelege zeigen?");
    }
    questions.truncate(3);
    let said = |field| Fact::get(&facts, field);
    let title = match &guide {
        Some(g) => g.vehicle(),
        None => [said("make"), said("model")]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" "),
    };
    let car_summary = [
        said("make"),
        said("model"),
        said("engine"),
        said("gearbox"),
        said("first_registration"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");
    let rows = match &guide {
        Some(g) => b.kb.parts(&g.id).await.map_err(storage_failure)?,
        None => vec![],
    };
    let vin = said("vin").map(|v| crate::vin::view(v, "posting", year));
    let review = Review {
        sample,
        posting: provenance,
        listing: text,
        reader,
        title: if title.is_empty() {
            "Your listing".into()
        } else {
            title
        },
        car: car_summary,
        facts,
        focus: guide.is_some().then_some("viewing"),
        guide: guide.map(|g| g.id),
        match_reason,
        year,
        km,
        ask_cents: ask,
        market,
        difference_cents: diff,
        price_note,
        next,
        checks,
        applies,
        applies_note,
        seller_message: format!("Guten Tag! {} Vielen Dank!", questions.join(" ")),
        ai: b.agents.is_some(),
        parts: rows.len(),
        manual: garage::manual_link(&rows),
        vin,
        id: format!(
            "{:x}-{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            sequence()
        ),
    };
    b.remember(
        review.id.clone(),
        serde_json::to_value(&review).map_err(|_| storage_failure(anyhow::anyhow!("review")))?,
    );
    Ok(Json(review))
}
fn sequence() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

async fn tip(State(b): State<Arc<Buyer>>, Json(t): Json<Tip>) -> Result<Json<Value>, Failure> {
    let guides = b.kb.guides().await.map_err(storage_failure)?;
    let Topic::Viewing = t.topic;
    let car: String = t.car.unwrap_or_default().chars().take(120).collect();
    let guide = t
        .guide
        .filter(|id| guides.iter().any(|g| &g.id == id && g.kind == "generation"));
    let question = format!("Known faults to check at a viewing of this car: {car}");
    let Some(guide) = guide else {
        return Ok(Json(json!({
            "quote": null,
            "reason": "No matching passage is available in the research."
        })));
    };
    let hits = b.kb.search(&question, Some(&guide), 12).await.map_err(|e| {
        eprintln!("Buyer tip: research search failed: {e:#}");
        failure(
            StatusCode::BAD_GATEWAY,
            "The research search did not return usable evidence. The price comparison and viewing plan are still available.",
        )
    })?;
    if let Some(agents) = &b.agents {
        let refs: Vec<_> = hits.iter().take(6).collect();
        let answer = agents.answer(&question, "en", &refs).await.map_err(|e| {
            eprintln!("Buyer tip: the chat model failed: {e:#}");
            failure(
                StatusCode::BAD_GATEWAY,
                "The model did not return a usable research answer. Your report is still available.",
            )
        })?;
        Ok(Json(json!({
            "quote": answer.quote,
            "source": answer.source,
            "reason": answer.reason,
            "method": "Model-selected research quote"
        })))
    } else {
        // Without a model, a matching known fault is the most useful excerpt for a viewing.
        let p = hits
            .iter()
            .find(|p| p.source().contains("/known-faults#"))
            .or(hits.first());
        Ok(Json(json!({
            "quote": p.map(|p| p.en.as_str()),
            "source": p.map(|p| p.source()),
            "reason": "No matching excerpt.",
            "method": "Research excerpt · no AI connected"
        })))
    }
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn linked_text(s: &str) -> String {
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[([^\[\]]{1,160})\]\((https://[^\s)]+)\)").unwrap());
    let mut html = String::new();
    let mut end = 0;
    for m in LINK.captures_iter(s) {
        let whole = m.get(0).unwrap();
        html.push_str(&esc(&s[end..whole.start()]));
        if url::Url::parse(&m[2])
            .is_ok_and(|u| u.host().is_some() && u.username().is_empty() && u.password().is_none())
        {
            html.push_str(&format!(
                "<a target='_blank' rel='noopener noreferrer' href=\"{}\">{}</a>",
                esc(&m[2]),
                esc(&m[1])
            ));
        } else {
            html.push_str(&esc(whole.as_str()));
        }
        end = whole.end();
    }
    html.push_str(&esc(&s[end..]));
    html
}
fn source_lines(lines: &[(usize, String)]) -> String {
    let mut html = String::new();
    let mut table = false;
    for (n, line) in lines {
        if line.trim().starts_with('|') {
            let cols: Vec<_> = line
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            if cols
                .iter()
                .all(|c| c.chars().all(|x| matches!(x, '-' | ':' | ' ')))
            {
                continue;
            }
            let tag = if table {
                "td"
            } else {
                html.push_str("<div class='table-scroll'><table>");
                table = true;
                "th"
            };
            html.push_str(&format!("<tr id='L{n}'>"));
            for cell in cols {
                html.push_str(&format!("<{tag}>{}</{tag}>", linked_text(cell)))
            }
            html.push_str("</tr>");
        } else {
            if table {
                html.push_str("</table></div>");
                table = false;
            }
            if !line.trim().is_empty() {
                html.push_str(&format!(
                    "<p id='L{n}'><small>{n}</small> {}</p>",
                    linked_text(line)
                ));
            }
        }
    }
    if table {
        html.push_str("</table></div>")
    }
    html
}
async fn passage(
    State(b): State<Arc<Buyer>>,
    Path((doc, key)): Path<(String, String)>,
) -> Result<Html<String>, StatusCode> {
    let internal = |_| StatusCode::INTERNAL_SERVER_ERROR;
    let d =
        b.kb.guide(&doc)
            .await
            .map_err(internal)?
            .ok_or(StatusCode::NOT_FOUND)?;
    let s =
        b.kb.section(&doc, &key)
            .await
            .map_err(internal)?
            .ok_or(StatusCode::NOT_FOUND)?;
    let numbered: Vec<(usize, String)> = s
        .lines
        .into_iter()
        .enumerate()
        .map(|(i, l)| (s.start as usize + i, l))
        .collect();
    let lines = source_lines(&numbered);
    Ok(Html(format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'><title>{}</title><link rel=stylesheet href=/buyer.css><main class=source><a href='/'>Buyer review</a><h1>{}</h1><h2>{}</h2><p>Owner-supplied research · {}</p>{lines}</main>",
        esc(&s.heading),
        esc(&d.title),
        esc(&s.heading),
        esc(&d.file)
    )))
}
