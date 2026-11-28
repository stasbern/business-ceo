//! Hand-authored test data. No seller, external URL, or real market observation.

use car_buying_agent_at::{ListingSignals, Mode, Screening, screen_listing};

pub const SNAPSHOT_DATE: &str = "2026-11-28";

pub struct Fixture {
    pub id: &'static str,
    pub listing_de: &'static str,
    pub asking_eur: u32,
    // Same-model, same-generation peers, preselected and deduplicated by the author.
    // Each pair is (synthetic vehicle ID, asking price in whole EUR).
    pub peers: &'static [(&'static str, u32)],
}

impl Fixture {
    pub fn screen<T>(&self, mode: Mode, score_mod: impl FnOnce() -> T) -> Screening<T> {
        // These are annotated inputs for a rules test, not extractor output.
        // None of these three texts reports a walk-away fault or explains a premium.
        let listing = ListingSignals {
            asking_cents: Some(u64::from(self.asking_eur) * 100),
            other_key_facts_missing: false,
            visible_walk_away: false,
            premium_explained_in_listing: false,
        };
        let asks: Vec<_> = self
            .peers
            .iter()
            .map(|&(_, eur)| u64::from(eur) * 100)
            .collect();
        screen_listing(mode, listing, &asks, score_mod)
    }
}

pub const SNAPSHOT: [Fixture; 3] = [
    Fixture {
        id: "golf-wien",
        listing_de: "VW Golf VI 1.6 TDI, 2011, 154000 km, Wien, privat. Preis: 5400 EUR.",
        asking_eur: 5400,
        peers: &[
            ("g1", 4800),
            ("g2", 5100),
            ("g3", 5400),
            ("g4", 5550),
            ("g5", 5900),
        ],
    },
    Fixture {
        id: "alfa-graz",
        listing_de: "Alfa Romeo 147 1.6 Twin Spark, 2006, 148000 km, Graz, privat. Preis: 4200 EUR.",
        asking_eur: 4200,
        peers: &[("a1", 3100), ("a2", 3500), ("a3", 3900)],
    },
    Fixture {
        id: "mx5-linz",
        listing_de: "Mazda MX-5 NB 1.8, 2002, 119000 km, Linz, privat. Preis: 11500 EUR.",
        asking_eur: 11500,
        peers: &[
            ("m1", 7300),
            ("m2", 8200),
            ("m3", 9100),
            ("m4", 9600),
            ("m5", 10000),
        ],
    },
];
