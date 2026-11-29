//! Persistent knowledge base in embedded SurrealDB, rebuilt from docs/research by file hash.
//! Code reads typed rows (prices, checks, faults, verdicts); retrieval reads `chunk`
//! through BM25 full text and, once embedded, Nomic vectors fused by reciprocal rank.
mod garage;
mod markdown;
mod parts;

pub use garage::{StoredCar, topic_key};
pub use parts::{PartRow, normalize as normalize_oem};

use crate::rag::{Encoder, Passage, words};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    io::Read,
    path::Path,
    sync::Arc,
};
use surrealdb::{
    Surreal,
    engine::local::{Db, RocksDb},
};
use tokio::sync::Mutex;

const MAX_BYTES: u64 = 512 * 1024;
const ROW_TABLES: [&str; 9] = [
    "fact",
    "engine",
    "price_band",
    "reliability",
    "fault",
    "viewing_check",
    "verdict",
    "recall",
    "cost",
];
const CANDIDATES: usize = 24;

/// Research files that become knowledge: generation guides and the parts playbook.
/// Project notes (RT-*, model-guide-pilot) are not buyer knowledge.
pub fn is_guide(name: &str, text: &str) -> bool {
    name.ends_with(".md")
        && (text
            .trim_start_matches('\u{feff}')
            .starts_with("# Buying Guide:")
            || name.contains("playbook"))
}
pub fn source(guide: &str, section: &str, line: i64) -> String {
    format!("/research/{guide}/{section}#L{line}")
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    pub guides: usize,
    pub chunks: usize,
    pub embedded: usize,
    /// off, pending, ready or failed.
    pub embedding: String,
    pub parts: usize,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct GuideRow {
    #[serde(rename = "key")]
    pub id: String,
    pub kind: String,
    pub file: String,
    pub title: String,
    pub byline: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub generation: Option<String>,
    pub first_year: Option<i64>,
    pub last_year: Option<i64>,
    pub market_observed: Option<String>,
    #[serde(default)]
    pub problems: Vec<String>,
}
impl GuideRow {
    pub fn vehicle(&self) -> String {
        [&self.make, &self.model, &self.generation]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ")
    }
    pub fn covers(&self, year: i64) -> bool {
        self.first_year.is_some_and(|f| f <= year) && self.last_year.is_none_or(|l| year <= l)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FactRow {
    pub fact: String,
    pub value: String,
    pub label: Option<String>,
    pub line: i64,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CheckRow {
    pub rank: i64,
    pub title: String,
    pub steps: Vec<String>,
    pub bad_result: Option<String>,
    pub line: i64,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FaultRow {
    pub system: String,
    pub fault: String,
    pub applies_to: String,
    pub symptoms: String,
    pub sources: String,
    pub label: Option<String>,
    pub line: i64,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct VerdictRow {
    pub finding: String,
    pub verdict: String,
    pub cost: String,
    pub label: Option<String>,
    pub line: i64,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Band {
    pub basis: String,
    pub group_label: String,
    pub mileage_band: String,
    pub low_eur: Option<i64>,
    pub median_eur: Option<i64>,
    pub high_eur: Option<i64>,
    pub n: i64,
    pub line: i64,
}
#[derive(Clone, Debug, Deserialize)]
pub struct SectionRow {
    pub heading: String,
    pub start: i64,
    pub lines: Vec<String>,
}
#[derive(Clone, Debug, Deserialize)]
struct ChunkRow {
    id: String,
    guide: String,
    section: String,
    heading: String,
    line: i64,
    text: String,
}

pub struct Kb {
    db: Surreal<Db>,
    encoder: Option<Arc<Encoder>>,
    writes: Mutex<()>,
    cars: Mutex<()>,
    status: std::sync::Mutex<Status>,
}

/// SCHEMAFULL `option<T>` fields take NONE, not NULL.
fn without_nulls(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.retain(|_, x| !x.is_null());
    }
    v
}

impl Kb {
    pub async fn open(path: &Path, encoder: Option<Arc<Encoder>>) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let db = Surreal::new::<RocksDb>(path).await.context(
            "Cannot open the knowledge base; check permissions and stop any other workbench using it",
        )?;
        db.use_ns("car_agent_at").use_db("kb").await?;
        db.query(include_str!("schema.surql"))
            .await?
            .check()
            .context("Knowledge-base schema")?;
        let embedding = if encoder.is_some() { "pending" } else { "off" };
        Ok(Self {
            db,
            encoder,
            writes: Mutex::new(()),
            cars: Mutex::new(()),
            status: std::sync::Mutex::new(Status {
                embedding: embedding.into(),
                ..Status::default()
            }),
        })
    }
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
    /// Vector search runs only once every passage has a vector. With a partial index,
    /// rank fusion favours embedded passages and buries the rest, so until then search stays BM25.
    pub fn vectors_ready(&self) -> bool {
        let s = self.status.lock().unwrap();
        self.encoder.is_some() && s.chunks > 0 && s.embedded >= s.chunks
    }
    pub fn embedder(&self) -> Option<&str> {
        self.encoder.as_deref().map(Encoder::name)
    }

    /// Re-read changed research files. Unchanged files keep their rows and vectors.
    pub async fn sync(&self, dir: &Path) -> Result<Status> {
        let _write = self.writes.lock().await;
        let mut problems = vec![];
        let mut seen = BTreeSet::new();
        let read = std::fs::read_dir(dir);
        let folder = read.is_ok();
        let entries = match read {
            Ok(e) => e.flatten().collect::<Vec<_>>(),
            Err(_) => {
                problems.push(format!(
                    "research folder not found: {}; the existing knowledge base is kept",
                    dir.display()
                ));
                vec![]
            }
        };
        let stored: BTreeMap<String, String> = self
            .values::<(String, String)>("SELECT VALUE [record::id(id), sha256] FROM guide")
            .await?
            .into_iter()
            .collect();
        let mut tables = vec![];
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let csv = name.ends_with(".csv");
            if !meta.is_file() || !(name.ends_with(".md") || csv) {
                continue;
            }
            let mut bytes = vec![];
            std::fs::File::open(entry.path())?
                .take(MAX_BYTES + 1)
                .read_to_end(&mut bytes)?;
            let Ok(text) = String::from_utf8(bytes) else {
                problems.push(format!("{name}: not UTF-8; ignored"));
                continue;
            };
            if csv {
                if parts::is_parts(&text) {
                    tables.push((name, text));
                }
                continue;
            }
            if !is_guide(&name, &text) {
                continue;
            }
            if text.len() as u64 > MAX_BYTES {
                problems.push(format!("{name}: over 512 KiB; ignored"));
                continue;
            }
            let parsed = match markdown::parse(&name, &text) {
                Ok(p) => p,
                Err(e) => {
                    problems.push(format!("{name}: {e}; ignored"));
                    continue;
                }
            };
            if !seen.insert(parsed.id.clone()) {
                problems.push(format!(
                    "{name}: another file already provides {}; ignored",
                    parsed.id
                ));
                continue;
            }
            let sha = format!("{:x}", Sha256::digest(text.as_bytes()));
            if stored.get(&parsed.id) != Some(&sha) {
                self.replace(&name, &sha, parsed).await?;
            }
        }
        if folder {
            for gone in stored.keys().filter(|id| !seen.contains(*id)) {
                self.delete(gone).await?;
            }
        }
        self.sync_parts(tables, folder, &mut problems).await?;
        for g in self.guides().await? {
            problems.extend(g.problems.iter().map(|p| format!("{}: {p}", g.file)));
        }
        self.refresh(problems).await
    }

    /// Parts tables are replaced per file when their hash changes; rows keep content-derived keys.
    async fn sync_parts(
        &self,
        tables: Vec<(String, String)>,
        folder: bool,
        problems: &mut Vec<String>,
    ) -> Result<()> {
        let stored: BTreeMap<String, String> = self
            .values::<(String, String)>("SELECT VALUE [record::id(id), sha256] FROM part_file")
            .await?
            .into_iter()
            .collect();
        let mut seen = BTreeSet::new();
        for (name, text) in tables {
            let key = markdown::slug(name.trim_end_matches(".csv"));
            seen.insert(key.clone());
            let (rows, skipped) = match parts::parse(&text) {
                Ok(parsed) => parsed,
                Err(e) => {
                    problems.push(format!("{name}: {e}; ignored"));
                    continue;
                }
            };
            problems.extend(skipped.into_iter().map(|p| format!("{name}: {p}")));
            let sha = format!("{:x}", Sha256::digest(text.as_bytes()));
            if stored.get(&key) == Some(&sha) {
                continue;
            }
            let rows: Vec<Value> = rows
                .into_iter()
                .map(|(k, row)| json!({"key": k, "row": row}))
                .collect();
            self.db
                .query(
                    "BEGIN TRANSACTION;
                     DELETE part WHERE file = $f;
                     FOR $r IN $rows {
                         CREATE type::record('part', $r.key) CONTENT object::extend($r.row,
                             { file: $f, guide: type::record('guide', $r.row.guide) });
                     };
                     UPSERT type::record('part_file', $f) CONTENT { sha256: $sha };
                     COMMIT TRANSACTION;",
                )
                .bind(("f", key))
                .bind(("rows", Value::from(rows)))
                .bind(("sha", sha))
                .await?
                .check()
                .with_context(|| format!("Cannot store {name} in the knowledge base"))?;
        }
        if folder {
            for gone in stored.keys().filter(|k| !seen.contains(*k)) {
                self.db
                    .query("DELETE part WHERE file = $f; DELETE type::record('part_file', $f);")
                    .bind(("f", gone.clone()))
                    .await?
                    .check()?;
            }
        }
        Ok(())
    }

    async fn replace(&self, file: &str, sha: &str, p: markdown::Parsed) -> Result<()> {
        let meta = without_nulls(json!({
            "kind": p.kind.as_str(), "file": file, "sha256": sha, "title": p.title,
            "byline": p.byline, "make": p.make, "model": p.model, "generation": p.generation,
            "first_year": p.first_year, "last_year": p.last_year,
            "market_observed": p.market_observed, "problems": p.problems,
        }));
        let sections: Vec<Value> = p
            .sections
            .iter()
            .map(
                |s| json!({"key": s.key, "heading": s.heading, "start": s.start, "lines": s.lines}),
            )
            .collect();
        let chunks: Vec<Value> = p
            .chunks
            .iter()
            .map(|c| {
                without_nulls(
                    json!({"section": c.section, "heading": c.heading, "line": c.line,
                                     "label": c.label, "text": c.text}),
                )
            })
            .collect();
        let mut sql = String::from(
            "BEGIN TRANSACTION; LET $g = type::record('guide', $id);
             DELETE chunk_vec WHERE guide = $g; DELETE chunk WHERE guide = $g; DELETE section WHERE guide = $g;",
        );
        for t in ROW_TABLES {
            sql.push_str(&format!(" DELETE {t} WHERE guide = $g;"));
        }
        sql.push_str(
            " DELETE $g; CREATE $g CONTENT $meta;
              FOR $r IN $sections { CREATE section CONTENT object::extend($r, { guide: $g }); };
              FOR $r IN $chunks { CREATE chunk CONTENT object::extend($r, { guide: $g }); };",
        );
        for t in ROW_TABLES {
            sql.push_str(&format!(
                " FOR $r IN ${t} {{ CREATE {t} CONTENT object::extend($r, {{ guide: $g }}); }};"
            ));
        }
        sql.push_str(" COMMIT TRANSACTION;");
        let mut q = self
            .db
            .query(sql)
            .bind(("id", p.id.clone()))
            .bind(("meta", meta))
            .bind(("sections", Value::from(sections)))
            .bind(("chunks", Value::from(chunks)));
        for t in ROW_TABLES {
            let rows: Vec<Value> = p
                .rows
                .iter()
                .filter(|(table, _)| *table == t)
                .map(|(_, v)| without_nulls(v.clone()))
                .collect();
            q = q.bind((t, Value::from(rows)));
        }
        q.await?
            .check()
            .with_context(|| format!("Cannot store {file} in the knowledge base"))?;
        Ok(())
    }
    async fn delete(&self, id: &str) -> Result<()> {
        let mut sql = String::from(
            "LET $g = type::record('guide', $id); DELETE chunk_vec WHERE guide = $g; DELETE chunk WHERE guide = $g; DELETE section WHERE guide = $g;",
        );
        for t in ROW_TABLES {
            sql.push_str(&format!(" DELETE {t} WHERE guide = $g;"));
        }
        sql.push_str(" DELETE $g;");
        self.db
            .query(sql)
            .bind(("id", id.to_owned()))
            .await?
            .check()?;
        Ok(())
    }
    async fn refresh(&self, problems: Vec<String>) -> Result<Status> {
        let guides = self.count("guide").await?;
        let chunks = self.count("chunk").await?;
        // Only the configured model's vectors count: after a model change the old ones do not
        // match its queries, so embedding must run again before vector search can.
        let embedded = match &self.encoder {
            Some(e) => self.count_vectors(e.name()).await?,
            None => self.count("chunk_vec").await?,
        };
        let parts = self.count("part").await?;
        let mut s = self.status.lock().unwrap();
        s.guides = guides;
        s.chunks = chunks;
        s.embedded = embedded;
        s.parts = parts;
        s.problems = problems;
        if self.encoder.is_some() && s.embedding != "failed" {
            s.embedding = if embedded == chunks {
                "ready"
            } else {
                "pending"
            }
            .into();
        }
        Ok(s.clone())
    }

    /// Embed every chunk without a vector from the configured model. Safe to rerun.
    pub async fn embed_missing(&self) -> Result<usize> {
        let Some(encoder) = &self.encoder else {
            return Ok(0);
        };
        let _write = self.writes.lock().await;
        let model = encoder.name().to_owned();
        let stored: Vec<Value> = self
            .values("SELECT VALUE [model, dimension] FROM kb_meta:embedding")
            .await?;
        if stored
            .first()
            .is_some_and(|m| m[0].as_str() != Some(model.as_str()))
        {
            // A different model's vectors are not comparable with this model's queries.
            self.db
                .query("DELETE chunk_vec; REMOVE INDEX IF EXISTS chunk_vec_hnsw ON chunk_vec; DELETE kb_meta:embedding;")
                .await?
                .check()?;
        }
        let mut dimension = stored
            .first()
            .filter(|m| m[0].as_str() == Some(model.as_str()))
            .and_then(|m| m[1].as_u64());
        // Read which chunks already have a vector once: a per-batch `NOT IN` subquery
        // rescans chunk_vec for every chunk and took minutes per batch at ~1,000 rows.
        let have: HashSet<String> = self
            .values::<String>("SELECT VALUE record::id(chunk) FROM chunk_vec")
            .await?
            .into_iter()
            .collect();
        let missing: Vec<ChunkRow> = self
            .rows::<ChunkRow>(
                "SELECT record::id(id) AS id, record::id(guide) AS guide, section, heading, line, text FROM chunk",
                None,
            )
            .await?
            .into_iter()
            .filter(|c| !have.contains(&c.id))
            .collect();
        let mut done = 0;
        for batch in missing.chunks(32) {
            let docs: Vec<_> = batch
                .iter()
                .map(|c| (format!("{} · {}", c.guide, c.heading), c.text.clone()))
                .collect();
            let vectors = encoder.embed_documents(&docs).await?;
            let dim = vectors[0].len() as u64;
            if dimension.is_none() {
                self.db
                    .query(format!(
                        "DEFINE INDEX IF NOT EXISTS chunk_vec_hnsw ON chunk_vec FIELDS embedding HNSW DIMENSION {dim} DIST COSINE;
                         UPSERT kb_meta:embedding CONTENT {{ model: $m, dimension: {dim} }};"
                    ))
                    .bind(("m", model.clone()))
                    .await?
                    .check()?;
                dimension = Some(dim);
            }
            anyhow::ensure!(
                dimension == Some(dim),
                "Embedding dimension changed from {dimension:?} to {dim}"
            );
            let rows: Vec<Value> = batch
                .iter()
                .zip(vectors)
                .map(|(c, v)| json!({"chunk": c.id, "guide": c.guide, "embedding": v}))
                .collect();
            self.db
                .query(
                    "FOR $r IN $rows { CREATE chunk_vec CONTENT {
                        chunk: type::record('chunk', $r.chunk), guide: type::record('guide', $r.guide),
                        model: $m, embedding: $r.embedding } };",
                )
                .bind(("rows", Value::from(rows)))
                .bind(("m", model.clone()))
                .await?
                .check()?;
            done += batch.len();
            self.status.lock().unwrap().embedded += batch.len();
        }
        let mut s = self.status.lock().unwrap();
        s.embedding = "ready".into();
        Ok(done)
    }
    pub fn embedding_failed(&self, reason: &str) {
        self.status.lock().unwrap().embedding = format!("failed: {reason}");
    }

    async fn count_vectors(&self, model: &str) -> Result<usize> {
        let rows: Vec<Value> = self
            .db
            .query("SELECT count() AS n FROM chunk_vec WHERE model = $m GROUP ALL")
            .bind(("m", model.to_owned()))
            .await?
            .take(0)?;
        Ok(rows.first().and_then(|r| r["n"].as_u64()).unwrap_or(0) as usize)
    }
    async fn count(&self, table: &str) -> Result<usize> {
        let rows: Vec<Value> = self
            .values(&format!("SELECT count() AS n FROM {table} GROUP ALL"))
            .await?;
        Ok(rows.first().and_then(|r| r["n"].as_u64()).unwrap_or(0) as usize)
    }
    async fn values<T: DeserializeOwned>(&self, sql: &str) -> Result<Vec<T>> {
        let v: Vec<Value> = self.db.query(sql.to_owned()).await?.take(0)?;
        v.into_iter()
            .map(|v| serde_json::from_value(v).map_err(Into::into))
            .collect()
    }
    async fn rows<T: DeserializeOwned>(&self, sql: &str, guide: Option<&str>) -> Result<Vec<T>> {
        let v: Vec<Value> = self
            .db
            .query(sql.to_owned())
            .bind(("g", guide.unwrap_or_default().to_owned()))
            .await?
            .take(0)?;
        v.into_iter()
            .map(|v| serde_json::from_value(v).map_err(Into::into))
            .collect()
    }

    pub async fn guides(&self) -> Result<Vec<GuideRow>> {
        self.rows(
            "SELECT record::id(id) AS key, * FROM guide ORDER BY make, model, first_year",
            None,
        )
        .await
    }
    pub async fn guide(&self, id: &str) -> Result<Option<GuideRow>> {
        Ok(self
            .rows(
                "SELECT record::id(id) AS key, * FROM type::record('guide', $g)",
                Some(id),
            )
            .await?
            .pop())
    }
    pub async fn facts(&self, guide: &str) -> Result<Vec<FactRow>> {
        self.rows(
            "SELECT * FROM fact WHERE guide = type::record('guide', $g) ORDER BY line",
            Some(guide),
        )
        .await
    }
    pub async fn checks(&self, guide: &str) -> Result<Vec<CheckRow>> {
        self.rows(
            "SELECT * FROM viewing_check WHERE guide = type::record('guide', $g) ORDER BY rank",
            Some(guide),
        )
        .await
    }
    pub async fn faults(&self, guide: &str) -> Result<Vec<FaultRow>> {
        self.rows(
            "SELECT * FROM fault WHERE guide = type::record('guide', $g) AND label != 'Rejected' ORDER BY line",
            Some(guide),
        )
        .await
    }
    pub async fn verdicts(&self, guide: &str) -> Result<Vec<VerdictRow>> {
        self.rows(
            "SELECT * FROM verdict WHERE guide = type::record('guide', $g) AND label != 'Rejected' ORDER BY line",
            Some(guide),
        )
        .await
    }
    pub async fn section(&self, guide: &str, key: &str) -> Result<Option<SectionRow>> {
        let v: Vec<Value> = self
            .db
            .query("SELECT * FROM section WHERE guide = type::record('guide', $g) AND key = $k")
            .bind(("g", guide.to_owned()))
            .bind(("k", key.to_owned()))
            .await?
            .take(0)?;
        Ok(v.into_iter()
            .next()
            .map(serde_json::from_value)
            .transpose()?)
    }
    /// A guide's whole text as stored, section by section (the parts playbook is read this way).
    pub async fn text(&self, guide: &str) -> Result<String> {
        let sections: Vec<SectionRow> = self
            .rows(
                "SELECT heading, start, lines FROM section WHERE guide = type::record('guide', $g) ORDER BY start",
                Some(guide),
            )
            .await?;
        Ok(sections
            .iter()
            .map(|s| format!("## {}\n{}", s.heading, s.lines.join("\n")))
            .collect::<Vec<_>>()
            .join("\n"))
    }
    /// Parts-table rows for a guide's vehicle, in file order.
    pub async fn parts(&self, guide: &str) -> Result<Vec<PartRow>> {
        self.rows(
            "SELECT record::id(id) AS key, * FROM part WHERE guide = type::record('guide', $g) ORDER BY file, line",
            Some(guide),
        )
        .await
    }
    /// Whether the guide's price table is split by mileage as well as registration year.
    pub async fn needs_mileage(&self, guide: &str) -> Result<bool> {
        Ok(!self
            .rows::<Value>(
                "SELECT line FROM price_band WHERE guide = type::record('guide', $g) AND basis = 'year_and_mileage' LIMIT 1",
                Some(guide),
            )
            .await?
            .is_empty())
    }
    /// The registration-year row (and mileage column for a joint table) covering this car.
    /// Separate year and mileage tables are never combined into an invented joint cell.
    pub async fn price_band(
        &self,
        guide: &str,
        year: i64,
        km: Option<i64>,
    ) -> Result<Option<Band>> {
        let joint = self.needs_mileage(guide).await?;
        let mileage = match (joint, km) {
            (false, _) => "All mileages",
            (true, None) => return Ok(None),
            (true, Some(0..100_000)) => "Under 100,000 km",
            (true, Some(100_000..150_000)) => "100,000–149,999 km",
            (true, Some(_)) => "150,000 km and more",
        };
        let v: Vec<Value> = self
            .db
            .query(
                "SELECT * FROM price_band WHERE guide = type::record('guide', $g) AND basis = $b
                 AND year_from <= $y AND year_to >= $y AND mileage_band = $m ORDER BY line LIMIT 1",
            )
            .bind(("g", guide.to_owned()))
            .bind((
                "b",
                if joint {
                    "year_and_mileage"
                } else {
                    "registration_year"
                }
                .to_owned(),
            ))
            .bind(("y", year))
            .bind(("m", mileage.to_owned()))
            .await?
            .take(0)?;
        Ok(v.into_iter()
            .next()
            .map(serde_json::from_value)
            .transpose()?)
    }

    /// Hybrid retrieval: BM25 (any query word) and, when embedded, HNSW nearest
    /// neighbours, fused by reciprocal rank. Rejected claims never qualify.
    pub async fn search(
        &self,
        query: &str,
        guide: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Passage>> {
        self.search_with(query, guide, limit, true).await
    }
    /// Keyword-only retrieval: no embedding call.
    pub async fn search_text(
        &self,
        query: &str,
        guide: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Passage>> {
        self.search_with(query, guide, limit, false).await
    }
    async fn search_with(
        &self,
        query: &str,
        guide: Option<&str>,
        limit: usize,
        vectors: bool,
    ) -> Result<Vec<Passage>> {
        let filter = if guide.is_some() {
            "AND guide = type::record('guide', $g)"
        } else {
            ""
        };
        let terms = words(query).join(" ");
        let mut lists: Vec<Vec<String>> = vec![];
        if !terms.is_empty() {
            let text: Vec<String> = self
                .db
                .query(format!(
                    "SELECT VALUE id FROM (SELECT record::id(id) AS id, search::score(1) AS score FROM chunk
                     WHERE text @1,OR@ $q AND label != 'Rejected' {filter} ORDER BY score DESC LIMIT {CANDIDATES})"
                ))
                .bind(("q", terms))
                .bind(("g", guide.unwrap_or_default().to_owned()))
                .await?
                .take(0)?;
            lists.push(text);
        }
        if vectors
            && let Some(encoder) = &self.encoder
            && self.vectors_ready()
        {
            let v = encoder.embed_query(query).await?;
            let near: Vec<String> = self
                .db
                .query(format!(
                    "SELECT VALUE record::id(chunk) FROM (SELECT chunk, vector::distance::knn() AS d FROM chunk_vec
                     WHERE embedding <|{CANDIDATES},64|> $v {filter} ORDER BY d) WHERE chunk.label != 'Rejected'"
                ))
                .bind(("v", v))
                .bind(("g", guide.unwrap_or_default().to_owned()))
                .await?
                .take(0)?;
            lists.push(near);
        }
        let mut fused: BTreeMap<String, f64> = BTreeMap::new();
        for list in &lists {
            for (rank, id) in list.iter().enumerate() {
                *fused.entry(id.clone()).or_default() += 1.0 / (60.0 + rank as f64 + 1.0);
            }
        }
        let mut ranked: Vec<_> = fused.into_iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let ids: Vec<String> = ranked.into_iter().take(limit).map(|(id, _)| id).collect();
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let rows: Vec<ChunkRow> = {
            let v: Vec<Value> = self
                .db
                .query(
                    "SELECT record::id(id) AS id, record::id(guide) AS guide, section, heading, line, text
                     FROM chunk WHERE record::id(id) IN $ids",
                )
                .bind(("ids", ids.clone()))
                .await?
                .take(0)?;
            v.into_iter()
                .map(serde_json::from_value)
                .collect::<Result<_, _>>()?
        };
        Ok(ids
            .iter()
            .filter_map(|id| rows.iter().find(|r| &r.id == id))
            .map(|r| {
                Passage::from_research(
                    r.id.clone(),
                    format!("{} · {}", r.guide, r.heading),
                    r.text.clone(),
                    source(&r.guide, &r.section, r.line),
                )
            })
            .collect())
    }
}

#[cfg(test)]
pub(crate) mod tests;
