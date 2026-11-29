//! Saved cars on the buyer page, and the parts assistant that works from a saved car:
//! the parts table filtered to this car, and the parts playbook worked through per question.
use super::{Buyer, Failure, failure, posting};
use crate::{
    ai::{Agents, PartOption},
    kb::{PartRow, StoredCar},
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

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
fn car_facts(s: &StoredCar) -> Value {
    super::car_json(
        s.facts
            .iter()
            .filter(|f| f["label"] == "sourced")
            .filter_map(|f| Some((f["field"].as_str()?, f["value"].as_str()?))),
    )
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
    let parts = match guide {
        Some(g) => b.kb.parts(g).await.map_err(stored)?.len(),
        None => 0,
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
        "ai": b.agents.is_some(), "parts": parts,
        "known_parts": known, "part_answers": s.answers,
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
    // Playbook step 1 by position; the model interprets the codes.
    let vin = s
        .facts
        .iter()
        .find(|f| f["field"] == "vin" && f["label"] == "sourced")
        .and_then(|f| f["value"].as_str())
        .filter(|v| v.len() == 17)
        .map(|v| {
            json!({"vin": v, "wmi_1_3": &v[..3], "platform_7_8": &v[6..8],
                "model_year_10": &v[9..10], "plant_11": &v[10..11]})
        });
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
