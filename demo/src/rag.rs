//! Small, read-only demo index. Rank fusion and embedding calls are adapted from
//! stasbern/svarog 89697a7 (rig/retrieval.rs and rig/knowledge/embedding.rs).
use anyhow::{Context, Result, ensure};
use rig::{DynModel, operation::Embedding, providers::openai::OpenAI};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::time::timeout;

#[derive(Deserialize)]
pub struct Passage {
    pub id: String,
    pub title: String,
    pub en: String,
    pub de: String,
    pub example: ExampleQuestion,
    #[serde(skip)]
    citation: Option<String>,
}
#[derive(Deserialize, Serialize)]
pub struct ExampleQuestion {
    pub en: String,
    pub de: String,
}
impl Passage {
    pub fn from_research(id: String, title: String, text: String, source: String) -> Self {
        Self {
            id,
            title,
            en: text,
            de: String::new(),
            example: ExampleQuestion {
                en: String::new(),
                de: String::new(),
            },
            citation: Some(source),
        }
    }
    pub fn source(&self) -> String {
        self.citation
            .clone()
            .unwrap_or_else(|| format!("/sources/{}", self.id))
    }
    pub fn text(&self, lang: &str) -> &str {
        if lang == "de" { &self.de } else { &self.en }
    }
}

pub struct Encoder {
    name: String,
    model: DynModel<Embedding>,
    query: String,
    document: String,
}
impl Encoder {
    pub fn new(provider: &OpenAI, name: &str, query: String, document: String) -> Result<Self> {
        ensure!(
            query.contains("{text}") && document.contains("{text}"),
            "Both embedding templates must contain {{text}}"
        );
        Ok(Self {
            name: name.into(),
            model: provider.embedding(name, None).into(),
            query,
            document,
        })
    }
    async fn encode(&self, inputs: Vec<String>) -> Result<Vec<Vec<f64>>> {
        let count = inputs.len();
        let reply = timeout(Duration::from_secs(120), self.model.call(inputs)).await??;
        let vectors: Vec<_> = reply.embeddings.into_iter().map(|e| e.vec).collect();
        ensure!(vectors.len() == count, "Wrong number of embeddings");
        let dims = vectors.first().context("No embedding")?.len();
        ensure!(
            dims > 0
                && vectors
                    .iter()
                    .all(|v| v.len() == dims && norm(v).is_finite() && norm(v) > 0.0),
            "Invalid embedding dimensions or values"
        );
        Ok(vectors)
    }
}
fn norm(v: &[f64]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

type DocumentVectors = tokio::sync::OnceCell<Vec<Vec<f64>>>;

pub struct Guide {
    pub docs: Vec<Passage>,
    words: Vec<Vec<String>>,
    semantic: Option<(Arc<Encoder>, DocumentVectors)>,
}

fn words(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "a", "an", "and", "are", "as", "at", "be", "can", "do", "for", "how", "i", "in", "is",
        "it", "my", "of", "on", "or", "the", "to", "what", "which", "with", "das", "dem", "den",
        "der", "die", "ein", "eine", "ich", "im", "in", "ist", "mit", "und", "was", "wie", "zu",
    ];
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !STOP.contains(w))
        .map(str::to_owned)
        .collect()
}

fn ranked(scores: impl Iterator<Item = (usize, f64)>) -> Vec<usize> {
    let mut scores: Vec<_> = scores.filter(|(_, s)| *s > 0.0 && s.is_finite()).collect();
    scores.sort_by(|(ai, a), (bi, b)| b.total_cmp(a).then(ai.cmp(bi)));
    scores.into_iter().take(24).map(|(i, _)| i).collect()
}

fn bm25(docs: &[Vec<String>], query: &str) -> Vec<usize> {
    let terms: BTreeSet<_> = words(query).into_iter().collect();
    let n = docs.len() as f64;
    let avg = docs.iter().map(Vec::len).sum::<usize>() as f64 / n;
    let mut scores = vec![0.0; docs.len()];
    for term in terms {
        let df = docs.iter().filter(|d| d.contains(&term)).count() as f64;
        let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
        for (i, d) in docs.iter().enumerate() {
            let tf = d.iter().filter(|w| **w == term).count() as f64;
            scores[i] += idf * tf * 2.2 / (tf + 1.2 * (0.25 + 0.75 * d.len() as f64 / avg));
        }
    }
    ranked(scores.into_iter().enumerate())
}

impl Guide {
    pub async fn new(encoder: Option<Encoder>) -> Result<Self> {
        let docs: Vec<Passage> = serde_json::from_str(include_str!("../corpus/guide.json"))?;
        let mut ids = BTreeSet::new();
        ensure!(
            !docs.is_empty()
                && docs.iter().all(|p| !p.id.is_empty()
                    && p.id.bytes().all(|c| c.is_ascii_lowercase() || c == b'-')
                    && ids.insert(&p.id)
                    && !p.title.trim().is_empty()
                    && !p.example.en.trim().is_empty()
                    && !p.example.de.trim().is_empty()
                    && !p.en.trim().is_empty()
                    && !p.de.trim().is_empty()),
            "Invalid demo corpus"
        );
        Ok(Self::index(docs, encoder.map(Arc::new)))
    }
    fn index(docs: Vec<Passage>, encoder: Option<Arc<Encoder>>) -> Self {
        let texts: Vec<_> = docs.iter().map(|p| format!("{}\n{}", p.en, p.de)).collect();
        let words = docs
            .iter()
            .zip(&texts)
            .map(|(p, t)| words(&format!("{} {t}", p.title)))
            .collect();
        // A restart just to reopen an inspection must not require a live model.
        let semantic = encoder.map(|e| (e, tokio::sync::OnceCell::new()));
        Self {
            docs,
            words,
            semantic,
        }
    }
    pub fn embedding_model(&self) -> Option<&str> {
        self.semantic.as_ref().map(|(e, _)| e.name.as_str())
    }
    pub fn research_index(&self, passages: Vec<Passage>) -> Self {
        Self::index(passages, self.semantic.as_ref().map(|(e, _)| e.clone()))
    }
    pub fn dimensions(&self) -> Option<usize> {
        self.semantic.as_ref()?.1.get()?.first().map(Vec::len)
    }
    #[cfg(feature = "saved-cars")]
    pub fn scoped(&self, coverage: &crate::model_guides::Coverage) -> Option<Self> {
        let crate::model_guides::Coverage::Sourced { checks, source, .. } = coverage else {
            return None;
        };
        let docs = checks
            .iter()
            .map(|c| Passage {
                id: c.id.clone(),
                title: c.part.clone(),
                en: c.prompt.clone(),
                de: c.prompt_de.clone(),
                example: ExampleQuestion {
                    en: String::new(),
                    de: String::new(),
                },
                citation: Some(format!("{}#page={}", source.url, c.page)),
            })
            .collect();
        Some(Self::index(
            docs,
            self.semantic.as_ref().map(|(e, _)| e.clone()),
        ))
    }
    pub fn method(&self) -> &'static str {
        if self.semantic.is_some() {
            "BM25 + vector (RRF)"
        } else {
            "BM25 (no embeddings configured)"
        }
    }
    pub async fn search(&self, query: &str) -> Result<Vec<&Passage>> {
        let lexical = bm25(&self.words, query);
        let mut fused = vec![0.0; self.docs.len()];
        let mut add_ranking = |ids: Vec<usize>| {
            for (index, id) in ids.into_iter().enumerate() {
                fused[id] += 1.0 / (60.0 + (index + 1) as f64);
            }
        };
        add_ranking(lexical);
        if let Some((e, cache)) = &self.semantic {
            let docs = cache
                .get_or_try_init(|| async {
                    let inputs = self
                        .docs
                        .iter()
                        .map(|p| {
                            e.document
                                .replace("{title}", &p.title)
                                .replace("{text}", &format!("{}\n{}", p.en, p.de))
                        })
                        .collect();
                    e.encode(inputs).await
                })
                .await?;
            let mut query_vectors = e.encode(vec![e.query.replace("{text}", query)]).await?;
            let q = query_vectors.pop().context("No query vector")?;
            ensure!(
                q.len() == docs[0].len(),
                "Query and document embedding dimensions differ"
            );
            let qnorm = norm(&q);
            add_ranking(ranked(docs.iter().enumerate().map(|(i, v)| {
                (
                    i,
                    v.iter().zip(&q).map(|(a, b)| a * b).sum::<f64>() / (norm(v) * qnorm),
                )
            })));
        }
        Ok(ranked(fused.into_iter().enumerate())
            .into_iter()
            .take(6)
            .map(|i| &self.docs[i])
            .collect())
    }
}
