//! The owner's parts table: one CSV row per OEM part for a fault or service job.
//! Rows link to a buying guide by vehicle name ("VW Golf Mk7 (2012–2020)" → vw-golf-mk7).
use super::markdown::slug;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const REQUIRED: [&str; 7] = [
    "model",
    "fault_or_job",
    "part",
    "oem_number",
    "oem_numbers_clean",
    "fits",
    "label",
];

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Source {
    pub name: String,
    pub url: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PartRow {
    pub key: String,
    pub vehicle: String,
    pub job: String,
    pub part: String,
    pub oem_text: String,
    pub oem_numbers: Vec<String>,
    pub fits: String,
    pub label: Option<String>,
    pub basis: Option<String>,
    pub sources: Vec<Source>,
    pub image_url: Option<String>,
    pub manual_url: Option<String>,
}

/// RFC 4180 records: quoted fields may hold commas, doubled quotes and line breaks.
fn records(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows = vec![];
    let (mut row, mut field) = (vec![], String::new());
    let (mut quoted, mut chars) = (
        false,
        text.trim_start_matches('\u{feff}').chars().peekable(),
    );
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') if field.is_empty() => quoted = true,
            (false, ',') => row.push(std::mem::take(&mut field)),
            (false, '\r') => (),
            (false, '\n') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => field.push(c),
        }
    }
    if quoted {
        return Err("unterminated quoted field".into());
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows.retain(|r| !(r.len() == 1 && r[0].trim().is_empty()));
    Ok(rows)
}

/// A CSV is the parts table when its header names the required columns.
pub fn is_parts(text: &str) -> bool {
    let header = text.lines().next().unwrap_or_default();
    REQUIRED
        .iter()
        .all(|c| header.contains(&format!("\"{c}\"")) || header.split(',').any(|h| h.trim() == *c))
}

/// Guide id for a vehicle name, the same slug the guide's own title produces.
pub fn guide_key(vehicle: &str) -> String {
    slug(vehicle.split(" (").next().unwrap_or(vehicle))
}

/// Part numbers compared without spaces, dots or dashes.
pub fn normalize(oem: &str) -> String {
    oem.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_uppercase()
}

fn https(url: &str) -> Option<String> {
    let u = url::Url::parse(url.trim()).ok()?;
    (u.scheme() == "https"
        && u.host().is_some()
        && u.username().is_empty()
        && u.password().is_none())
    .then(|| u.to_string())
}

/// (stable key, content without `file`) per row, and one problem per skipped row.
type Rows = (Vec<(String, Value)>, Vec<String>);

/// The key hashes the row's identity, so unchanged rows keep the cars that link to them.
pub fn parse(text: &str) -> Result<Rows, String> {
    let mut rows = records(text)?.into_iter();
    let header = rows.next().ok_or("empty file")?;
    let col = |name: &str| header.iter().position(|h| h.trim() == name);
    for c in REQUIRED {
        col(c).ok_or_else(|| format!("missing column {c}"))?;
    }
    let (mut out, mut problems, mut seen) = (vec![], vec![], BTreeSet::new());
    for (i, r) in rows.enumerate() {
        let line = i + 2;
        let get = |name: &str| {
            col(name)
                .and_then(|c| r.get(c))
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let (Some(vehicle), Some(part)) = (get("model"), get("part")) else {
            problems.push(format!("row {line}: no vehicle or part; skipped"));
            continue;
        };
        let clean = get("oem_numbers_clean").unwrap_or_default();
        let tokens: Vec<&str> = clean.split_whitespace().collect();
        // "G 052 180 A2" is one spaced VAG number, not four.
        let oem_numbers: Vec<String> = if tokens.iter().any(|t| t.len() < 5) {
            vec![normalize(&clean)]
        } else {
            tokens.iter().map(|t| normalize(t)).collect()
        }
        .into_iter()
        .filter(|n| n.len() >= 5)
        .collect();
        let mut sources = vec![];
        for k in 1..=5 {
            if let (Some(name), Some(url)) = (
                get(&format!("source_{k}_name")),
                get(&format!("source_{k}_url")).and_then(|u| https(&u)),
            ) {
                sources.push(json!({"name": name, "url": url}));
            }
        }
        let image_url = (get("image_status").as_deref() != Some("no_direct_image"))
            .then(|| get("image_url").and_then(|u| https(&u)))
            .flatten();
        let mut row = json!({
            "line": line,
            "guide": guide_key(&vehicle),
            "vehicle": vehicle,
            "job": get("fault_or_job").unwrap_or_default(),
            "part": part,
            "oem_text": get("oem_number").unwrap_or_default(),
            "oem_numbers": oem_numbers,
            "fits": get("fits").unwrap_or_default(),
            "label": get("label"),
            "basis": get("fault_basis"),
            "sources": sources,
            "image_url": image_url,
            "manual_url": get("manual_link").and_then(|u| https(&u)),
        });
        if let Some(o) = row.as_object_mut() {
            o.retain(|_, v| !v.is_null());
        }
        let identity = [
            &row["vehicle"],
            &row["job"],
            &row["part"],
            &row["oem_text"],
            &row["fits"],
        ]
        .map(|v| v.as_str().unwrap_or_default())
        .join("\u{1f}");
        let key = format!("{:x}", Sha256::digest(identity.as_bytes()))[..16].to_owned();
        if !seen.insert(key.clone()) {
            problems.push(format!("row {line}: repeats an earlier row; skipped"));
            continue;
        }
        out.push((key, row));
    }
    Ok((out, problems))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_fields_keep_commas_quotes_and_spaced_vag_numbers() {
        let csv = "\u{feff}\"model\",\"guide_id\",\"fault_or_job\",\"part\",\"oem_number\",\"oem_numbers_clean\",\"fits\",\"label\",\"fault_basis\",\"source_1_name\",\"source_1_url\",\"image_url\",\"image_status\",\"manual_link\"\r\n\
\"VW Golf Mk7 (2012–2020)\",\"volkswagen-golf-7\",\"Oil service, 2.0 TDI\",\"Oil \"\"filter\"\"\",\"03N115562B\",\"03N115562B\",\"EA288, 1.6 and 2.0\",\"Verified\",\"guide\",\"Cox\",\"https://cox.example/a\",\"https://img.example/x.jpg\",\"direct_url_available\",\"http://manual.example/\"\r\n\
\"Audi A4 B7 (2004–2009)\",\"audi-a4-b7\",\"CVT\",\"CVT fluid\",\"G 052 180 A2\",\"G 052 180 A2\",\"01J\",\"Verified\",\"\",\"\",\"\",\"\",\"no_direct_image\",\"\"\r\n\
\"BMW 3er E90 (2005–2013)\",\"x\",\"Chain\",\"Tensioner\",\"11318586699 (replaces 11318576201)\",\"11318586699 11318576201\",\"N47\",\"Sourced\",\"\",\"Bad\",\"javascript:alert(1)\",\"\",\"\",\"\"\r\n\
\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\r\n";
        assert!(is_parts(csv));
        let (rows, problems) = parse(csv).unwrap();
        let rows: Vec<Value> = rows.into_iter().map(|(_, r)| r).collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(problems, ["row 5: no vehicle or part; skipped"]);
        assert_eq!(rows[0]["guide"], "vw-golf-mk7");
        assert_eq!(rows[0]["job"], "Oil service, 2.0 TDI");
        assert_eq!(rows[0]["part"], "Oil \"filter\"");
        assert_eq!(
            rows[0]["sources"],
            json!([{"name":"Cox","url":"https://cox.example/a"}])
        );
        assert!(
            rows[0].get("manual_url").is_none(),
            "plain http is not linked"
        );
        assert_eq!(rows[1]["oem_numbers"], json!(["G052180A2"]));
        assert!(rows[1].get("image_url").is_none());
        assert_eq!(rows[2]["guide"], "bmw-3er-e90");
        assert_eq!(
            rows[2]["oem_numbers"],
            json!(["11318586699", "11318576201"])
        );
        assert_eq!(rows[2]["sources"], json!([]));
        assert!(!is_parts("\"model\",\"part\"\n"));
    }
}
