#[path = "../fixtures/step1.rs"]
mod fixtures;

use car_buying_agent_at::{Mode, PricePosition};
use fixtures::{SNAPSHOT, SNAPSHOT_DATE};

fn main() {
    println!("Synthetic rules demo | {SNAPSHOT_DATE} | source: fixtures/step1.rs");
    println!("Asking prices, not sale prices. Not market data or buying advice.\n");
    for case in &SNAPSHOT {
        let result = case.screen::<()>(Mode::Daily, || unreachable!("daily must skip scoring"));
        let position = match result.price_position {
            PricePosition::NotEnoughData => "not enough data to judge the price",
            PricePosition::MissingListingPrice => "unknown: missing listing price",
            PricePosition::BelowRange => "below the sample range",
            PricePosition::WithinRange => "within the sample range",
            PricePosition::AboveRange => "above the sample range",
        };
        println!("[{}] {}", case.id, case.listing_de);
        println!(
            "  {} comparables | {} | visit: {:?}",
            result.sample_size, position, result.visit
        );
    }
}
