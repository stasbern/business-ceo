//! Read-only snapshot preparation. The two lookups share no model or marketplace calls.
use super::Shared;
use crate::model_guides::{Coverage, fixture_facts};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use car_buying_agent_at::{
    MIN_COMPARABLES, MaybeReason, Mode, NoReason, PricePosition, VisitVerdict,
    snapshot::{Fixture, SNAPSHOT, SNAPSHOT_DATE},
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use std::collections::BTreeMap;
use std::time::SystemTime;

const BASIS: &str = "Asking prices, not sale prices.";

#[derive(Serialize)]
struct PriceRange {
    position: &'static str,
    low_eur: u32,
    high_eur: u32,
}

#[derive(Serialize)]
pub(super) struct Example {
    id: &'static str,
    title: &'static str,
    asking_eur: u32,
    sample_size: usize,
    comparison: Option<PriceRange>,
    price_note: &'static str,
    price_label: &'static str,
    verdict: &'static str,
    reason: String,
    peers: &'static [(&'static str, u32)],
    source: String,
}

impl Example {
    fn from_fixture(f: &'static Fixture) -> Self {
        let screen = f.screen(Mode::Daily, || ());
        let (position, price_note) = match screen.price_position {
            PricePosition::NotEnoughData => (None, "Not enough data to judge the price."),
            PricePosition::MissingListingPrice => (None, "The listing has no quoted asking price."),
            PricePosition::BelowRange => (Some("below"), "Below the sample range."),
            PricePosition::WithinRange => (Some("within"), "Within the sample range."),
            PricePosition::AboveRange => (Some("above"), "Above the sample range."),
        };
        // The domain result controls whether a range may be published. Never infer
        // a price position in the web layer just because there are some prices.
        let comparison = position.and_then(|position| {
            let prices = f.peers.iter().map(|&(_, price)| price);
            Some(PriceRange {
                position,
                low_eur: prices.clone().min()?,
                high_eur: prices.max()?,
            })
        });
        let (verdict, reason) = match screen.visit {
            VisitVerdict::Yes => ("yes", "The key facts are present in this example, with no annotated walk-away fault or unexplained premium.".into()),
            VisitVerdict::Maybe(MaybeReason::TooFewComparables) => ("maybe", format!("Only {} comparable cars; the rule needs at least {MIN_COMPARABLES} to judge the asking price.", screen.sample_size)),
            VisitVerdict::Maybe(MaybeReason::MissingKeyFacts) => ("maybe", "Key listing facts are missing.".into()),
            VisitVerdict::No(NoReason::UnexplainedPremium) => ("no", "The seller asks more than every comparable in the sample and the listing gives no reason for the premium.".into()),
            VisitVerdict::No(NoReason::VisibleWalkAway) => ("no", "The example identifies a walk-away fault in the listing.".into()),
        };
        Self {
            id: f.id,
            title: f.title,
            asking_eur: f.asking_eur,
            sample_size: screen.sample_size,
            price_label: if comparison.is_some() {
                "sourced"
            } else {
                "unknown"
            },
            comparison,
            price_note,
            verdict,
            reason,
            peers: f.peers,
            source: format!("/example-sources/{}", f.id),
        }
    }
}

#[derive(Serialize)]
pub(super) struct FrozenMarket {
    synthetic: bool,
    snapshot_date: &'static str,
    possibly_out_of_date: bool,
    price_basis: &'static str,
    cases: Vec<PreparedExample>,
}

#[derive(Serialize)]
struct PreparedExample {
    #[serde(flatten)]
    market: Example,
    model_checks: Coverage,
}

async fn parallel_evidence<M: Send + 'static, G: Send + 'static>(
    market: impl FnOnce() -> M + Send + 'static,
    guides: impl FnOnce() -> G + Send + 'static,
) -> Result<(M, G), StatusCode> {
    tokio::try_join!(
        tokio::task::spawn_blocking(market),
        tokio::task::spawn_blocking(guides)
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn stale_on(today: NaiveDate) -> Result<bool, StatusCode> {
    let date = SNAPSHOT_DATE
        .parse::<NaiveDate>()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(crate::possibly_stale_on(date, today))
}
fn stale_now() -> Result<bool, StatusCode> {
    stale_on(DateTime::<Utc>::from(SystemTime::now()).date_naive())
}

pub(super) async fn examples(State(app): Shared) -> Result<Json<FrozenMarket>, StatusCode> {
    let catalog = app.model_guides.clone();
    let (market, mut guides) = parallel_evidence(
        || {
            SNAPSHOT
                .iter()
                .map(Example::from_fixture)
                .collect::<Vec<_>>()
        },
        move || {
            SNAPSHOT
                .iter()
                .map(|f| (f.id, catalog.lookup(&fixture_facts(f))))
                .collect::<BTreeMap<_, _>>()
        },
    )
    .await?;
    let cases = market
        .into_iter()
        .map(|market| {
            let model_checks = guides
                .remove(market.id)
                .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
            Ok(PreparedExample {
                market,
                model_checks,
            })
        })
        .collect::<Result<_, StatusCode>>()?;
    Ok(Json(FrozenMarket {
        synthetic: true,
        snapshot_date: SNAPSHOT_DATE,
        possibly_out_of_date: stale_now()?,
        price_basis: BASIS,
        cases,
    }))
}

pub(super) async fn source(Path(id): Path<String>) -> Result<String, StatusCode> {
    let f = SNAPSHOT
        .iter()
        .find(|f| f.id == id)
        .ok_or(StatusCode::NOT_FOUND)?;
    let stale = if stale_now()? {
        " · possibly out of date"
    } else {
        ""
    };
    let peers = f
        .peers
        .iter()
        .map(|(id, price)| format!("{id}: {price} EUR"))
        .collect::<Vec<_>>()
        .join("\n");
    let signals = f.signals();
    Ok(format!(
        "Fictional snapshot · {} · {SNAPSHOT_DATE}{stale}\nProject-authored example, not Austrian market evidence. {BASIS}\n\nDE: {}\nEN: {}\n\nComparable cars (same model and generation; distinct IDs; subject excluded):\n{peers}\n\nHand-annotated rule inputs, not model findings:\nOther key facts missing: {}\nVisible walk-away fault: {}\nExplained premium: {}\n",
        f.title,
        f.listing_de,
        f.listing_en,
        signals.other_key_facts_missing,
        signals.visible_walk_away,
        signals.premium_explained_in_listing
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn both_evidence_workers_start_before_either_must_finish() {
        use std::{sync::mpsc::channel, time::Duration};
        let (a, ar) = channel();
        let (b, br) = channel();
        let pair = parallel_evidence(
            move || {
                a.send("market").unwrap();
                br.recv_timeout(Duration::from_secs(3))
            },
            move || {
                b.send("guide").unwrap();
                ar.recv_timeout(Duration::from_secs(3))
            },
        )
        .await
        .unwrap();
        assert_eq!((pair.0.unwrap(), pair.1.unwrap()), ("guide", "market"));
    }

    #[test]
    fn snapshot_age_warning_starts_on_day_31_not_day_30() {
        let day: NaiveDate = SNAPSHOT_DATE.parse().unwrap();
        assert!(!stale_on(day + chrono::Days::new(30)).unwrap());
        assert!(stale_on(day + chrono::Days::new(31)).unwrap());
    }
}
