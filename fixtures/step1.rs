//! Hand-authored test data. No seller, external URL, or real market observation.

use crate::{ListingSignals, Mode, Screening, screen_listing};

pub const SNAPSHOT_DATE: &str = "2026-11-28";

pub struct Fixture {
    pub id: &'static str,
    pub title: &'static str,
    pub listing_de: &'static str,
    pub listing_en: &'static str,
    pub asking_eur: u32,
    /// Hand-annotated quotes for offline guide matching; never applied to a pasted listing.
    pub fact_quotes: &'static [(&'static str, &'static str)],
    // Same-model, same-generation peers, preselected and deduplicated by the author.
    // Each pair is (synthetic vehicle ID, asking price in whole EUR).
    pub peers: &'static [(&'static str, u32)],
}

impl Fixture {
    pub fn signals(&self) -> ListingSignals {
        // These are annotated inputs for a rules test, not extractor output.
        // None of these three texts reports a walk-away fault or explains a premium.
        ListingSignals {
            asking_cents: Some(u64::from(self.asking_eur) * 100),
            other_key_facts_missing: false,
            visible_walk_away: false,
            premium_explained_in_listing: false,
        }
    }

    pub fn screen<T>(&self, mode: Mode, score_mod: impl FnOnce() -> T) -> Screening<T> {
        let asks: Vec<_> = self
            .peers
            .iter()
            .map(|&(_, eur)| u64::from(eur) * 100)
            .collect();
        screen_listing(mode, self.signals(), &asks, score_mod)
    }
}

pub const SNAPSHOT: [Fixture; 3] = [
    Fixture {
        id: "golf-wien",
        title: "VW Golf VI · Wien",
        listing_de: "VW Golf VI 1.6 TDI, 2011, 154000 km, Wien, privat. Preis: 5400 EUR.",
        listing_en: "VW Golf VI 1.6 TDI, 2011, 154,000 km, Vienna, private seller. Asking price: EUR 5,400.",
        asking_eur: 5400,
        fact_quotes: &[
            ("make", "VW"),
            ("model", "Golf VI"),
            ("engine", "1.6 TDI"),
            ("year", "2011"),
            ("km", "154000 km"),
            ("price", "5400 EUR"),
        ],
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
        title: "Alfa Romeo 147 · Graz",
        listing_de: "Alfa Romeo 147 1.6 Twin Spark, 2006, 148000 km, Graz, privat. Preis: 4200 EUR.",
        listing_en: "Alfa Romeo 147 1.6 Twin Spark, 2006, 148,000 km, Graz, private seller. Asking price: EUR 4,200.",
        asking_eur: 4200,
        fact_quotes: &[
            ("make", "Alfa Romeo"),
            ("model", "147"),
            ("engine", "1.6 Twin Spark"),
            ("year", "2006"),
            ("km", "148000 km"),
            ("price", "4200 EUR"),
        ],
        peers: &[("a1", 3100), ("a2", 3500), ("a3", 3900)],
    },
    Fixture {
        id: "mx5-linz",
        title: "Mazda MX-5 NB · Linz",
        listing_de: "Mazda MX-5 NB 1.8, 2002, 119000 km, Linz, privat. Preis: 11500 EUR.",
        listing_en: "Mazda MX-5 NB 1.8, 2002, 119,000 km, Linz, private seller. Asking price: EUR 11,500.",
        asking_eur: 11500,
        fact_quotes: &[
            ("make", "Mazda"),
            ("model", "MX-5 NB"),
            ("engine", "1.8"),
            ("year", "2002"),
            ("km", "119000 km"),
            ("price", "11500 EUR"),
        ],
        peers: &[
            ("m1", 7300),
            ("m2", 8200),
            ("m3", 9100),
            ("m4", 9600),
            ("m5", 10000),
        ],
    },
];
