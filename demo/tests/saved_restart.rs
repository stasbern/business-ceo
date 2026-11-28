#![cfg(feature = "saved-cars")]
//! An actual process restart with a real, temporary RocksDB directory.
use anyhow::{Context, Result, ensure};
use axum::{Json, Router, routing::post};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

struct Workbench {
    child: Child,
    base: String,
}
impl Drop for Workbench {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Workbench {
    fn start(dir: &Path, provider: &str, owner: &str) -> Result<Self> {
        Self::start_with_catalog(dir, provider, owner, "")
    }
    fn start_with_catalog(dir: &Path, provider: &str, owner: &str, catalog: &str) -> Result<Self> {
        Self::start_services(dir, provider, owner, catalog, "http://127.0.0.1:1/v1")
    }
    fn start_services(
        dir: &Path,
        provider: &str,
        owner: &str,
        catalog: &str,
        embedding_url: &str,
    ) -> Result<Self> {
        let mut command = Self::command(dir, owner);
        command
            .env("MODEL_GUIDE_FILE", catalog)
            .env("BASE_MODEL", "restart-test")
            .env("LLM_BASE_URL", provider)
            .env("LLM_API_KEY", "")
            .env("EXTRACTION_MODE", "json")
            .env("LLM_DIALECT", "llamacpp")
            // These deliberately dead endpoints must not be needed to open an inspection.
            .env("EMBEDDING_MODEL", "never-call-for-saved-cars")
            .env("EMBEDDING_BASE_URL", embedding_url)
            .env("EMBEDDING_DIALECT", "llamacpp")
            .env("EMBEDDING_API_KEY", "")
            .env("EMBEDDING_QUERY_TEMPLATE", "{text}")
            .env("EMBEDDING_DOCUMENT_TEMPLATE", "{text}");
        Self::launch(command)
    }
    fn command(dir: &Path, owner: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_car-agent-live"));
        command
            .current_dir(dir)
            .env("DEMO_CAR_DB", dir.join("cars.db"))
            .env("DEMO_PORT", "0")
            .env("DEMO_ACCOUNT", owner);
        command
    }
    fn launch(mut command: Command) -> Result<Self> {
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let mut app = Self {
            child,
            base: String::new(),
        };
        let stdout = app.child.stdout.take().context("missing server stdout")?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(url) = line
                    .strip_prefix("Open ")
                    .and_then(|s| s.split_whitespace().next())
                {
                    let _ = tx.send(url.to_owned());
                    break;
                }
            }
        });
        app.base = rx
            .recv_timeout(Duration::from_secs(60))
            .context("server failed to announce its address")?;
        Ok(app)
    }
    fn car(&self, id: &str) -> String {
        format!("{}/api/cars/{id}", self.base)
    }
}
async fn post_ok(http: &Client, url: &str, body: Value) -> Result<Value> {
    let response = http.post(url).json(&body).send().await?;
    let status = response.status();
    let text = response.text().await?;
    ensure!(status.is_success(), "{url} returned {status}: {text}");
    Ok(serde_json::from_str(&text)?)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fictional_example_is_saved_and_inspected_with_no_model_configured() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut command = Workbench::command(dir.path(), "no-model");
    for key in ["BASE_MODEL", "EMBEDDING_MODEL", "LLM_BASE_URL"] {
        command.env_remove(key);
    }
    let app = Workbench::launch(command)?;
    let http = Client::builder().timeout(Duration::from_secs(15)).build()?;
    let status: Value = http
        .get(format!("{}/api/status", app.base))
        .send()
        .await?
        .json()
        .await?;
    ensure!(
        status["model"].is_null() && status["saved_cars"] == true,
        "{status}"
    );
    let created = post_ok(
        &http,
        &format!("{}/api/cars/from-example/golf-wien", app.base),
        json!({}),
    )
    .await?;
    let id = created["car"]["id"].as_str().context("car id")?;
    let visit = post_ok(&http, &app.car(id), json!({"kind":"visit","revision":0})).await?;
    ensure!(visit["next_card"]["id"] == "identity", "{visit}");
    let extract = http
        .post(format!("{}/api/cars", app.base))
        .json(&json!({"text": "VW Golf VI, 2011", "mode": "daily"}))
        .send()
        .await?;
    ensure!(
        extract.status() == StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        extract.status()
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_after_three_cards_survives_offline_and_is_scoped_to_account_and_car() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let count = Arc::new(AtomicUsize::new(0));
    let requests = count.clone();
    let mock=Router::new().route("/v1/chat/completions",post(move ||{let requests=requests.clone();async move {
        requests.fetch_add(1,Ordering::SeqCst);
        let facts=json!({"facts":[{"field":"make","value":"Skoda","quote":"Skoda"},{"field":"price","value":"5750","quote":"5750 EUR"},{"field":"km","value":"123000","quote":"123.000 km"},{"field":"first_registration","value":"2014","quote":"2014"},{"field":"location","value":"Private address 123","quote":"Private address 123"},{"field":"warranty","value":"seller@example.test","quote":"seller@example.test"}]});
        Json(json!({"id":"mock","object":"chat.completion","created":1,"model":"restart-test","choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":facts.to_string()}}],"usage":{"prompt_tokens":8,"completion_tokens":10,"total_tokens":18}}))
    }}));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let provider = format!("http://{}/v1", socket.local_addr()?);
    let upstream = tokio::spawn(async move { axum::serve(socket, mock).await.unwrap() });
    let http = Client::builder().timeout(Duration::from_secs(15)).build()?;
    let app = Workbench::start(dir.path(), &provider, "buyer-a")?;
    let data = json!({"text":"Skoda 2014, 123.000 km, 5750 EUR. Private address 123, seller@example.test.","mode":"daily"});
    let preview = post_ok(
        &http,
        &format!("{}/api/listing", app.base),
        json!({"text":data["text"]}),
    )
    .await?;
    let ticket = preview["preview_id"]
        .as_str()
        .context("missing preview ticket")?;
    let ticket_url = format!("{}/api/cars/from-preview/{ticket}", app.base);
    let view = post_ok(&http, &ticket_url, json!({"mode":"daily"})).await?;
    assert_eq!(
        count.load(Ordering::SeqCst),
        1,
        "saving a preview must not repeat extraction"
    );
    assert_eq!(view["car"]["model_checks"], preview["model_checks"]);
    assert_eq!(
        http.post(&ticket_url)
            .json(&json!({"mode":"daily"}))
            .send()
            .await?
            .status(),
        410
    );
    let id = view["car"]["id"].as_str().unwrap().to_owned();
    let url = app.car(&id);
    let other = post_ok(&http, &format!("{}/api/cars", app.base), data).await?;
    let second = other["car"]["id"].as_str().unwrap().to_owned();
    assert_ne!(id, second);
    assert_eq!(view["car"]["stage"], "visit_decision");
    assert_eq!(
        view["car"]["facts"],
        json!({"make":"Skoda","year":"2014","price":"5750 EUR","km":"123000 km"})
    );
    assert!(!view.to_string().contains("seller@example"));
    let handoff = http
        .get(format!("{}/api/cars/{id}/handoff", app.base))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    assert!(!handoff.contains("seller@example") && !handoff.contains("Private address"));
    post_ok(&http, &url, json!({"kind":"visit","revision":0})).await?;
    let wrong = http
        .post(&url)
        .json(&json!({"kind":"answer","card":"invoices","answer":"looks_fine","revision":1}))
        .send()
        .await?;
    assert_eq!(wrong.status(), StatusCode::CONFLICT);
    let answer = json!({"kind":"answer","card":"identity","answer":"looks_fine","revision":1});
    let (a, b) = tokio::join!(
        http.post(&url).json(&answer).send(),
        http.post(&url).json(&answer).send()
    );
    let mut statuses = [a?.status().as_u16(), b?.status().as_u16()];
    statuses.sort();
    assert_eq!(statuses, [200, 409]);
    post_ok(
        &http,
        &url,
        json!({"kind":"answer","card":"papers","answer":"not_sure","revision":2}),
    )
    .await?;
    let before = post_ok(
        &http,
        &url,
        json!({"kind":"answer","card":"invoices","answer":"problem","revision":3}),
    )
    .await?;
    assert_eq!(before["next_card"]["id"], "odometer");
    assert_eq!(count.load(Ordering::SeqCst), 2);
    drop(app); // kill the process, release the native DB lock, keep only the directory
    upstream.abort();
    let _ = upstream.await;
    let offline = "http://127.0.0.1:1/v1";
    let other_owner = Workbench::start(dir.path(), offline, "buyer-b")?;
    let list: Value = http
        .get(format!("{}/api/cars", other_owner.base))
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(list["cars"], json!([]));
    assert_eq!(http.get(other_owner.car(&id)).send().await?.status(), 404);
    assert_eq!(
        http.delete(other_owner.car(&id)).send().await?.status(),
        404
    );
    drop(other_owner);
    let resumed = Workbench::start(dir.path(), offline, "buyer-a")?;
    let url = resumed.car(&id);
    let after: Value = http
        .get(&url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(after, before);
    assert_eq!(after["car"]["answers"].as_array().unwrap().len(), 3);
    assert!(
        after["professional_check"]["text"]
            .as_str()
            .unwrap()
            .contains("before payment")
            || after["professional_check"]["text"]
                .as_str()
                .unwrap()
                .contains("Before payment")
    );
    let done = post_ok(
        &http,
        &url,
        json!({"kind":"answer","card":"odometer","answer":"looks_fine","revision":4}),
    )
    .await?;
    assert_eq!(done["car"]["stage"], "complete");
    assert!(done["next_card"].is_null());
    assert!(done["worksheet"]["bands"].is_null());
    assert!(
        done["car"]["finances"]["estimates"]
            .as_object()
            .unwrap()
            .is_empty()
    );
    let peer = json!({"id":"AT01","cents":520000,"date":"2020-01-01","source":"https://example.at/listings/1"});
    let partial = post_ok(
        &http,
        &url,
        json!({"kind":"add_peer","revision":5,"peer":peer}),
    )
    .await?;
    assert_eq!(
        partial["car"]["finances"]["peers"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(partial["worksheet"]["reference"].is_null());
    assert_eq!(
        http.post(&url)
            .json(&json!({"kind":"add_peer","revision":6,"peer":peer}))
            .send()
            .await?
            .status(),
        422
    );
    let url2 = resumed.car(&second);
    post_ok(&http, &url2, json!({"kind":"visit","revision":0})).await?;
    let stopped = post_ok(
        &http,
        &url2,
        json!({"kind":"answer","card":"identity","answer":"problem","revision":1}),
    )
    .await?;
    assert_eq!(stopped["car"]["stage"], "walk_away");
    assert_eq!(stopped["worksheet"]["status"], "walk_away");
    assert!(stopped["worksheet"]["bands"].is_null());
    assert!(stopped["next_card"].is_null());
    http.delete(&url).send().await?.error_for_status()?;
    assert_eq!(http.get(&url).send().await?.status(), 404);
    assert_eq!(http.get(&url2).send().await?.status(), 200);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn negotiation_survives_restart_and_model_qa_uses_only_the_saved_guide() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let http = Client::new();
    let embedding_calls = Arc::new(AtomicUsize::new(0));
    let calls = embedding_calls.clone();
    let embedding_socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let emb_url = format!("http://{}/v1", embedding_socket.local_addr()?);
    let emb=Router::new().route("/v1/embeddings",post(move |Json(body):Json<Value>| {let calls=calls.clone();async move {
        calls.fetch_add(1,Ordering::SeqCst);let rows:Vec<_>=body["input"].as_array().unwrap().iter().enumerate().map(|(i,_)|json!({"object":"embedding","index":i,"embedding":[1.0,0.0]})).collect();Json(json!({"object":"list","model":body["model"],"data":rows,"usage":{"prompt_tokens":2,"total_tokens":2}}))
    }}));
    let emb_task = tokio::spawn(async move { axum::serve(embedding_socket, emb).await.unwrap() });
    let chat_socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let chat_url = format!("http://{}/v1", chat_socket.local_addr()?);
    let chat=Router::new().route("/v1/chat/completions",post(|Json(body):Json<Value>|async move{
        let text=body["messages"].to_string();assert!(text.contains("Let a mechanic establish the cause."));for private in ["quote:Q42","480000","service-records","single_pct"] {assert!(!text.contains(private));}
        Json(json!({"id":"scope-check","object":"chat.completion","created":1,"model":"restart-test","choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":json!({"id":"model-oil","quote":"Let a mechanic establish the cause."}).to_string()}}],"usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15}}))
    }));
    let chat_task = tokio::spawn(async move { axum::serve(chat_socket, chat).await.unwrap() });
    let app = Workbench::start_services(dir.path(), &chat_url, "buyer-a", "", &emb_url)?;
    let created = post_ok(
        &http,
        &format!("{}/api/cars/from-example/golf-wien", app.base),
        json!({}),
    )
    .await?;
    let id = created["car"]["id"].as_str().unwrap().to_string();
    let url = app.car(&id);
    post_ok(&http,&url,json!({"kind":"budget","revision":0,"settings":{"purchase":480000,"reserve":65000,"workshop":null,"single_pct":30,"total_pct":50}})).await?;
    post_ok(&http, &url, json!({"kind":"visit","revision":1})).await?;
    let mut last = Value::Null;
    for (i, (card, a)) in [
        ("identity", "looks_fine"),
        ("papers", "looks_fine"),
        ("model-suspension", "problem"),
        ("model-oil", "not_sure"),
        ("model-corrosion", "looks_fine"),
        ("invoices", "looks_fine"),
        ("odometer", "looks_fine"),
    ]
    .into_iter()
    .enumerate()
    {
        last = post_ok(
            &http,
            &url,
            json!({"kind":"answer","revision":i+2,"card":card,"answer":a}),
        )
        .await?;
    }
    assert_eq!(
        last["worksheet"]["bands"],
        json!({"floor":455000,"ceiling":510000})
    );
    assert_eq!(last["worksheet"]["warnings"].as_array().unwrap().len(), 2);
    let changed=post_ok(&http,&url,json!({"kind":"estimate","revision":9,"card":"model-suspension","estimate":{"class":"fixable","low":40000,"high":65000,"source":"quote:Q42","date":"2020-01-01","needs_workshop":false}})).await?;
    assert_eq!(
        changed["worksheet"]["bands"],
        json!({"floor":445000,"ceiling":500000})
    );
    assert_eq!(
        changed["worksheet"]["arguments"][0]["evidence"]["source"],
        "quote:Q42"
    );
    assert_eq!(embedding_calls.load(Ordering::SeqCst), 0);
    for _ in 0..2 {
        let r = post_ok(
            &http,
            &format!("{url}/ask-guide"),
            json!({"question":"What should I ask about oil loss?","language":"en"}),
        )
        .await?;
        assert_eq!(r["chat_called"], true);
        assert_eq!(r["dimensions"], 2);
        assert!(
            r["answer"]["source"]
                .as_str()
                .unwrap()
                .ends_with(".pdf#page=1")
        );
    }
    assert_eq!(embedding_calls.load(Ordering::SeqCst), 3);
    drop(app);
    emb_task.abort();
    chat_task.abort();
    let reopened = Workbench::start(dir.path(), "http://127.0.0.1:1/v1", "buyer-a")?;
    let url = reopened.car(&id);
    let persisted: Value = http
        .get(&url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(
        persisted, changed,
        "asking AI must not mutate progress or financial evidence"
    );
    let export = http
        .get(format!("{url}/handoff"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    assert!(
        export.contains("EUR 4450.00")
            && export.contains("quote:Q42")
            && export.contains("Draft DE:")
    );
    let cleared = post_ok(
        &http,
        &url,
        json!({"kind":"remove_estimate","card":"model-suspension","revision":10}),
    )
    .await?;
    assert_eq!(cleared["worksheet"]["status"], "unknown");
    assert!(cleared["worksheet"]["bands"].is_null());
    drop(reopened);
    let other = Workbench::start(dir.path(), "http://127.0.0.1:1/v1", "buyer-b")?;
    let url = other.car(&id);
    assert_eq!(
        http.get(format!("{url}/cost/model-oil"))
            .send()
            .await?
            .status(),
        404
    );
    assert_eq!(
        http.post(format!("{url}/ask-guide"))
            .json(&json!({"question":"oil","language":"en"}))
            .send()
            .await?
            .status(),
        404
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn covered_inspection_and_export_survive_offline_restart_and_corpus_replacement() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let http = Client::builder().timeout(Duration::from_secs(12)).build()?;
    let offline = "http://127.0.0.1:1/v1";
    let first = Workbench::start(dir.path(), offline, "alice")?;
    let v = post_ok(
        &http,
        &format!("{}/api/cars/from-example/golf-wien", first.base),
        json!({}),
    )
    .await?;
    let id = v["car"]["id"].as_str().unwrap().to_owned();
    let url = first.car(&id);
    assert_eq!(v["total_cards"], 7);
    assert_eq!(v["car"]["model_checks"]["label"], "sourced");
    assert_eq!(v["car"]["example_id"], "golf-wien");
    post_ok(&http, &url, json!({"kind":"visit","revision":0})).await?;
    post_ok(
        &http,
        &url,
        json!({"kind":"answer","card":"identity","answer":"looks_fine","revision":1}),
    )
    .await?;
    let at_model = post_ok(
        &http,
        &url,
        json!({"kind":"answer","card":"papers","answer":"not_sure","revision":2}),
    )
    .await?;
    assert_eq!(at_model["next_card"]["id"], "model-suspension");
    assert_eq!(at_model["car"]["stage"], "inspecting");
    let before = post_ok(
        &http,
        &url,
        json!({"kind":"answer","card":"model-suspension","answer":"problem","revision":3}),
    )
    .await?;
    assert_eq!(before["next_card"]["id"], "model-oil");
    drop(first);
    let path = dir.path().join("replacement.json");
    std::fs::write(&path, r#"{"schema":1,"guides":[]}"#)?;
    let replacement = path.to_str().context("test path")?;
    let app = Workbench::start_with_catalog(dir.path(), offline, "alice", replacement)?;
    let after: Value = http
        .get(app.car(&id))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(after, before);
    let second = post_ok(
        &http,
        &format!("{}/api/cars/from-example/golf-wien", app.base),
        json!({}),
    )
    .await?;
    assert_eq!(second["total_cards"], 4);
    assert_eq!(second["car"]["model_checks"]["label"], "unknown");
    let pack_path = after["export_url"].as_str().unwrap();
    let pack_url = format!("{}{pack_path}", app.base);
    let response = http.get(pack_url).send().await?.error_for_status()?;
    assert!(
        response.headers()["content-disposition"]
            .to_str()?
            .starts_with("attachment;")
    );
    let text = response.text().await?;
    for s in [
        "FICTIONAL",
        "[not sure] papers",
        "[problem] model-suspension",
        "[not answered] model-oil",
        "Before payment",
        "#page=1",
        "ADAC",
        "unknown",
        "ÖAMTC",
    ] {
        assert!(text.contains(s), "missing {s}");
    }
    drop(app);
    let other = Workbench::start_with_catalog(dir.path(), offline, "bob", replacement)?;
    assert_eq!(
        http.get(format!("{}{pack_path}", other.base))
            .send()
            .await?
            .status(),
        404
    );
    Ok(())
}
