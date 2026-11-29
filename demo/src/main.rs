mod ai;
mod buyer;
#[cfg(feature = "saved-cars")]
mod cars;
mod catalog;
mod kb;
mod manual;
mod market_examples;
mod model_guides;
#[cfg(test)]
mod protocol_tests;
mod rag;
mod seller;
mod vin;
mod web;

use ai::{Agents, connect, setting};
use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use kb::Kb;
use rag::Encoder;
#[cfg(feature = "saved-cars")]
use rag::Guide;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

struct App {
    model_guides: Arc<model_guides::Catalog>,
    #[cfg(feature = "saved-cars")]
    cars: Option<cars::Store>,
    chat: Option<Chat>,
    kb: Arc<Kb>,
    encoder: Option<Arc<Encoder>>,
}
/// The configured chat model. Absent, the workbench still serves everything that needs no model.
struct Chat {
    agents: Arc<Agents>,
    model: String,
    mode: String,
}
type Shared = State<Arc<App>>;
type Failure = (StatusCode, Json<Value>);
fn failure(status: StatusCode, message: &'static str) -> Failure {
    (status, Json(json!({"error":message})))
}
fn chat(app: &App) -> Result<&Chat, Failure> {
    app.chat.as_ref().ok_or_else(|| {
        failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "No chat model is configured. Set LLM_BASE_URL and BASE_MODEL in the repository-root .env and restart.",
        )
    })
}
/// Dated asking prices and postings are flagged as possibly out of date after 30 days.
fn possibly_stale(date: chrono::NaiveDate) -> bool {
    let today = chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now()).date_naive();
    possibly_stale_on(date, today)
}
fn possibly_stale_on(date: chrono::NaiveDate, today: chrono::NaiveDate) -> bool {
    (today - date).num_days() > 30
}

#[derive(Deserialize)]
struct Listing {
    text: String,
}
#[derive(Deserialize)]
struct Question {
    question: String,
    language: String,
}

async fn listing(State(app): Shared, Json(input): Json<Listing>) -> Result<Json<Value>, Failure> {
    if input.text.trim().is_empty() || input.text.chars().count() > 24_000 {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            "Enter 1 to 24,000 characters of listing text.",
        ));
    }
    let chat = chat(&app)?;
    let facts = chat.agents.read_posting(&input.text).await.map_err(|e| {
        agent_failure(&e, "Extraction failed. Check the endpoint, model ID, key, and extraction mode. No sample output was substituted.")
    })?;
    let seller_questions = seller::draft(&facts);
    let model_checks = app.model_guides.lookup(&facts);
    #[cfg(feature = "saved-cars")]
    let preview_id = if let Some(store) = &app.cars {
        Some(store.prepare_preview(&facts, &model_checks).await)
    } else {
        None
    };
    #[cfg(not(feature = "saved-cars"))]
    let preview_id: Option<String> = None;
    Ok(Json(json!({
        "model": chat.model,
        "facts": facts,
        "source": "submitted listing",
        "seller_questions": seller_questions,
        "model_checks": model_checks,
        "preview_id": preview_id
    })))
}

fn valid_question(input: &Question) -> Result<(), Failure> {
    if input.question.trim().is_empty()
        || input.question.chars().count() > 1000
        || !matches!(input.language.as_str(), "en" | "de")
    {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            "Enter a question (1–1000 characters) and choose en or de.",
        ));
    }
    Ok(())
}
fn retrieval(kb: &Kb) -> &'static str {
    if kb.vectors_ready() {
        "BM25 + vector (RRF) over the research knowledge base"
    } else {
        "BM25 over the research knowledge base"
    }
}

/// A question across every research guide: hybrid retrieval, then a verbatim quote.
async fn ask(State(app): Shared, Json(input): Json<Question>) -> Result<Json<Value>, Failure> {
    valid_question(&input)?;
    let chat = chat(&app)?;
    let hits = app.kb.search(&input.question, None, 6).await.map_err(|e| {
        eprintln!("Research question: search failed: {e:#}");
        failure(
            StatusCode::BAD_GATEWAY,
            "Research retrieval failed. Check the embedding service, or the startup log for the knowledge base.",
        )
    })?;
    let refs: Vec<_> = hits.iter().collect();
    let answer = chat
        .agents
        .answer(&input.question, &input.language, &refs)
        .await
        .map_err(|e| {
            agent_failure(
                &e,
                "Guide chat failed. Check your chat endpoint, model ID and key.",
            )
        })?;
    Ok(Json(json!({
        "answer": answer,
        "retrieval": retrieval(&app.kb),
        "embedding_model": app.kb.embedder(),
        "retrieved": hits.iter().map(|p| &p.id).collect::<Vec<_>>(),
        "chat_called": !hits.is_empty(),
        "model": chat.model
    })))
}
#[cfg(feature = "saved-cars")]
async fn answer_index(app: &App, guide: &Guide, input: &Question) -> Result<Json<Value>, Failure> {
    query_guide(chat(app)?, guide, input).await
}

#[cfg(feature = "saved-cars")]
async fn query_guide(chat: &Chat, guide: &Guide, input: &Question) -> Result<Json<Value>, Failure> {
    valid_question(input)?;
    let hits = guide.search(&input.question).await.map_err(|_| {
        failure(
            StatusCode::BAD_GATEWAY,
            "Embedding retrieval unavailable. Check the configured embedding service and model.",
        )
    })?;
    let answer = chat
        .agents
        .answer(&input.question, &input.language, &hits)
        .await
        .map_err(|e| {
            agent_failure(
                &e,
                "Guide chat failed. Check your chat endpoint, model ID and key.",
            )
        })?;
    Ok(Json(json!({
        "answer": answer,
        "retrieval": guide.method(),
        "embedding_model": guide.embedding_model(),
        "dimensions": guide.dimensions(),
        "retrieved": hits.iter().map(|p| &p.id).collect::<Vec<_>>(),
        "chat_called": !hits.is_empty(),
        "model": chat.model
    })))
}

// User-triggered test, not a startup probe. Only research guide text is sent.
async fn model_check(State(app): Shared, Json(_): Json<Empty>) -> Result<Json<Value>, Failure> {
    let Some(chat) = &app.chat else {
        return Ok(Json(json!({
            "ok": false,
            "reason": "No chat model configured. Set LLM_BASE_URL and BASE_MODEL and restart. Neither model was called."
        })));
    };
    check_pair(chat, app.encoder.as_deref(), &app.kb).await
}

const PAIR_QUESTION: &str = "Which plastic part leaks coolant on the Golf Mk7 2.0 TDI?";
/// Nomic re-ranks Golf Mk7 research passages for a fixed question; Inkling must quote the cooling fault.
async fn check_pair(
    chat: &Chat,
    encoder: Option<&Encoder>,
    kb: &Kb,
) -> Result<Json<Value>, Failure> {
    let Some(encoder) = encoder else {
        return Ok(Json(
            json!({"ok":false,"reason":"No embedding model configured. Set EMBEDDING_MODEL to its served ID and restart. Neither model was called."}),
        ));
    };
    let unavailable = |_| {
        failure(
            StatusCode::BAD_GATEWAY,
            "Embedding call failed. Check EMBEDDING_BASE_URL and EMBEDDING_MODEL.",
        )
    };
    let mut hits = kb
        .search_text(PAIR_QUESTION, Some("vw-golf-mk7"), 8)
        .await
        .map_err(|_| {
            failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The knowledge base could not be read.",
            )
        })?;
    if hits.is_empty() {
        return Ok(Json(
            json!({"ok":false,"reason":"The Golf Mk7 research guide is not in the knowledge base, so there is nothing to check against."}),
        ));
    }
    let query = encoder
        .embed_query(PAIR_QUESTION)
        .await
        .map_err(unavailable)?;
    let docs: Vec<_> = hits
        .iter()
        .map(|p| (p.title.clone(), p.en.clone()))
        .collect();
    let vectors = encoder.embed_documents(&docs).await.map_err(unavailable)?;
    let cosine = |v: &[f64]| {
        let dot: f64 = v.iter().zip(&query).map(|(a, b)| a * b).sum();
        dot / (v.iter().map(|x| x * x).sum::<f64>().sqrt()
            * query.iter().map(|x| x * x).sum::<f64>().sqrt())
    };
    let mut ranked: Vec<_> = hits
        .drain(..)
        .zip(vectors.iter().map(|v| cosine(v)))
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top: Vec<_> = ranked.iter().take(4).map(|(p, _)| p).collect();
    let answer = chat
        .agents
        .answer(PAIR_QUESTION, "en", &top)
        .await
        .map_err(|e| {
            agent_failure(
                &e,
                "Chat call failed. Check LLM_BASE_URL, BASE_MODEL and key.",
            )
        })?;
    let ok = answer
        .source
        .as_deref()
        .is_some_and(|s| s.starts_with("/research/vw-golf-mk7/known-faults"))
        && answer
            .quote
            .as_deref()
            .is_some_and(|q| q.to_lowercase().contains("thermostat"));
    Ok(Json(json!({
        "ok": ok,
        "reason": if ok {
            "Embedding ranking and a source-checked chat answer passed."
        } else {
            "Could not verify the thermostat answer from both models."
        },
        "model": chat.model,
        "embedding_model": encoder.name(),
        "dimensions": query.len(),
        "answer": answer
    })))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

// Browsing the guide list makes no model or embedding call.
async fn research_topics(State(app): Shared) -> Result<Json<Vec<Value>>, Failure> {
    let guides = app.kb.guides().await.map_err(|_| {
        failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The knowledge base could not be read.",
        )
    })?;
    Ok(Json(
        guides
            .iter()
            .map(|g| {
                let (source, en, de, example_en, example_de) = if g.kind == "generation" {
                    let v = g.vehicle();
                    (
                        format!("/research/{}/at-a-glance", g.id),
                        format!("{v}: market prices, known faults, viewing checks, walk-away costs, recalls and running costs."),
                        format!("{v}: Marktpreise, bekannte Mängel, Besichtigungs-Checks, Kosten und Rückrufe (englischer Leitfaden)."),
                        format!("What should I check at a viewing of the {v}?"),
                        format!("Worauf sollte ich bei der Besichtigung eines {v} achten?"),
                    )
                } else {
                    (
                        format!("/research/{}/inputs", g.id),
                        "How to confirm an exact replacement part.".into(),
                        "Wie man ein exaktes Ersatzteil bestätigt (englischer Leitfaden).".into(),
                        "What do I need to confirm an exact part number?".into(),
                        "Was brauche ich, um eine genaue Teilenummer zu bestätigen?".into(),
                    )
                };
                json!({
                    "title": g.title, "source": source,
                    "example": {"en": example_en, "de": example_de},
                    "note": {"en": en, "de": de}
                })
            })
            .collect(),
    ))
}

async fn local_only(req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let allowed = matches!(host.split(':').next(), Some("localhost" | "127.0.0.1"));
    let origin_ok = req
        .headers()
        .get(header::ORIGIN)
        .is_none_or(|v| v.to_str().ok() == Some(format!("http://{host}").as_str()));
    if !allowed || !origin_ok {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut res = next.run(req).await;
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res
}

fn agent_failure(error: &anyhow::Error, generic: &'static str) -> Failure {
    // Never echo upstream payloads, user prompts or keys in a browser error; the operator's log gets the cause.
    let cause: String = format!("{error:#}").chars().take(1200).collect();
    eprintln!("Model request failed: {cause}");
    if error.is::<tokio::time::error::Elapsed>() {
        failure(
            StatusCode::GATEWAY_TIMEOUT,
            "The model request timed out. Check model load and inference speed, or raise LLM_TIMEOUT_SECS.",
        )
    } else if error.is::<serde_json::Error>() {
        failure(
            StatusCode::BAD_GATEWAY,
            "The model responded but did not return the required JSON. Check the chat template, context size, or extraction mode.",
        )
    } else {
        failure(StatusCode::BAD_GATEWAY, generic)
    }
}

async fn status(State(app): Shared) -> Json<Value> {
    #[cfg(feature = "saved-cars")]
    let saved = app.cars.is_some();
    #[cfg(not(feature = "saved-cars"))]
    let saved = false;
    Json(json!({
        "model": app.chat.as_ref().map(|c| &c.model),
        "embedding_model": app.kb.embedder(),
        "extraction": app.chat.as_ref().map(|c| &c.mode),
        "retrieval": retrieval(&app.kb),
        "knowledge": app.kb.status(),
        "saved_cars": saved
    }))
}

fn routes(app: App) -> Router {
    let router = Router::new();
    #[cfg(feature = "saved-cars")]
    let router = router.merge(cars::routes());
    router
        .route(
            "/workbench",
            get(|| async { Html(include_str!("../web/index.html")) }),
        )
        .route("/api/status", get(status))
        .route("/api/models/check", post(model_check))
        .route(
            "/worksheet.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../web/worksheet.js"),
                )
            }),
        )
        .route(
            "/workbench.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../web/workbench.js"),
                )
            }),
        )
        .route(
            "/cars.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../web/cars.js"),
                )
            }),
        )
        .route("/api/listing", post(listing))
        .route("/api/ask", post(ask))
        .route("/api/guide/topics", get(research_topics))
        .route("/api/examples", get(market_examples::examples))
        .route(
            "/market-examples.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../web/market-examples.js"),
                )
            }),
        )
        .route("/example-sources/{id}", get(market_examples::source))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(middleware::from_fn(local_only))
        .with_state(Arc::new(app))
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let check_only = match args.next() {
        None => false,
        Some(arg) if arg == "--check-models" && args.next().is_none() => true,
        _ => anyhow::bail!("Usage: car-agent-live [--check-models]"),
    };
    match dotenvy::from_path(".env") {
        Ok(_) => (),
        Err(err) if err.not_found() => (),
        Err(_) => anyhow::bail!("Invalid .env configuration (values suppressed)"),
    }
    let research_dir = setting("BUYER_RESEARCH_DIR").unwrap_or_else(|| "docs/research".into());
    let research_dir = std::path::Path::new(&research_dir);
    if check_only {
        // Same providers and citation check as the browser, on a throwaway knowledge base,
        // so a running workbench (which locks data/kb.db) is not needed or disturbed.
        let (chat, encoder) = configure_models(true)?;
        let scratch = std::env::temp_dir().join(format!("car-agent-check-{}", std::process::id()));
        let kb = Kb::open(&scratch, None).await?;
        kb.sync(research_dir).await?;
        let result = check_pair(&chat, encoder.as_ref(), &kb).await;
        drop(kb);
        let _ = std::fs::remove_dir_all(&scratch);
        let Json(report) = result.map_err(|(_, Json(body))| {
            anyhow::anyhow!(
                "{}",
                body["error"].as_str().unwrap_or("Provider check failed")
            )
        })?;
        anyhow::ensure!(
            report["ok"] == true,
            "{}",
            report["reason"].as_str().unwrap_or("Pair check failed")
        );
        println!("{report}");
        return Ok(());
    }
    let (chat, encoder) = if setting("BASE_MODEL").is_some() || setting("EMBEDDING_MODEL").is_some()
    {
        let (chat, encoder) = configure_models(false)?;
        (Some(chat), encoder.map(Arc::new))
    } else {
        (None, None)
    };
    let kb_path = setting("KB_DB").unwrap_or_else(|| "data/kb.db".into());
    let kb = Arc::new(Kb::open(std::path::Path::new(&kb_path), encoder.clone()).await?);
    let report = kb.sync(research_dir).await?;
    let shown = std::path::absolute(research_dir).unwrap_or_else(|_| research_dir.to_owned());
    eprintln!(
        "Knowledge base {kb_path}: {} guides, {} passages, {} parts rows from {} ({} embedded)",
        report.guides,
        report.chunks,
        report.parts,
        shown.display(),
        report.embedded
    );
    for problem in &report.problems {
        eprintln!("Research warning: {problem}");
    }
    if encoder.is_some() && report.embedded < report.chunks {
        let kb = kb.clone();
        tokio::spawn(async move {
            match kb.embed_missing().await {
                Ok(n) => eprintln!("Knowledge base: embedded {n} passages; vector search is on."),
                Err(e) => {
                    kb.embedding_failed("see the startup log");
                    eprintln!(
                        "Knowledge base: embedding failed ({e}); keyword search still works."
                    );
                }
            }
        });
    }
    let model_guides = Arc::new(model_guides::Catalog::load(
        setting("MODEL_GUIDE_FILE")
            .as_deref()
            .map(std::path::Path::new),
    )?);
    #[cfg(feature = "saved-cars")]
    let cars = Some(
        cars::Store::open(
            std::path::Path::new(&setting("DEMO_CAR_DB").unwrap_or_else(|| "data/cars.db".into())),
            setting("DEMO_ACCOUNT").unwrap_or_else(|| "local-buyer".into()),
        )
        .await?,
    );
    let buyer = buyer::routes(kb.clone(), chat.as_ref().map(|c| c.agents.clone()));
    let description = match &chat {
        Some(c) => format!(
            "model: {} · {} · chat connection tested on first request",
            c.model,
            retrieval(&kb)
        ),
        None => "local research · no AI configured".into(),
    };
    let router = routes(App {
        #[cfg(feature = "saved-cars")]
        cars,
        model_guides,
        chat,
        kb,
        encoder,
    });
    serve_ui(buyer.merge(router), &description).await
}

/// Chat agents and the optional embedding encoder from the environment.
fn configure_models(check_only: bool) -> Result<(Chat, Option<Encoder>)> {
    let url = setting("LLM_BASE_URL")
        .context("Set LLM_BASE_URL to your local OpenAI-compatible /v1 endpoint")?;
    let name = setting("BASE_MODEL")
        .context("Set BASE_MODEL to the exact model ID from your server's GET /v1/models")?;
    let dialect = setting("LLM_DIALECT").unwrap_or_else(|| "llamacpp".into());
    let key = setting("LLM_API_KEY").unwrap_or_default();
    let mode = setting("EXTRACTION_MODE").unwrap_or_else(|| "json".into());
    let provider = connect(&url, &dialect, &key)
        .context("Invalid chat configuration (LLM_BASE_URL / LLM_DIALECT)")?;
    if check_only {
        // Display only the validated origin, never userinfo, paths or API keys.
        eprintln!(
            "Chat (LLM_BASE_URL): {}",
            url::Url::parse(&url)?.origin().ascii_serialization()
        );
    }
    let web = web::Web::configured();
    eprintln!(
        "{}",
        web.as_ref().map_or(
            "Parts web search: off (set BRAVE_API_KEY to let the parts agent search the web).",
            |w| w.describe()
        )
    );
    let catalog = catalog::Catalog::configured()?;
    eprintln!(
        "{}",
        catalog.as_ref().map_or_else(
            || "Parts catalog: off (set RAPIDAPI_KEY to let the parts agent use Auto Parts Catalog).".to_owned(),
            |c| format!("{} {} requests left this month.", c.describe(), c.left())
        )
    );
    let agents = Arc::new(
        Agents::new(&provider, &name, &mode)?
            .with_web(web)
            .with_catalog(catalog),
    );
    let encoder = if let Some(model) = setting("EMBEDDING_MODEL") {
        let endpoint = setting("EMBEDDING_BASE_URL").unwrap_or_else(|| url.clone());
        let emb_key = setting("EMBEDDING_API_KEY")
            .unwrap_or_else(|| if endpoint == url { key } else { String::new() });
        let e = connect(
            &endpoint,
            &setting("EMBEDDING_DIALECT").unwrap_or(dialect),
            &emb_key,
        )
        .context("Invalid embedding configuration (EMBEDDING_BASE_URL / EMBEDDING_DIALECT)")?;
        if check_only {
            let source = if setting("EMBEDDING_BASE_URL").is_some() {
                "EMBEDDING_BASE_URL"
            } else {
                "shared LLM_BASE_URL"
            };
            eprintln!(
                "Embeddings ({source}): {}",
                url::Url::parse(&endpoint)?.origin().ascii_serialization()
            );
        }
        Some(Encoder::new(
            &e,
            &model,
            setting("EMBEDDING_QUERY_TEMPLATE").unwrap_or_else(|| "{text}".into()),
            setting("EMBEDDING_DOCUMENT_TEMPLATE").unwrap_or_else(|| "{title}: {text}".into()),
        )?)
    } else {
        None
    };
    Ok((
        Chat {
            agents,
            model: name,
            mode,
        },
        encoder,
    ))
}

async fn serve_ui(router: Router, description: &str) -> Result<()> {
    let port: u16 = setting("DEMO_PORT")
        .unwrap_or_else(|| "8765".into())
        .parse()
        .context("Invalid DEMO_PORT")?;
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .context("Cannot bind demo port")?;
    println!("Open http://{} · {}", listener.local_addr()?, description);
    axum::serve(listener, router).await?;
    Ok(())
}
