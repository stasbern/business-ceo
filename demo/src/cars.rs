//! Saved inspection v1. A read or transition never invokes Rig or a marketplace.
use super::{Failure, Shared, agent_failure, failure};
use crate::ai::Fact;
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path as FsPath,
    sync::{Arc, LazyLock},
    time::{SystemTime, UNIX_EPOCH},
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
#[derive(Serialize)]
struct Card {
    id: &'static str,
    prompt: &'static str,
    dealbreaker: bool,
}
// Freeze this order and wording for v1. Introduce a new version for a different deck.
const CARDS: [Card; 4] = [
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
}
impl Car {
    fn current(&self) -> Option<&'static Card> {
        (self.stage == Stage::Inspecting)
            .then(|| CARDS.get(self.answers.len()))
            .flatten()
    }
    fn view(&self) -> Value {
        json!({"car":self,"next_card":self.current(),"total_cards":CARDS.len(),"source":"/inspection-guide"})
    }
    fn advance(&mut self, action: Action) -> Result<(), Failure> {
        match (self.stage, action) {
            (Stage::VisitDecision, Action::Visit) => self.stage = Stage::Inspecting,
            (Stage::VisitDecision, Action::Drop) => self.stage = Stage::Dropped,
            (Stage::Inspecting, Action::Answer { card, answer }) => {
                let expected = self.current().ok_or_else(conflict)?;
                if expected.id != card {
                    return Err(conflict());
                }
                self.answers.push(Observation { card, answer });
                if expected.dealbreaker && answer == Answer::Problem {
                    self.stage = Stage::WalkAway;
                } else if self.answers.len() == CARDS.len() {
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
}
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
        })
    }
    fn key(&self, id: &str) -> String {
        format!("{}:{id}", self.owner)
    }
    async fn create(&self, mode: Mode, facts: &[Fact]) -> Result<Car> {
        let car = Car {
            schema: 1,
            id: Uuid::new_v4().to_string(),
            mode,
            saved_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)?
                .as_secs()
                .try_into()?,
            facts: safe_facts(facts),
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
        ensure!(c.schema == 1, "Unsupported car schema");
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
    Answer { card: String, answer: Answer },
}

pub fn routes() -> Router<Arc<super::App>> {
    Router::new()
        .route("/api/cars", get(list).post(create))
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
        db.create(input.mode, &facts)
            .await
            .map_err(storage_error)?
            .view(),
    ))
}
async fn list(State(app): Shared) -> Result<Json<Value>, Failure> {
    let cars = store(&app)?.list().await.map_err(storage_error)?;
    Ok(Json(
        json!({"cars":cars.iter().map(|c|json!({"id":c.id,"make":c.facts.get("make"),"mode":c.mode,"stage":c.stage,"answered":c.answers.len()})).collect::<Vec<_>>()}),
    ))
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
