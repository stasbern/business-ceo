//! Opt-in probes. The pair talks directly to the configured providers against the
//! repository research; the other two exercise an already-running workbench over HTTP.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{collections::HashMap, path::Path, process::Command};

#[path = "support/pair_routing.rs"]
mod pair_routing;

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("demo crate lives in the repository root")
}

fn pair_command(root: &Path) -> Command {
    // Cargo runs integration tests in the demo package, not the repository root.
    let mut command = Command::new(env!("CARGO_BIN_EXE_car-agent-live"));
    command.current_dir(root).arg("--check-models");
    command
}

fn workbench_base(root: &Path, inherited: impl Fn(&str) -> Option<String>) -> Result<String> {
    // Do not install private file values into the test runner's shared environment.
    let mut file = HashMap::new();
    match dotenvy::from_path_iter(root.join(".env")) {
        Ok(items) => {
            for item in items {
                let (key, value) = item
                    .map_err(|_| anyhow::anyhow!("Invalid repository .env (values suppressed)"))?;
                if matches!(
                    key.as_str(),
                    "DEMO_TEST_BASE_URL" | "DEMO_TEST_PORT" | "DEMO_PORT"
                ) {
                    file.entry(key).or_insert(value);
                }
            }
        }
        Err(e) if e.not_found() => (),
        Err(_) => anyhow::bail!("Cannot read repository .env (values suppressed)"),
    }
    resolve_workbench(|key| {
        inherited(key)
            .or_else(|| file.get(key).cloned())
            .filter(|v| !v.trim().is_empty())
    })
}

fn resolve_workbench(get: impl Fn(&str) -> Option<String>) -> Result<String> {
    if let Some(base) = get("DEMO_TEST_BASE_URL") {
        let u = url::Url::parse(&base).context("Invalid DEMO_TEST_BASE_URL")?;
        ensure!(
            matches!(u.scheme(), "http" | "https")
                && u.host().is_some()
                && u.username().is_empty()
                && u.password().is_none()
                && u.query().is_none()
                && u.fragment().is_none(),
            "Use a workbench HTTP(S) base URL without credentials, query, or fragment"
        );
        return Ok(u.as_str().trim_end_matches('/').to_owned());
    }
    let port: u16 = get("DEMO_TEST_PORT")
        .or_else(|| get("DEMO_PORT"))
        .unwrap_or_else(|| "8765".into())
        .parse()
        .context("Invalid workbench port (DEMO_TEST_PORT or DEMO_PORT)")?;
    ensure!(
        port != 0,
        "The workbench uses a dynamic port; set DEMO_TEST_PORT to the actual bound port"
    );
    Ok(format!("http://127.0.0.1:{port}"))
}

#[tokio::test]
#[ignore = "requires the running demo configured with the operator's actual chat model"]
async fn live_extraction_and_rag() -> Result<()> {
    let base = workbench_base(repo_root(), |key| std::env::var(key).ok())?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(900))
        .build()?;
    let status: Value = client
        .get(format!("{base}/api/status"))
        .send()
        .await
        .context("Start the configured workbench first")?
        .error_for_status()?
        .json()
        .await?;
    println!(
        "Configured chat model: {}; retrieval: {}",
        status["model"], status["retrieval"]
    );

    // Vary the asking price so replaying a fixed demo extraction cannot pass.
    let euros = 4000 + SystemTime::now().duration_since(UNIX_EPOCH)?.subsec_nanos() % 6000;
    let text = format!(
        "VW Golf VI, 1.6 TDI, Baujahr 2011. Preis: {euros} EUR. Standort Graz, Privatverkauf."
    );
    let reply: Value = client
        .post(format!("{base}/api/listing"))
        .json(&json!({"text":text}))
        .send()
        .await?
        .json()
        .await?;
    ensure!(
        reply.get("error").is_none(),
        "Extraction: {}",
        reply["error"]
    );
    let facts = reply["facts"]
        .as_array()
        .context("No extracted fact sheet")?;
    ensure!(
        facts.iter().any(|f| f["field"] == "price"
            && f["label"] == "sourced"
            && f["quote"]
                .as_str()
                .is_some_and(|q| q.contains(&euros.to_string()) && text.contains(q))),
        "Model did not extract the current listing's exact asking price"
    );
    ensure!(
        facts
            .iter()
            .any(|f| f["field"] == "km" && f["label"] == "unknown"),
        "Absent mileage was not unknown"
    );
    let questions = reply["seller_questions"]
        .as_array()
        .context("No seller draft in listing preview")?;
    ensure!(
        questions.len() <= 3
            && questions.iter().any(|q| q["field"] == "km")
            && !questions.iter().any(|q| q["field"] == "price"),
        "Draft should ask about missing mileage, not the quoted price"
    );
    // Compare with the server's own fixture to support operator-supplied catalogs.
    let examples: Value = client
        .get(format!("{base}/api/examples"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let golf = examples["cases"]
        .as_array()
        .and_then(|cs| cs.iter().find(|c| c["id"] == "golf-wien"))
        .context("Missing Golf fixture")?;
    ensure!(
        reply["model_checks"]["label"] == golf["model_checks"]["label"],
        "Live extracted identity did not match the guide coverage of the same hand-annotated model"
    );
    if golf["model_checks"]["label"] == "sourced" {
        ensure!(
            reply["model_checks"] == golf["model_checks"],
            "Live preview selected different guide evidence"
        );
    }
    let reply: Value = client
        .post(format!("{base}/api/ask"))
        .json(&json!({"question":"Which plastic part leaks coolant on the Golf Mk7 2.0 TDI?","language":"en"}))
        .send()
        .await?
        .json()
        .await?;
    ensure!(reply.get("error").is_none(), "Guide: {}", reply["error"]);
    let answer = &reply["answer"];
    let source = answer["source"]
        .as_str()
        .filter(|s| s.starts_with("/research/vw-golf-mk7/"))
        .with_context(|| format!("Model did not cite the Golf Mk7 research: {answer}"))?;
    let quote = answer["quote"]
        .as_str()
        .filter(|q| !q.trim().is_empty())
        .context("No supported guide quote")?;
    client
        .get(format!(
            "{base}{}",
            source.split('#').next().unwrap_or(source)
        ))
        .send()
        .await?
        .error_for_status()?;
    println!("Live listing: {euros} EUR; absent mileage unknown.");
    println!(
        "Live research answer ({}): {quote} [{source}]",
        reply["retrieval"]
    );
    Ok(())
}

fn sourced<'a>(review: &'a Value, field: &str) -> Option<&'a str> {
    review["facts"]
        .as_array()?
        .iter()
        .find(|f| f["field"] == field && f["label"] == "sourced")?["value"]
        .as_str()
}

/// The buyer flow end to end on the running workbench: the model reads a posting,
/// picks the guide, and code prices it from the knowledge base.
#[tokio::test]
#[ignore = "requires the running workbench with the chat model; set POSTING_URL to also read one real posting"]
async fn live_posting_review() -> Result<()> {
    let base = workbench_base(repo_root(), |key| std::env::var(key).ok())?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(900))
        .build()?;
    let status: Value = client
        .get(format!("{base}/api/status"))
        .send()
        .await
        .context("Start the configured workbench first")?
        .error_for_status()?
        .json()
        .await?;
    println!(
        "Model: {} · knowledge: {}",
        status["model"], status["knowledge"]
    );
    ensure!(
        status["knowledge"]["guides"].as_u64().unwrap_or(0) > 0,
        "The knowledge base has no research guides; check BUYER_RESEARCH_DIR and the startup log"
    );

    // Synthetic saved page with a fresh price, so a replayed answer cannot pass.
    let euros = 8000 + SystemTime::now().duration_since(UNIX_EPOCH)?.subsec_nanos() % 3000;
    let html = include_str!("fixtures/willhaben-synthetic.html").replace(
        "€ 9.750",
        &format!("€ {}.{:03}", euros / 1000, euros % 1000),
    );
    let started = std::time::Instant::now();
    let review: Value = client
        .post(format!("{base}/api/buyer/posting-copy"))
        .header(
            "x-posting-url",
            "https://www.willhaben.at/iad/gebrauchtwagen/d/auto/fixture-9000000000000001/",
        )
        .body(html)
        .send()
        .await?
        .json()
        .await?;
    ensure!(review.get("error").is_none(), "Review: {}", review["error"]);
    for (field, expected) in [
        ("km", "167000".to_owned()),
        ("price", euros.to_string()),
        ("first_registration", "04/2016".to_owned()),
    ] {
        ensure!(
            sourced(&review, field) == Some(expected.as_str()),
            "{field}: expected {expected}, got {:?}",
            sourced(&review, field)
        );
    }
    ensure!(
        sourced(&review, "vin").is_none(),
        "A VIN was reported although the posting has none"
    );
    ensure!(
        review["guide"] == "vw-golf-mk7",
        "Guide match: {} ({})",
        review["guide"],
        review["match_reason"]
    );
    ensure!(
        review["market"]["median"].is_i64(),
        "No price group: {}",
        review["price_note"]
    );
    println!(
        "Synthetic posting in {:.0?}: {} sourced facts, guide {}, median €{}, {} applicable findings ({})",
        started.elapsed(),
        review["facts"]
            .as_array()
            .map_or(0, |f| f.iter().filter(|f| f["label"] == "sourced").count()),
        review["guide"],
        review["market"]["median"],
        review["applies"].as_array().map_or(0, Vec::len),
        review["applies_note"]
    );

    let Ok(url) = std::env::var("POSTING_URL") else {
        println!("POSTING_URL not set; skipped the real posting.");
        return Ok(());
    };
    let started = std::time::Instant::now();
    let review: Value = client
        .post(format!("{base}/api/buyer/review"))
        .json(&json!({"kind":"link","url":url}))
        .send()
        .await?
        .json()
        .await?;
    ensure!(
        review.get("error").is_none(),
        "Real posting: {}",
        review["error"]
    );
    ensure!(
        sourced(&review, "make").is_some(),
        "The model could not quote the make from the real posting"
    );
    println!(
        "Real posting in {:.0?} via {}:",
        started.elapsed(),
        review["posting"]["method"]
    );
    for f in review["facts"].as_array().into_iter().flatten() {
        if f["label"] == "sourced" {
            println!(
                "  {:<20} {:<28} « {} »",
                f["field"].as_str().unwrap_or(""),
                f["value"].as_str().unwrap_or(""),
                f["quote"].as_str().unwrap_or("")
            );
        }
    }
    println!(
        "  guide {} ({}) · market {} · {}",
        review["guide"], review["match_reason"], review["market"]["median"], review["next"]
    );
    for a in review["applies"].as_array().into_iter().flatten() {
        println!("  applies: {} [{}]", a["title"], a["source"]);
    }
    Ok(())
}

#[test]
#[ignore = "requires the configured Inkling and Nomic provider endpoints, not a running workbench"]
fn live_inkling_and_nomic_pair() -> Result<()> {
    let status = pair_command(repo_root())
        .status()
        .context("Cannot launch the model pair probe")?;
    ensure!(
        status.success(),
        "Direct provider check failed; see the configuration or inference error above"
    );
    Ok(())
}
