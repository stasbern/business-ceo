//! A first service after buying a used car, as one box per task. Condition tasks are decided
//! by looking (Good / Needs work / Not sure); interval tasks by when they were last done,
//! from the service book (an unknown history counts as due, or "find out" for a timing belt).
//! A task that is to do gets its parts from the parts assistant, a how-to video search and a
//! step-by-step guide from the workshop manual, the same as any parts question or repair.
use super::{Buyer, Failure, failure};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::Datelike;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Decided by the buyer's look: good, needs work, not sure.
    Check,
    /// Decided by when it was last done; `find_out` when an unknown history must not be guessed.
    Interval {
        km: Option<u64>,
        months: Option<u32>,
        find_out: bool,
    },
}
#[derive(Clone, Copy, PartialEq)]
pub enum Only {
    Any,
    /// Not on an electric car.
    Engine,
    Diesel,
    Petrol,
    Automatic,
}
pub struct Task {
    pub id: &'static str,
    pub title: &'static str,
    pub kind: Kind,
    pub only: Only,
    /// How to check it, or what decides when it is due.
    pub how: &'static [&'static str],
    /// The question for the parts assistant when it is to do.
    pub parts: Option<&'static str>,
    /// The repair-guide topic for the workshop manual.
    pub manual: Option<&'static str>,
    /// The job for the how-to video search.
    pub video: &'static str,
}

const fn every(km: u64, months: u32) -> Kind {
    Kind::Interval {
        km: Some(km),
        months: Some(months),
        find_out: false,
    }
}
pub const TASKS: &[Task] = &[
    Task {
        id: "oil",
        title: "Engine oil and oil filter",
        kind: every(15_000, 12),
        only: Only::Engine,
        how: &[
            "Due every 15,000 km or 12 months, whichever comes first (some long-life services allow up to 30,000 km or 2 years: see the service book).",
            "Old oil can look clean, so go by the date and km in the service book, not the dipstick colour.",
            "With an unknown history, change it now: it is cheap and gives you a known start.",
        ],
        parts: Some("oil filter, drain plug seal and the engine oil specification"),
        manual: Some("engine oil and oil filter change"),
        video: "engine oil and oil filter change",
    },
    Task {
        id: "air_filter",
        title: "Air filter",
        kind: Kind::Check,
        only: Only::Engine,
        how: &[
            "Open the airbox (clips or a few screws) and take out the element.",
            "Good: pleats light grey, you can see light through them.",
            "Needs work: dark, clogged, oily, wet or damaged, or no record of a change in the last 30,000 km.",
        ],
        parts: Some("air filter"),
        manual: Some("air filter element replacing"),
        video: "air filter replacement",
    },
    Task {
        id: "cabin_filter",
        title: "Cabin (pollen) filter",
        kind: every(15_000, 12),
        only: Only::Any,
        how: &[
            "Due every 15,000 km or 12 months.",
            "Signs it is overdue: musty smell, weak fan, misting windows.",
        ],
        parts: Some("cabin filter (pollen filter, activated carbon)"),
        manual: Some("dust and pollen filter replacing"),
        video: "cabin pollen filter replacement",
    },
    Task {
        id: "brakes",
        title: "Brakes: pads, discs and rear shoes",
        kind: Kind::Check,
        only: Only::Any,
        how: &[
            "Look through the wheel spokes at the front (and rear) pads: at least 3 mm of friction material is good.",
            "Discs: smooth, no deep grooves, no thick rust edge or step at the outer rim.",
            "Rear drums, if fitted: the shoes need the drum off; at least 2 mm lining is good.",
            "Brake hoses: no cracks, bulges or wet spots. The car pulls straight and does not judder when braking.",
        ],
        parts: Some("front brake pads and front brake discs"),
        manual: Some("front brake pads replacing"),
        video: "front brake pads and discs replacement",
    },
    Task {
        id: "brake_fluid",
        title: "Brake fluid",
        kind: Kind::Interval {
            km: None,
            months: Some(24),
            find_out: false,
        },
        only: Only::Any,
        how: &[
            "Due every 2 years whatever the mileage: brake fluid takes up water you cannot see.",
            "With an unknown history, change it now.",
        ],
        parts: Some("brake fluid (DOT 4) specification and quantity"),
        manual: Some("brake fluid change bleeding brake system"),
        video: "brake fluid change bleeding",
    },
    Task {
        id: "fluids",
        title: "Coolant, washer and other fluid levels",
        kind: Kind::Check,
        only: Only::Any,
        how: &[
            "Engine cold: coolant between MIN and MAX, the maker's colour, no oil film or brown sludge.",
            "Brake fluid between the marks on the reservoir (a low level can mean worn pads or a leak).",
            "Washer fluid full, with antifreeze in winter.",
            "Needs work: a level below MIN, a wrong colour or a level that keeps dropping.",
        ],
        parts: Some("coolant (antifreeze) specification and quantity"),
        manual: Some("coolant draining and filling"),
        video: "coolant level check and top up",
    },
    Task {
        id: "tyres",
        title: "Tyres and wheels",
        kind: Kind::Check,
        only: Only::Any,
        how: &[
            "Tread: at least 3 mm on summer tyres (1.6 mm is the legal minimum); winter tyres need at least 4 mm to count as winter tyres in Austria.",
            "Age: the DOT code on the sidewall ends in week and year (e.g. 2319 = week 23 of 2019); replace tyres older than about 6 years.",
            "No cracks, bulges or uneven wear; pressures as on the door-pillar sticker.",
        ],
        parts: None,
        manual: Some("wheels and tyres wheel bolt tightening torque"),
        video: "how to check tyre tread depth and DOT age",
    },
    Task {
        id: "battery",
        title: "Battery",
        kind: Kind::Check,
        only: Only::Any,
        how: &[
            "The engine starts at once, without a slow crank.",
            "With a multimeter, engine off for an hour: 12.5 V or more is good, below 12.2 V is weak.",
            "Terminals clean and tight; the date on the case under about 5 years.",
        ],
        parts: Some("battery (capacity, AGM or EFB, start-stop)"),
        manual: Some("battery removing and installing"),
        video: "car battery test with multimeter and replacement",
    },
    Task {
        id: "lights_wipers",
        title: "Lights and wipers",
        kind: Kind::Check,
        only: Only::Any,
        how: &[
            "All lights work: dipped and main beam, indicators, brake lights (ask someone to look), reverse, fog, number plate.",
            "Wipers clear the screen without streaks; the rubber is not cracked.",
        ],
        parts: Some("front wiper blades and headlight bulbs"),
        manual: Some("wiper blades replacing"),
        video: "wiper blades replacement",
    },
    Task {
        id: "underbody",
        title: "Leaks, suspension and exhaust",
        kind: Kind::Check,
        only: Only::Any,
        how: &[
            "Look under the car on level ground: no fresh drips of oil, coolant or gearbox oil.",
            "Drive-shaft boots behind the front wheels whole, no grease spray around them.",
            "No knocking over bumps; exhaust without holes or loud blowing.",
            "Needs work here usually means a workshop look to find the source.",
        ],
        parts: None,
        manual: None,
        video: "car underbody inspection leaks suspension",
    },
    Task {
        id: "aux_belt",
        title: "Auxiliary drive belt",
        kind: Kind::Check,
        only: Only::Engine,
        how: &[
            "Engine off: look along the ribbed belt for cracks across the ribs, fraying or glazing.",
            "Engine running: no squeal, the tensioner does not jump.",
        ],
        parts: Some("auxiliary drive belt (ribbed V-belt) and tensioner"),
        manual: Some("ribbed belt removing and installing"),
        video: "serpentine belt replacement",
    },
    Task {
        id: "spark_plugs",
        title: "Spark plugs",
        kind: every(60_000, 48),
        only: Only::Petrol,
        how: &[
            "Typically every 60,000 km or 4 years; the service book has the exact interval for this engine.",
            "Signs: misfires, rough idle, hard starting.",
        ],
        parts: Some("spark plugs"),
        manual: Some("spark plugs removing and installing"),
        video: "spark plugs replacement",
    },
    Task {
        id: "fuel_filter",
        title: "Diesel fuel filter",
        kind: every(60_000, 48),
        only: Only::Diesel,
        how: &[
            "Typically every 60,000 km; the service book has the exact interval.",
            "An old filter causes hard starting and power loss, and water in it can damage the injection pump.",
        ],
        parts: Some("diesel fuel filter"),
        manual: Some("fuel filter replacing diesel"),
        video: "diesel fuel filter replacement",
    },
    Task {
        id: "timing_belt",
        title: "Timing belt and water pump",
        kind: Kind::Interval {
            km: Some(120_000),
            months: Some(60),
            find_out: true,
        },
        only: Only::Engine,
        how: &[
            "Only for engines with a timing belt: a timing chain has no fixed interval (mark Not applicable).",
            "Intervals range from about 120,000 km or 5 years to over 200,000 km depending on the engine; the service book or a workshop has this engine's figure. Due is worked out with the shorter one.",
            "Do not guess an unknown history: a broken belt usually wrecks the engine. Ask the seller for the invoice or have a workshop check.",
        ],
        parts: Some("timing belt kit with tensioner, idler and water pump"),
        manual: Some("toothed belt removing and installing"),
        video: "timing belt and water pump replacement",
    },
    Task {
        id: "gearbox_oil",
        title: "Automatic or DSG gearbox oil",
        kind: every(60_000, 72),
        only: Only::Automatic,
        how: &[
            "Wet-clutch DSG (6-speed, 7-speed DQ381) and most automatics: typically every 60,000 km.",
            "The dry 7-speed DSG (DQ200) has no oil change: mark Not applicable.",
            "Signs: jerky shifts, slipping, a warning light.",
        ],
        parts: Some("automatic gearbox oil and filter"),
        manual: Some("automatic gearbox oil change"),
        video: "DSG gearbox oil change",
    },
];

fn applies(t: &Task, fuel: &str, gearbox: &str) -> bool {
    let electric = fuel.contains("electric");
    match t.only {
        Only::Any => true,
        Only::Engine => !electric,
        // An unknown fuel shows both, so nothing is hidden by a missing fact.
        Only::Diesel => fuel.contains("diesel") || fuel.is_empty(),
        Only::Petrol => fuel.contains("petrol") || fuel.contains("hybrid") || fuel.is_empty(),
        Only::Automatic => gearbox != "manual" && !electric,
    }
}

/// "2024-03" → months since year 0.
fn month(s: &str) -> Option<i64> {
    let (y, m) = s.split_once('-')?;
    let (y, m): (i64, i64) = (y.parse().ok()?, m.parse().ok()?);
    ((1950..=2100).contains(&y) && (1..=12).contains(&m)).then_some(y * 12 + m - 1)
}
fn month_text(n: i64) -> String {
    format!("{:02}/{}", n % 12 + 1, n / 12)
}

/// Where a task stands: open, done, todo, workshop, find_out or na; with a short note.
pub fn state(t: &Task, a: &Value, car_km: Option<u64>, today: i64) -> (&'static str, String) {
    let status = a["status"].as_str().unwrap_or_default();
    match (t.kind, status) {
        (_, "na") => ("na", "Not applicable to this car.".into()),
        (Kind::Check, "good") => ("done", "Checked: good.".into()),
        (Kind::Check, "needs") => ("todo", "Needs work.".into()),
        (Kind::Check, "unsure") => (
            "workshop",
            "Not sure: have a workshop look at the next visit.".into(),
        ),
        (Kind::Interval { .. }, "never") => ("todo", "Never done: do it now.".into()),
        (Kind::Interval { find_out: true, .. }, "unknown") => (
            "find_out",
            "Unknown history: ask the seller for the invoice or have a workshop check before driving far."
                .into(),
        ),
        (Kind::Interval { .. }, "unknown") => (
            "todo",
            "Unknown history: do it now as a known start.".into(),
        ),
        (Kind::Interval { km, months, .. }, "done") => {
            let last_km = a["km"].as_u64();
            let last = a["date"].as_str().and_then(month);
            let mut due = vec![];
            let mut next = vec![];
            if let (Some(every), Some(done)) = (km, last_km) {
                match car_km {
                    Some(now) if now >= done + every => due.push(format!("{} km since", now - done)),
                    _ => next.push(format!("{} km", done + every)),
                }
            }
            if let (Some(every), Some(done)) = (months, last) {
                if today >= done + i64::from(every) {
                    due.push(format!("last done {}", month_text(done)));
                } else {
                    next.push(month_text(done + i64::from(every)));
                }
            }
            if !due.is_empty() {
                ("todo", format!("Due: {}.", due.join(", ")))
            } else if !next.is_empty() {
                ("done", format!("Next due at {}.", next.join(" or ")))
            } else {
                (
                    "open",
                    "Add the km or the month it was last done.".into(),
                )
            }
        }
        _ => ("open", String::new()),
    }
}

/// The service boxes for one saved car, with the buyer's answers and where each stands.
pub fn view(facts: &[(&str, &str)], answers: &Value) -> Value {
    let fact = |f: &str| {
        facts
            .iter()
            .rev()
            .find(|(k, _)| *k == f)
            .map(|(_, v)| v.to_lowercase())
            .unwrap_or_default()
    };
    let (fuel, gearbox) = (fact("fuel"), fact("gearbox"));
    let car_km = fact("km").parse::<u64>().ok();
    let now = chrono::Utc::now().date_naive();
    let today = i64::from(now.year()) * 12 + i64::from(now.month0());
    let tasks: Vec<Value> = TASKS
        .iter()
        .filter(|t| applies(t, &fuel, &gearbox))
        .map(|t| {
            let a = &answers[t.id];
            let (state, note) = state(t, a, car_km, today);
            json!({
                "id": t.id, "title": t.title,
                "kind": if matches!(t.kind, Kind::Check) { "check" } else { "interval" },
                "how": t.how, "parts": t.parts, "manual": t.manual, "video": t.video,
                "answer": if a.is_object() { a.clone() } else { Value::Null },
                "state": state, "note": note,
            })
        })
        .collect();
    json!({"tasks": tasks, "km": car_km})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Answer {
    task: String,
    status: String,
    #[serde(default)]
    km: Option<u64>,
    #[serde(default)]
    date: Option<String>,
}

/// Saves one answer for one task of this car.
pub(super) async fn answer(
    State(b): State<Arc<Buyer>>,
    Path(key): Path<String>,
    Json(a): Json<Answer>,
) -> Result<Json<Value>, Failure> {
    let bad = |m: &'static str| failure(StatusCode::BAD_REQUEST, m);
    let Some(task) = TASKS.iter().find(|t| t.id == a.task) else {
        return Err(bad("Unknown service task."));
    };
    let check = matches!(task.kind, Kind::Check);
    let allowed: &[&str] = if check {
        &["good", "needs", "unsure", "na", "clear"]
    } else {
        &["done", "unknown", "never", "na", "clear"]
    };
    if !allowed.contains(&a.status.as_str()) {
        return Err(bad("That answer does not fit this task."));
    }
    let date = match a.date.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => {
            let now = chrono::Utc::now().date_naive();
            let today = i64::from(now.year()) * 12 + i64::from(now.month0());
            match month(d) {
                Some(m) if m <= today => Some(d.to_owned()),
                _ => {
                    return Err(bad(
                        "Give the month it was done as YYYY-MM, not in the future.",
                    ));
                }
            }
        }
        None => None,
    };
    if a.km.is_some_and(|k| k > 2_000_000) {
        return Err(bad("Give the odometer reading in km."));
    }
    if a.status == "done" && a.km.is_none() && date.is_none() {
        return Err(bad("Give the km or the month it was last done."));
    }
    let stored = (a.status != "clear").then(|| {
        json!({"status": a.status, "km": if a.status == "done" { json!(a.km) } else { Value::Null },
               "date": if a.status == "done" { json!(date) } else { Value::Null },
               "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)})
    });
    b.kb.set_service_answer(&key, task.id, stored)
        .await
        .map_err(|e| {
            eprintln!("Service answer: {e:#}");
            failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The service answer could not be saved.",
            )
        })?;
    super::garage::shaped_for(&b, &key).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str) -> &'static Task {
        TASKS.iter().find(|t| t.id == id).unwrap()
    }
    const NOV_2026: i64 = 2026 * 12 + 10;

    #[test]
    fn checks_follow_the_buyers_look() {
        let s = |st: &str| state(task("brakes"), &json!({"status": st}), None, NOV_2026).0;
        assert_eq!(
            (s("good"), s("needs"), s("unsure"), s("na"), s("")),
            ("done", "todo", "workshop", "na", "open")
        );
    }

    #[test]
    fn interval_tasks_are_due_by_km_or_by_time_and_an_unknown_history_is_due() {
        let oil = task("oil");
        let at = |a: Value, km: Option<u64>| state(oil, &a, km, NOV_2026);
        assert_eq!(
            at(json!({"status": "done", "km": 150_000}), Some(167_000)).0,
            "todo",
            "17,000 km since"
        );
        let (s, note) = at(
            json!({"status": "done", "km": 160_000, "date": "2026-06"}),
            Some(167_000),
        );
        assert_eq!(s, "done");
        assert_eq!(note, "Next due at 175000 km or 06/2027.");
        assert_eq!(
            at(json!({"status": "done", "date": "2025-09"}), None).0,
            "todo",
            "14 months since"
        );
        assert_eq!(at(json!({"status": "unknown"}), None).0, "todo");
        assert_eq!(at(json!({"status": "never"}), None).0, "todo");
        // Brake fluid goes by time only, whatever the km.
        assert_eq!(
            state(
                task("brake_fluid"),
                &json!({"status": "done", "km": 1, "date": "2025-01"}),
                Some(900_000),
                NOV_2026
            )
            .0,
            "done"
        );
        // A timing belt is never guessed.
        assert_eq!(
            state(
                task("timing_belt"),
                &json!({"status": "unknown"}),
                None,
                NOV_2026
            )
            .0,
            "find_out"
        );
    }

    #[test]
    fn tasks_fit_the_engine_and_gearbox() {
        let ids = |fuel: &str, gearbox: &str| -> Vec<&str> {
            TASKS
                .iter()
                .filter(|t| applies(t, fuel, gearbox))
                .map(|t| t.id)
                .collect()
        };
        let diesel = ids("diesel", "manual");
        assert!(
            diesel.contains(&"fuel_filter")
                && !diesel.contains(&"spark_plugs")
                && !diesel.contains(&"gearbox_oil")
        );
        let petrol_dsg = ids("petrol", "automatic");
        assert!(
            petrol_dsg.contains(&"spark_plugs")
                && petrol_dsg.contains(&"gearbox_oil")
                && !petrol_dsg.contains(&"fuel_filter")
        );
        let ev = ids("electric", "automatic");
        assert!(!ev.contains(&"oil") && ev.contains(&"brakes") && !ev.contains(&"gearbox_oil"));
    }
}
