//! Offline regression: run the real one-shot executable, not the browser proxy.
use super::{pair_command, workbench_base};
use anyhow::Result;
use axum::{Json, Router, http::HeaderMap, routing::post};
use serde_json::{Value, json};
use std::{path::Path, process::Command};
use tokio::{net::TcpListener, sync::mpsc};

fn isolated_probe(root: &Path) -> Command {
    let mut cmd = pair_command(root);
    // Nothing from the developer's real model settings may win over the test fixture.
    for key in [
        "LLM_BASE_URL",
        "BASE_MODEL",
        "LLM_DIALECT",
        "LLM_API_KEY",
        "EXTRACTION_MODE",
        "EMBEDDING_MODEL",
        "EMBEDDING_BASE_URL",
        "EMBEDDING_DIALECT",
        "EMBEDDING_API_KEY",
        "EMBEDDING_QUERY_TEMPLATE",
        "EMBEDDING_DOCUMENT_TEMPLATE",
        "LLM_TIMEOUT_SECS",
        "LLM_MAX_TOKENS",
        "LLM_REASONING_EFFORT",
        "LLM_TEMPERATURE",
        "KB_DB",
    ] {
        cmd.env_remove(key);
    }
    cmd.env(
        "BUYER_RESEARCH_DIR",
        super::repo_root().join("docs/research"),
    );
    cmd.env("NO_PROXY", "localhost,127.0.0.1");
    cmd
}

async fn serve(router: Router) -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Ok(port)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn standalone_pair_uses_two_dotenv_bases_without_any_workbench() -> Result<()> {
    let (events, mut seen) = mpsc::unbounded_channel();
    let chat_events = events.clone();
    let chat=serve(Router::new().route("/inkling/v1/chat/completions",post(move |headers:HeaderMap,Json(body):Json<Value>| {
        let events=chat_events.clone(); async move {
            assert_eq!(headers["authorization"], "Bearer fixture-chat-key");
            assert_eq!(body["model"], "inkling-fixture");
            events.send("chat").unwrap();
            // Quote the cooling row only if retrieval actually handed it over.
            let user = body["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "user").unwrap()["content"].clone();
            let text = user.as_str().map(str::to_owned).unwrap_or_else(|| user[0]["text"].as_str().unwrap().to_owned());
            let prompt: Value = serde_json::from_str(&text).unwrap();
            let quote = "Plastic thermostat module goes brittle and leaks";
            let id = prompt["passages"].as_array().unwrap().iter().find(|p| p["text"].as_str().unwrap().contains(quote)).map(|p| p["id"].clone());
            Json(json!({"object":"chat.completion","id":"fixture","created":1,"model":"inkling-fixture","choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":json!({"id":id,"quote":quote}).to_string()}}],"usage":{"prompt_tokens":8,"completion_tokens":4,"total_tokens":12}}))
        }
    }))).await?;
    let embed=serve(Router::new().route("/nomic/v1/embeddings",post(move |headers:HeaderMap,Json(body):Json<Value>| {
        let events=events.clone(); async move {
            assert_eq!(headers["authorization"], "Bearer fixture-embed-key");
            assert_eq!(body["model"], "nomic-fixture");
            let inputs=body["input"].as_array().unwrap();
            let (stage,prefix)=if inputs.len()==1 {("query","search_query: ")} else {("documents","search_document: ")};
            assert!(inputs.iter().all(|s|s.as_str().unwrap().starts_with(prefix)));
            events.send(stage).unwrap();
            let data:Vec<_>=(0..inputs.len()).map(|i|json!({"object":"embedding","index":i,"embedding":[1.0,0.0]})).collect();
            Json(json!({"object":"list","model":"nomic-fixture","data":data,"usage":{"prompt_tokens":4,"total_tokens":4}}))
        }
    }))).await?;
    let tmp = tempfile::tempdir()?;
    let settings = format!(
        "LLM_BASE_URL=http://localhost:{chat}/inkling/v1/\nBASE_MODEL=inkling-fixture\nLLM_API_KEY=fixture-chat-key\nEMBEDDING_BASE_URL=http://127.0.0.1:{embed}/nomic/v1\nEMBEDDING_MODEL=nomic-fixture\nEMBEDDING_API_KEY=fixture-embed-key\nEMBEDDING_QUERY_TEMPLATE=\"search_query: {{text}}\"\nEMBEDDING_DOCUMENT_TEMPLATE=\"search_document: {{text}}\"\n"
    );
    std::fs::write(tmp.path().join(".env"), settings)?;
    let result = isolated_probe(tmp.path())
        .env("DEMO_TEST_PORT", "invalid")
        .env("DEMO_PORT", "invalid")
        .env("MODEL_GUIDE_FILE", "must-not-open")
        .output()?;
    let diagnostics = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{diagnostics}");
    let report: Value = serde_json::from_slice(&result.stdout)?;
    assert_eq!(report["ok"], true);
    assert_eq!(report["dimensions"], 2);
    assert!(
        report["answer"]["source"]
            .as_str()
            .unwrap()
            .starts_with("/research/vw-golf-mk7/known-faults#L")
    );
    assert_eq!(
        [seen.try_recv()?, seen.try_recv()?, seen.try_recv()?],
        ["query", "documents", "chat"]
    );
    assert!(seen.try_recv().is_err());
    for secret in ["fixture-chat-key", "fixture-embed-key"] {
        assert!(!diagnostics.contains(secret) && !report.to_string().contains(secret));
    }
    Ok(())
}

#[test]
fn standalone_pair_rejects_missing_provider_configuration() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let result = isolated_probe(tmp.path()).output()?;
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Set LLM_BASE_URL"));
    std::fs::write(
        tmp.path().join(".env"),
        "LLM_BASE_URL=http://127.0.0.1:1/v1\nBASE_MODEL=fixture\n",
    )?;
    let result = isolated_probe(tmp.path()).output()?;
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Neither model was called"));
    Ok(())
}

#[test]
fn workbench_test_target_is_separate_from_provider_configuration() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    std::fs::write(
        tmp.path().join(".env"),
        "DEMO_PORT=9481\nLLM_BASE_URL=https://chat.example/v1\nEMBEDDING_BASE_URL=https://embed.example/v1\n",
    )?;
    assert_eq!(
        workbench_base(tmp.path(), |_| None)?,
        "http://127.0.0.1:9481"
    );
    assert_eq!(
        workbench_base(tmp.path(), |k| (k == "DEMO_TEST_PORT")
            .then(|| "9482".into()))?,
        "http://127.0.0.1:9482"
    );
    assert_eq!(
        workbench_base(tmp.path(), |k| (k == "DEMO_TEST_BASE_URL")
            .then(|| "https://workbench.example/proxy/".into()))?,
        "https://workbench.example/proxy"
    );
    Ok(())
}
