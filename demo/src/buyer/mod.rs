//! Buyer entry point: one listing in, one plain-language brief out. No database or live marketplace needed.
mod blank;
mod models;
mod posting;
mod research;
#[cfg(test)]
pub(crate) mod tests;

use super::{Failure, failure};
use crate::{ai::Agents, rag::Guide};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode, header},
    middleware,
    response::Html,
    routing::{get, post},
};
use regex::Regex;
use research::{Research, source};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::Path as FsPath,
    sync::{Arc, LazyLock},
};

const SAMPLE: &str = "VW Golf VII 2.0 TDI, Schaltgetriebe. Erstzulassung 2016, 165.000 km. Preis: 9.500 EUR. Standort Graz, Privatverkauf.";
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Ord, PartialOrd, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Focus {
    Cooling,
    Gearbox,
    Body,
    Parts,
    Viewing,
}
impl Focus {
    fn query(self) -> &'static str {
        match self {
            Self::Viewing => "Which checks should I make at the viewing of this generation?",
            Self::Cooling => {
                "What should I check with the engine cold for coolant loss on the Golf VII 2.0 TDI?"
            }
            Self::Gearbox => {
                "What should I check for judder or missing gears on the DQ200 gearbox?"
            }
            Self::Body => "What should I check for damp carpet and water ingress in the cabin?",
            Self::Parts => {
                "What vehicle information do I need to confirm an exact part number and its revision?"
            }
        }
    }
}
struct Buyer {
    research: Research,
    agents: Option<Arc<Agents>>,
    postings: posting::Importer,
    blank: blank::Blank,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Sample,
    Listing { text: String },
    Link { url: String },
    PastedPosting { url: String, text: String },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tip {
    focus: Focus,
    guide: Option<String>,
}

pub fn routes(dir: &FsPath, base: &Guide, agents: Option<Arc<Agents>>) -> Router {
    let b = Arc::new(Buyer {
        research: Research::load(dir, base),
        agents,
        postings: posting::Importer::configured(),
        blank: blank::Blank::default(),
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
        .route("/research/{doc}/{section}", get(passage))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .route(
            "/api/buyer/posting-copy",
            post(posting_copy).layer(DefaultBodyLimit::max(posting::MAX_BYTES)),
        )
        .layer(middleware::from_fn(super::local_only))
        .with_state(b)
}
// For clear ad text only. If units, identity or multiple values are ambiguous, abstain.
fn unique<T: Ord>(v: impl Iterator<Item = T>) -> Option<T> {
    let mut s: BTreeSet<_> = v.collect();
    if s.len() == 1 { s.pop_first() } else { None }
}
fn grouped(s: &str) -> Option<u32> {
    let s = s.trim();
    let parts: Vec<_> = s.split(['.', ',', ' ']).collect();
    if parts.len() > 1 && (parts[0].len() > 3 || parts.iter().skip(1).any(|p| p.len() != 3)) {
        return None;
    }
    parts.concat().parse::<u32>().ok()
}
fn cents(s: &str) -> Option<u32> {
    let s = s.trim();
    let (whole, frac) = s
        .rsplit_once([',', '.'])
        .filter(|(_, r)| r.len() == 2)
        .map_or((s, 0), |(l, r)| (l, r.parse().unwrap_or(0)));
    grouped(whole)?.checked_mul(100)?.checked_add(frac)
}
struct Identity {
    mk7: bool,
    year: Option<u32>,
    km: Option<u32>,
    ask: Option<u32>,
    focus: Focus,
}
fn identify(s: &str) -> Identity {
    static MK7: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(?:vw|volkswagen)[\s-]+golf[\s-]+(?:mk\s*7(?:\.5)?|vii(?:\.5)?|7(?:\.5)?)\b",
        )
        .unwrap()
    });
    static EXCLUDED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(?:cabrio(?:let)?|sportsvan|golf[\s-]+(?:plus|vi|viii|mk\s*[68]|[68]))\b",
        )
        .unwrap()
    });
    static REG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:erstzulassung|ez|first registered|first registration)\s*[:.]?\s*(?:(?:\d{1,2}[./-]){1,2})?((?:19|20)\d{2})\b").unwrap()
    });
    static KM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?:^|[^\pL\d.,])([0-9]{1,3}(?:[., ][0-9]{3})+|[0-9]+)\s*(?:km|kilometer)\b",
        )
        .unwrap()
    });
    static PRICE: LazyLock<Regex> = LazyLock::new(|| {
        let amount = r"((?:[0-9]{1,3}(?:[., ][0-9]{3})+|[0-9]+)(?:[.,][0-9]{2})?)";
        Regex::new(&format!(
            r"(?i)(?:(?:€|\bEUR\b)\s*{amount}\b|(?:^|[^\pL\d.,]){amount}\s*(?:€|EUR\b))"
        ))
        .unwrap()
    });
    static INSTALLMENT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:leasing|finanzierung|anzahlung|monatsrate|monatlich|monthly|deposit|per month|pro monat)\b|/\s*(?:monat|month)\b").unwrap()
    });
    static TDI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b2[.,]0\s*TDI\b").unwrap());
    static DQ: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bDQ[ -]?200\b").unwrap());
    static MANUAL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(?:manual|schaltgetriebe|handschalter)\b").unwrap());
    static OTHER_ENGINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(?:tsi|gti|gte|1[.,]6\s*tdi)\b").unwrap());
    let mk7 = MK7.is_match(s) && !EXCLUDED.is_match(s);
    let year = unique(REG.captures_iter(s).filter_map(|m| m[1].parse().ok()));
    let km = unique(KM.captures_iter(s).filter_map(|m| grouped(&m[1])));
    let ask = (!INSTALLMENT.is_match(s))
        .then(|| {
            unique(
                PRICE
                    .captures_iter(s)
                    .filter_map(|m| cents(m.get(1).or_else(|| m.get(2))?.as_str())),
            )
        })
        .flatten();
    let focus = if TDI.is_match(s) && !DQ.is_match(s) && !OTHER_ENGINE.is_match(s) {
        Focus::Cooling
    } else if DQ.is_match(s) && !TDI.is_match(s) && !MANUAL.is_match(s) {
        Focus::Gearbox
    } else {
        Focus::Body
    };
    Identity {
        mk7,
        year,
        km,
        ask,
        focus,
    }
}

#[derive(Serialize)]
struct Check {
    title: String,
    action: String,
    question: &'static str,
    source: String,
}
fn checks(r: &Research, focus: Focus) -> Vec<Check> {
    let mut list = vec![];
    let mut add = |section, needle: &str, title: &str, action: &str, question| {
        if let Some((n, _)) = r.line("golf", section, |s| {
            s.contains(needle) && (section != "known-faults" || research::usable_row(s, 4))
        }) {
            list.push(Check {
                title: title.into(),
                action: action.into(),
                question,
                source: source("golf", section, n),
            })
        }
    };
    match focus {
        Focus::Cooling => add(
            "known-faults",
            "| Cooling | Plastic thermostat module",
            "Coolant history",
            "Ask for the thermostat repair invoice and check the coolant level with the engine cold. A mechanic can confirm a leak.",
            "Gibt es einen Beleg über Arbeiten am Thermostat oder über Kühlmittelverlust?",
        ),
        Focus::Gearbox => add(
            "known-faults",
            "| Gearbox | 7-speed dry DSG",
            "Gearbox operation",
            "Ask about missing gears or warning lights and request gearbox service records. Judder alone is not a diagnosis.",
            "Gab es Getriebewarnungen oder fehlende Gänge, und gibt es dazu Werkstattbelege?",
        ),
        _ => (),
    };
    add(
        "known-faults",
        "| Body | Water gets in",
        "Dry interior",
        "Look under the floor mats for damp carpet. Ask about any previous water damage.",
        "Ist der Innenraum trocken, und gab es früher Wassereintritt?",
    );
    add(
        "top-3-checks-at-a-viewing",
        "Read the last §57a inspection report",
        "Last inspection report",
        "Ask to see the last inspection report, especially the notes on brakes, springs and dampers.",
        "Könnten Sie mir bitte den letzten §57a-Prüfbericht zeigen?",
    );
    list
}

async fn review(
    State(b): State<Arc<Buyer>>,
    Json(input): Json<Input>,
) -> Result<Json<Value>, Failure> {
    let (sample, text, provenance) = match input {
        Input::Sample => (true, SAMPLE.into(), Value::Null),
        Input::Listing { text } => (false, text, Value::Null),
        Input::Link { url } => {
            let link = posting::Link::parse(&url)?;
            let import = b.postings.fetch(&link).await?;
            (false, import.fields.text(), json!(import))
        }
        Input::PastedPosting { url, text } => {
            let link = posting::Link::parse(&url)?;
            (
                false,
                text,
                json!({"url":link.url.as_str(),"method":"buyer-pasted text · link not verified"}),
            )
        }
    };
    build_review(&b, sample, text, provenance).await
}

async fn posting_copy(
    State(b): State<Arc<Buyer>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, Failure> {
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
    build_review(&b, false, import.fields.text(), json!(import)).await
}

async fn build_review(
    b: &Buyer,
    sample: bool,
    text: String,
    provenance: Value,
) -> Result<Json<Value>, Failure> {
    if text.trim().is_empty() || text.chars().count() > 8000 {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            "Paste 1–8,000 characters of listing text, or try the example.",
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
    let mut i = identify(&text);
    let (extracted, reader) = match (sample, &b.agents) {
        (false, Some(_)) if i.mk7 && i.year.is_some() && i.km.is_some() && i.ask.is_some() => (
            None,
            "Read directly from explicit listing text; no model needed for the price comparison",
        ),
        (false, Some(a)) => match a.extract(&text).await {
            Ok(f) => (Some(f), "AI checked listing quotes"),
            Err(_) => (None, "AI unavailable; using only explicit listing text"),
        },
        (true, _) => (None, "Illustrative listing · automatic text review"),
        _ => (None, "Explicit listing text · no AI connected"),
    };
    // Broaden word order only for verbatim identity quotes. Never override an explicit
    // exclusion or treat a build year as the registration year used by the market table.
    if let Some(facts) = &extracted {
        let q = |key| {
            facts
                .iter()
                .find(|f| f.field == key && f.label == "sourced")
                .and_then(|f| f.quote.as_deref())
        };
        if let (Some(make), Some(model)) = (q("make"), q("model"))
            && matches!(make.to_ascii_lowercase().as_str(), "vw" | "volkswagen")
            && matches!(
                model.to_ascii_lowercase().as_str(),
                "golf vii" | "golf mk7" | "golf 7"
            )
        {
            i.mk7 = identify(&format!("{make} {model}. {text}")).mk7;
        }
    }
    let matched = models::matched(&text);
    let other = matched.filter(|(m, _)| {
        !i.mk7
            && i.year.is_none_or(|y| (m.years.0..=m.years.1).contains(&y))
            && b.research.docs.contains_key(m.id)
    });
    let mk7_covered = i.mk7
        && matched.is_none()
        && i.year.is_none_or(|y| (2012..=2020).contains(&y))
        && b.research.docs.contains_key("golf");
    let covered = mk7_covered || other.is_some();
    let market = if let Some((m, _)) = other {
        i.year.and_then(|y| b.research.market_for(m.id, y, i.km))
    } else if mk7_covered {
        i.year.zip(i.km).and_then(|(y, k)| b.research.market(y, k))
    } else {
        None
    };
    let diff = market
        .as_ref()
        .and_then(|c| c.median)
        .zip(i.ask)
        .map(|(m, a)| i64::from(a) - 100 * i64::from(m));
    let price_note = if !covered {
        "No applicable guide for this make, generation and registration. The year alone does not establish a generation."
    } else if i.year.is_none() || (mk7_covered && i.km.is_none()) {
        "The guide needs a clear first-registration year and mileage to choose a comparison group."
    } else if market.as_ref().is_some_and(|c| c.n < 5) {
        "The guide recorded fewer than five cars in this group. That is too few to judge the price."
    } else if market.is_none() {
        "The research contains no usable price group for this registration year and mileage."
    } else if i.ask.is_none() {
        "There is no unambiguous EUR asking price to compare with the guide."
    } else {
        "These are asking prices from a dated guide, not sale prices or a recommended offer."
    };
    let cards = if let Some((m, _)) = other {
        b.research.model_checks(m.id)
    } else if mk7_covered {
        checks(&b.research, i.focus)
    } else {
        vec![]
    };
    let priced = diff.is_some();
    let above = market
        .as_ref()
        .and_then(|c| c.high)
        .zip(i.ask)
        .is_some_and(|(h, a)| i64::from(a) > i64::from(h) * 100);
    let next = if !covered {
        if !b.research.docs.keys().any(|id| *id != "parts") {
            "The buying guide isn’t available on this workbench yet."
        } else {
            "This car is outside the guide’s coverage."
        }
    } else if market.as_ref().is_some_and(|c| c.n < 5) {
        "Too few ads to judge this price. Get another comparison before offering."
    } else if !priced {
        "Ask for the missing evidence before making an offer."
    } else if above {
        "Ask what justifies the higher asking price before arranging a visit."
    } else if market
        .as_ref()
        .and_then(|c| c.low)
        .zip(i.ask)
        .is_some_and(|(l, a)| i64::from(a) < 100 * i64::from(l))
    {
        "The ask is low for this group. Check the condition before travelling."
    } else {
        "The price fits the guide’s range. Ask for the records before travelling."
    };
    let mut questions = vec![];
    if i.year.is_none() {
        questions.push("Wann war die Erstzulassung?");
    }
    if i.km.is_none() {
        questions.push("Wie hoch ist der aktuelle Kilometerstand?");
    }
    if i.ask.is_none() {
        questions.push("Wie hoch ist der Angebotspreis in Euro?");
    }
    if !covered {
        questions.push("Um welche Modellgeneration handelt es sich genau?");
    }
    if above {
        questions.push("Welche Ausstattung oder belegten Arbeiten erklären den höheren Preis?");
    }
    for c in &cards {
        if !questions.contains(&c.question) {
            questions.push(c.question)
        }
    }
    if questions.is_empty() {
        questions.push("Könnten Sie mir bitte die vorhandenen Servicebelege zeigen?");
    }
    questions.truncate(3);
    let cooling_limit = if mk7_covered && i.focus == Focus::Cooling {
        b.research.line("golf","walk-away-deduct-or-ignore",|l|l.starts_with("| Coolant residue or low coolant on a 2.0 TDI") && research::usable_row(l,3)).and_then(|(n,l)|{let row:Vec<_>=l.trim_matches('|').split('|').map(str::trim).collect();Some(json!({"estimate":row.get(2)?,"source":source("golf","walk-away-deduct-or-ignore",n)}))})
    } else {
        None
    };
    let title = if let Some((m, _)) = other {
        format!("{} {}", m.make, m.kind)
    } else if i.mk7 {
        "Volkswagen Golf Mk7".to_owned()
    } else {
        let fields = &provenance["fields"];
        fields["vehicle"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| {
                let s = [fields["make"].as_str(), fields["model"].as_str()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ");
                (!s.is_empty()).then_some(s)
            })
            .unwrap_or_else(|| "Your listing".into())
    };
    let focus = if let Some((m, _)) = other {
        b.research
            .viewing
            .contains_key(m.id)
            .then_some(Focus::Viewing)
    } else {
        (mk7_covered && b.research.indexes.contains_key(&i.focus)).then_some(i.focus)
    };
    Ok(Json(
        json!({"sample":sample,"posting":provenance,"listing":text,"reader":reader,"facts":extracted,"title":title,"matched_vehicle":other.map(|(_,v)|v),"matched_make":other.map(|(m,_)|m.make),"guide":other.map(|(m,_)|m.id),"year":i.year,"km":i.km,"ask_cents":i.ask,"market":market,"difference_cents":diff,"price_note":price_note,"next":next,"checks":cards,"seller_message":format!("Guten Tag! {} Vielen Dank!",questions.join(" ")),"focus":focus,"ai":b.agents.is_some(),"parts":b.research.indexes.contains_key(&Focus::Parts),"cooling_limit":cooling_limit}),
    ))
}

async fn tip(State(b): State<Arc<Buyer>>, Json(t): Json<Tip>) -> Result<Json<Value>, Failure> {
    let index = match (t.focus, t.guide.as_deref()) {
        (Focus::Viewing, Some(id)) => b.research.viewing.get(id),
        (_, None) => b.research.indexes.get(&t.focus),
        _ => None,
    };
    let Some(idx) = index else {
        return Ok(Json(
            json!({"quote":null,"reason":"No matching passage is available in the mirrored research."}),
        ));
    };
    let hits=idx.search(t.focus.query()).await.map_err(|_|failure(StatusCode::BAD_GATEWAY,"The embedding service did not return usable evidence. The price comparison and viewing plan are still available."))?;
    if let Some(agents) = &b.agents {
        let answer=agents.answer(t.focus.query(),"en",&hits).await.map_err(|_|failure(StatusCode::BAD_GATEWAY,"The model did not return a usable research answer. Your report is still available."))?;
        Ok(Json(
            json!({"quote":answer.quote,"source":answer.source,"reason":answer.reason,"method":"Model-selected research quote"}),
        ))
    } else {
        let p = hits.first();
        Ok(Json(
            json!({"quote":p.map(|p|p.en.as_str()),"source":p.map(|p|p.source()),"reason":"No matching excerpt.","method":"Research excerpt · no AI connected"}),
        ))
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
    let d = b
        .research
        .docs
        .get(doc.as_str())
        .ok_or(StatusCode::NOT_FOUND)?;
    let s = d.sections.get(&key).ok_or(StatusCode::NOT_FOUND)?;
    let lines = source_lines(&s.lines);
    Ok(Html(format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'><title>{}</title><link rel=stylesheet href=/buyer.css><main class=source><a href='/'>Buyer review</a><h1>{}</h1><h2>{}</h2><p>Owner-supplied research · {}</p>{lines}</main>",
        esc(&s.heading),
        esc(&d.title),
        esc(&s.heading),
        esc(d.name)
    )))
}
