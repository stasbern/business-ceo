//! Offline Step 1 rules. Inputs are normalized evidence, not free-form listing text.

// Explicit example data; normal listing screening never searches or selects it.
#[path = "../fixtures/step1.rs"]
pub mod snapshot;

pub const MIN_COMPARABLES: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Daily,
    Mod,
}

#[derive(Debug, Clone, Copy)]
pub struct ListingSignals {
    pub asking_cents: Option<u64>,
    /// Missing key facts other than the price (which is checked separately).
    pub other_key_facts_missing: bool,
    pub visible_walk_away: bool,
    pub premium_explained_in_listing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PricePosition {
    NotEnoughData,
    MissingListingPrice,
    BelowRange,
    WithinRange,
    AboveRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoReason {
    VisibleWalkAway,
    UnexplainedPremium,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaybeReason {
    MissingKeyFacts,
    TooFewComparables,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisitVerdict {
    No(NoReason),
    Maybe(MaybeReason),
    Yes,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Screening<T> {
    pub sample_size: usize,
    pub price_position: PricePosition,
    pub visit: VisitVerdict,
    pub modifiability: Option<T>,
}

fn price_position(asking_cents: Option<u64>, comparable_asks_cents: &[u64]) -> PricePosition {
    if comparable_asks_cents.len() < MIN_COMPARABLES {
        return PricePosition::NotEnoughData;
    }
    let Some(asking) = asking_cents else {
        return PricePosition::MissingListingPrice;
    };
    if comparable_asks_cents.iter().all(|&price| asking > price) {
        PricePosition::AboveRange
    } else if comparable_asks_cents.iter().all(|&price| asking < price) {
        PricePosition::BelowRange
    } else {
        PricePosition::WithinRange
    }
}

/// Apply the S1-3a and S1-7 rules; run the supplied scoring node only in Mod mode.
/// The caller supplies one EUR asking price per distinct comparable car (not the subject).
/// Selecting tiers, matching duplicate vehicles and extracting signals belong upstream.
pub fn screen_listing<T>(
    mode: Mode,
    listing: ListingSignals,
    comparable_asks_cents: &[u64],
    score_mod: impl FnOnce() -> T,
) -> Screening<T> {
    let position = price_position(listing.asking_cents, comparable_asks_cents);
    let modifiability = match mode {
        Mode::Daily => None,
        Mode::Mod => Some(score_mod()),
    };
    let visit = if listing.visible_walk_away {
        VisitVerdict::No(NoReason::VisibleWalkAway)
    } else if position == PricePosition::AboveRange && !listing.premium_explained_in_listing {
        VisitVerdict::No(NoReason::UnexplainedPremium)
    } else if listing.asking_cents.is_none() || listing.other_key_facts_missing {
        VisitVerdict::Maybe(MaybeReason::MissingKeyFacts)
    } else if position == PricePosition::NotEnoughData {
        VisitVerdict::Maybe(MaybeReason::TooFewComparables)
    } else {
        VisitVerdict::Yes
    };
    Screening {
        sample_size: comparable_asks_cents.len(),
        price_position: position,
        visit,
        modifiability,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASKS: [u64; 5] = [120, 80, 90, 150, 100];
    const COMPLETE: ListingSignals = ListingSignals {
        asking_cents: Some(100),
        other_key_facts_missing: false,
        visible_walk_away: false,
        premium_explained_in_listing: false,
    };

    fn daily(listing: ListingSignals, asks: &[u64]) -> Screening<()> {
        screen_listing(Mode::Daily, listing, asks, || panic!("daily ran scoring"))
    }

    #[test]
    fn zero_through_four_comparables_never_produce_a_position() {
        for size in 0..5 {
            for asking in [1, 200] {
                let listing = ListingSignals {
                    asking_cents: Some(asking),
                    ..COMPLETE
                };
                let result = daily(listing, &ASKS[..size]);
                assert_eq!(result.sample_size, size);
                assert_eq!(result.price_position, PricePosition::NotEnoughData);
                assert_eq!(
                    result.visit,
                    VisitVerdict::Maybe(MaybeReason::TooFewComparables)
                );
            }
        }
    }

    #[test]
    fn five_comparables_allow_a_position_with_inclusive_endpoints() {
        use PricePosition::*;
        for (price, expected) in [
            (79, BelowRange),
            (80, WithinRange),
            (100, WithinRange),
            (150, WithinRange),
            (151, AboveRange),
        ] {
            assert_eq!(price_position(Some(price), &ASKS), expected);
        }
    }

    #[test]
    fn missing_price_is_not_zero_and_missing_facts_are_not_a_yes() {
        let no_price = daily(
            ListingSignals {
                asking_cents: None,
                ..COMPLETE
            },
            &ASKS,
        );
        assert_eq!(no_price.price_position, PricePosition::MissingListingPrice);
        assert_eq!(
            no_price.visit,
            VisitVerdict::Maybe(MaybeReason::MissingKeyFacts)
        );
        let incomplete = ListingSignals {
            other_key_facts_missing: true,
            ..COMPLETE
        };
        assert_eq!(
            daily(incomplete, &ASKS).visit,
            VisitVerdict::Maybe(MaybeReason::MissingKeyFacts)
        );
    }

    #[test]
    fn evidenced_stop_takes_precedence_over_uncertainty() {
        let listing = ListingSignals {
            asking_cents: None,
            visible_walk_away: true,
            ..COMPLETE
        };
        assert_eq!(
            daily(listing, &[]).visit,
            VisitVerdict::No(NoReason::VisibleWalkAway)
        );
    }

    #[test]
    fn unexplained_premium_is_no_even_with_another_fact_missing() {
        let listing = ListingSignals {
            asking_cents: Some(151),
            other_key_facts_missing: true,
            ..COMPLETE
        };
        assert_eq!(
            daily(listing, &ASKS).visit,
            VisitVerdict::No(NoReason::UnexplainedPremium)
        );
    }

    #[test]
    fn an_explained_premium_is_not_automatically_a_no() {
        let listing = ListingSignals {
            asking_cents: Some(151),
            premium_explained_in_listing: true,
            ..COMPLETE
        };
        let result = daily(listing, &ASKS);
        assert_eq!(result.price_position, PricePosition::AboveRange);
        assert_eq!(result.visit, VisitVerdict::Yes);
    }

    #[test]
    fn reordering_the_sample_does_not_change_the_assessment() {
        let mut reordered = ASKS;
        reordered.reverse();
        assert_eq!(daily(COMPLETE, &ASKS), daily(COMPLETE, &reordered));
    }
}
