//! Icam — iPhone-to-PC webcam server.
//!
//! Launcher + camera-backend detection.
//! Detects the OS camera API capability, offers a recommended backend,
//! and lets the user override via CLI flag or future settings file.
//!
//!   GET  /        status page
//!   GET  /health  JSON health check + backend info
//!   GET  /ws      WebSocket upgrade point (frame intake; stubbed here)
//!
//! CLI:
//!   icam.exe                    auto-detect backend, show launcher UI
//!   icam.exe --backend mf       force Media Foundation virtual camera
//!   icam.exe --backend dshow    force DirectShow virtual camera (softcam)
//!   icam.exe --no-launcher      headless (just run server with auto backend)
//!   icam.exe --demo             start a 320x240 bouncing-balls test camera

mod softcam_ffi;

use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    extract::State,
    response::{Html, IntoResponse},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tracing::info;

// ── Backend detection ──────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// Windows 11 22H2+ Media Foundation Virtual Camera (MFCreateVirtualCamera)
    Mf,
    /// DirectShow filter (softcam-based) — works on Win10 and Win11
    Dshow,
}

impl std::fmt::Display for Backend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Backend::Mf => write!(f, "Media Foundation Virtual Camera"),
            Backend::Dshow => write!(f, "DirectShow Virtual Camera (Softcam)"),
        }
    }
}

/// Detect the best available backend for this OS.
fn detect_backend() -> Backend {
    #[cfg(target_os = "windows")]
    {
        let build: u32 = {
            let output = std::process::Command::new("cmd")
                .args(["/C", "ver"])
                .output();
            let stdout = output
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default();
            // Parse "Microsoft Windows [Version 10.0.19045]" -> 19045
            stdout
                .lines()
                .find_map(|line| {
                    let line = line.trim();
                    let v = line
                        .strip_prefix("Microsoft Windows [Version ")?
                        .trim_end_matches(']');
                    v.split('.').nth(2)?.parse::<u32>().ok()
                })
                .unwrap_or(0)
        };
        if build >= 22621 {
            Backend::Mf
        } else {
            Backend::Dshow
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Backend::Dshow
    }
}

/// Parse --backend from CLI args.
fn parse_backend_arg() -> Option<Backend> {
    let args: Vec<String> = std::env::args().collect();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--backend" && i + 1 < args.len() {
            return match args[i + 1].to_lowercase().as_str() {
                "mf" | "mediastudio" | "mfvcam" => Some(Backend::Mf),
                "dshow" | "directshow" | "ds" => Some(Backend::Dshow),
                _ => None,
            };
        }
        i += 1;
    }
    None
}

fn has_flag(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

// ── Stats ──────────────────────────────────────────────────────────

#[derive(Default)]
struct Stats {
    frames_received: AtomicU64,
    bytes_received: AtomicU64,
}

type SharedStats = Arc<Stats>;

// ── App State ──────────────────────────────────────────────────────

#[derive(Clone)]
struct AppState {
    stats: SharedStats,
    backend: Backend,
}

// ── Web UI ─────────────────────────────────────────────────────────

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
  .badge { display:inline-block; padding:2px 8px; border-radius:6px;
           font-size:.8rem; font-weight:600; }
  .badge-mf { background:#1b4332; color:#52b788; }
  .badge-dshow { background:#3d2b1f; color:#e6a157; }
</style>
</head>
<body>
  <div class="card">
    <h1>📱 <span class="accent">Icam</span> Server</h1>
    <p id="backend">...</p>
    <p>iPhone pairing &amp; streaming UI arrives in the next milestone.</p>
  </div>
  <script>
    fetch('/health').then(r=>r.json()).then(d=>{
      const b = d.backend || '?';
      const cls = b === 'mf' ? 'badge-mf' : 'badge-dshow';
      document.getElementById('backend').innerHTML =
        'Backend: <span class="badge ' + cls + '">' + b.toUpperCase() + '</span>';
    });
  </script>
</body>
</html>"#;

async fn index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

#[derive(Serialize)]
struct HealthResponse {
    ok: bool,
    app: &'static str,
    version: &'static str,
    backend: &'static str,
    frames_received: u64,
    bytes_received: u64,
}

async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let b = match state.backend {
        Backend::Mf => "mf",
        Backend::Dshow => "dshow",
    };
    Json(HealthResponse {
        ok: true,
        app: "icam",
        version: env!("CARGO_PKG_VERSION"),
        backend: b,
        frames_received: state.stats.frames_received.load(Ordering::Relaxed),
        bytes_received: state.stats.bytes_received.load(Ordering::Relaxed),
    })
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state.stats))
}

async fn handle_socket(mut socket: WebSocket, stats: SharedStats) {
    let id = rand_client_id();
    info!(client = %id, "WebSocket client connected");

    while let Some(Ok(msg)) = socket.recv().await {
        match msg {
            Message::Binary(bytes) => {
                stats.frames_received.fetch_add(1, Ordering::Relaxed);
                stats
                    .bytes_received
                    .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            }
            Message::Text(text) => {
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

// ── Demo camera (bouncing balls, for testing softcam) ──────────────

const DEMO_W: u32 = 320;
const DEMO_H: u32 = 240;

async fn run_demo_camera() {
    use softcam_ffi::SoftcamCamera;
    use std::time::{Duration, Instant};

    let cam = match SoftcamCamera::new(DEMO_W, DEMO_H, 30.0) {
        Some(c) => c,
        None => {
            eprintln!("[demo] Failed to create softcam camera. Is softcam.dll available?");
            return;
        }
    };

    println!("[demo] Softcam camera created: {}x{}", DEMO_W, DEMO_H);
    println!("[demo] Waiting for a connection (app to open the camera)...");
    cam.wait_for_connection(0.0); // block until connected
    println!("[demo] Connected! Sending bouncing-balls demo frames.");

    let mut frame = vec![0u8; (DEMO_W * DEMO_H * 3) as usize];
    let frame_size = frame.len();
    let interval = Duration::from_secs_f32(1.0 / 30.0);
    let start = Instant::now();
    let mut frame_idx: u64 = 0;

    loop {
        let t = start.elapsed().as_secs_f32();
        // Simple bouncing ball pattern: two circles bouncing
        for y in 0..DEMO_H {
            for x in 0..DEMO_W {
                let idx = ((y * DEMO_W + x) * 3) as usize;
                // Ball 1: bounces left-right
                let bx1 = (DEMO_W as f32 * 0.25) + (DEMO_W as f32 * 0.5 * (t * 0.7).sin() * 0.5 + 0.5);
                let by1 = DEMO_H as f32 * 0.5;
                let d1 = ((x as f32 - bx1).powi(2) + (y as f32 - by1).powi(2)).sqrt();
                // Ball 2: bounces up-down
                let bx2 = DEMO_W as f32 * 0.75;
                let by2 = (DEMO_H as f32 * 0.5) + (DEMO_H as f32 * 0.3 * (t * 1.1).sin());
                let d2 = ((x as f32 - bx2).powi(2) + (y as f32 - by2).powi(2)).sqrt();

                let in1 = d1 < 30.0;
                let in2 = d2 < 25.0;

                if in1 {
                    frame[idx] = 255; // B
                    frame[idx + 1] = 100; // G
                    frame[idx + 2] = 50; // R
                } else if in2 {
                    frame[idx] = 50;
                    frame[idx + 1] = 200;
                    frame[idx + 2] = 255;
                } else {
                    frame[idx] = 20;
                    frame[idx + 1] = 20;
                    frame[idx + 2] = 20;
                }
            }
        }

        cam.send_frame(&frame);
        frame_idx += 1;

        if frame_idx % 300 == 0 {
            println!("[demo] Sent {frame_idx} frames");
        }

        // Pace to ~30fps
        let elapsed = start.elapsed();
        let target = Duration::from_secs_f64(frame_idx as f64 / 30.0);
        if target > elapsed {
            tokio::time::sleep(target - elapsed).await;
        }
    }
}

// ── Launcher UI (CLI) ─────────────────────────────────────────────

fn print_launcher(backend: Backend, manual: bool) {
    println!();
    println!("  ============================================");
    println!("       Icam Launcher");
    println!("  ============================================");
    println!();

    match backend {
        Backend::Mf => {
            println!("  [OK] Detected: Windows 11 - Media Foundation Virtual Camera");
            println!("       (modern API, appears in all apps including browsers)");
        }
        Backend::Dshow => {
            println!("  [!!] Detected: Windows 10 (or older Win11)");
            println!("       Using DirectShow Virtual Camera (Softcam)");
            println!("       Works in OBS/Zoom/Discord/browsers via DirectShow bridge.");
        }
    }

    if manual {
        println!("  [..] Manual override: using user-selected backend");
    } else {
        println!("  [??] Auto-detected backend. Override with:");
        println!("       icam.exe --backend mf     (force Media Foundation)");
        println!("       icam.exe --backend dshow  (force DirectShow)");
    }

    println!();
    println!("  Server starting on http://0.0.0.0:8765");
    println!("  Press Ctrl+C to stop.");
    println!();
}

// ── Main ───────────────────────────────────────────────────────────

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    let detected = detect_backend();
    let manual = parse_backend_arg();
    let backend = manual.unwrap_or(detected);

    if !has_flag("--no-launcher") {
        print_launcher(backend, manual.is_some());
    }

    // Demo mode: just start a test camera and exit
    if has_flag("--demo") {
        run_demo_camera().await;
        return;
    }

    let stats: SharedStats = Arc::new(Stats::default());
    let state = AppState { stats, backend };

    let app = Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/ws", get(ws_handler))
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], 8765));
    info!("Icam server listening on http://{addr}  backend={backend}");

    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}