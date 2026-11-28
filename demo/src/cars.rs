//! Saved inspections. A read, transition or export never invokes Rig or a marketplace.
mod worksheet;
use super::{Failure, Shared, agent_failure, failure};
use crate::ai::Fact;
use crate::model_guides::{Coverage, fixture_facts};
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use car_buying_agent_at::snapshot::{SNAPSHOT, SNAPSHOT_DATE};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    path::Path as FsPath,
    sync::{Arc, LazyLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use surrealdb::{
    Surreal,
    engine::local::{Db, RocksDb},
};
use tokio::sync::Mutex;
use uuid::Uuid;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Daily,
    Mod,
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    VisitDecision,
    Inspecting,
    Complete,
    Dropped,
    WalkAway,
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Answer {
    LooksFine,
    NotSure,
    Problem,
}
#[derive(Clone, Copy, Serialize)]
struct Card<'a> {
    id: &'a str,
    prompt: &'a str,
    dealbreaker: bool,
}
// Freeze this order and wording for v1. Introduce a new version for a different deck.
const CARDS: [Card<'static>; 4] = [
    Card {
        id: "identity",
        prompt: "Does the vehicle identification number on the car match its documents? Do not enter the number here.",
        dealbreaker: true,
    },
    Card {
        id: "papers",
        prompt: "Do the vehicle documents shown belong to this car? Do not enter personal details.",
        dealbreaker: true,
    },
    Card {
        id: "invoices",
        prompt: "Compare the service invoices available with the service history described by the seller.",
        dealbreaker: false,
    },
    Card {
        id: "odometer",
        prompt: "Compare the odometer reading you see with the mileage stated in the listing.",
        dealbreaker: false,
    },
];

#[derive(Serialize, Deserialize)]
struct Observation {
    card: String,
    answer: Answer,
}
#[derive(Serialize, Deserialize)]
struct Car {
    schema: u8,
    id: String,
    mode: Mode,
    saved_at: i64,
    facts: BTreeMap<String, String>,
    stage: Stage,
    answers: Vec<Observation>,
    revision: i64,
    #[serde(default)]
    finances: worksheet::Evidence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model_checks: Option<Coverage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    example_id: Option<String>,
}
const LIFT_CHECK: &str = "A dealbreaker was marked not sure. Before payment, ask a mechanic or ÖAMTC for a professional check on a lift and clarification of the documents. This is not a diagnosis.";
const OAMTC: &str =
    "https://www.oeamtc.at/mitgliedschaft/pruefdienst-leistungen/kauf-ueberpruefung/";
impl Car {
    fn model_cards(&self) -> &[crate::model_guides::Check] {
        self.model_checks
            .as_ref()
            .map(Coverage::checks)
            .unwrap_or_default()
    }
    fn card_at(&self, index: usize) -> Option<Card<'_>> {
        if index < 2 {
            return CARDS.get(index).copied();
        }
        let model = self.model_cards();
        if let Some(check) = model.get(index - 2) {
            return Some(Card {
                id: &check.id,
                prompt: &check.prompt,
                dealbreaker: false,
            });
        }
        CARDS.get(index - model.len()).copied()
    }
    fn current(&self) -> Option<Card<'_>> {
        (self.stage == Stage::Inspecting)
            .then(|| self.card_at(self.answers.len()))
            .flatten()
    }
    fn total(&self) -> usize {
        CARDS.len() + self.model_cards().len()
    }
    fn needs_lift(&self) -> bool {
        self.answers.iter().any(|a| {
            a.answer == Answer::NotSure && CARDS.iter().any(|c| c.id == a.card && c.dealbreaker)
        })
    }
    fn price_date(&self) -> Option<chrono::NaiveDate> {
        if self.example_id.is_some() {
            SNAPSHOT_DATE.parse().ok()
        } else {
            chrono::DateTime::from_timestamp(self.saved_at, 0).map(|d| d.date_naive())
        }
    }
    fn price_stale(&self) -> bool {
        self.price_date().is_some_and(|d| {
            (chrono::DateTime::<chrono::Utc>::from(SystemTime::now()).date_naive() - d).num_days()
                > 30
        })
    }
    fn handoff(&self) -> String {
        let mut lines = vec![
            "VIEWING HANDOFF · Austria".to_owned(),
            format!(
                "Car {} · mode {} · stage {}",
                self.id,
                json!(self.mode),
                json!(self.stage)
            ),
            format!(
                "Saved (UTC): {}",
                chrono::DateTime::from_timestamp(self.saved_at, 0)
                    .map(|d| d.to_rfc3339())
                    .unwrap_or_else(|| "unknown".into())
            ),
        ];
        lines.push(match &self.example_id {Some(id)=>format!("FICTIONAL frozen example {id} · {SNAPSHOT_DATE}. Not market evidence."),None=>"Source: retained quotes from the buyer's submitted listing (not independently verified).".into()});
        for (k, v) in &self.facts {
            lines.push(format!("{k}: {v}"))
        }
        if self.price_stale() {
            lines.push("Listing/price possibly out of date (older than 30 days).".into());
        }
        lines.push("Asking prices, not sale prices. No media attached.".into());
        if self.needs_lift() {
            lines.push(format!("\n{LIFT_CHECK}\n{OAMTC}"))
        }
        lines.push("\nInspection answers are buyer observations, not confirmed defects:".into());
        for i in 0..self.total() {
            if let Some(c) = self.card_at(i) {
                let answer = self
                    .answers
                    .get(i)
                    .map(|a| match a.answer {
                        Answer::LooksFine => "looks fine",
                        Answer::NotSure => "not sure",
                        Answer::Problem => "problem",
                    })
                    .unwrap_or("not answered");
                lines.push(format!("- [{}] {}: {}", answer, c.id, c.prompt));
            }
        }
        lines.push("\nGeneric checks: project inspection checklist v1 (identity, papers, invoices, odometer).".into());
        match &self.model_checks {
            Some(Coverage::Sourced {
                vehicle,
                source,
                checks,
            }) => {
                lines.push(format!(
                    "Model guide: {vehicle} · {} · checked {} (sourced)",
                    source.title, source.checked
                ));
                for c in checks {
                    lines.push(format!(
                        "{}: {} / {} · {}#page={}",
                        c.id, c.term_de, c.term_en, source.url, c.page
                    ))
                }
            }
            Some(Coverage::Unknown { reason }) => {
                lines.push(format!("Model guide: unknown — {reason}"))
            }
            None => lines.push(
                "Model guide: unknown — legacy inspection; original card order preserved.".into(),
            ),
        }
        lines.push(worksheet::handoff(self));
        lines.join("\n") + "\n"
    }
    fn view(&self) -> Value {
        json!({"car":self,"worksheet":worksheet::calculate(self),"next_card":self.current(),"total_cards":self.total(),"source":"/inspection-guide","price_date":self.price_date().map(|d|d.to_string()),"price_stale":self.price_stale(),"professional_check":self.needs_lift().then(||json!({"text":LIFT_CHECK,"source":OAMTC})),"export_url":format!("/api/cars/{}/handoff",self.id)})
    }
    fn advance(&mut self, action: Action) -> Result<(), Failure> {
        match (self.stage, action) {
            (_, Action::Budget { settings }) => {
                self.finances.settings(settings).map_err(invalid)?
            }
            (_, Action::AddPeer { peer }) if self.example_id.is_none() => {
                self.finances.peer(peer).map_err(invalid)?
            }
            (_, Action::RemovePeer { peer_id }) if self.example_id.is_none() => {
                let i = self
                    .finances
                    .peers
                    .iter()
                    .position(|p| p.id == peer_id)
                    .ok_or_else(|| invalid("Unknown peer ID."))?;
                self.finances.peers.remove(i);
            }
            (_, Action::Estimate { card, estimate }) => {
                if !self.model_cards().iter().any(|c| c.id == card)
                    || !self
                        .answers
                        .iter()
                        .any(|a| a.card == card && a.answer != Answer::LooksFine)
                {
                    return Err(invalid(
                        "Record a model-card problem or uncertain observation before attaching its estimate.",
                    ));
                }
                self.finances.estimate(card, estimate).map_err(invalid)?;
            }
            (_, Action::RemoveEstimate { card }) => {
                self.finances
                    .estimates
                    .remove(&card)
                    .ok_or_else(|| invalid("No estimate for this card."))?;
            }
            (Stage::VisitDecision, Action::Visit) => self.stage = Stage::Inspecting,
            (Stage::VisitDecision, Action::Drop) => self.stage = Stage::Dropped,
            (Stage::Inspecting, Action::Answer { card, answer }) => {
                let expected = self.current().ok_or_else(conflict)?;
                if expected.id != card {
                    return Err(conflict());
                }
                let dealbreaker = expected.dealbreaker;
                self.answers.push(Observation { card, answer });
                if dealbreaker && answer == Answer::Problem {
                    self.stage = Stage::WalkAway;
                } else if self.answers.len() == self.total() {
                    self.stage = Stage::Complete;
                }
            }
            _ => return Err(conflict()),
        }
        self.revision += 1;
        Ok(())
    }
}

// Only tightly bounded vehicle facts may cross the persistence boundary. Full
// listing text, chat, arbitrary model strings, URLs and seller details never do.
fn safe_facts(facts: &[Fact]) -> BTreeMap<String, String> {
    static KM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\A(?:[0-9]{1,6}|[0-9]{1,3}[. ][0-9]{3})\s?km\z").unwrap()
    });
    static ASK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\A(?:[0-9]{1,7}|[0-9]{1,3}(?:[. ][0-9]{3}){1,2})(?:,[0-9]{2})?\s?(?:EUR|€)\z",
        )
        .unwrap()
    });
    const MAKES: &[&str] = &[
        "Volkswagen",
        "VW",
        "Skoda",
        "Škoda",
        "Audi",
        "BMW",
        "Seat",
        "Opel",
        "Ford",
        "Fiat",
        "Alfa Romeo",
        "Mazda",
        "Toyota",
        "Renault",
        "Mercedes-Benz",
        "Honda",
        "Volvo",
        "Kia",
        "Hyundai",
        "Peugeot",
        "Citroën",
        "Suzuki",
    ];
    facts
        .iter()
        .filter_map(|f| {
            let q = f.quote.as_deref()?;
            let ok = match f.field {
                "year" => {
                    q.len() == 4
                        && q.bytes().all(|c| c.is_ascii_digit())
                        && q.parse::<u16>()
                            .is_ok_and(|year| (1886..=2099).contains(&year))
                }
                "make" => MAKES.iter().any(|m| m.to_lowercase() == q.to_lowercase()),
                "km" => KM.is_match(q),
                "price" => ASK.is_match(q),
                _ => false,
            };
            ok.then(|| (f.field.to_owned(), q.to_owned()))
        })
        .collect()
}

pub struct Store {
    db: Surreal<Db>,
    owner: String,
    writes: Mutex<()>,
    previews: Mutex<VecDeque<Pending>>,
    // At most one guide snapshot's index, containing only reviewed guide text.
    scoped_guide: Mutex<Option<(String, Arc<crate::rag::Guide>)>>,
}
struct Pending {
    id: String,
    created: Instant,
    facts: BTreeMap<String, String>,
    coverage: Coverage,
}
const PREVIEW_TTL: Duration = Duration::from_secs(15 * 60);
const PREVIEW_LIMIT: usize = 32;
impl Store {
    pub async fn open(path: &FsPath, owner: String) -> Result<Self> {
        ensure!(
            !owner.is_empty()
                && owner.len() <= 64
                && owner
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
            "DEMO_ACCOUNT must be 1–64 letters, digits, hyphens or underscores"
        );
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let db = Surreal::new::<RocksDb>(path).await.context(
            "Cannot open car database; check permissions and stop any other workbench using it",
        )?;
        db.use_ns("car_agent_at").use_db("inspections").await?;
        db.query("DEFINE TABLE IF NOT EXISTS saved_car SCHEMALESS")
            .await?
            .check()?;
        Ok(Self {
            db,
            owner,
            writes: Mutex::new(()),
            previews: Mutex::new(VecDeque::new()),
            scoped_guide: Mutex::new(None),
        })
    }
    fn key(&self, id: &str) -> String {
        format!("{}:{id}", self.owner)
    }
    pub async fn prepare_preview(&self, facts: &[Fact], coverage: &Coverage) -> String {
        let mut previews = self.previews.lock().await;
        previews.retain(|p| p.created.elapsed() < PREVIEW_TTL);
        if previews.len() >= PREVIEW_LIMIT {
            previews.pop_front();
        }
        let id = Uuid::new_v4().to_string();
        previews.push_back(Pending {
            id: id.clone(),
            created: Instant::now(),
            facts: safe_facts(facts),
            coverage: coverage.clone(),
        });
        id
    }
    async fn save_preview(&self, id: &str, mode: Mode) -> Result<Car, Failure> {
        let mut previews = self.previews.lock().await;
        previews.retain(|p| p.created.elapsed() < PREVIEW_TTL);
        let Some(i) = previews.iter().position(|p| p.id == id) else {
            return Err(failure(
                StatusCode::GONE,
                "Preview expired or already saved. Reopen Cars or extract again.",
            ));
        };
        let p = &previews[i];
        let car = self
            .create(mode, p.facts.clone(), p.coverage.clone(), None)
            .await
            .map_err(storage_error)?;
        previews.remove(i);
        Ok(car)
    }
    async fn create(
        &self,
        mode: Mode,
        facts: BTreeMap<String, String>,
        model_checks: Coverage,
        example_id: Option<&str>,
    ) -> Result<Car> {
        let car = Car {
            schema: 2,
            finances: worksheet::Evidence::from_example(example_id, &model_checks),
            model_checks: Some(model_checks),
            example_id: example_id.map(str::to_owned),
            id: Uuid::new_v4().to_string(),
            mode,
            saved_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)?
                .as_secs()
                .try_into()?,
            facts,
            stage: Stage::VisitDecision,
            answers: vec![],
            revision: 0,
        };
        self.db
            .query(
                "CREATE type::record('saved_car',$key) SET owner=$owner, rev=0, payload=$payload",
            )
            .bind(("key", self.key(&car.id)))
            .bind(("owner", self.owner.clone()))
            .bind(("payload", serde_json::to_string(&car)?))
            .await?
            .check()?;
        Ok(car)
    }
    async fn load(&self, id: &str) -> Result<Option<Car>> {
        let rows: Vec<String> = self
            .db
            .query("SELECT VALUE payload FROM type::record('saved_car',$key)")
            .bind(("key", self.key(id)))
            .await?
            .take(0)?;
        rows.first().map(|s| Self::decode(s)).transpose()
    }
    fn decode(s: &str) -> Result<Car> {
        let c: Car = serde_json::from_str(s)?;
        ensure!(
            matches!(
                (c.schema, c.model_checks.as_ref()),
                (1, None) | (2, Some(_))
            ),
            "Unsupported car schema or missing guide snapshot"
        );
        Ok(c)
    }
    async fn list(&self) -> Result<Vec<Car>> {
        let rows: Vec<String> = self
            .db
            .query("SELECT VALUE payload FROM saved_car WHERE owner=$owner")
            .bind(("owner", self.owner.clone()))
            .await?
            .take(0)?;
        let mut cars = rows
            .iter()
            .map(|s| Self::decode(s))
            .collect::<Result<Vec<_>>>()?;
        cars.sort_by(|a, b| b.saved_at.cmp(&a.saved_at).then_with(|| a.id.cmp(&b.id)));
        Ok(cars)
    }
    async fn update(&self, id: &str, input: Change) -> Result<Value, Failure> {
        let _guard = self.writes.lock().await;
        let mut car = self
            .load(id)
            .await
            .map_err(storage_error)?
            .ok_or_else(missing)?;
        if input.revision != car.revision {
            return Err(conflict());
        }
        car.advance(input.action)?;
        let data = serde_json::to_string(&car).map_err(storage_error)?;
        const UPDATE: &str = "UPDATE type::record('saved_car',$key) SET rev=$next, payload=$payload WHERE rev=$old RETURN VALUE rev";
        let rows: Vec<i64> = self
            .db
            .query(UPDATE)
            .bind(("key", self.key(id)))
            .bind(("next", car.revision))
            .bind(("old", input.revision))
            .bind(("payload", data))
            .await
            .map_err(storage_error)?
            .take(0)
            .map_err(storage_error)?;
        if rows != [car.revision] {
            return Err(conflict());
        }
        Ok(car.view())
    }
}
fn conflict() -> Failure {
    failure(
        StatusCode::CONFLICT,
        "This action is stale or out of order. Reopen the car to see its current card.",
    )
}
fn invalid(message: &'static str) -> Failure {
    failure(StatusCode::UNPROCESSABLE_ENTITY, message)
}
fn missing() -> Failure {
    failure(
        StatusCode::NOT_FOUND,
        "Car not found for this local account.",
    )
}
fn storage_error<E>(_: E) -> Failure {
    failure(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not read or save the car. No progress has been confirmed.",
    )
}
fn store(app: &super::App) -> Result<&Store, Failure> {
    app.cars
        .as_ref()
        .ok_or_else(|| failure(StatusCode::SERVICE_UNAVAILABLE, "Car storage not enabled."))
}
#[derive(Deserialize)]
struct Intake {
    text: String,
    mode: Mode,
}
#[derive(Deserialize)]
struct Change {
    revision: i64,
    #[serde(flatten)]
    action: Action,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Action {
    Visit,
    Drop,
    Answer {
        card: String,
        answer: Answer,
    },
    Budget {
        settings: worksheet::Settings,
    },
    AddPeer {
        peer: worksheet::Peer,
    },
    RemovePeer {
        peer_id: String,
    },
    Estimate {
        card: String,
        estimate: worksheet::Estimate,
    },
    RemoveEstimate {
        card: String,
    },
}

pub fn routes() -> Router<Arc<super::App>> {
    Router::new()
        .route("/api/cars", get(list).post(create))
        .route(
            "/api/cars/from-preview/{id}",
            axum::routing::post(from_preview),
        )
        .route(
            "/api/cars/from-example/{id}",
            axum::routing::post(create_example),
        )
        .route("/api/cars/{id}/handoff", get(export))
        .route("/api/cars/{id}/ask-guide", axum::routing::post(ask_guide))
        .route(
            "/worksheet-fixtures/golf-wien",
            get(worksheet::demo_cost_source),
        )
        .route("/api/cars/{id}/cost/{card}", get(cost_source))
        .route("/api/cars/{id}", get(open).post(change).delete(remove))
        .route(
            "/inspection-guide",
            get(|| async {
                format!(
                    "Project-authored demo checklist v1 · sourced, not official guidance.\n\n{}",
                    CARDS
                        .iter()
                        .map(|c| c.prompt)
                        .collect::<Vec<_>>()
                        .join("\n\n")
                )
            }),
        )
}
async fn create(State(app): Shared, Json(input): Json<Intake>) -> Result<Json<Value>, Failure> {
    let db = store(&app)?;
    if input.text.trim().is_empty() || input.text.chars().count() > 8000 {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            "Enter 1 to 8000 characters of listing text.",
        ));
    }
    let facts = app
        .agents
        .extract(&input.text)
        .await
        .map_err(|e| agent_failure(&e, "Extraction failed. No car was saved."))?;
    Ok(Json(
        db.create(
            input.mode,
            safe_facts(&facts),
            app.model_guides.lookup(&facts),
            None,
        )
        .await
        .map_err(storage_error)?
        .view(),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartExample {}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SavePreview {
    mode: Mode,
}
async fn from_preview(
    State(app): Shared,
    Path(id): Path<String>,
    Json(input): Json<SavePreview>,
) -> Result<Json<Value>, Failure> {
    Ok(Json(
        store(&app)?.save_preview(&id, input.mode).await?.view(),
    ))
}
async fn create_example(
    State(app): Shared,
    Path(id): Path<String>,
    Json(_): Json<StartExample>,
) -> Result<Json<Value>, Failure> {
    let f = SNAPSHOT.iter().find(|f| f.id == id).ok_or_else(missing)?;
    let facts = fixture_facts(f);
    let car = store(&app)?
        .create(
            Mode::Daily,
            safe_facts(&facts),
            app.model_guides.lookup(&facts),
            Some(f.id),
        )
        .await
        .map_err(storage_error)?;
    Ok(Json(car.view()))
}
async fn export(State(app): Shared, Path(id): Path<String>) -> Result<impl IntoResponse, Failure> {
    let car = store(&app)?
        .load(&id)
        .await
        .map_err(storage_error)?
        .ok_or_else(missing)?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"viewing-{}.txt\"", car.id),
            ),
        ],
        car.handoff(),
    ))
}
async fn cost_source(
    State(app): Shared,
    Path((id, card)): Path<(String, String)>,
) -> Result<String, Failure> {
    let c = store(&app)?
        .load(&id)
        .await
        .map_err(storage_error)?
        .ok_or_else(missing)?;
    let e = c.finances.estimates.get(&card).ok_or_else(missing)?;
    Ok(format!(
        "Recorded cost evidence (not independently verified)\n{}\n{}",
        card,
        worksheet::describe_estimate(e)
    ))
}
async fn list(State(app): Shared) -> Result<Json<Value>, Failure> {
    let cars = store(&app)?.list().await.map_err(storage_error)?;
    Ok(Json(
        json!({"cars":cars.iter().map(|c|json!({"id":c.id,"make":c.facts.get("make"),"mode":c.mode,"stage":c.stage,"answered":c.answers.len(),"fictional":c.example_id.is_some()})).collect::<Vec<_>>()}),
    ))
}
async fn ask_guide(
    State(app): Shared,
    Path(id): Path<String>,
    Json(q): Json<super::Question>,
) -> Result<Json<Value>, Failure> {
    let db = store(&app)?;
    let c = db
        .load(&id)
        .await
        .map_err(storage_error)?
        .ok_or_else(missing)?;
    if q.question.trim().is_empty()
        || q.question.chars().count() > 1000
        || !matches!(q.language.as_str(), "en" | "de")
    {
        return Err(invalid("Enter a question and choose en or de."));
    }
    let Some(coverage @ Coverage::Sourced { .. }) = &c.model_checks else {
        return Ok(Json(
            json!({"answer":crate::ai::Answer::unknown("This car has no saved model-guide coverage."),"chat_called":false,"retrieved":[]}),
        ));
    };
    let key = serde_json::to_string(coverage).map_err(storage_error)?;
    let index = {
        let mut slot = db.scoped_guide.lock().await;
        if let Some((old, g)) = slot.as_ref()
            && old == &key
        {
            g.clone()
        } else {
            let g = Arc::new(app.guide.scoped(coverage).ok_or_else(missing)?);
            *slot = Some((key, g.clone()));
            g
        }
    };
    super::answer_index(&app, &index, &q).await
}
async fn open(State(app): Shared, Path(id): Path<String>) -> Result<Json<Value>, Failure> {
    Ok(Json(
        store(&app)?
            .load(&id)
            .await
            .map_err(storage_error)?
            .ok_or_else(missing)?
            .view(),
    ))
}
async fn change(
    State(app): Shared,
    Path(id): Path<String>,
    Json(input): Json<Change>,
) -> Result<Json<Value>, Failure> {
    Ok(Json(store(&app)?.update(&id, input).await?))
}
async fn remove(State(app): Shared, Path(id): Path<String>) -> Result<Json<Value>, Failure> {
    let db = store(&app)?;
    let _guard = db.writes.lock().await;
    db.load(&id)
        .await
        .map_err(storage_error)?
        .ok_or_else(missing)?;
    db.db
        .query("DELETE type::record('saved_car',$key) RETURN NONE")
        .bind(("key", db.key(&id)))
        .await
        .map_err(storage_error)?
        .check()
        .map_err(storage_error)?;
    Ok(Json(json!({"deleted":true})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_record_keeps_its_original_four_card_deck_and_answers() {
        let payload=json!({"schema":1,"id":"old-car","mode":"daily","saved_at":1720000000,"facts":{"make":"VW"},"stage":"inspecting","revision":4,"answers":[{"card":"identity","answer":"looks_fine"},{"card":"papers","answer":"not_sure"},{"card":"invoices","answer":"problem"}]}).to_string();
        let mut c = Store::decode(&payload).unwrap();
        assert_eq!(c.total(), 4);
        assert_eq!(c.current().unwrap().id, "odometer");
        assert!(c.needs_lift());
        c.advance(Action::Answer {
            card: "odometer".into(),
            answer: Answer::LooksFine,
        })
        .unwrap();
        assert!(c.current().is_none());
        assert_eq!(c.answers.len(), 4);
        assert!(c.handoff().contains("legacy inspection"));
        let bad = payload.replace("\"schema\":1", "\"schema\":2");
        assert!(Store::decode(&bad).is_err());
    }
}
