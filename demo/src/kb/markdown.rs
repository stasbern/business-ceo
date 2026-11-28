//! Deterministic reader for the project's own research Markdown: headings, tables and
//! numbered checks. Free text (seller postings, questions) is read by the model, not here.
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Generation,
    Playbook,
}
impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Generation => "generation",
            Self::Playbook => "playbook",
        }
    }
}

#[derive(Debug)]
pub struct Parsed {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub byline: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub generation: Option<String>,
    pub first_year: Option<i64>,
    pub last_year: Option<i64>,
    pub market_observed: Option<String>,
    pub sections: Vec<Section>,
    /// (table, record content without `guide`).
    pub rows: Vec<(&'static str, Value)>,
    pub chunks: Vec<Chunk>,
    pub problems: Vec<String>,
}
#[derive(Debug)]
pub struct Section {
    pub key: String,
    pub heading: String,
    pub start: usize,
    pub lines: Vec<String>,
}
#[derive(Debug)]
pub struct Chunk {
    pub section: String,
    pub heading: String,
    pub line: usize,
    pub label: Option<String>,
    pub text: String,
}

pub fn slug(s: &str) -> String {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}
/// Plain text for retrieval and display: link text without URLs, no emphasis markers.
pub fn plain(s: &str) -> String {
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[([^\[\]]*)\]\([^()\s]*\)").unwrap());
    LINK.replace_all(s, "$1")
        .replace("**", "")
        .replace("\\~", "~")
        .trim()
        .to_owned()
}
fn cells(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|c| c.trim().to_owned())
        .collect()
}
fn separator(cells: &[String]) -> bool {
    cells
        .iter()
        .all(|c| !c.is_empty() && c.chars().all(|x| matches!(x, '-' | ':' | ' ')))
}
const LABELS: [&str; 4] = ["Verified", "Sourced", "Unknown", "Rejected"];

/// "2015–2016", "2017–2019 (facelift)" or "2007".
fn years(group: &str) -> (Option<i64>, Option<i64>) {
    let group = group.split(" (").next().unwrap_or(group).trim();
    let (a, b) = group.split_once('–').unwrap_or((group, group));
    (a.trim().parse().ok(), b.trim().parse().ok())
}
/// Parsed price cell: (low, high, median, n).
type Cell = (Option<i64>, Option<i64>, Option<i64>, i64);
/// "€6,900–11,000 (€9,000), n=19" or "Too few (3)".
fn price_cell(cell: &str) -> Option<Cell> {
    static CELL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^€([\d,]+)–€?([\d,]+) \(€([\d,]+)\), n=(\d+)$").unwrap());
    static THIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^too few \((?:n=)?(\d+)\)$").unwrap());
    let cell = plain(cell).replace('*', "");
    if let Some(m) = THIN.captures(&cell) {
        return Some((None, None, None, m[1].parse().ok()?));
    }
    let m = CELL.captures(&cell)?;
    let eur = |i: usize| m[i].replace(',', "").parse::<i64>().ok();
    let (low, high, median) = (eur(1)?, eur(2)?, eur(3)?);
    (low..=high).contains(&median).then_some((
        Some(low),
        Some(high),
        Some(median),
        m[4].parse().ok()?,
    ))
}

pub fn parse(file: &str, text: &str) -> Result<Parsed, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines().enumerate().map(|(i, l)| (i + 1, l));
    let title = lines
        .next()
        .and_then(|(_, l)| l.strip_prefix("# "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or("no '# ' title on the first line")?
        .to_owned();
    let mut p = Parsed {
        id: String::new(),
        kind: Kind::Playbook,
        title: title.clone(),
        byline: None,
        make: None,
        model: None,
        generation: None,
        first_year: None,
        last_year: None,
        market_observed: None,
        sections: vec![],
        rows: vec![],
        chunks: vec![],
        problems: vec![],
    };
    if let Some(rest) = title.strip_prefix("Buying Guide:") {
        // "VW Golf Mk7 (2012–2020), Austria"
        let (name, tail) = rest
            .split_once(" (")
            .ok_or("guide title lacks '(<first year>–<last year>)'")?;
        let words: Vec<&str> = name.split_whitespace().collect();
        if words.len() < 3 {
            return Err("guide title needs make, model and generation".into());
        }
        let span = tail.split(')').next().unwrap_or_default();
        let (first, last) = span.split_once('–').unwrap_or((span, span));
        p.kind = Kind::Generation;
        p.id = slug(name);
        p.make = Some(words[0].to_owned());
        p.model = Some(words[1..words.len() - 1].join(" "));
        p.generation = Some(words[words.len() - 1].to_owned());
        p.first_year = Some(first.trim().parse().map_err(|_| "unreadable first year")?);
        p.last_year = last.trim().parse().ok();
    } else {
        p.id = slug(file.trim_end_matches(".md"));
    }
    for (n, line) in lines {
        // Two mirrored guides carry stray U+0001 bytes; they are encoding debris, not content.
        let clean: String;
        let line = if line.chars().any(|c| c.is_control() && c != '\t') {
            clean = line
                .chars()
                .filter(|c| !c.is_control() || *c == '\t')
                .collect();
            clean.as_str()
        } else {
            line
        };
        if let Some(h) = line.strip_prefix("## ") {
            let key = slug(h);
            if p.sections.iter().any(|s| s.key == key) {
                return Err(format!("repeated section '## {h}'"));
            }
            p.sections.push(Section {
                key,
                heading: h.trim().to_owned(),
                start: n + 1,
                lines: vec![],
            });
        } else if let Some(s) = p.sections.last_mut() {
            s.lines.push(line.to_owned());
        } else if p.byline.is_none() && !line.trim().is_empty() {
            p.byline = Some(plain(line));
        }
    }
    let sections = std::mem::take(&mut p.sections);
    for s in &sections {
        read_section(&mut p, s);
    }
    p.sections = sections;
    if p.kind == Kind::Generation {
        let has = |t: &str| p.rows.iter().any(|(table, _)| *table == t);
        for (table, what) in [
            ("price_band", "Market in Austria price table"),
            ("viewing_check", "numbered Top-3 checks"),
            ("fault", "Known faults table"),
            ("verdict", "Walk away table"),
        ] {
            if !has(table) {
                p.problems.push(format!("no readable {what}"));
            }
        }
        if has("price_band") && p.market_observed.is_none() {
            p.problems
                .push("market source line lacks 'saved DD Mon YYYY'".into());
        }
    }
    Ok(p)
}

fn read_section(p: &mut Parsed, s: &Section) {
    // Link lists and the pipeline's own format description are not buyer knowledge.
    let indexed = !matches!(s.key.as_str(), "sources" | "guide-format-for-the-pipeline");
    let mut chunk = |p: &mut Parsed, line: usize, label: Option<&str>, text: String| {
        if indexed && text.chars().count() >= 25 {
            p.chunks.push(Chunk {
                section: s.key.clone(),
                heading: s.heading.clone(),
                line,
                label: label.map(str::to_owned),
                text,
            });
        }
    };
    let mut rejected = false;
    let mut i = 0;
    while i < s.lines.len() {
        let n = s.start + i;
        let t = s.lines[i].trim();
        if t.is_empty() {
            rejected = false;
            i += 1;
            continue;
        }
        if t.starts_with('|') {
            let first = i;
            while i < s.lines.len() && s.lines[i].trim().starts_with('|') {
                i += 1;
            }
            let table: Vec<(usize, Vec<String>)> = (first..i)
                .map(|j| (s.start + j, cells(&s.lines[j])))
                .collect();
            read_table(p, s, &table, &mut chunk);
            continue;
        }
        if s.key == "market-in-austria" && t.starts_with("Source:") {
            static SAVED: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"(?i)\bsaved (\d{1,2} [A-Za-z]{3} \d{4})\b").unwrap());
            if let Some(d) = SAVED
                .captures(t)
                .and_then(|m| chrono::NaiveDate::parse_from_str(&m[1], "%d %b %Y").ok())
            {
                p.market_observed = Some(d.to_string());
            }
        }
        if let Some(title) = numbered(t) {
            let rank = t.split('.').next().and_then(|r| r.parse::<i64>().ok());
            let (mut steps, mut bad) = (vec![], None);
            i += 1;
            while i < s.lines.len() && s.lines[i].starts_with("  ") {
                let item = s.lines[i].trim().trim_start_matches("- ");
                match item.strip_prefix("**Bad result:**") {
                    Some(b) => bad = Some(plain(b)),
                    None => steps.push(plain(item)),
                }
                i += 1;
            }
            let text = format!(
                "{title}. {}{}",
                steps.join(" "),
                bad.as_ref()
                    .map(|b| format!(" Bad result: {b}"))
                    .unwrap_or_default()
            );
            if s.key == "top-3-checks-at-a-viewing" {
                p.rows.push((
                    "viewing_check",
                    json!({"line": n, "rank": rank.unwrap_or(0), "title": title, "steps": steps, "bad_result": bad}),
                ));
            }
            chunk(p, n, None, text);
            continue;
        }
        if t.starts_with("**Rejected claim") {
            rejected = true;
        }
        let label = rejected.then_some("Rejected");
        chunk(p, n, label, plain(t.trim_start_matches("- ")));
        i += 1;
    }
}
/// "1. **Gearbox: drive it cold and warm.**" → "Gearbox: drive it cold and warm".
fn numbered(t: &str) -> Option<String> {
    let (rank, rest) = t.split_once(". ")?;
    if rank.is_empty() || !rank.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let title = rest.trim().strip_prefix("**")?.strip_suffix("**")?;
    Some(title.trim().trim_end_matches('.').to_owned())
}

fn read_table(
    p: &mut Parsed,
    s: &Section,
    table: &[(usize, Vec<String>)],
    chunk: &mut impl FnMut(&mut Parsed, usize, Option<&str>, String),
) {
    let Some(((_, header), rest)) = table.split_first() else {
        return;
    };
    let Some((_, body)) = rest.split_first().filter(|((_, c), _)| separator(c)) else {
        p.problems
            .push(format!("{}: table without a header separator", s.heading));
        return;
    };
    let first = header[0].as_str();
    // The label legend repeats in every guide; it is not knowledge about the car.
    if first == "Label" {
        return;
    }
    let label_col = header.iter().position(|h| h == "Label");
    for (n, row) in body {
        if row.len() != header.len() {
            p.problems.push(format!(
                "{} line {n}: {} cells under a {}-column header",
                s.heading,
                row.len(),
                header.len()
            ));
            continue;
        }
        let label = label_col
            .map(|c| row[c].as_str())
            .filter(|l| LABELS.contains(l));
        let c = |i: usize| plain(&row[i]);
        let opt = |name: &str| header.iter().position(|h| h.starts_with(name)).map(c);
        let typed: Option<(&'static str, Value)> = match (s.key.as_str(), first) {
            ("at-a-glance", "Fact") => Some(("fact", json!({"fact": c(0), "value": c(1)}))),
            ("engines-and-versions", "Engine") => Some((
                "engine",
                json!({"name": c(0), "power_years": c(1), "gearboxes": c(2), "verdict": c(3)}),
            )),
            ("reliability", "Source") => Some((
                "reliability",
                json!({"source": c(0), "measures": c(1), "result": c(2)}),
            )),
            ("known-faults", "System") => Some((
                "fault",
                json!({"system": c(0), "fault": c(1), "applies_to": c(2), "symptoms": c(3), "sources": opt("Sources").unwrap_or_default()}),
            )),
            ("walk-away-deduct-or-ignore", "Finding") => Some((
                "verdict",
                json!({"finding": c(0), "verdict": c(1), "cost": c(2)}),
            )),
            ("recalls", "Recall") => Some((
                "recall",
                json!({"recall": c(0), "affected": c(1), "risk": c(2), "sources": opt("Sources")}),
            )),
            ("running-costs-in-austria", "Engine") => Some((
                "cost",
                json!({"kind": "tax", "item": c(0), "detail": (1..row.len()).map(c).collect::<Vec<_>>()}),
            )),
            ("running-costs-in-austria", "Cost") => Some((
                "cost",
                json!({"kind": "running", "item": c(0), "detail": [c(1)]}),
            )),
            ("service-and-wear-part-costs", "Job") => Some((
                "cost",
                json!({"kind": "service", "item": c(0), "detail": [c(1), c(2), c(3)]}),
            )),
            _ => None,
        };
        if let Some((table, mut v)) = typed {
            v["line"] = json!(n);
            v["label"] = json!(label);
            p.rows.push((table, v));
        }
        if s.key == "market-in-austria" {
            price_bands(p, header, *n, row);
        }
        let text = header
            .iter()
            .zip(row)
            .map(|(h, v)| format!("{}: {}", plain(h), plain(v)))
            .collect::<Vec<_>>()
            .join("; ");
        chunk(p, *n, label, format!("{}: {text}", s.heading));
    }
}

fn price_bands(p: &mut Parsed, header: &[String], n: usize, row: &[String]) {
    let mut band = |basis: &str, group: &str, mileage: &str, cell: &str| {
        let (year_from, year_to) = if basis == "mileage" {
            (None, None)
        } else {
            years(group)
        };
        if basis != "mileage" && year_from.is_none() {
            p.problems
                .push(format!("Market line {n}: unreadable year group '{group}'"));
            return;
        }
        match price_cell(cell) {
            Some((low, high, median, count)) => p.rows.push((
                "price_band",
                json!({"line": n, "basis": basis, "group_label": plain(group), "year_from": year_from,
                       "year_to": year_to, "mileage_band": mileage, "low_eur": low, "median_eur": median,
                       "high_eur": high, "n": count}),
            )),
            None => p
                .problems
                .push(format!("Market line {n}: unreadable price cell '{cell}'")),
        }
    };
    match header[0].as_str() {
        "First registered" if header.len() == 2 => {
            band("registration_year", &row[0], "All mileages", &row[1])
        }
        "First registered" => {
            for (j, h) in header.iter().enumerate().skip(1) {
                if h != "Typical mileage" {
                    band("year_and_mileage", &row[0], h, &row[j]);
                }
            }
        }
        "Mileage band" if header.len() == 2 => band("mileage", &row[0], &row[0], &row[1]),
        _ => (),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUIDE: &str = "# Buying Guide: VW Golf Mk7 (2012–2020), Austria\n\nNov 28, 2026 · Test\n\n## At a glance\n| Fact | Value | Label |\n| --- | --- | --- |\n| Years | 2012–2020 | Verified |\n\n| Label | Meaning | What |\n| --- | --- | --- |\n| Verified | Two sources | Verdict |\n## Engines and versions\n**Rejected claim.** One site says the 1.4 TSI has a chain.\n- *Forum:* removed because it contradicts two sources.\n\nThe safest pick is the 1.5 TSI evo for petrol buyers.\n## Market in Austria\n| First registered | Typical mileage | Under 100,000 km | 100,000–149,999 km | 150,000 km and more | All mileages |\n| --- | --- | --- | --- | --- | --- |\n| 2015–2016 | ~165,000 km | Too few (3) | €9,000–15,000 (€11,000), n=7 | €6,900–11,000 (€9,000), n=19 | €7,500–11,800 (€9,000), n=29 |\n| 2017–2019 (facelift) | ~115,000 km | €13,200–26,600 (€14,800), n=10 | €11,200–16,100 (€13,500), n=9 | €7,800–13,100 (€11,200), n=6 | €11,200–17,400 (€13,500), n=25 |\n\nSource: willhaben, saved 28 Nov 2026.\n## Known faults\n| System | Fault | Engines and years | Symptoms | Label | Sources |\n| --- | --- | --- | --- | --- | --- |\n| Cooling | Plastic thermostat module leaks | 2.0 TDI | Coolant loss | Verified | [hh-autos](https://example.invalid/a) |\n## Top-3 checks at a viewing\n1. **Coolant: look before the engine runs.**\n   - With the engine cold, the coolant level should sit between MIN and MAX.\n   - **Bad result:** residue or a wandering needle.\n## Walk away, deduct or ignore\n| Finding | Verdict | Cost to fix | Label |\n| --- | --- | --- | --- |\n| Coolant residue on a 2.0 TDI | Deduct | Up to €1,500 | Verified |\n## Sources\n- [Example source with a long title](https://example.invalid/b)\n";

    #[test]
    fn guide_tables_become_typed_rows_and_rejected_text_is_labelled() {
        let p = parse("golf.md", GUIDE).unwrap();
        assert_eq!(p.id, "vw-golf-mk7");
        assert_eq!(
            (
                p.make.as_deref(),
                p.model.as_deref(),
                p.generation.as_deref()
            ),
            (Some("VW"), Some("Golf"), Some("Mk7"))
        );
        assert_eq!((p.first_year, p.last_year), (Some(2012), Some(2020)));
        assert_eq!(p.market_observed.as_deref(), Some("2026-11-28"));
        assert!(p.problems.is_empty(), "{:?}", p.problems);
        let bands: Vec<_> = p.rows.iter().filter(|(t, _)| *t == "price_band").collect();
        assert_eq!(bands.len(), 8);
        let facelift = &bands[5].1;
        assert_eq!(
            (facelift["year_from"].as_i64(), facelift["year_to"].as_i64()),
            (Some(2017), Some(2019))
        );
        assert_eq!(bands[2].1["median_eur"], 9000);
        assert!(bands[0].1["median_eur"].is_null());
        let check = p.rows.iter().find(|(t, _)| *t == "viewing_check").unwrap();
        assert_eq!(check.1["bad_result"], "residue or a wandering needle.");
        let fault = p.rows.iter().find(|(t, _)| *t == "fault").unwrap();
        assert_eq!(fault.1["sources"], "hh-autos");
        let rejected: Vec<_> = p
            .chunks
            .iter()
            .filter(|c| c.label.as_deref() == Some("Rejected"))
            .collect();
        assert_eq!(rejected.len(), 2);
        assert!(p.chunks.iter().all(|c| c.section != "sources"));
        assert!(!p.chunks.iter().any(|c| c.text.contains("Two sources")));
    }

    #[test]
    fn broken_guides_report_instead_of_guessing() {
        assert!(parse("x.md", "no title").is_err());
        let p = parse(
            "x.md",
            &GUIDE
                .replace("(€9,000), n=19", "(€99,000), n=19")
                .replace("saved 28 Nov 2026", "saved recently"),
        )
        .unwrap();
        assert!(
            p.problems
                .iter()
                .any(|e| e.contains("unreadable price cell"))
        );
        assert!(p.problems.iter().any(|e| e.contains("saved DD Mon YYYY")));
    }

    #[test]
    fn every_repository_guide_parses_without_problems() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/research");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        let mut generations = 0;
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(e.path()).unwrap();
            if !super::super::is_guide(&name, &text) {
                continue;
            }
            let p = parse(&name, &text).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(p.problems.is_empty(), "{name}: {:?}", p.problems);
            generations += usize::from(p.kind == Kind::Generation);
        }
        assert!(generations == 0 || generations == 13, "{generations}");
    }
}
