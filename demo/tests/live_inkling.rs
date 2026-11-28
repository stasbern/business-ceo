//! Opt-in acceptance probe for an already-running workbench, not a provider mock.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[tokio::test]
#[ignore = "requires the running demo configured with the operator's actual chat model"]
async fn live_extraction_and_rag() -> Result<()> {
    let port: u16 = std::env::var("DEMO_TEST_PORT")
        .unwrap_or_else(|_| "8765".into())
        .parse()?;
    let base = format!("http://127.0.0.1:{port}");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(260))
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
    let reply: Value = client.post(format!("{base}/api/ask")).json(&json!({"question":"Which service invoices should I ask the seller to show?","language":"en"})).send().await?.json().await?;
    ensure!(reply.get("error").is_none(), "Guide: {}", reply["error"]);
    let answer = &reply["answer"];
    ensure!(
        reply["chat_called"] == true && answer["source"] == "/sources/service-records",
        "Model did not select the relevant service-records passage"
    );
    let quote = answer["quote"]
        .as_str()
        .filter(|q| !q.trim().is_empty())
        .context("No supported guide quote")?;
    let source = client
        .get(format!("{base}/sources/service-records"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    ensure!(source.contains(quote), "Answer is absent from the source");
    println!("Live extraction: {euros} EUR; absent mileage unknown. Live guide: {quote}");
    Ok(())
}

#[tokio::test]
#[ignore = "requires the running workbench configured for both a chat and an embedding server"]
async fn live_inkling_and_nomic_pair() -> Result<()> {
    let port: u16 = std::env::var("DEMO_TEST_PORT")
        .unwrap_or_else(|_| "8765".into())
        .parse()?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(375))
        .build()?;
    let r: Value = client
        .post(format!("http://127.0.0.1:{port}/api/models/check"))
        .json(&json!({}))
        .send()
        .await
        .context("Start the configured workbench first")?
        .json()
        .await?;
    ensure!(
        r["ok"] == true && r["dimensions"].as_u64().unwrap_or(0) > 0,
        "Pair probe did not pass: {}",
        r.get("reason")
            .or_else(|| r.get("error"))
            .unwrap_or(&Value::Null)
    );
    ensure!(
        r["answer"]["source"] == "/sources/service-records",
        "Missing verified citation"
    );
    println!(
        "Verified chat {}, embeddings {} ({} dimensions), quote: {}",
        r["model"], r["embedding_model"], r["dimensions"], r["answer"]["quote"]
    );
    Ok(())
}
