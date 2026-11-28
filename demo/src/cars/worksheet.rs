//! The price engine takes only saved observations and dated evidence. No model I/O.
use super::{Answer, Car, Stage};
use car_buying_agent_at::{
    MIN_COMPARABLES,
    snapshot::{SNAPSHOT, SNAPSHOT_DATE},
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_CENTS: u32 = 100_000_000;
const DEMO_SOURCE: &str = "/worksheet-fixtures/golf-wien";
const EXAMPLE_COSTS: [(&str, u32, u32); 2] = [
    ("model-suspension", 30_000, 55_000),
    ("model-oil", 12_000, 30_000),
];

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Peer {
    pub id: String,
    pub cents: u32,
    pub source: String,
    pub date: String,
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Class {
    Fixable,
    Cosmetic,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Estimate {
    pub class: Class,
    pub low: u32,
    pub high: u32,
    pub source: String,
    pub date: String,
    pub needs_workshop: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub purchase: Option<u32>,
    pub reserve: Option<u32>,
    pub workshop: Option<u32>,
    pub single_pct: u8,
    pub total_pct: u8,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            purchase: None,
            reserve: None,
            workshop: None,
            single_pct: 30,
            total_pct: 50,
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Evidence {
    pub peers: Vec<Peer>,
    pub estimates: BTreeMap<String, Estimate>,
    pub settings: Settings,
}

fn code(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}
fn dated(s: &str) -> bool {
    s.parse::<NaiveDate>()
        .is_ok_and(|d| d <= chrono::Utc::now().date_naive())
}
fn public_url(s: &str) -> Option<String> {
    let mut u = url::Url::parse(s).ok()?;
    if s.len() > 1024
        || u.scheme() != "https"
        || u.host().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return None;
    }
    let path = u.path().trim_end_matches('/').to_owned();
    u.set_path(&path);
    Some(u.to_string())
}
pub(super) fn money(c: u64) -> String {
    format!("EUR {}.{:02}", c / 100, c % 100)
}
fn date_note(date: &str) -> String {
    if date
        .parse::<NaiveDate>()
        .is_ok_and(|d| (chrono::Utc::now().date_naive() - d).num_days() > 30)
    {
        format!("{date} · possibly out of date")
    } else {
        date.into()
    }
}
pub(super) fn describe_estimate(e: &Estimate) -> String {
    format!(
        "{}–{} · {} · {}",
        money(e.low.into()),
        money(e.high.into()),
        date_note(&e.date),
        e.source
    )
}
impl Evidence {
    pub fn from_example(id: Option<&str>, coverage: &crate::model_guides::Coverage) -> Self {
        let mut data = Self::default();
        let Some(f) = SNAPSHOT.iter().find(|f| Some(f.id) == id) else {
            return data;
        };
        data.peers = f
            .peers
            .iter()
            .map(|(key, euros)| Peer {
                id: key.to_string(),
                cents: euros * 100,
                source: format!("/example-sources/{}", f.id),
                date: SNAPSHOT_DATE.into(),
            })
            .collect();
        // Never attach demo costs to a pasted ad or to a different operator-supplied guide.
        if f.id == "golf-wien"
            && let crate::model_guides::Coverage::Sourced { source, checks, .. } = coverage
            && source.url
                == "https://assets.adac.de/image/upload/Autodatenbank/GWInfo/gw0174-vw-golf-vi-2008-2012-diesel-bericht.pdf"
        {
            for (key, low, high) in EXAMPLE_COSTS {
                if checks.iter().any(|c| c.id == key) {
                    data.estimates.insert(
                        key.into(),
                        Estimate {
                            class: Class::Fixable,
                            low,
                            high,
                            source: DEMO_SOURCE.into(),
                            date: SNAPSHOT_DATE.into(),
                            needs_workshop: false,
                        },
                    );
                }
            }
        }
        data
    }
    pub fn settings(&mut self, s: Settings) -> Result<(), &'static str> {
        if [s.purchase, s.reserve, s.workshop]
            .into_iter()
            .flatten()
            .any(|v| v > MAX_CENTS)
            || !(1..=100).contains(&s.single_pct)
            || !(1..=100).contains(&s.total_pct)
        {
            return Err("Budgets must be 0–1,000,000 EUR and percentages 1–100.");
        }
        self.settings = s;
        Ok(())
    }
    pub fn peer(&mut self, mut p: Peer) -> Result<(), &'static str> {
        if !code(&p.id)
            || !dated(&p.date)
            || p.cents == 0
            || p.cents > MAX_CENTS
            || self.peers.len() >= 40
        {
            return Err(
                "Use a unique vehicle code, positive dated asking price, and at most 40 peers.",
            );
        }
        p.source = public_url(&p.source)
            .ok_or("Use an HTTPS evidence URL without credentials, query or fragment.")?;
        if self
            .peers
            .iter()
            .any(|x| x.id.eq_ignore_ascii_case(&p.id) || x.source == p.source)
        {
            return Err("That vehicle code or source URL is already in this sample.");
        }
        self.peers.push(p);
        Ok(())
    }
    pub fn estimate(&mut self, card: String, mut e: Estimate) -> Result<(), &'static str> {
        if !dated(&e.date) || e.low > e.high || e.high > MAX_CENTS || e.high == 0 {
            return Err("Provide a dated, positive repair range with low at or below high.");
        }
        if !e.source.strip_prefix("quote:").is_some_and(code) {
            e.source = public_url(&e.source)
                .ok_or("Supply an HTTPS source or a private quote reference such as quote:Q-42.")?;
        }
        self.estimates.insert(card, e);
        Ok(())
    }
}

pub(super) async fn demo_cost_source() -> String {
    let mut text = format!(
        "Fictional Golf exercise · {SNAPSHOT_DATE}\nInvented repair estimates, not market prices or ADAC data. Apply only to this saved fictional example.\n"
    );
    for (id, low, high) in EXAMPLE_COSTS {
        text.push_str(&format!(
            "{id}: {} – {}\n",
            money(low.into()),
            money(high.into())
        ))
    }
    text
}
fn median(peers: &[Peer]) -> Option<u64> {
    if peers.len() < MIN_COMPARABLES {
        return None;
    }
    let mut v: Vec<u64> = peers.iter().map(|p| u64::from(p.cents)).collect();
    v.sort_unstable();
    let mid = v.len() / 2;
    Some((v[(v.len() - 1) / 2] + v[mid]) / 2) // floor a half-cent median, documented on the sheet
}
#[derive(Serialize)]
pub(super) struct Row<'a> {
    card: &'a str,
    part: &'a str,
    answer: Answer,
    class: &'static str,
    estimate: Option<&'a Estimate>,
}
#[derive(Serialize)]
pub(super) struct Bands {
    pub floor: u64,
    pub ceiling: u64,
}
#[derive(Serialize)]
pub(super) struct Argument<'a> {
    pub card: &'a str,
    pub en: String,
    pub de: String,
    pub evidence: &'a Estimate,
}
#[derive(Serialize)]
pub(super) struct Sheet<'a> {
    pub status: &'static str,
    pub reason: String,
    pub reference: Option<u64>,
    pub oldest_input_date: Option<&'a str>,
    pub bands: Option<Bands>,
    pub rows: Vec<Row<'a>>,
    pub steps: Vec<String>,
    pub warnings: Vec<String>,
    pub arguments: Vec<Argument<'a>>,
}

pub(super) fn calculate(c: &Car) -> Sheet<'_> {
    let e = &c.finances;
    let ref_price = median(&e.peers);
    let prefs = &e.settings;
    let mut out = Sheet {
        status: "unknown",
        reason: String::new(),
        reference: ref_price,
        oldest_input_date: e.peers.iter().map(|p| p.date.as_str()).min(),
        bands: None,
        rows: vec![],
        steps: vec![],
        warnings: vec![],
        arguments: vec![],
    };
    let (mut low, mut high, mut uncertain) = (0u64, 0u64, 0u64);
    let mut missing = false;
    let mut stop = None;
    let mut personal = false;
    if let Some(r) = ref_price {
        out.steps.push(format!(
            "Median of {} distinct tier-one asks = {} (half cents rounded down).",
            e.peers.len(),
            money(r)
        ))
    }
    for obs in &c.answers {
        if obs.answer == Answer::LooksFine {
            continue;
        }
        let check = c.model_cards().iter().find(|k| k.id == obs.card);
        let part = check.map_or(obs.card.as_str(), |k| k.part.as_str());
        let est = e.estimates.get(&obs.card);
        if let Some(q) = est {
            out.oldest_input_date = Some(
                out.oldest_input_date
                    .map_or(q.date.as_str(), |old| old.min(q.date.as_str())),
            );
        }
        let mut disposition = "unknown";
        if matches!(obs.card.as_str(), "identity" | "papers") {
            if obs.answer == Answer::Problem {
                disposition = "walk away";
                stop = Some("A dealbreaker was marked problem.");
            } else {
                disposition = "professional check";
            }
        } else if let Some(q) = est {
            if obs.answer == Answer::NotSure {
                disposition = "uncertain";
                uncertain += u64::from(q.high);
            } else if q.class == Class::Cosmetic {
                disposition = "ignore";
            } else {
                low += u64::from(q.low);
                high += u64::from(q.high);
                disposition = "deduct";
                if let Some(r) =
                    ref_price.filter(|r| u64::from(q.high) * 100 > r * u64::from(prefs.single_pct))
                {
                    disposition = "walk away";
                    out.steps.push(format!(
                        "{part}: upper estimate {} exceeds {}% of {}.",
                        money(q.high.into()),
                        prefs.single_pct,
                        money(r)
                    ));
                    stop = Some(
                        "One high repair estimate exceeds the single-repair percentage limit.",
                    );
                } else if q.needs_workshop && prefs.workshop == Some(0) {
                    disposition = "walk away for you";
                    personal = true;
                }
            }
        } else {
            missing = true;
        }
        out.rows.push(Row {
            card: &obs.card,
            part,
            answer: obs.answer,
            class: disposition,
            estimate: est,
        });
    }
    if stop.is_none()
        && let Some(r) = ref_price.filter(|r| high * 100 > r * u64::from(prefs.total_pct))
    {
        stop = Some("Combined high fixable costs exceed the total repair percentage limit.");
        out.steps.push(format!(
            "Combined upper estimates {} exceed {}% of {}.",
            money(high),
            prefs.total_pct,
            money(r)
        ));
        for row in &mut out.rows {
            if row.class == "deduct" {
                row.class = "walk away";
            }
        }
    }
    if c.needs_lift() {
        out.warnings.push("Professional check before payment. Any bands assume the uncertain dealbreaker is cleared, not that it costs zero to resolve.".into());
    }
    if let Some(b) = prefs.reserve
        && high + uncertain > u64::from(b)
    {
        out.warnings.push(format!(
            "Known high repair exposure exceeds the separate reserve by {}.",
            money(high + uncertain - u64::from(b))
        ));
    }
    let decision = if let Some(reason) = stop {
        ("walk_away", reason)
    } else if personal {
        (
            "walk_away_for_you",
            "A fixable item needs workshop help and the workshop budget is explicitly zero.",
        )
    } else if c.stage == Stage::Dropped {
        ("dropped", "You dropped this car.")
    } else if c.stage != Stage::Complete {
        (
            "incomplete",
            "Finish the inspection before using a price band.",
        )
    } else if ref_price.is_none() {
        (
            "unknown",
            "Not enough data to judge the price: five distinct tier-one asking prices are required.",
        )
    } else if missing {
        (
            "unknown",
            "A problem or uncertain item lacks a dated repair assessment. It has not been counted as free.",
        )
    } else {
        (
            "ready",
            "Bands are calculated from the saved evidence, not sale prices or a model valuation.",
        )
    };
    out.status = decision.0;
    out.reason = decision.1.into();
    if out.status == "ready"
        && let Some(r) = ref_price
    {
        if let (Some(ceiling), Some(floor)) = (r.checked_sub(low), r.checked_sub(high + uncertain))
        {
            out.steps.push(format!(
                "Ceiling: {} − {} low fixable costs = {}.",
                money(r),
                money(low),
                money(ceiling)
            ));
            out.steps.push(format!(
                "Fair floor: {} − {} high fixable costs − {} high uncertain costs = {}.",
                money(r),
                money(high),
                money(uncertain),
                money(floor)
            ));
            if let Some(b) = prefs.purchase
                && ceiling > u64::from(b)
            {
                out.warnings.push(format!("Ceiling exceeds the purchase budget by {}. Your reserve is not purchase money.",money(ceiling-u64::from(b))));
            }
            out.bands = Some(Bands { floor, ceiling });
        } else {
            out.status = "unknown";
            out.reason =
                "Repair exposure exceeds the reference; there is no non-negative fair range."
                    .into();
        }
    }
    if !matches!(
        out.status,
        "walk_away" | "walk_away_for_you" | "dropped" | "incomplete"
    ) {
        let mut candidates: Vec<_> = out
            .rows
            .iter()
            .filter(|r| r.class == "deduct")
            .filter_map(|row| row.estimate.map(|est| (row, est)))
            .collect();
        candidates.sort_by_key(|(_, q)| std::cmp::Reverse(q.high));
        for (row, q) in candidates.into_iter().take(3) {
            let de = c
                .model_cards()
                .iter()
                .find(|k| k.id == row.card)
                .map_or(row.part, |k| k.term_de.as_str());
            let range = format!("{}–{}", money(q.low.into()), money(q.high.into()));
            out.arguments.push(Argument{card:row.card,en:format!("I marked {} as a problem. The documented estimate is {range}; can we take that into account?",row.part),de:format!("Beim Punkt {de} habe ich ein Problem vermerkt. Der Kostenvoranschlag beträgt {range}. Können wir das beim Preis berücksichtigen?"),evidence:q});
        }
    }
    out
}

pub(super) fn handoff(c: &Car) -> String {
    let s = calculate(c);
    let mut lines = vec![format!(
        "\nNEGOTIATION WORKSHEET · {}\n{}",
        s.status, s.reason
    )];
    if c.example_id.is_some() {
        lines.push(
            "FICTIONAL comparison exercise. Demo estimates are not workshop quotes or ADAC data."
                .into(),
        );
    }
    if let Some(d) = s.oldest_input_date {
        lines.push(format!(
            "Oldest worksheet input: {}. Asking prices, not sale prices.",
            date_note(d)
        ));
    }
    let prefs = &c.finances.settings;
    for (name, v) in [
        ("Purchase budget", prefs.purchase),
        ("Reserve", prefs.reserve),
        ("Workshop budget", prefs.workshop),
    ] {
        if let Some(cents) = v {
            lines.push(format!("{name} (buyer-set): {}", money(cents.into())));
        }
    }
    for p in &c.finances.peers {
        lines.push(format!(
            "Tier-one ask {}: {} · {} · {}",
            p.id,
            money(p.cents.into()),
            date_note(&p.date),
            p.source
        ));
    }
    for row in s.rows {
        lines.push(format!(
            "{}: {} · {}",
            row.part,
            row.class,
            row.estimate
                .map(describe_estimate)
                .unwrap_or_else(|| "repair estimate unknown/not applicable".into())
        ));
    }
    lines.extend(s.steps);
    lines.extend(s.warnings);
    if let Some(b) = s.bands {
        lines.push(format!(
            "Great deal: below {}. Fair: {}–{}. Walk away above {}.",
            money(b.floor),
            money(b.floor),
            money(b.ceiling),
            money(b.ceiling)
        ));
    }
    for a in s.arguments {
        lines.push(format!(
            "Draft EN: {}\nDraft DE: {}\nSource: {}",
            a.en,
            a.de,
            describe_estimate(a.evidence)
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::super::{Mode, Observation};
    use super::*;
    use crate::model_guides::{Catalog, fixture_facts};

    fn golf() -> Car {
        let guide = Catalog::load(None)
            .unwrap()
            .lookup(&fixture_facts(&SNAPSHOT[0]));
        let finances = Evidence::from_example(Some("golf-wien"), &guide);
        let mut c = Car {
            schema: 2,
            id: "test".into(),
            mode: Mode::Daily,
            saved_at: 1,
            facts: BTreeMap::new(),
            stage: Stage::Complete,
            answers: vec![],
            revision: 8,
            model_checks: Some(guide),
            example_id: Some("golf-wien".into()),
            finances,
        };
        c.answers = (0..c.total())
            .map(|i| Observation {
                card: c.card_at(i).unwrap().id.into(),
                answer: Answer::LooksFine,
            })
            .collect();
        c
    }
    fn mark(c: &mut Car, key: &str, a: Answer) {
        c.answers.iter_mut().find(|f| f.card == key).unwrap().answer = a;
    }
    #[test]
    fn golf_records_each_deduction_and_uncertain_items_only_reduce_the_floor() {
        let mut c = golf();
        mark(&mut c, "model-suspension", Answer::Problem);
        mark(&mut c, "model-oil", Answer::NotSure);
        c.finances.settings.purchase = Some(480000);
        c.finances.settings.reserve = Some(65000);
        let w = calculate(&c);
        assert_eq!(w.status, "ready");
        assert_eq!(w.reference, Some(540000));
        let b = w.bands.as_ref().unwrap();
        assert_eq!((b.floor, b.ceiling), (455000, 510000));
        assert_eq!(w.arguments.len(), 1);
        assert_eq!(w.arguments[0].card, "model-suspension");
        assert_eq!(w.steps.len(), 3);
        assert_eq!(w.warnings.len(), 2);
        assert_eq!(
            serde_json::to_value(&w).unwrap(),
            serde_json::to_value(calculate(&c)).unwrap()
        );
    }
    #[test]
    fn strict_single_and_combined_thresholds_and_budget_unknown_vs_zero() {
        let mut c = golf();
        for p in &mut c.finances.peers {
            p.cents = 10000;
        }
        for (key, high) in [("model-oil", 3000), ("model-suspension", 2000)] {
            mark(&mut c, key, Answer::Problem);
            let q = c.finances.estimates.get_mut(key).unwrap();
            q.low = 100;
            q.high = high;
            q.needs_workshop = true;
        }
        assert_eq!(calculate(&c).status, "ready");
        c.finances.settings.workshop = Some(0);
        assert_eq!(calculate(&c).status, "walk_away_for_you");
        assert!(calculate(&c).bands.is_none());
        c.finances.settings.workshop = None;
        c.finances
            .estimates
            .get_mut("model-suspension")
            .unwrap()
            .high = 2001;
        assert!(calculate(&c).reason.contains("Combined"));
        c.finances.estimates.get_mut("model-oil").unwrap().high = 3001;
        let w = calculate(&c);
        assert!(w.reason.contains("One high"));
        assert!(w.bands.is_none() && w.arguments.is_empty());
        c.finances.settings.single_pct = 31;
        c.finances.settings.total_pct = 51;
        assert_eq!(calculate(&c).status, "ready");
    }
    #[test]
    fn nothing_invents_missing_costs_market_or_inspection_answers() {
        let mut c = golf();
        mark(&mut c, "model-corrosion", Answer::Problem);
        assert_eq!(calculate(&c).status, "unknown");
        assert!(calculate(&c).bands.is_none());
        mark(&mut c, "model-corrosion", Answer::LooksFine);
        c.finances.peers.truncate(3);
        assert!(calculate(&c).reference.is_none());
        assert!(calculate(&c).bands.is_none());
        c.stage = Stage::Inspecting;
        assert_eq!(calculate(&c).status, "incomplete");
        mark(&mut c, "identity", Answer::Problem);
        assert_eq!(calculate(&c).status, "walk_away");
        assert!(calculate(&c).bands.is_none());
    }
    #[test]
    fn cosmetic_is_ignored_and_uncertain_dealbreaker_needs_a_check_not_a_cost() {
        let mut c = golf();
        mark(&mut c, "papers", Answer::NotSure);
        mark(&mut c, "model-oil", Answer::Problem);
        c.finances.estimates.get_mut("model-oil").unwrap().class = Class::Cosmetic;
        let w = calculate(&c);
        assert!(w.rows.iter().any(|r| r.class == "ignore"));
        assert_eq!(w.bands.unwrap().floor, 540000);
        assert!(!w.warnings.is_empty());
        assert!(w.arguments.is_empty());
    }
    #[test]
    fn even_median_is_order_independent_and_rounds_fractional_cent_down() {
        let mut c = golf();
        let mut extra = c.finances.peers[0].clone();
        extra.cents = 540003;
        c.finances.peers.push(extra);
        c.finances.peers.reverse();
        assert_eq!(median(&c.finances.peers), Some(540001));
    }
    #[test]
    fn manual_evidence_is_validated_and_fictional_values_never_seed_live_cars() {
        let c = golf();
        let mut live = Evidence::from_example(None, c.model_checks.as_ref().unwrap());
        assert!(live.peers.is_empty() && live.estimates.is_empty());
        let mut p = Peer {
            id: "a01".into(),
            cents: 10000,
            date: "2020-01-01".into(),
            source: "https://example.at/listing/1/".into(),
        };
        live.peer(p.clone()).unwrap();
        p.id = "a02".into();
        p.source.pop();
        assert!(live.peer(p.clone()).is_err());
        p.source = "https://example.at/listing/2?phone=private".into();
        assert!(live.peer(p).is_err());
        let mut e = c.finances.estimates["model-oil"].clone();
        e.source = "quote:Q42".into();
        e.date = "2020-01-01".into();
        live.estimate("oil".into(), e.clone()).unwrap();
        e.date = "2999-01-01".into();
        assert!(live.estimate("oil".into(), e.clone()).is_err());
        e.date = "2020-01-01".into();
        e.low = e.high + 1;
        assert!(live.estimate("oil".into(), e).is_err());
    }
}
