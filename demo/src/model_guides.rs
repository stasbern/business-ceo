//! Deterministic retrieval of reviewed, page-linked buying-guide passages.
//! The operator supplies guide data, never the listing, browser or chat model.
use crate::ai::Fact;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, io::Read, path::Path};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub title: String,
    pub url: String,
    pub checked: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub id: String,
    pub part: String,
    pub page: u16,
    pub term_de: String,
    pub term_en: String,
    pub prompt: String,
    pub prompt_de: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Guide {
    vehicle: String,
    makes: Vec<String>,
    models: Vec<String>,
    engines: Vec<String>,
    first_year: u16,
    last_year: u16,
    source: Source,
    checks: Vec<Check>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    schema: u8,
    guides: Vec<Guide>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "label", rename_all = "snake_case")]
pub enum Coverage {
    Sourced {
        vehicle: String,
        source: Source,
        checks: Vec<Check>,
    },
    Unknown {
        reason: String,
    },
}
impl Coverage {
    pub fn unknown(reason: &str) -> Self {
        Self::Unknown {
            reason: reason.into(),
        }
    }
    #[cfg(feature = "saved-cars")]
    pub fn checks(&self) -> &[Check] {
        match self {
            Self::Sourced { checks, .. } => checks,
            Self::Unknown { .. } => &[],
        }
    }
}
fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn matches(aliases: &[String], s: &str) -> bool {
    aliases.iter().any(|a| norm(a) == norm(s))
}
fn short(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}
impl Catalog {
    pub fn load(path: Option<&Path>) -> Result<Self> {
        const LIMIT: u64 = 2 * 1024 * 1024;
        let text = if let Some(path) = path {
            let mut text = String::new();
            std::fs::File::open(path)
                .context("Cannot open configured MODEL_GUIDE_FILE")?
                .take(LIMIT + 1)
                .read_to_string(&mut text)?;
            ensure!(text.len() as u64 <= LIMIT, "Model guide file exceeds 2 MiB");
            text
        } else {
            include_str!("../corpus/model-guides.json").to_owned()
        };
        Self::parse(&text)
    }
    fn parse(text: &str) -> Result<Self> {
        let c: Self = serde_json::from_str(text).context("Invalid model-guide manifest")?;
        ensure!(c.schema == 1, "Unsupported model-guide schema");
        for g in &c.guides {
            let u = url::Url::parse(&g.source.url)?;
            ensure!(
                u.scheme() == "https"
                    && u.host().is_some()
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.fragment().is_none()
                    && u.query().is_none(),
                "Expected public HTTPS document URL without credentials, query or fragment"
            );
            ensure!(
                short(&g.vehicle)
                    && short(&g.source.title)
                    && g.source.checked.parse::<chrono::NaiveDate>().is_ok()
                    && g.first_year <= g.last_year,
                "Invalid source or vehicle scope"
            );
            for aliases in [&g.makes, &g.models, &g.engines] {
                ensure!(
                    !aliases.is_empty() && aliases.iter().all(|s| short(s)),
                    "Empty vehicle scope/alias"
                );
            }
            let mut ids = HashSet::new();
            ensure!(
                !g.checks.is_empty()
                    && g.checks.iter().all(|k| k.page > 0
                        && k.id.starts_with("model-")
                        && k.id.len() > 6
                        && k.id
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                        && ids.insert(&k.id)
                        && [&k.part, &k.term_de, &k.term_en, &k.prompt, &k.prompt_de]
                            .iter()
                            .all(|s| short(s))),
                "Invalid or duplicate model card"
            );
        }
        Ok(c)
    }
    pub fn lookup(&self, facts: &[Fact]) -> Coverage {
        let field = |key| {
            facts
                .iter()
                .find(|f| f.field == key && f.label == "sourced")
                .and_then(|f| f.quote.as_deref())
        };
        let (Some(make), Some(model), Some(engine), Some(year)) = (
            field("make"),
            field("model"),
            field("engine"),
            Fact::registration_year(facts).and_then(|y| u16::try_from(y).ok()),
        ) else {
            return Coverage::unknown(
                "Need quoted make, model with generation, engine and year. No guide was assumed.",
            );
        };
        let mut found = self.guides.iter().filter(|g| {
            matches(&g.makes, make)
                && matches(&g.models, model)
                && matches(&g.engines, engine)
                && (g.first_year..=g.last_year).contains(&year)
        });
        let Some(g) = found.next() else {
            return Coverage::unknown(
                "No reviewed guide matches the quoted make, model/generation, engine and year.",
            );
        };
        if found.next().is_some() {
            return Coverage::unknown("More than one guide matches. No checks selected.");
        }
        Coverage::Sourced {
            vehicle: g.vehicle.clone(),
            source: g.source.clone(),
            checks: g.checks.iter().take(3).cloned().collect(),
        }
    }
}

pub fn fixture_facts(f: &car_buying_agent_at::snapshot::Fixture) -> Vec<Fact> {
    f.fact_quotes
        .iter()
        .filter(|(_, q)| f.listing_de.contains(q))
        .map(|&(field, q)| {
            // Fixture years are first registrations; mileage and price values are their digits.
            let (field, value) = match field {
                "year" => ("first_registration", q.to_owned()),
                "km" | "price" => (field, q.chars().filter(char::is_ascii_digit).collect()),
                _ => (field, q.to_owned()),
            };
            Fact {
                field,
                value: Some(value),
                quote: Some(q.into()),
                label: "sourced",
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use car_buying_agent_at::snapshot::SNAPSHOT;
    use serde_json::{Value, json};

    #[test]
    fn no_generation_engine_or_year_is_inferred_and_ambiguous_scopes_are_unknown() {
        let c = Catalog::load(None).unwrap();
        let set = |f: &mut Vec<Fact>, field: &str, bad: &str| {
            let fact = f.iter_mut().find(|x| x.field == field).unwrap();
            fact.quote = Some(bad.into());
            fact.value = Some(bad.into());
        };
        for (field, bad) in [
            ("model", "Golf"),
            ("model", "Golf VII"),
            ("model", "Golf VI Plus"),
            ("make", "Audi"),
            ("engine", "TSI"),
            ("first_registration", "2013"),
            ("first_registration", "2007"),
        ] {
            let mut f = fixture_facts(&SNAPSHOT[0]);
            set(&mut f, field, bad);
            assert!(
                matches!(c.lookup(&f), Coverage::Unknown { .. }),
                "{field}: {bad}"
            );
        }
        for year in ["2008", "2012"] {
            let mut f = fixture_facts(&SNAPSHOT[0]);
            set(&mut f, "first_registration", year);
            assert!(matches!(c.lookup(&f), Coverage::Sourced { .. }));
        }
        assert!(matches!(c.lookup(&[]), Coverage::Unknown { .. }));
        let mut data: Value =
            serde_json::from_str(include_str!("../corpus/model-guides.json")).unwrap();
        let second = data["guides"][0].clone();
        data["guides"].as_array_mut().unwrap().push(second);
        let ambiguous = Catalog::parse(&data.to_string()).unwrap();
        assert!(matches!(
            ambiguous.lookup(&fixture_facts(&SNAPSHOT[0])),
            Coverage::Unknown { .. }
        ));
    }

    #[test]
    fn malformed_sources_or_missing_passage_metadata_are_rejected() {
        for (pointer, value) in [
            ("/schema", json!(9)),
            ("/guides/0/source/url", json!("javascript:alert(1)")),
            ("/guides/0/source/checked", json!("undated")),
            ("/guides/0/checks/0/page", json!(0)),
            ("/guides/0/checks/0/term_de", json!("")),
            ("/guides/0/checks/1/id", json!("model-suspension")),
            ("/guides/0/engines", json!([])),
        ] {
            let mut data: Value =
                serde_json::from_str(include_str!("../corpus/model-guides.json")).unwrap();
            *data.pointer_mut(pointer).unwrap() = value;
            assert!(Catalog::parse(&data.to_string()).is_err(), "{pointer}");
        }
    }
}
