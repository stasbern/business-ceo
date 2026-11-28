//! On-demand personal use on the buyer's loopback instance, not a bundled contract or arbitrary URL relay.
use super::{Failure, failure};
use axum::{body::Bytes, http::StatusCode};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const URL: &str = "https://www.oeamtc.at/Kaufvertrag+Privatperson+bf+Sept+26.pdf/17.930.500";
const LENGTH: usize = 170875;
const SHA: &str = "006703bb1ccf7908ad980eb57b3b43cf15a002bf1e26c1be95fc7f50611d408f";
fn unavailable() -> Failure {
    failure(
        StatusCode::BAD_GATEWAY,
        "The ÖAMTC blank could not be retrieved. Your entries are still here; try again later.",
    )
}
fn changed() -> Failure {
    failure(
        StatusCode::UNPROCESSABLE_ENTITY,
        "The publisher did not return the supported blank form. No draft was generated; your entries are still here.",
    )
}
#[derive(Default)]
pub(super) struct Blank {
    cache: Mutex<(Option<Bytes>, Option<Instant>)>,
}
impl Blank {
    pub async fn get(&self) -> Result<Bytes, Failure> {
        let mut state = self.cache.lock().await;
        if let Some(b) = &state.0 {
            return Ok(b.clone());
        }
        if state
            .1
            .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
        {
            return Err(unavailable());
        }
        state.1 = Some(Instant::now());
        let client = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| unavailable())?;
        let r = client
            .get(URL)
            .header("Accept", "application/pdf")
            .header("Accept-Encoding", "identity")
            .send()
            .await
            .map_err(|_| unavailable())?;
        let b = checked_response(r).await?;
        state.0 = Some(b.clone());
        Ok(b)
    }
}
async fn checked_response(mut r: reqwest::Response) -> Result<Bytes, Failure> {
    if r.status() != StatusCode::OK {
        return Err(unavailable());
    }
    if !r
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| {
            s.split(';')
                .next()
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/pdf"))
        })
        || r.content_length().is_some_and(|n| n > LENGTH as u64)
    {
        return Err(changed());
    }
    let mut b = Vec::with_capacity(LENGTH);
    while let Some(chunk) = r.chunk().await.map_err(|_| unavailable())? {
        if chunk.len() > LENGTH - b.len() {
            return Err(changed());
        }
        b.extend_from_slice(&chunk)
    }
    if b.len() != LENGTH || format!("{:x}", Sha256::digest(&b)) != SHA {
        return Err(changed());
    }
    Ok(b.into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn wrong_pdf_is_never_delivered() {
        use axum::{Router, routing::get};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let a = l.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                l,
                Router::new().route(
                    "/",
                    get(|| async { ([("content-type", "application/pdf")], vec![0u8; LENGTH]) }),
                ),
            )
            .await
            .unwrap()
        });
        let r = reqwest::get(format!("http://{a}/")).await.unwrap();
        assert_eq!(
            checked_response(r).await.unwrap_err().0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        server.abort();
    }
}
