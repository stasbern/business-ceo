//! Minimal bounded MCP stdio client for the pinned server's legacy handshake and one read-only tool.
use super::{BLOCKED, Failure, Fields, Link, MAX_BYTES, UNREADABLE, failure, vehicle_fields};
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, Command},
};

const SCRIPT: &str = "data/tools/willhaben-mcp/dist/index.js";
#[derive(Default)]
pub(super) struct Server {
    script: Option<PathBuf>,
    node: Option<PathBuf>,
    #[cfg(test)]
    pub(super) fixtures: Option<PathBuf>,
}
fn protocol() -> Failure {
    failure(
        StatusCode::BAD_GATEWAY,
        "The installed willhaben MCP server did not return a usable response. No second request was made.",
    )
}
impl Server {
    pub fn configured() -> Self {
        Self {
            script: Some(
                crate::ai::setting("WILLHABEN_MCP_SCRIPT")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| SCRIPT.into()),
            ),
            node: crate::ai::setting("WILLHABEN_MCP_NODE").map(PathBuf::from),
            #[cfg(test)]
            fixtures: None,
        }
    }
    pub async fn lookup(&self, link: &Link) -> Result<Option<Fields>, Failure> {
        let Some(script) = self.script.as_ref() else {
            return Ok(None);
        };
        match std::fs::metadata(script) {
            Ok(m) if m.is_file() => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            _ => return Err(protocol()),
        }
        let node = self.node.clone().unwrap_or_else(|| {
            let local = PathBuf::from("data/tools/node")
                .join(format!("node{}", std::env::consts::EXE_SUFFIX));
            if local.is_file() {
                local
            } else {
                "node".into()
            }
        });
        let mut cmd = Command::new(node);
        cmd.arg(script).env_clear();
        for key in [
            "SystemRoot",
            "WINDIR",
            "PATH",
            "TEMP",
            "TMP",
            "TMPDIR",
            "LANG",
        ] {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
        #[cfg(test)]
        if let Some(dir) = &self.fixtures {
            cmd.env("WILLHABEN_MCP_FIXTURES", dir);
        }
        let mut child = match cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
        {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(protocol()),
        };
        let mut tx = child.stdin.take().ok_or_else(protocol)?;
        let mut rx = BufReader::new(child.stdout.take().ok_or_else(protocol)?);
        let result=tokio::time::timeout(Duration::from_secs(20),async {
            send(&mut tx,json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"car-buying-agent-at","version":"1"}}})).await?;
            let init=receive(&mut rx,1).await?; if !matches!(init["protocolVersion"].as_str(),Some("2025-11-25"|"2025-06-18"|"2025-03-26"))||!init["capabilities"]["tools"].is_object(){return Err(protocol())}
            send(&mut tx,json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await?;
            send(&mut tx,json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"willhaben_get_listing","arguments":{"id":link.id}}})).await?;
            let reply=receive(&mut rx,2).await?;
            if reply["isError"]==true {
                let denied=reply["content"].as_array().into_iter().flatten().filter_map(|v|v["text"].as_str()).any(|s|{let s=s.to_ascii_lowercase();["403","429","blocked","captcha","forbidden","login"].iter().any(|k|s.contains(k))});
                return Err(if denied{failure(StatusCode::FORBIDDEN,BLOCKED)}else{protocol()});
            }
            from_listing(&reply["structuredContent"]["listing"],link).map(Some)
        }).await;
        drop(tx);
        let _ = child.kill().await;
        result.map_err(|_| {
            failure(
                StatusCode::GATEWAY_TIMEOUT,
                "The willhaben MCP lookup timed out. No second request was made.",
            )
        })?
    }
}
async fn send(tx: &mut ChildStdin, msg: Value) -> Result<(), Failure> {
    let line = format!("{msg}\n");
    tx.write_all(line.as_bytes())
        .await
        .map_err(|_| protocol())?;
    tx.flush().await.map_err(|_| protocol())
}
async fn receive(reader: &mut (impl AsyncBufRead + Unpin), id: u32) -> Result<Value, Failure> {
    let mut budget = MAX_BYTES;
    for _ in 0..8 {
        let mut line = vec![];
        loop {
            let buf = reader.fill_buf().await.map_err(|_| protocol())?;
            if buf.is_empty() {
                return Err(protocol());
            }
            let end = buf.iter().position(|b| *b == b'\n');
            let n = end.map_or(buf.len(), |i| i + 1);
            budget = budget.checked_sub(n).ok_or_else(protocol)?;
            line.extend_from_slice(&buf[..n]);
            reader.consume(n);
            if end.is_some() {
                break;
            }
        }
        let mut msg: Value = serde_json::from_slice(&line).map_err(|_| protocol())?;
        if msg["jsonrpc"] != "2.0" {
            return Err(protocol());
        }
        if msg["id"] == id && msg["result"].is_object() {
            return Ok(msg["result"].take());
        }
        if !msg["id"].is_null() || !msg["method"].is_string() {
            return Err(protocol());
        }
    }
    Err(protocol())
}
fn from_listing(l: &Value, link: &Link) -> Result<Fields, Failure> {
    let bad = || failure(StatusCode::UNPROCESSABLE_ENTITY, UNREADABLE);
    if l["vertical"] != "Auto & Motor" || l["id"].as_str() != Some(&link.id) {
        return Err(bad());
    }
    // The server sometimes emits /iad/object?adId=ID when no SEO URL exists. Never follow it.
    let url = l["url"].as_str().ok_or_else(bad)?;
    if url != format!("https://www.willhaben.at/iad/object?adId={}", link.id)
        && !Link::parse(url).is_ok_and(|v| v.id == link.id)
    {
        return Err(bad());
    }
    let mut attrs = vec![];
    for (name, v) in l["attributes"].as_object().into_iter().flatten() {
        if matches!(
            name.as_str(),
            "CAR_MODEL/MAKE"
                | "MAKE"
                | "CAR_MODEL/MODEL"
                | "MODEL"
                | "TRANSMISSION"
                | "ENGINE/FUEL"
                | "MILEAGE"
                | "FIRST_REGISTRATION"
                | "FIRST_REGISTRATION_DATE"
        ) {
            attrs.push(json!({"name":name,"values":if v.is_array(){v.clone()}else{json!([v])}}));
        }
    }
    for (name, val) in [
        ("PRICE_FOR_DISPLAY", l["price"].as_str()),
        ("DESCRIPTION", l["description"].as_str()),
        (
            "ISPRIVATE",
            l["is_private"].as_bool().map(|p| if p { "1" } else { "0" }),
        ),
    ] {
        if let Some(v) = val {
            attrs.push(json!({"name":name,"values":[v]}));
        }
    }
    vehicle_fields(
        &json!({"id":link.id,"verticalId":3,"description":l["title"],"attributes":{"attribute":attrs},"publishedDate":l["published_date"]}),
        &link.id,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const URL: &str =
        "https://www.willhaben.at/iad/gebrauchtwagen/d/auto/fixture-9000000000000001/";
    #[test]
    fn result_is_bound_to_car_and_discards_contacts() {
        let link = Link::parse(URL).unwrap();
        let mut l = json!({"id":link.id,"vertical":"Auto & Motor","url":URL,"title":"Audi A4 B7","description":"EZ 2006. Contact: nobody@example.invalid","price":"€ 4.500","advertiser":{"name":"not returned"},"attributes":{"MILEAGE":"160000"}});
        let f = from_listing(&l, &link).unwrap();
        assert_eq!(f.0["registration"], "2006");
        assert_eq!(f.0["vehicle"], "Audi A4 B7");
        assert!(!f.text().contains("Contact"));
        l["url"] = json!(URL.replace("0001/", "0002/"));
        assert!(from_listing(&l, &link).is_err());
    }
    #[tokio::test]
    #[ignore = "requires pinned local willhaben MCP installation and Node; upstream fixture mode only"]
    async fn real_mcp_stdio_reads_one_offline_posting() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let s = Server {
            script: Some(root.join(SCRIPT)),
            node: crate::ai::setting("WILLHABEN_MCP_NODE").map(PathBuf::from),
            fixtures: Some(root.join("demo/tests/fixtures")),
        };
        let f = s
            .lookup(&Link::parse(URL).unwrap())
            .await
            .unwrap()
            .expect("install the pinned willhaben MCP and Node first");
        assert_eq!(f.0["price"], "€ 9.750");
        assert_eq!(f.0["km"], "167000");
        assert!(!f.text().contains("10/10"));
        let blocked = s
            .lookup(&Link::parse(&URL.replace("0001/", "0002/")).unwrap())
            .await
            .unwrap_err();
        assert_eq!(blocked.0, StatusCode::FORBIDDEN);
        use crate::buyer::{self, Input, Research};
        let dir = tempfile::tempdir().unwrap();
        buyer::tests::mirror(dir.path());
        let guide = crate::rag::Guide::new(None).await.unwrap();
        let mut postings = super::super::Importer::new("9000000000000001");
        postings.mcp = s;
        let b = std::sync::Arc::new(buyer::Buyer {
            postings,
            research: Research::load(dir.path(), &guide),
            agents: None,
            blank: Default::default(),
        });
        for method in ["willhaben MCP", "24-hour cache"] {
            let axum::Json(r) = buyer::review(
                axum::extract::State(b.clone()),
                axum::Json(Input::Link { url: URL.into() }),
            )
            .await
            .unwrap();
            assert_eq!(r["posting"]["method"], method);
            assert_eq!(r["ask_cents"], 975000);
            assert_eq!(r["year"], 2016);
            assert_eq!(r["market"]["n"], 19);
            assert!(!r.to_string().contains("10/10"));
        }
    }
}
