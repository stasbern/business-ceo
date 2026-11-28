//! Runtime, allowlisted Markdown input. No directory crawl, web fetch or execution.
use super::Focus;
use crate::rag::{Guide, Passage};
use chrono::NaiveDate;
use regex::Regex;
use serde::Serialize;
use std::{collections::BTreeMap, io::Read, path::Path, sync::LazyLock};

const FILES: [(&str, &str); 2] = [
    ("golf", "Buying_Guide_VW_Golf_Mk7_20122020_Austria.md"),
    ("parts", "oem-part-lookup-playbook.md"),
];
const MAX_BYTES: u64 = 512 * 1024;
pub struct Section {
    pub heading: String,
    pub lines: Vec<(usize, String)>,
}
pub struct Document {
    pub name: &'static str,
    pub title: String,
    pub sections: BTreeMap<String, Section>,
}
pub struct Research {
    pub docs: BTreeMap<&'static str, Document>,
    pub indexes: BTreeMap<Focus, Guide>,
}
#[derive(Serialize)]
pub struct Cell {
    pub n: u32,
    pub low: Option<u32>,
    pub high: Option<u32>,
    pub median: Option<u32>,
    pub year_group: String,
    pub km_group: String,
    pub source: String,
    pub date: String,
    pub stale: bool,
}

fn slug(s: &str) -> String {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}
fn columns(line: &str) -> Vec<&str> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}
pub(super) fn usable_row(line: &str, label: usize) -> bool {
    matches!(columns(line).get(label), Some(&"Verified" | &"Sourced"))
}
pub fn source(doc: &str, section: &str, line: usize) -> String {
    format!("/research/{doc}/{section}#L{line}")
}
fn read_document(dir: &Path, name: &'static str) -> Option<Document> {
    let path = dir.join(name);
    if !std::fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > MAX_BYTES {
        return None;
    }
    let title = text
        .lines()
        .next()?
        .trim_start_matches('\u{feff}')
        .strip_prefix("# ")?
        .trim()
        .to_owned();
    let mut sections = BTreeMap::new();
    let mut current = None;
    for (i, line) in text.lines().enumerate() {
        if let Some(h) = line.strip_prefix("## ") {
            let key = slug(h);
            if sections.contains_key(&key) {
                return None;
            }
            sections.insert(
                key.clone(),
                Section {
                    heading: h.into(),
                    lines: Vec::new(),
                },
            );
            current = Some(key);
        } else if let Some(s) = current.as_ref().and_then(|k| sections.get_mut(k)) {
            s.lines.push((i + 1, line.to_owned()));
        }
    }
    Some(Document {
        name,
        title,
        sections,
    })
}
impl Research {
    pub fn load(dir: &Path, base: &Guide) -> Self {
        let docs = FILES
            .into_iter()
            .filter_map(|(id, name)| read_document(dir, name).map(|d| (id, d)))
            .collect();
        let mut r = Self {
            docs,
            indexes: BTreeMap::new(),
        };
        for focus in [Focus::Cooling, Focus::Gearbox, Focus::Body, Focus::Parts] {
            let passages = r.passages(focus);
            if !passages.is_empty() {
                r.indexes.insert(focus, base.research_index(passages));
            }
        }
        r
    }
    pub fn line(
        &self,
        doc: &str,
        section: &str,
        predicate: impl Fn(&str) -> bool,
    ) -> Option<(usize, &str)> {
        self.docs
            .get(doc)?
            .sections
            .get(section)?
            .lines
            .iter()
            .find(|(_, s)| predicate(s))
            .map(|(n, s)| (*n, s.as_str()))
    }
    /// Only curated, applicable sections enter a particular question. Research labels
    /// describe the author's review, not a confirmed defect, official law or fitment.
    fn passages(&self, focus: Focus) -> Vec<Passage> {
        let mut out = vec![];
        let mut add = |doc: &str, section: &str, n: usize, text: &str| {
            let text = text.trim().trim_start_matches("- ").trim();
            let text = text.split(" ([").next().unwrap_or(text).trim_end();
            if text.len() >= 12 && text.len() <= 1500 {
                out.push(Passage::from_research(
                    format!("{doc}-L{n}-{}", out.len()),
                    format!(
                        "{} · {}",
                        self.docs[doc].title, self.docs[doc].sections[section].heading
                    ),
                    text.into(),
                    source(doc, section, n),
                ));
            }
        };
        if focus == Focus::Parts {
            if let Some(d) = self.docs.get("parts") {
                for (key, section) in &d.sections {
                    if key.starts_with("step-5-") || key == "inputs" || key.starts_with("step-3-") {
                        // Select informational prose only; skip search recipes, code blocks and tool instructions.
                        if key.starts_with("step-5-") {
                            if let Some((n, s)) = section
                                .lines
                                .iter()
                                .find(|(_, l)| l.starts_with("- Cross-check"))
                            {
                                let joined = section
                                    .lines
                                    .iter()
                                    .skip_while(|(i, _)| i != n)
                                    .skip(1)
                                    .take_while(|(_, s)| s.starts_with("  "))
                                    .fold(s.clone(), |mut a, (_, s)| {
                                        a.push(' ');
                                        a.push_str(s.trim());
                                        a
                                    });
                                add("parts", key, *n, &joined);
                            }
                        } else if key == "inputs" {
                            for (n, s) in &section.lines {
                                if s.starts_with("- ") {
                                    add("parts", key, *n, s)
                                }
                            }
                        } else if let Some((n, s)) =
                            section.lines.iter().find(|(_, l)| l.starts_with("Rule:"))
                        {
                            let next = section
                                .lines
                                .iter()
                                .find(|(i, _)| *i == *n + 1)
                                .map(|(_, l)| l.as_str())
                                .unwrap_or("");
                            add("parts", key, *n, &format!("{s} {next}"));
                        }
                    }
                }
            }
        } else {
            let prefix = match focus {
                Focus::Cooling => "| Cooling | Plastic thermostat module",
                Focus::Gearbox => "| Gearbox | 7-speed dry DSG",
                Focus::Body => "| Body | Water gets in",
                Focus::Parts => unreachable!(),
            };
            if let Some((n, s)) = self.line("golf", "known-faults", |s| {
                s.starts_with(prefix) && usable_row(s, 4)
            }) {
                let cells = columns(s);
                if cells.len() >= 6 {
                    add("golf", "known-faults", n, cells[1]);
                    add("golf", "known-faults", n, cells[3]);
                }
            }
            if let Some(sec) = self
                .docs
                .get("golf")
                .and_then(|d| d.sections.get("top-3-checks-at-a-viewing"))
            {
                for (n, s) in &sec.lines {
                    let l = s.trim();
                    if match focus {
                        Focus::Cooling => {
                            l.starts_with("- With the engine cold")
                                || l.starts_with("- Ask for invoices for the thermostat")
                        }
                        Focus::Gearbox => l.starts_with("- DSG DQ200"),
                        Focus::Body => l.starts_with("While you are at it"),
                        _ => false,
                    } {
                        add("golf", "top-3-checks-at-a-viewing", *n, l);
                    }
                }
            }
        }
        out
    }
    pub fn market(&self, year: u32, km: u32) -> Option<Cell> {
        let document = self.docs.get("golf")?;
        let section = document.sections.get("market-in-austria")?;
        // Use the observation date, not the guide byline or today's ingestion date.
        static SAVED: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)\bsaved (\d{1,2} [A-Za-z]{3} \d{4})\b").unwrap());
        let date = section
            .lines
            .iter()
            .filter(|(_, l)| l.starts_with("Source:"))
            .find_map(|(_, s)| {
                NaiveDate::parse_from_str(&SAVED.captures(s)?[1], "%d %b %Y").ok()
            })?;
        let header = section
            .lines
            .iter()
            .find(|(_, s)| s.starts_with("| First registered |"))?;
        let headers = columns(&header.1);
        let km_group = match km {
            0..100_000 => "Under 100,000 km",
            100_000..150_000 => "100,000–149,999 km",
            _ => "150,000 km and more",
        };
        let col = headers.iter().position(|s| *s == km_group)?;
        static CELL: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^€([\d,]+)–([\d,]+) \(€([\d,]+)\), n=(\d+)$").unwrap());
        static THIN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^Too few \((\d+)\)$").unwrap());
        for (n, line) in &section.lines {
            if !line.starts_with('|') {
                continue;
            }
            let row = columns(line);
            let Some((start, end)) = row.first()?.split_once('–') else {
                continue;
            };
            let (Ok(start), Ok(end)) = (start.parse::<u32>(), end.parse::<u32>()) else {
                continue;
            };
            if !(start..=end).contains(&year) {
                continue;
            }
            let raw = *row.get(col)?;
            let mut c = Cell {
                n: 0,
                low: None,
                high: None,
                median: None,
                year_group: row[0].into(),
                km_group: km_group.into(),
                source: source("golf", "market-in-austria", *n),
                date: date.to_string(),
                stale: (chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now())
                    .date_naive()
                    - date)
                    .num_days()
                    > 30,
            };
            if let Some(m) = THIN.captures(raw) {
                c.n = m[1].parse().ok()?;
                return Some(c);
            }
            let m = CELL.captures(raw)?;
            c.n = m[4].parse().ok()?;
            if c.n >= 5 {
                let eur = |i: usize| m[i].replace(',', "").parse::<u32>().ok();
                let (low, mid, high) = (eur(1)?, eur(3)?, eur(2)?);
                if !(low..=high).contains(&mid) {
                    return None;
                }
                c.low = Some(low);
                c.median = Some(mid);
                c.high = Some(high);
            }
            return Some(c);
        }
        None
    }
}
