//! The server at its largest body and many clients at once. Not run by
//! default: `cargo test --release -p mfa-sync-server --test stress -- --ignored --nocapture`.

use std::sync::Arc;
use std::time::Instant;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt as _;
use mfa_sync_server::store::Store;
use mfa_sync_server::{app, AppState, MAX_BODY_BYTES};
use tower::ServiceExt as _;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const URI: &str = "/v1/files/mfa-sync.vault";
const CLIENTS: usize = 32;
const ROUNDS: usize = 20;

async fn send(
    app: &Router,
    request: axum::http::request::Builder,
    body: Vec<u8>,
) -> (StatusCode, String, usize) {
    let request = request
        .uri(URI)
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Body::from(body))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let etag = response
        .headers()
        .get("etag")
        .map(|value| value.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let length = response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .len();
    (status, etag, length)
}

fn blob(fill: usize) -> Vec<u8> {
    let mut bytes = vec![u8::try_from(fill % 251).unwrap(); MAX_BODY_BYTES];
    bytes[..3].copy_from_slice(b"MFA");
    bytes[3] = 1;
    bytes
}

/// Every client writes against the revision it read, so exactly one per round
/// may win; a second winner is a lost vault.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "stress"]
async fn largest_blob_with_many_clients() {
    let directory = tempfile::tempdir().unwrap();
    let state = AppState::new(TOKEN.to_owned(), Store::new(directory.path())).unwrap();
    let app = app(Arc::new(state));

    let (status, mut etag, _) = send(
        &app,
        Request::builder()
            .method("PUT")
            .header("if-none-match", "*"),
        blob(0),
    )
    .await;
    assert!(status.is_success(), "{status}");

    let (mut reads, mut writes) = (Vec::new(), Vec::new());
    for round in 1..=ROUNDS {
        let started = Instant::now();
        let clients: Vec<_> = (0..CLIENTS)
            .map(|_| {
                let app = app.clone();
                tokio::spawn(async move { send(&app, Request::builder(), Vec::new()).await })
            })
            .collect();
        for client in clients {
            assert_eq!(client.await.unwrap().2, MAX_BODY_BYTES);
        }
        reads.push(started.elapsed());

        let started = Instant::now();
        let clients: Vec<_> = (0..CLIENTS)
            .map(|client| {
                let (app, etag) = (app.clone(), etag.clone());
                tokio::spawn(async move {
                    let request = Request::builder().method("PUT").header("if-match", etag);
                    send(&app, request, blob(round * CLIENTS + client)).await
                })
            })
            .collect();
        let mut winners = Vec::new();
        for client in clients {
            let (status, etag, _) = client.await.unwrap();
            if status.is_success() {
                winners.push(etag);
            } else {
                assert_eq!(status, StatusCode::PRECONDITION_FAILED);
            }
        }
        assert_eq!(winners.len(), 1);
        etag = winners.remove(0);
        writes.push(started.elapsed());
    }

    reads.sort();
    writes.sort();
    println!(
        "{CLIENTS} clients, {} MiB: reads p50 {:?} max {:?}; writes p50 {:?} max {:?}",
        MAX_BODY_BYTES >> 20,
        reads[ROUNDS / 2],
        reads[ROUNDS - 1],
        writes[ROUNDS / 2],
        writes[ROUNDS - 1],
    );
    assert_eq!(
        std::fs::read_dir(directory.path()).unwrap().count(),
        1,
        "temporary files left behind"
    );
}
