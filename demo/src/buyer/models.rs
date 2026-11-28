//! Explicit generation identifiers only: a registration year alone is not model identity.
use regex::Regex;
use std::sync::LazyLock;
pub(super) struct Model {
    pub id: &'static str,
    pub file: &'static str,
    pub make: &'static str,
    pub kind: &'static str,
    pub years: (u32, u32),
    pattern: Regex,
}
pub(super) static MODELS: LazyLock<Vec<Model>> = LazyLock::new(|| {
    let rows = [
        (
            "audi-a4-b7",
            "Audi",
            "A4 B7",
            2004,
            2009,
            r"Audi\s+A4(?:\s+(?:Avant|Limousine|Cabriolet))?\s+B7",
        ),
        (
            "audi-a4-b8",
            "Audi",
            "A4 B8",
            2007,
            2015,
            r"Audi\s+A4(?:\s+(?:Avant|Limousine|allroad))?\s+B8",
        ),
        (
            "audi-a4-b9",
            "Audi",
            "A4 B9",
            2015,
            2024,
            r"Audi\s+A4(?:\s+(?:Avant|Limousine|allroad))?\s+B9",
        ),
        (
            "audi-a6-c6",
            "Audi",
            "A6 C6",
            2004,
            2011,
            r"Audi\s+A6(?:\s+(?:Avant|Limousine|allroad))?\s+C6",
        ),
        (
            "audi-a6-c7",
            "Audi",
            "A6 C7",
            2011,
            2018,
            r"Audi\s+A6(?:\s+(?:Avant|Limousine|allroad))?\s+C7",
        ),
        (
            "audi-a6-c8",
            "Audi",
            "A6 C8",
            2018,
            2025,
            r"Audi\s+A6(?:\s+(?:Avant|Limousine|allroad))?\s+C8",
        ),
        (
            "bmw-3er-reihe-e90",
            "BMW",
            "3er E90 family",
            2005,
            2013,
            r"BMW\s+(?:(?:3er|3[0-9]{2}[a-z]{0,2})(?:\s+Touring)?\s+)?E9[0-3]",
        ),
        (
            "bmw-3er-reihe-f30",
            "BMW",
            "3er F30 family",
            2012,
            2019,
            r"BMW\s+(?:(?:3er|3[0-9]{2}[a-z]{0,2})(?:\s+Touring)?\s+)?F3[01]",
        ),
        (
            "bmw-3er-reihe-g20",
            "BMW",
            "3er G20 family",
            2019,
            2026,
            r"BMW\s+(?:(?:3er|3[0-9]{2}[a-z]{0,2})(?:\s+Touring)?\s+)?G2[01]",
        ),
        (
            "volkswagen-golf-5",
            "Volkswagen",
            "Golf Mk5",
            2003,
            2009,
            r"(?:VW|Volkswagen)[\s-]+Golf[\s-]+(?:Mk\s*5|5|V)",
        ),
        (
            "volkswagen-golf-6",
            "Volkswagen",
            "Golf Mk6",
            2008,
            2013,
            r"(?:VW|Volkswagen)[\s-]+Golf[\s-]+(?:Mk\s*6|6|VI)",
        ),
        (
            "volkswagen-golf-8",
            "Volkswagen",
            "Golf Mk8",
            2019,
            2026,
            r"(?:VW|Volkswagen)[\s-]+Golf[\s-]+(?:Mk\s*8|8|VIII)",
        ),
    ];
    let files = [
        "audi-a4-b7.md",
        "audi-a4-b8.md",
        "audi-a4-b9.md",
        "audi-a6-c6.md",
        "audi-a6-c7.md",
        "audi-a6-c8.md",
        "bmw-3er-reihe-e90.md",
        "bmw-3er-reihe-f30.md",
        "bmw-3er-reihe-g20.md",
        "volkswagen-golf-5.md",
        "volkswagen-golf-6.md",
        "volkswagen-golf-8.md",
    ];
    rows.into_iter()
        .zip(files)
        .map(|((id, make, kind, a, b, p), file)| Model {
            id,
            file,
            make,
            kind,
            years: (a, b),
            pattern: Regex::new(&format!(r"(?i)\b(?:{p})\b")).unwrap(),
        })
        .collect()
});
pub(super) fn matched(s: &str) -> Option<(&'static Model, &str)> {
    static EXCLUDE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:e[ -]?tron|RS[46]|S[46]|CrossGolf|Sportsvan|Golf\s+(?:\w+\s+)?Plus|Jetta|M3|i4)\b").unwrap()
    });
    if EXCLUDE.is_match(s) {
        return None;
    }
    let mut hits = MODELS
        .iter()
        .filter_map(|m| m.pattern.find(s).map(|v| (m, v.as_str())));
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}
