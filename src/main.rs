//! Icam — iPhone-to-PC webcam server.
//!
//! Serves the iPhone web app over HTTP(S) and receives camera frames
//! over a WebSocket. In this skeleton stage it exposes:
//!
//!   GET  /        status page
//!   GET  /health  JSON health check
//!   GET  /ws      WebSocket upgrade point (frame intake; stubbed here)
//!
//! The full stream pipeline, TLS/QR pairing and virtual-camera bridge
//! land in the milestones after this skeleton.

use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    response::{Html, IntoResponse},
    routing::get,
    Json, Router,
};
use serde_json::json;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tracing::info;

/// Frames received over the WebSocket (counter — real pipeline comes later).
#[derive(Default)]
struct Stats {
    frames_received: AtomicU64,
    bytes_received: AtomicU64,
}

type SharedStats = Arc<Stats>;

const INDEX_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Icam Server</title>
<style>
  body { font-family: system-ui, sans-serif; background:#111; color:#eee;
         display:flex; align-items:center; justify-content:center;
         height:100vh; margin:0; }
  .card { background:#1c1c1e; border:1px solid #333; border-radius:16px;
          padding:2rem 2.5rem; max-width:28rem; }
  h1 { margin:0 0 .25rem; font-size:1.5rem; }
  .accent { color:#0a84ff; }
  p { color:#999; }
  code { background:#000; padding:2px 6px; border-radius:4px; }
</style>
</head>
<body>
  <div class="card">
    <h1>📱 <span class="accent">Icam</span> Server</h1>
    <p>Running. Skeleton stage.</p>
    <p>Endpoints:</p>
    <ul>
      <li><code>GET /health</code></li>
      <li><code>GET /ws</code> — WebSocket (stream intake)</li>
    </ul>
    <p>iPhone pairing &amp; streaming UI arrives in the next milestone.</p>
  </div>
</body>
</html>"#;

async fn index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn health(stats: axum::extract::State<SharedStats>) -> impl IntoResponse {
    Json(json!({
        "ok": true,
        "app": "icam",
        "version": env!("CARGO_PKG_VERSION"),
        "frames_received": stats.frames_received.load(Ordering::Relaxed),
        "bytes_received": stats.bytes_received.load(Ordering::Relaxed),
    }))
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    axum::extract::State(stats): axum::extract::State<SharedStats>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, stats))
}

async fn handle_socket(mut socket: WebSocket, stats: SharedStats) {
    let id = rand_client_id();
    info!(client = %id, "WebSocket client connected");

    // Keep the socket alive; count incoming frames. The real frame
    // pipeline (decode → rotate/crop → shared memory) replaces this stub.
    while let Some(Ok(msg)) = socket.recv().await {
        match msg {
            Message::Binary(bytes) => {
                stats.frames_received.fetch_add(1, Ordering::Relaxed);
                stats
                    .bytes_received
                    .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            }
            Message::Text(text) => {
                // Control messages (settings, orientation events...) — stub: log
                info!(client = %id, "control msg: {}", &text.chars().take(120).collect::<String>());
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    info!(client = %id, "WebSocket client disconnected");
}

fn rand_client_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("c-{n:x}")
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=debug".into()),
        )
        .init();

    let stats: SharedStats = Arc::new(Stats::default());

    let app = Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/ws", get(ws_handler))
        .with_state(stats);

    let addr = SocketAddr::from(([0, 0, 0, 0], 8765));
    info!("Icam server skeleton listening on http://{addr}");

    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}