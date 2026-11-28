//! Read-only demo endpoints. No app state, user listing, provider, or marketplace is an input.
use axum::{Json, extract::Path, http::StatusCode};
use car_buying_agent_at::{
    MIN_COMPARABLES, MaybeReason, Mode, NoReason, PricePosition, VisitVerdict,
    snapshot::{Fixture, SNAPSHOT, SNAPSHOT_DATE},
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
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
    cases: Vec<Example>,
}

fn stale_on(today: NaiveDate) -> Result<bool, StatusCode> {
    let date = SNAPSHOT_DATE
        .parse::<NaiveDate>()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((today - date).num_days() > 30)
}
fn stale_now() -> Result<bool, StatusCode> {
    stale_on(DateTime::<Utc>::from(SystemTime::now()).date_naive())
}

pub(super) async fn examples() -> Result<Json<FrozenMarket>, StatusCode> {
    Ok(Json(FrozenMarket {
        synthetic: true,
        snapshot_date: SNAPSHOT_DATE,
        possibly_out_of_date: stale_now()?,
        price_basis: BASIS,
        cases: SNAPSHOT.iter().map(Example::from_fixture).collect(),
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

    #[test]
    fn snapshot_age_warning_starts_on_day_31_not_day_30() {
        let day: NaiveDate = SNAPSHOT_DATE.parse().unwrap();
        assert!(!stale_on(day + chrono::Days::new(30)).unwrap());
        assert!(stale_on(day + chrono::Days::new(31)).unwrap());
    }
}
