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
        let child = Command::new(env!("CARGO_BIN_EXE_car-agent-live"))
            .current_dir(dir)
            .env("DEMO_CAR_DB", dir.join("cars.db"))
            .env("DEMO_PORT", "0")
            .env("DEMO_ACCOUNT", owner)
            .env("BASE_MODEL", "restart-test")
            .env("LLM_BASE_URL", provider)
            .env("LLM_API_KEY", "")
            .env("EXTRACTION_MODE", "json")
            .env("LLM_DIALECT", "llamacpp")
            // These deliberately dead endpoints must not be needed to open an inspection.
            .env("EMBEDDING_MODEL", "never-call-for-saved-cars")
            .env("EMBEDDING_BASE_URL", "http://127.0.0.1:1/v1")
            .env("EMBEDDING_DIALECT", "llamacpp")
            .env("EMBEDDING_API_KEY", "")
            .env("EMBEDDING_QUERY_TEMPLATE", "{text}")
            .env("EMBEDDING_DOCUMENT_TEMPLATE", "{text}")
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
async fn restart_after_three_cards_survives_offline_and_is_scoped_to_account_and_car() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let count = Arc::new(AtomicUsize::new(0));
    let requests = count.clone();
    let mock=Router::new().route("/v1/chat/completions",post(move ||{let requests=requests.clone();async move {
        requests.fetch_add(1,Ordering::SeqCst);
        let facts=json!({"facts":[{"field":"make","quote":"Skoda"},{"field":"price","quote":"5750 EUR"},{"field":"km","quote":"123.000 km"},{"field":"year","quote":"2014"},{"field":"location","quote":"Private address 123"},{"field":"photos","quote":"seller@example.test"}]});
        Json(json!({"id":"mock","object":"chat.completion","created":1,"model":"restart-test","choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":facts.to_string()}}],"usage":{"prompt_tokens":8,"completion_tokens":10,"total_tokens":18}}))
    }}));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let provider = format!("http://{}/v1", socket.local_addr()?);
    let upstream = tokio::spawn(async move { axum::serve(socket, mock).await.unwrap() });
    let http = Client::builder().timeout(Duration::from_secs(15)).build()?;
    let app = Workbench::start(dir.path(), &provider, "buyer-a")?;
    let data = json!({"text":"Skoda 2014, 123.000 km, 5750 EUR. Private address 123, seller@example.test.","mode":"daily"});
    let view = post_ok(&http, &format!("{}/api/cars", app.base), data.clone()).await?;
    let id = view["car"]["id"].as_str().unwrap().to_owned();
    let url = app.car(&id);
    let other = post_ok(&http, &format!("{}/api/cars", app.base), data).await?;
    let second = other["car"]["id"].as_str().unwrap().to_owned();
    assert_ne!(id, second);
    assert_eq!(view["car"]["stage"], "visit_decision");
    assert_eq!(
        view["car"]["facts"],
        json!({"make":"Skoda","year":"2014","price":"5750 EUR","km":"123.000 km"})
    );
    assert!(!view.to_string().contains("seller@example"));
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
    let done = post_ok(
        &http,
        &url,
        json!({"kind":"answer","card":"odometer","answer":"looks_fine","revision":4}),
    )
    .await?;
    assert_eq!(done["car"]["stage"], "complete");
    assert!(done["next_card"].is_null());
    let url2 = resumed.car(&second);
    post_ok(&http, &url2, json!({"kind":"visit","revision":0})).await?;
    let stopped = post_ok(
        &http,
        &url2,
        json!({"kind":"answer","card":"identity","answer":"problem","revision":1}),
    )
    .await?;
    assert_eq!(stopped["car"]["stage"], "walk_away");
    assert!(stopped["next_card"].is_null());
    http.delete(&url).send().await?.error_for_status()?;
    assert_eq!(http.get(&url).send().await?.status(), 404);
    assert_eq!(http.get(&url2).send().await?.status(), 200);
    Ok(())
}
