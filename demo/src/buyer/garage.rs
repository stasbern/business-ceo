//! Saved cars on the buyer page, and the parts assistant that works from a saved car:
//! the parts table filtered to this car, and the parts playbook worked through per question.
use super::{Buyer, Failure, failure, posting};
use crate::{
    ai::{Agents, PartOption},
    kb::{PartRow, StoredCar},
    manual::{self, Block, Entry},
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

const NO_MODEL: &str = "The parts assistant needs the chat model. Set LLM_BASE_URL and BASE_MODEL in the repository-root .env and restart.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Save {
    review: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ask {
    question: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Repair {
    topic: String,
    /// Search the manual again and replace this topic's guide; otherwise an existing one is kept.
    #[serde(default)]
    again: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Vin {
    vin: String,
}

/// The buyer's VIN for a saved car; an empty value removes it. Parts and repair work use it.
pub(super) async fn set_vin(
    State(b): State<Arc<Buyer>>,
    Path(key): Path<String>,
    Json(v): Json<Vin>,
) -> Result<Json<Value>, Failure> {
    load(&b, &key).await?;
    let vin = match v.vin.trim() {
        "" => None,
        raw => Some(crate::vin::normalize(raw).ok_or_else(|| {
            failure(
                StatusCode::BAD_REQUEST,
                "A VIN (FIN) has 17 letters and digits, never I, O or Q. It is on the Typenschein and under the windscreen.",
            )
        })?),
    };
    b.kb.set_buyer_fact(&key, "vin", vin.as_deref())
        .await
        .map_err(stored)?;
    shaped(&b, &key).await
}

/// The workshop manual the parts table names for this model (its most common link).
pub(super) fn manual_link(rows: &[PartRow]) -> Option<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for url in rows.iter().filter_map(|r| r.manual_url.as_deref()) {
        *counts.entry(url).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(u, _)| u.to_owned())
}

fn stored(e: anyhow::Error) -> Failure {
    eprintln!("Saved cars: {e:#}");
    failure(
        StatusCode::INTERNAL_SERVER_ERROR,
        "The saved car could not be read or written. Check the startup log.",
    )
}
fn model_failure(step: &str, e: &anyhow::Error) -> Failure {
    eprintln!("Parts assistant: the chat model failed while {step}.");
    crate::agent_failure(
        e,
        "The chat model could not answer. Check the endpoint, model ID and key. Nothing was stored.",
    )
}
fn agents(b: &Buyer) -> Result<&Agents, Failure> {
    b.agents
        .as_deref()
        .ok_or_else(|| failure(StatusCode::SERVICE_UNAVAILABLE, NO_MODEL))
}
fn not_found() -> Failure {
    failure(StatusCode::NOT_FOUND, "No saved car with this id.")
}
async fn load(b: &Buyer, key: &str) -> Result<StoredCar, Failure> {
    if key.is_empty() || key.len() > 40 || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(not_found());
    }
    b.kb.car(key).await.map_err(stored)?.ok_or_else(not_found)
}
fn field_value(f: &Value) -> Option<(&str, &str)> {
    Some((f["field"].as_str()?, f["value"].as_str()?))
}
/// Facts the models see: what the buyer entered replaces the posting's value for that field.
fn effective(s: &StoredCar) -> Vec<(&str, &str)> {
    let buyer: Vec<(&str, &str)> = s
        .facts
        .iter()
        .filter(|f| f["label"] == "buyer")
        .filter_map(field_value)
        .collect();
    s.facts
        .iter()
        .filter(|f| f["label"] == "sourced")
        .filter_map(field_value)
        .filter(|(field, _)| !buyer.iter().any(|(b, _)| b == field))
        .chain(buyer.iter().copied())
        .collect()
}
fn car_facts(s: &StoredCar) -> Value {
    let mut car = super::car_json(effective(s));
    if let Some(v) = vin_info(s).filter(|v| !v["decoded"].is_null()) {
        car["vin_decoded"] = v["decoded"].clone();
    }
    car
}
fn vin_info(s: &StoredCar) -> Option<Value> {
    let entered = s
        .facts
        .iter()
        .any(|f| f["field"] == "vin" && f["label"] == "buyer");
    let (_, vin) = effective(s).into_iter().find(|(f, _)| *f == "vin")?;
    let source = if entered { "buyer" } else { "posting" };
    Some(crate::vin::view(vin, source, s.car["year"].as_i64()))
}
fn options(rows: &[PartRow]) -> Vec<PartOption> {
    rows.iter()
        .map(|r| PartOption {
            id: r.key.clone(),
            job: r.job.clone(),
            part: r.part.clone(),
            oem: r.oem_text.clone(),
            oem_numbers: r.oem_numbers.clone(),
            fits: r.fits.clone(),
            label: r.label.clone(),
            sources: r.sources.iter().map(|s| s.name.clone()).collect(),
        })
        .collect()
}
/// A parts-table row as the page shows it.
fn card(row: &Value) -> Value {
    json!({
        "key": row["key"], "vehicle": row["vehicle"], "job": row["job"], "part": row["part"],
        "oem": row["oem_text"], "fits": row["fits"], "label": row["label"], "basis": row["basis"],
        "sources": row["sources"], "image_url": row["image_url"], "manual_url": row["manual_url"],
    })
}

/// The saved car in the shape of a live review, plus its parts work.
pub(super) async fn shaped_for(b: &Buyer, key: &str) -> Result<Json<Value>, Failure> {
    shaped(b, key).await
}
async fn shaped(b: &Buyer, key: &str) -> Result<Json<Value>, Failure> {
    let s = load(b, key).await?;
    let c = &s.car;
    let guide = c["guide_key"].as_str();
    let stale = |date: &Value| {
        date.as_str()
            .and_then(|d| d.get(..10)?.parse::<chrono::NaiveDate>().ok())
            .map(crate::possibly_stale)
    };
    let posting = c["url"].as_str().map(|url| {
        json!({"url": url, "method": c["read_method"], "read_at": c["read_at"],
            "published": c["published"], "possibly_stale": stale(&c["published"])})
    });
    let mut market = c["market"].clone();
    if let Some(m) = market.as_object_mut()
        && let Some(s) = stale(&m["date"])
    {
        m.insert("stale".into(), json!(s));
    }
    let rows = match guide {
        Some(g) => b.kb.parts(g).await.map_err(stored)?,
        None => vec![],
    };
    let known: Vec<Value> = s
        .parts
        .iter()
        .map(|p| {
            let mut card = card(&p["row"]);
            card["key"] = p["key"].clone();
            card["why"] = p["why"].clone();
            card
        })
        .collect();
    // Rows the fit left out, so "8 rows, 2 fit" says what the other 6 are for.
    let other: Vec<Value> = if s.parts.is_empty() {
        vec![]
    } else {
        rows.iter()
            .filter(|r| !s.parts.iter().any(|p| p["key"] == r.key.as_str()))
            .map(|r| json!({"part": r.part, "job": r.job, "fits": r.fits}))
            .collect()
    };
    // Earlier copies of the same topic (from before one guide per topic) show once, newest.
    let mut guides: Vec<&Value> = vec![];
    for g in s.guides.iter().rev() {
        let k = g["topic"].as_str().map(crate::kb::topic_key);
        if !guides
            .iter()
            .any(|h| h["topic"].as_str().map(crate::kb::topic_key) == k)
        {
            guides.push(g);
        }
    }
    guides.reverse();
    let or_empty = |v: &Value| if v.is_array() { v.clone() } else { json!([]) };
    Ok(Json(json!({
        "saved": {"id": key, "saved_at": c["saved_at"], "updated_at": c["updated_at"]},
        "sample": c["sample"], "posting": posting, "listing": c["posting_text"], "reader": c["reader"],
        "facts": s.facts, "title": c["title"], "car": c["summary"], "guide": guide,
        "match_reason": c["match_reason"], "year": c["year"], "km": c["km"],
        "ask_cents": c["ask_cents"], "market": market, "difference_cents": c["difference_cents"],
        "price_note": c["price_note"], "next": c["next"], "checks": or_empty(&c["checks"]),
        "applies": or_empty(&c["applies"]), "applies_note": c["applies_note"],
        "seller_message": c["seller_message"], "focus": guide.map(|_| "viewing"),
        "ai": b.agents.is_some(), "parts": rows.len(), "manual": manual_link(&rows),
        "vin": vin_info(&s),
        "known_parts": known, "other_parts": other, "part_answers": s.answers, "repair_guides": guides,
        "service": super::service::view(&effective(&s), &s.service),
    })))
}

pub(super) async fn list(State(b): State<Arc<Buyer>>) -> Result<Json<Vec<Value>>, Failure> {
    Ok(Json(b.kb.cars().await.map_err(stored)?))
}

pub(super) async fn save(
    State(b): State<Arc<Buyer>>,
    Json(s): Json<Save>,
) -> Result<Json<Value>, Failure> {
    let review = b.recalled(&s.review).ok_or_else(|| {
        failure(
            StatusCode::GONE,
            "This review is no longer in memory (the workbench restarted or many reviews followed). Review the posting again, then save.",
        )
    })?;
    let posting_id = if review["sample"] == true {
        Some("sample".to_owned())
    } else {
        review["posting"]["url"]
            .as_str()
            .and_then(|u| posting::Link::parse(u).ok())
            .map(|l| l.id)
    };
    let key =
        b.kb.save_car(&review, posting_id.as_deref())
            .await
            .map_err(stored)?;
    shaped(&b, &key).await
}

pub(super) async fn open(
    State(b): State<Arc<Buyer>>,
    Path(key): Path<String>,
) -> Result<Json<Value>, Failure> {
    shaped(&b, &key).await
}

pub(super) async fn remove(
    State(b): State<Arc<Buyer>>,
    Path(key): Path<String>,
) -> Result<StatusCode, Failure> {
    load(&b, &key).await?;
    b.kb.delete_car(&key).await.map_err(stored)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The model filters the guide's parts-table rows to the ones that fit this car.
pub(super) async fn fit(
    State(b): State<Arc<Buyer>>,
    Path(key): Path<String>,
) -> Result<Json<Value>, Failure> {
    let agents = agents(&b)?;
    let s = load(&b, &key).await?;
    let Some(guide) = s.car["guide_key"].as_str() else {
        return Err(failure(
            StatusCode::CONFLICT,
            "No buying guide matched this car, so the parts table has no rows for it.",
        ));
    };
    let rows = b.kb.parts(guide).await.map_err(stored)?;
    if rows.is_empty() {
        return Err(failure(
            StatusCode::CONFLICT,
            "The parts table has no rows for this model yet.",
        ));
    }
    let picks = agents
        .fit_parts(&car_facts(&s), &options(&rows))
        .await
        .map_err(|e| model_failure("choosing the parts that fit", &e))?;
    b.kb.set_car_parts(&key, &picks, agents.model())
        .await
        .map_err(stored)?;
    shaped(&b, &key).await
}

/// The parts playbook worked through for one part, with numbers only from the parts table.
pub(super) async fn ask(
    State(b): State<Arc<Buyer>>,
    Path(key): Path<String>,
    Json(a): Json<Ask>,
) -> Result<Json<Value>, Failure> {
    let question = a.question.trim();
    if !(3..=300).contains(&question.chars().count()) {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            "Describe the part in 3–300 characters, e.g. 'front control arm, left'.",
        ));
    }
    let agents = agents(&b)?;
    let s = load(&b, &key).await?;
    let guides = b.kb.guides().await.map_err(stored)?;
    let Some(playbook) = guides.iter().find(|g| g.kind == "playbook") else {
        return Err(failure(
            StatusCode::CONFLICT,
            "The parts playbook is not in the research folder, so there is no procedure to follow.",
        ));
    };
    let playbook = b.kb.text(&playbook.id).await.map_err(stored)?;
    let rows = match s.car["guide_key"].as_str() {
        Some(g) => b.kb.parts(g).await.map_err(stored)?,
        None => vec![],
    };
    // Playbook step 1 by position; the model interprets the maker's codes.
    let vin = vin_info(&s).map(|v| v["decoded"].clone());
    let answer = agents
        .part_answer(&car_facts(&s), vin, question, &playbook, &options(&rows))
        .await
        .map_err(|e| model_failure("working through the parts playbook", &e))?;
    let mut stored_answer = json!(answer);
    for c in stored_answer["candidates"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        if let Some(row) = rows.iter().find(|r| c["row"] == r.key.as_str()) {
            c["part"] = card(&json!(row));
        }
    }
    b.kb.add_part_answer(&key, question, stored_answer, agents.model())
        .await
        .map_err(stored)?;
    shaped(&b, &key).await
}

fn manual_failure(e: anyhow::Error) -> Failure {
    eprintln!("Workshop manual: {e:#}");
    failure(
        StatusCode::BAD_GATEWAY,
        "The workshop-manual site did not return a usable page. The manual link still works; try again later.",
    )
}
fn youtube(s: &StoredCar, topic: &str, query: Option<String>) -> String {
    let query = query.unwrap_or_else(|| {
        format!(
            "{} {topic} repair",
            s.car["summary"].as_str().unwrap_or("car")
        )
    });
    let mut u = url::Url::parse("https://www.youtube.com/results").expect("static URL");
    u.query_pairs_mut().append_pair("search_query", &query);
    u.to_string()
}
/// Manual paragraphs become numbered steps; each figure belongs to the step before it.
fn steps(blocks: &[Block]) -> Vec<Value> {
    let mut steps: Vec<Value> = vec![];
    for block in blocks {
        match block {
            Block::Text { text } => steps.push(json!({"text": text, "images": []})),
            Block::Image { src, alt } => {
                if steps.is_empty() {
                    steps.push(json!({"text": null, "images": []}));
                }
                if let Some(images) = steps.last_mut().and_then(|s| s["images"].as_array_mut()) {
                    images.push(json!({"src": src, "alt": alt}));
                }
            }
        }
    }
    steps
}
/// `None` when the site fails (logged with the URL): one missing page must not sink the guide.
async fn manual_page(b: &Buyer, url: &str) -> Result<Option<manual::Page>, Failure> {
    if let Some(cached) = b.kb.manual_page(url).await.map_err(stored)?
        && let Ok(page) = serde_json::from_value(cached)
    {
        return Ok(Some(page));
    }
    let page = match b.manuals.page(url).await {
        Ok(page) => page,
        Err(e) => {
            eprintln!("Workshop manual: skipped a page: {e:#}");
            return Ok(None);
        }
    };
    b.kb.put_manual_page(url, json!(page))
        .await
        .map_err(stored)?;
    Ok(Some(page))
}
/// The entries the model chooses, in its order.
async fn pick(
    agents: &Agents,
    car: &Value,
    topic: &str,
    manual: &str,
    entries: &[Entry],
) -> Result<(Vec<Entry>, Option<String>), Failure> {
    let candidates: Vec<(String, String)> = entries
        .iter()
        .take(40)
        .enumerate()
        .map(|(i, e)| (format!("p{i}"), e.path.clone()))
        .collect();
    let (ids, reason) = agents
        .manual_pages(car, topic, manual, &candidates)
        .await
        .map_err(|e| model_failure("choosing manual pages", &e))?;
    let chosen = ids
        .iter()
        .filter_map(|id| id.get(1..)?.parse::<usize>().ok())
        .filter_map(|i| entries.get(i).cloned())
        .collect();
    Ok((chosen, reason))
}
const MAX_READS: usize = 8;
/// Reads the chosen pages in order. A folder page's links go back to the model (or are
/// followed when there is one), up to three levels down; returns the pages and the failures.
async fn read_pages(
    b: &Buyer,
    agents: &Agents,
    car: &Value,
    topic: &str,
    manual: &str,
    chosen: Vec<Entry>,
) -> Result<(Vec<(String, manual::Page)>, usize), Failure> {
    let mut queue: VecDeque<(Entry, usize)> = chosen.into_iter().map(|e| (e, 0)).collect();
    let (mut pages, mut reads, mut missed) = (vec![], 0, 0);
    while let Some((entry, depth)) = queue.pop_front() {
        if pages.len() >= 3 || reads >= MAX_READS {
            break;
        }
        reads += 1;
        let Some(page) = manual_page(b, &entry.url).await? else {
            missed += 1;
            continue;
        };
        if !page.is_folder() {
            pages.push((entry.path, page));
            continue;
        }
        if depth >= 3 {
            continue;
        }
        let children: Vec<Entry> = page
            .links
            .iter()
            .map(|l| Entry {
                path: format!("{} / {}", entry.path, l.path),
                url: l.url.clone(),
            })
            .collect();
        let next = if children.len() == 1 {
            children
        } else {
            pick(agents, car, topic, manual, &children).await?.0
        };
        for e in next.into_iter().rev() {
            queue.push_front((e, depth + 1));
        }
    }
    Ok((pages, missed))
}

/// Asks the model again whether this buyer can do the job with their current tools, on the
/// guide's own pages: only the summary is redone, the manual is not searched or read again.
pub(super) async fn check(
    State(b): State<Arc<Buyer>>,
    Path(key): Path<String>,
    Json(r): Json<Repair>,
) -> Result<Json<Value>, Failure> {
    let agents = agents(&b)?;
    let s = load(&b, &key).await?;
    let wanted = crate::kb::topic_key(&r.topic);
    let Some(saved) = s.guides.iter().rev().find(|g| {
        g["topic"]
            .as_str()
            .is_some_and(|t| crate::kb::topic_key(t) == wanted)
    }) else {
        return Err(failure(
            StatusCode::NOT_FOUND,
            "There is no repair guide for this topic yet.",
        ));
    };
    let mut guide = saved["guide"].clone();
    let topic = saved["topic"].as_str().unwrap_or(&r.topic).to_owned();
    let text: String = guide["pages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            let steps: Vec<&str> = p["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|st| st["text"].as_str())
                .collect();
            format!(
                "## {}\n{}",
                p["path"].as_str().unwrap_or_default(),
                steps.join("\n")
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    if text.trim().is_empty() {
        return Err(failure(
            StatusCode::CONFLICT,
            "This guide has no manual page to judge. Use Search again.",
        ));
    }
    let tools = super::toolkit::load(&b)
        .await
        .map(|k| k.names())
        .unwrap_or_default();
    if tools.is_empty() {
        return Err(failure(
            StatusCode::CONFLICT,
            "Add your tools on the start page first.",
        ));
    }
    let summary = agents
        .repair_summary(
            &car_facts(&s),
            &topic,
            guide["manual"]["title"].as_str().unwrap_or_default(),
            &text,
            &tools,
        )
        .await
        .map_err(|e| model_failure("judging the job against your tools", &e))?;
    guide["summary"] = json!(summary);
    b.kb.add_repair_guide(&key, &topic, guide, agents.model())
        .await
        .map_err(stored)?;
    shaped(&b, &key).await
}

/// A step-by-step guide for one part or problem from this model's workshop manual:
/// the model finds the pages, the steps and figures are the manual's own.
pub(super) async fn repair(
    State(b): State<Arc<Buyer>>,
    Path(key): Path<String>,
    Json(r): Json<Repair>,
) -> Result<Json<Value>, Failure> {
    let topic = r.topic.trim();
    if !(3..=300).contains(&topic.chars().count()) {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            "Describe the part or problem in 3–300 characters.",
        ));
    }
    let agents = agents(&b)?;
    let s = load(&b, &key).await?;
    // One guide per part or problem: asking again shows it, only "Search again" replaces it.
    let wanted = crate::kb::topic_key(topic);
    if !r.again
        && s.guides.iter().any(|g| {
            g["topic"]
                .as_str()
                .is_some_and(|t| crate::kb::topic_key(t) == wanted)
        })
    {
        return shaped(&b, &key).await;
    }
    let rows = match s.car["guide_key"].as_str() {
        Some(g) => b.kb.parts(g).await.map_err(stored)?,
        None => vec![],
    };
    let Some(link) = manual_link(&rows) else {
        return Err(failure(
            StatusCode::CONFLICT,
            "The parts table has no workshop-manual link for this model.",
        ));
    };
    let Some(base) = b.manuals.base(&link) else {
        return Err(failure(
            StatusCode::CONFLICT,
            "The parts table's manual link is not on LEMON Manuals or CHARM, so it cannot be read here.",
        ));
    };
    let car = car_facts(&s);
    let cached = b.kb.manual_index(base.as_str()).await.map_err(stored)?;
    let (index, fresh) = b
        .manuals
        .index(&base, cached)
        .await
        .map_err(manual_failure)?;
    if let Some((title, hrefs)) = fresh {
        b.kb.put_manual_index(base.as_str(), &title, &hrefs)
            .await
            .map_err(stored)?;
    }
    let sections = index.sections(150);
    let (mut tried, mut video, mut reason) = (vec![], None, None);
    let (mut pages, mut missed, mut best) = (vec![], 0, vec![]);
    // When nothing among the best matches fits, the model searches once more with other words.
    for _ in 0..2 {
        let terms = agents
            .manual_terms(&car, topic, &sections, &tried)
            .await
            .map_err(|e| model_failure("finding manual search terms", &e))?;
        video = video.or(terms.youtube);
        let mut words = terms.terms.clone();
        words.push(topic.to_owned());
        tried.extend(terms.terms);
        let ranked: Vec<Entry> = manual::rank(&index.entries, &words, 40)
            .into_iter()
            .cloned()
            .collect();
        if ranked.is_empty() {
            continue;
        }
        if best.is_empty() {
            best = ranked.iter().take(3).cloned().collect();
        }
        let (chosen, why) = pick(agents, &car, topic, &index.title, &ranked).await?;
        reason = why;
        let (found, failed) = read_pages(&b, agents, &car, topic, &index.title, chosen).await?;
        missed += failed;
        pages = found;
        if !pages.is_empty() {
            break;
        }
    }
    // Nothing the model would call a match: show the best keyword matches, labelled as such,
    // rather than an empty guide.
    let closest = pages.is_empty() && missed == 0 && !best.is_empty();
    if closest {
        let (found, failed) = read_pages(&b, agents, &car, topic, &index.title, best).await?;
        missed += failed;
        pages = found;
    }
    if pages.is_empty() && missed > 0 {
        return Err(failure(
            StatusCode::BAD_GATEWAY,
            "The workshop-manual site did not return the pages chosen for this job. The manual link still works; try again later.",
        ));
    }
    let text: String = pages
        .iter()
        .map(|(path, p)| {
            let body: Vec<&str> = p
                .blocks
                .iter()
                .filter_map(|b| match b {
                    Block::Text { text } => Some(text.as_str()),
                    Block::Image { .. } => None,
                })
                .collect();
            format!("## {path}\n{}", body.join("\n"))
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let summary = if pages.is_empty() {
        None
    } else {
        match agents
            .repair_summary(
                &car,
                topic,
                &index.title,
                &text,
                &super::toolkit::load(&b)
                    .await
                    .map(|k| k.names())
                    .unwrap_or_default(),
            )
            .await
        {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("Repair guide: summary failed, steps are still shown: {e:#}");
                None
            }
        }
    };
    let guide = json!({
        "topic": topic,
        "manual": {"url": base.as_str(), "title": index.title},
        "youtube": youtube(&s, topic, video),
        "terms": tried,
        "reason": reason,
        "closest": closest && !pages.is_empty(),
        "summary": summary,
        "pages": pages.iter().map(|(path, p)| json!({
            "url": p.url, "path": path, "title": p.title, "courtesy": p.courtesy,
            "steps": steps(&p.blocks),
        })).collect::<Vec<_>>(),
    });
    b.kb.add_repair_guide(&key, topic, guide, agents.model())
        .await
        .map_err(stored)?;
    shaped(&b, &key).await
}
