use std::collections::HashSet;

use car_buying_agent_at::snapshot::{SNAPSHOT, SNAPSHOT_DATE};
use car_buying_agent_at::{MaybeReason, Mode, NoReason, PricePosition, VisitVerdict};

#[test]
fn frozen_inputs_have_distinct_vehicles_and_matching_listing_prices() {
    assert_eq!(SNAPSHOT_DATE, "2026-11-28");
    let mut ids = HashSet::new();
    for case in &SNAPSHOT {
        assert!(ids.insert(case.id));
        for &(field, quote) in case.fact_quotes {
            assert!(
                !quote.is_empty() && case.listing_de.contains(quote),
                "{}: {field}",
                case.id
            );
        }
        assert!(
            case.listing_de
                .contains(&format!("Preis: {} EUR.", case.asking_eur))
        );
        for &(id, _) in case.peers {
            assert!(ids.insert(id), "repeated fixture vehicle: {id}");
        }
    }
}

#[test]
fn daily_snapshot_returns_yes_maybe_no_without_ever_running_scoring() {
    let expected = [
        (
            "golf-wien",
            5,
            PricePosition::WithinRange,
            VisitVerdict::Yes,
        ),
        (
            "alfa-graz",
            3,
            PricePosition::NotEnoughData,
            VisitVerdict::Maybe(MaybeReason::TooFewComparables),
        ),
        (
            "mx5-linz",
            5,
            PricePosition::AboveRange,
            VisitVerdict::No(NoReason::UnexplainedPremium),
        ),
    ];
    for (case, (id, count, position, visit)) in SNAPSHOT.iter().zip(expected) {
        let result = case.screen::<()>(Mode::Daily, || panic!("daily invoked the score node"));
        assert_eq!(case.id, id);
        assert_eq!(result.sample_size, count, "{id}");
        assert_eq!(result.price_position, position, "{id}");
        assert_eq!(result.visit, visit, "{id}");
        assert_eq!(result.modifiability, None, "{id}");
    }
}

#[test]
fn same_listing_in_mod_mode_runs_the_node_once_without_changing_the_verdict() {
    let case = &SNAPSHOT[0];
    let mut calls = 0;
    let result = case.screen(Mode::Mod, || {
        calls += 1;
        "scorer test double"
    });
    assert_eq!(calls, 1);
    assert_eq!(result.modifiability, Some("scorer test double"));
    assert_eq!(result.visit, VisitVerdict::Yes);
}
