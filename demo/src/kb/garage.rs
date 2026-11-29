//! Saved cars: what a review showed when saved, the posting's facts as rows,
//! and the parts work done for that car. Research sync never touches these tables.
use super::{Kb, without_nulls};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// One saved car as stored, for the buyer page to render.
pub struct StoredCar {
    pub car: Value,
    pub facts: Vec<Value>,
    pub parts: Vec<Value>,
    pub answers: Vec<Value>,
    pub guides: Vec<Value>,
    /// Service answers by task id (an empty object when none).
    pub service: Value,
}

/// Topics that differ only in case, spacing or trailing punctuation are the same guide.
pub fn topic_key(topic: &str) -> String {
    topic
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches(['.', '!', '?', ':', ';', ','])
        .to_lowercase()
}
fn now() -> String {
    chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now())
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
fn cache_key(url: &str) -> String {
    format!("{:x}", Sha256::digest(url.as_bytes()))[..32].to_owned()
}
/// Manual pages older than this are read again.
const FRESH_DAYS: i64 = 30;
fn fresh(fetched_at: &Value) -> bool {
    fetched_at
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .is_some_and(|t| {
            chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now())
                .signed_duration_since(t)
                .num_days()
                < FRESH_DAYS
        })
}

impl Kb {
    /// Store a review (as the buyer page received it). Saving the same posting again
    /// replaces that car's content and facts but keeps its parts work and first save date.
    pub async fn save_car(&self, review: &Value, posting_id: Option<&str>) -> Result<String> {
        let _write = self.cars.lock().await;
        let existing: Vec<Value> = match posting_id {
            Some(id) => self
                .db
                .query(
                    "SELECT record::id(id) AS key, saved_at FROM car WHERE posting_id = $p LIMIT 1",
                )
                .bind(("p", id.to_owned()))
                .await?
                .take(0)?,
            None => vec![],
        };
        let now = now();
        let (key, saved_at) = match existing.first() {
            Some(c) => (
                c["key"].as_str().context("stored car key")?.to_owned(),
                c["saved_at"].as_str().unwrap_or(&now).to_owned(),
            ),
            None => {
                let id: Option<String> = self.db.query("RETURN rand::ulid()").await?.take(0)?;
                (id.context("new car id")?, now.clone())
            }
        };
        let posting = &review["posting"];
        let guide = review["guide"].as_str().map(str::to_owned);
        let content = without_nulls(json!({
            "saved_at": saved_at, "updated_at": now,
            "sample": review["sample"].as_bool().unwrap_or(false),
            "posting_id": posting_id, "url": posting["url"], "read_method": posting["method"],
            "read_at": posting["read_at"], "published": posting["published"],
            "posting_text": review["listing"], "reader": review["reader"],
            "title": review["title"], "summary": review["car"],
            "guide_key": guide, "match_reason": review["match_reason"],
            "year": review["year"], "km": review["km"], "ask_cents": review["ask_cents"],
            "difference_cents": review["difference_cents"], "market": review["market"],
            "price_note": review["price_note"], "next": review["next"],
            "checks": review["checks"], "applies": review["applies"],
            "applies_note": review["applies_note"], "seller_message": review["seller_message"],
        }));
        let facts: Vec<Value> = review["facts"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(n, f)| {
                without_nulls(json!({"n": n, "field": f["field"], "value": f["value"],
                    "quote": f["quote"], "label": f["label"]}))
            })
            .collect();
        let link = if guide.is_some() {
            "type::record('guide', $g)"
        } else {
            "NONE"
        };
        self.db
            .query(format!(
                "BEGIN TRANSACTION;
                 LET $car = type::record('car', $k);
                 UPSERT $car CONTENT object::extend($c, {{ guide: {link} }});
                 DELETE car_fact WHERE car = $car AND label != 'buyer';
                 FOR $f IN $facts {{ CREATE car_fact CONTENT object::extend($f, {{ car: $car }}); }};
                 COMMIT TRANSACTION;"
            ))
            .bind(("k", key.clone()))
            .bind(("c", content))
            .bind(("g", guide.unwrap_or_default()))
            .bind(("facts", Value::from(facts)))
            .await?
            .check()
            .context("Cannot save the car")?;
        Ok(key)
    }

    /// Saved cars, most recently updated first.
    pub async fn cars(&self) -> Result<Vec<Value>> {
        Ok(self
            .db
            .query(
                "SELECT record::id(id) AS key, title, summary, url, year, km, ask_cents, guide_key,
                        sample, saved_at, updated_at FROM car ORDER BY updated_at DESC",
            )
            .await?
            .take(0)?)
    }

    pub async fn car(&self, key: &str) -> Result<Option<StoredCar>> {
        let mut res = self
            .db
            .query(
                "LET $car = type::record('car', $k);
                 SELECT * OMIT id, guide FROM $car;
                 SELECT n, field, value, quote, label FROM car_fact WHERE car = $car ORDER BY n;
                 SELECT n, why, model, record::id(part) AS key, part.* AS row FROM car_part
                     WHERE car = $car ORDER BY n;
                 SELECT asked_at, question, model, answer FROM part_answer WHERE car = $car ORDER BY asked_at;
                 SELECT asked_at, topic, model, guide FROM repair_guide WHERE car = $car ORDER BY asked_at;
                 SELECT VALUE answers FROM type::record('car_service', $k);",
            )
            .bind(("k", key.to_owned()))
            .await?;
        let mut car: Vec<Value> = res.take(1)?;
        let Some(car) = car.pop() else {
            return Ok(None);
        };
        let parts: Vec<Value> = res.take(3)?;
        Ok(Some(StoredCar {
            car,
            facts: res.take(2)?,
            // A part removed from the parts table since is no longer offered.
            parts: parts.into_iter().filter(|p| p["row"].is_object()).collect(),
            answers: res.take(4)?,
            guides: res.take(5)?,
            service: res
                .take::<Vec<Value>>(6)?
                .into_iter()
                .next()
                .filter(Value::is_object)
                .unwrap_or_else(|| serde_json::json!({})),
        }))
    }

    pub async fn delete_car(&self, key: &str) -> Result<bool> {
        let _write = self.cars.lock().await;
        let mut res = self
            .db
            .query(
                "LET $car = type::record('car', $k);
                 DELETE car_fact WHERE car = $car;
                 DELETE car_part WHERE car = $car;
                 DELETE part_answer WHERE car = $car;
                 DELETE repair_guide WHERE car = $car;
                 DELETE type::record('car_service', $k);
                 DELETE $car RETURN BEFORE;",
            )
            .bind(("k", key.to_owned()))
            .await?;
        // The car's own DELETE is the last of the seven statements.
        let gone: Vec<Value> = res.take(6)?;
        Ok(!gone.is_empty())
    }

    /// A fact the buyer entered (e.g. the VIN), kept across re-saves; `None` removes it.
    pub async fn set_buyer_fact(&self, key: &str, field: &str, value: Option<&str>) -> Result<()> {
        let _write = self.cars.lock().await;
        self.db
            .query(
                "BEGIN TRANSACTION;
                 LET $car = type::record('car', $k);
                 DELETE car_fact WHERE car = $car AND label = 'buyer' AND field = $f;
                 IF $v != NONE { CREATE car_fact CONTENT { car: $car, n: 1000, field: $f, value: $v, label: 'buyer' } };
                 UPDATE $car SET updated_at = $now;
                 COMMIT TRANSACTION;",
            )
            .bind(("k", key.to_owned()))
            .bind(("f", field.to_owned()))
            .bind(("v", value.map(str::to_owned)))
            .bind(("now", now()))
            .await?
            .check()
            .context("Cannot store the fact")?;
        Ok(())
    }

    /// Replace the car's fitting parts: (part key, why) in display order.
    pub async fn set_car_parts(
        &self,
        key: &str,
        picks: &[(String, String)],
        model: &str,
    ) -> Result<()> {
        let _write = self.cars.lock().await;
        let picks: Vec<Value> = picks
            .iter()
            .enumerate()
            .map(|(n, (part, why))| json!({"n": n, "part": part, "why": why}))
            .collect();
        self.db
            .query(
                "BEGIN TRANSACTION;
                 LET $car = type::record('car', $k);
                 DELETE car_part WHERE car = $car;
                 FOR $p IN $picks {
                     CREATE car_part CONTENT { car: $car, part: type::record('part', $p.part),
                         n: $p.n, why: $p.why, model: $m };
                 };
                 UPDATE $car SET updated_at = $now;
                 COMMIT TRANSACTION;",
            )
            .bind(("k", key.to_owned()))
            .bind(("picks", Value::from(picks)))
            .bind(("m", model.to_owned()))
            .bind(("now", now()))
            .await?
            .check()
            .context("Cannot store the car's parts")?;
        Ok(())
    }

    pub async fn add_part_answer(
        &self,
        key: &str,
        question: &str,
        answer: Value,
        model: &str,
    ) -> Result<()> {
        let _write = self.cars.lock().await;
        let now = now();
        self.db
            .query(
                "LET $car = type::record('car', $k);
                 CREATE part_answer CONTENT { car: $car, asked_at: $now, question: $q, model: $m, answer: $a };
                 UPDATE $car SET updated_at = $now;",
            )
            .bind(("k", key.to_owned()))
            .bind(("now", now))
            .bind(("q", question.to_owned()))
            .bind(("m", model.to_owned()))
            .bind(("a", answer))
            .await?
            .check()
            .context("Cannot store the parts answer")?;
        Ok(())
    }

    /// Stores the car's one guide for this topic, replacing any earlier guide for the same topic.
    pub async fn add_repair_guide(
        &self,
        key: &str,
        topic: &str,
        guide: Value,
        model: &str,
    ) -> Result<()> {
        let _write = self.cars.lock().await;
        let now = now();
        let earlier: Vec<Value> = self
            .db
            .query("SELECT record::id(id) AS id, topic FROM repair_guide WHERE car = type::record('car', $k)")
            .bind(("k", key.to_owned()))
            .await?
            .take(0)?;
        let same: Vec<String> = earlier
            .iter()
            .filter(|g| {
                g["topic"]
                    .as_str()
                    .is_some_and(|t| topic_key(t) == topic_key(topic))
            })
            .filter_map(|g| g["id"].as_str().map(str::to_owned))
            .collect();
        self.db
            .query(
                "LET $car = type::record('car', $k);
                 FOR $id IN $same { DELETE type::record('repair_guide', $id); };
                 CREATE repair_guide CONTENT { car: $car, asked_at: $now, topic: $t, model: $m, guide: $g };
                 UPDATE $car SET updated_at = $now;",
            )
            .bind(("k", key.to_owned()))
            .bind(("same", same))
            .bind(("now", now))
            .bind(("t", topic.to_owned()))
            .bind(("m", model.to_owned()))
            .bind(("g", guide))
            .await?
            .check()
            .context("Cannot store the repair guide")?;
        Ok(())
    }

    /// Sets (or with `None` clears) one service task's answer for a saved car.
    pub async fn set_service_answer(
        &self,
        key: &str,
        task: &str,
        answer: Option<Value>,
    ) -> Result<()> {
        let _write = self.cars.lock().await;
        let current: Vec<Value> = self
            .db
            .query("SELECT VALUE answers FROM type::record('car_service', $k)")
            .bind(("k", key.to_owned()))
            .await?
            .take(0)?;
        let mut answers = current
            .into_iter()
            .next()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        match answer {
            Some(a) => answers.insert(task.to_owned(), a),
            None => answers.remove(task),
        };
        self.db
            .query(
                "UPSERT type::record('car_service', $k) CONTENT { answers: $a };
                 UPDATE type::record('car', $k) SET updated_at = $now;",
            )
            .bind(("k", key.to_owned()))
            .bind(("a", Value::Object(answers)))
            .bind(("now", now()))
            .await?
            .check()
            .context("Cannot store the service answer")?;
        Ok(())
    }

    /// The buyer's saved toolkit, if any.
    pub async fn toolkit(&self) -> Result<Option<Value>> {
        let v: Vec<Value> = self
            .db
            .query("SELECT VALUE kit FROM toolkit:local")
            .await?
            .take(0)?;
        Ok(v.into_iter().next().filter(|v| v.is_object()))
    }
    pub async fn set_toolkit(&self, kit: Value) -> Result<()> {
        let _write = self.cars.lock().await;
        self.db
            .query("UPSERT toolkit:local CONTENT { kit: $k, updated_at: $now };")
            .bind(("k", kit))
            .bind(("now", now()))
            .await?
            .check()
            .context("Cannot store the toolkit")?;
        Ok(())
    }

    /// A manual's table of contents read within the last 30 days: (vehicle, links).
    pub async fn manual_index(&self, url: &str) -> Result<Option<(String, Vec<String>)>> {
        let rows: Vec<Value> = self
            .db
            .query("SELECT title, hrefs, fetched_at FROM type::record('manual_index', $k)")
            .bind(("k", cache_key(url)))
            .await?
            .take(0)?;
        Ok(rows.into_iter().find(|r| fresh(&r["fetched_at"])).map(|r| {
            let hrefs = r["hrefs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|h| h.as_str().map(str::to_owned))
                .collect();
            (r["title"].as_str().unwrap_or_default().to_owned(), hrefs)
        }))
    }
    pub async fn put_manual_index(&self, url: &str, title: &str, hrefs: &[String]) -> Result<()> {
        self.db
            .query("UPSERT type::record('manual_index', $k) CONTENT { url: $u, fetched_at: $now, title: $t, hrefs: $h }")
            .bind(("k", cache_key(url)))
            .bind(("u", url.to_owned()))
            .bind(("now", now()))
            .bind(("t", title.to_owned()))
            .bind(("h", Value::from(hrefs.to_vec())))
            .await?
            .check()?;
        Ok(())
    }
    pub async fn manual_page(&self, url: &str) -> Result<Option<Value>> {
        let rows: Vec<Value> = self
            .db
            .query("SELECT page, fetched_at FROM type::record('manual_page', $k)")
            .bind(("k", cache_key(url)))
            .await?
            .take(0)?;
        Ok(rows
            .into_iter()
            .find(|r| fresh(&r["fetched_at"]))
            .map(|r| r["page"].clone()))
    }
    pub async fn put_manual_page(&self, url: &str, page: Value) -> Result<()> {
        self.db
            .query("UPSERT type::record('manual_page', $k) CONTENT { url: $u, fetched_at: $now, page: $p }")
            .bind(("k", cache_key(url)))
            .bind(("u", url.to_owned()))
            .bind(("now", now()))
            .bind(("p", page))
            .await?
            .check()?;
        Ok(())
    }
}
