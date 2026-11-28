mod ai;
mod buyer;
#[cfg(feature = "saved-cars")]
mod cars;
mod market_examples;
mod model_guides;
#[cfg(test)]
mod protocol_tests;
mod rag;
mod seller;

use ai::{Agents, connect, setting};
use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use rag::{Encoder, Guide};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

struct App {
    model_guides: Arc<model_guides::Catalog>,
    #[cfg(feature = "saved-cars")]
    cars: Option<cars::Store>,
    agents: Arc<Agents>,
    guide: Guide,
    model: String,
    mode: String,
}
type Shared = State<Arc<App>>;
type Failure = (StatusCode, Json<Value>);
fn failure(status: StatusCode, message: &'static str) -> Failure {
    (status, Json(json!({"error":message})))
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
    if input.text.trim().is_empty() || input.text.chars().count() > 8000 {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            "Enter 1 to 8000 characters of listing text.",
        ));
    }
    let facts = app.agents.extract(&input.text).await.map_err(|e| {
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
    Ok(Json(
        json!({"model":app.model,"facts":facts,"source":"submitted listing","seller_questions":seller_questions,"model_checks":model_checks,"preview_id":preview_id}),
    ))
}

async fn ask(State(app): Shared, Json(input): Json<Question>) -> Result<Json<Value>, Failure> {
    answer_index(&app, &app.guide, &input).await
}
async fn answer_index(app: &App, guide: &Guide, input: &Question) -> Result<Json<Value>, Failure> {
    query_guide(&app.agents, &app.model, guide, input).await
}

async fn query_guide(
    agents: &Agents,
    model: &str,
    guide: &Guide,
    input: &Question,
) -> Result<Json<Value>, Failure> {
    if input.question.trim().is_empty()
        || input.question.chars().count() > 1000
        || !matches!(input.language.as_str(), "en" | "de")
    {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            "Enter a question (1–1000 characters) and choose en or de.",
        ));
    }
    let hits = guide.search(&input.question).await.map_err(|_| {
        failure(
            StatusCode::BAD_GATEWAY,
            "Embedding retrieval unavailable. Check the configured embedding service and model.",
        )
    })?;
    let answer = agents
        .answer(&input.question, &input.language, &hits)
        .await
        .map_err(|e| {
            agent_failure(
                &e,
                "Guide chat failed. Check your chat endpoint, model ID and key.",
            )
        })?;
    Ok(Json(
        json!({"answer":answer,"retrieval":guide.method(),"embedding_model":guide.embedding_model(),"dimensions":guide.dimensions(),"retrieved":hits.iter().map(|p| &p.id).collect::<Vec<_>>(),"chat_called":!hits.is_empty(),"model":model}),
    ))
}

// User-triggered test, not a startup probe. Only bundled public checklist text is sent.
async fn model_check(State(app): Shared, Json(_): Json<Empty>) -> Result<Json<Value>, Failure> {
    check_pair(&app.agents, &app.model, &app.guide).await
}

async fn check_pair(agents: &Agents, model: &str, guide: &Guide) -> Result<Json<Value>, Failure> {
    let Some(embedding) = guide.embedding_model() else {
        return Ok(Json(
            json!({"ok":false,"reason":"No embedding model configured. Set EMBEDDING_MODEL to its served ID and restart. Neither model was called."}),
        ));
    };
    let Json(r) = query_guide(
        agents,
        model,
        guide,
        &Question {
            question: "Which service invoices should I ask the seller to show?".into(),
            language: "en".into(),
        },
    )
    .await?;
    let ok = r["chat_called"] == true
        && r["answer"]["source"] == "/sources/service-records"
        && r["dimensions"].as_u64().unwrap_or(0) > 0;
    Ok(Json(
        json!({"ok":ok,"reason":if ok{"Embedding search and a source-checked chat answer passed."}else{"Could not verify a service-records answer from both models."},"model":model,"embedding_model":embedding,"dimensions":r["dimensions"],"answer":r["answer"]}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

async fn source(State(app): Shared, Path(id): Path<String>) -> Result<String, StatusCode> {
    let p = app
        .guide
        .docs
        .iter()
        .find(|p| p.id == id)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(format!(
        "{}\nProject-authored demo guide · sourced, not official guidance\n\nEN: {}\n\nDE: {}",
        p.title, p.en, p.de
    ))
}

// Browsing a source note must not run a search, initialize embeddings, or call chat.
async fn checklist_topics(State(app): Shared) -> Json<Vec<Value>> {
    Json(
        app.guide
            .docs
            .iter()
            .map(|p| {
                json!({
                    "title":p.title, "source":format!("/sources/{}",p.id), "example":p.example,
                    "note":{"en":p.en,"de":p.de}
                })
            })
            .collect(),
    )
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
    // Never echo upstream payloads, user prompts or keys in a browser error.
    if error.is::<tokio::time::error::Elapsed>() {
        failure(
            StatusCode::GATEWAY_TIMEOUT,
            "Model request exceeded 120 seconds. Check model load and inference speed.",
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
    Json(
        json!({"model":app.model,"embedding_model":app.guide.embedding_model(),"extraction":app.mode,"retrieval":app.guide.method(),"passages":app.guide.docs.len(),"saved_cars":saved}),
    )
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
        .route("/api/guide/topics", get(checklist_topics))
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
        .route("/sources/{id}", get(source))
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
    if !check_only && setting("BASE_MODEL").is_none() && setting("EMBEDDING_MODEL").is_none() {
        let guide = Guide::new(None).await?;
        let buyer = buyer::routes(std::path::Path::new(&research_dir), &guide, None);
        let info=Router::new().route("/workbench",get(||async{Html("<meta charset=utf-8><title>Advanced tools</title><p>The advanced workbench needs a configured chat endpoint. The buyer review works without one.</p><a href='/'>Return to buyer review</a>")})).layer(middleware::from_fn(local_only));
        return serve_ui(buyer.merge(info), "local research · no AI configured").await;
    }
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
    let agents = Arc::new(Agents::new(&provider, &name, &mode)?);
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
    let guide = Guide::new(encoder)
        .await
        .context("Cannot initialize the bundled guide")?;
    if check_only {
        // Same providers and citation check as the browser; no workbench HTTP request,
        // database, model-guide pack, or listening port is needed.
        let Json(report) =
            check_pair(&agents, &name, &guide)
                .await
                .map_err(|(_, Json(body))| {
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
    let buyer = buyer::routes(
        std::path::Path::new(&research_dir),
        &guide,
        Some(agents.clone()),
    );
    let description = format!(
        "model: {name} · {} · chat connection tested on first request",
        guide.method()
    );
    let router = routes(App {
        #[cfg(feature = "saved-cars")]
        cars,
        model_guides,
        agents,
        guide,
        model: name,
        mode,
    });
    serve_ui(buyer.merge(router), &description).await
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
