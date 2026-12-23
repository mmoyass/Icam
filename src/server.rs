//! HTTPS/WSS server: serves the phone web app, receives JPEG frames,
//! feeds the virtual camera (softcam) and the GUI preview.

use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    extract::State,
    response::{Html, IntoResponse},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tracing::{info, warn};

use crate::phone_page::PHONE_PAGE;
use crate::softcam_ffi::SoftcamCamera;
use crate::{certs, common, AppState};

/// Live state shared with the async server task.
#[derive(Default)]
struct LiveState {
    phone_connected: AtomicBool,
    frames: AtomicU64,
    bytes: AtomicU64,
    /// Latest frame as JPEG (for GUI preview), scaled down.
    preview: Mutex<Option<Arc<Vec<u8>>>>,
    /// Current negotiated frame size.
    size: Mutex<(u32, u32)>,
    /// Config from phone (fps, rotation...).
    fps: AtomicU64,
}

#[derive(Clone)]
struct ServerState {
    live: Arc<LiveState>,
    app_state: Arc<Mutex<AppState>>,
}

/// Run the HTTPS + WSS server. Blocks until the task is cancelled.
pub async fn run(
    app_state: Arc<Mutex<AppState>>,
    port: u16,
    _settings: common::Settings,
) -> Result<(), String> {
    let hostnames = certs::lan_hostnames();
    let cert_paths = certs::get_or_create_certs(&hostnames)?;

    // Primary LAN IP for the URL shown to the phone
    let lan_ip = hostnames
        .iter()
        .find(|h| h.as_str() != "localhost")
        .cloned()
        .unwrap_or_else(|| "localhost".to_string());

    let live = Arc::new(LiveState::default());
    let state = ServerState {
        live: live.clone(),
        app_state: app_state.clone(),
    };

    let app = Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/ws", get(ws_handler))
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));

    // Mark running in shared GUI state
    {
        let mut s = app_state.lock().unwrap();
        s.server_running = true;
        s.server_url = format!("https://{lan_ip}:{port}/");
        s.error.clear();
    }

    info!("Icam HTTPS server on https://{lan_ip}:{port}/");

    let tls = axum_server::tls_rustls::RustlsConfig::from_pem_file(
        &cert_paths.cert_pem,
        &cert_paths.key_pem,
    )
    .await
    .map_err(|e| format!("TLS config: {e}"))?;

    // Frame pump + stats reporter lives alongside the server
    let pump_live = live.clone();
    let pump_app = app_state.clone();
    tokio::spawn(async move { stats_reporter(pump_live, pump_app).await });

    axum_server::bind_rustls(addr, tls)
        .serve(app.into_make_service())
        .await
        .map_err(|e| format!("server: {e}"))?;

    Ok(())
}

async fn index() -> impl IntoResponse {
    // Cache-bust: the phone page changes often during development; never let
    // Safari serve a stale copy.
    (
        [(axum::http::header::CACHE_CONTROL, "no-store, no-cache, must-revalidate, max-age=0")],
        Html(PHONE_PAGE),
    )
}

#[derive(Serialize)]
struct Health {
    ok: bool,
    app: &'static str,
    version: &'static str,
    phone_connected: bool,
    frames: u64,
    bytes: u64,
}

async fn health(State(state): State<ServerState>) -> impl IntoResponse {
    Json(Health {
        ok: true,
        app: "icam",
        version: env!("CARGO_PKG_VERSION"),
        phone_connected: state.live.phone_connected.load(Ordering::Relaxed),
        frames: state.live.frames.load(Ordering::Relaxed),
        bytes: state.live.bytes.load(Ordering::Relaxed),
    })
}

#[derive(Deserialize)]
struct PhoneConfig {
    #[serde(default)]
    r#type: String,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    fps: Option<u64>,
    #[serde(default)]
    rotation: Option<u32>,
    #[serde(default)]
    mirror: Option<bool>,
}

/// Rotation state applied server-side to outgoing frames.
#[derive(Default)]
struct RotationState {
    degrees: std::sync::atomic::AtomicU32,
    mirror: std::sync::atomic::AtomicBool,
}

impl RotationState {
    fn store(&self, v: u32) {
        self.degrees.store(v, std::sync::atomic::Ordering::Relaxed);
    }
    fn load(&self) -> u32 {
        self.degrees.load(std::sync::atomic::Ordering::Relaxed)
    }
    fn set_mirror(&self, v: bool) {
        self.mirror.store(v, std::sync::atomic::Ordering::Relaxed);
    }
    fn mirror(&self) -> bool {
        self.mirror.load(std::sync::atomic::Ordering::Relaxed)
    }
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<ServerState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(mut socket: WebSocket, state: ServerState) {
    let id = format!("c{:x}", rand_u64());
    info!(client = %id, "phone connected");

    state.live.phone_connected.store(true, Ordering::Relaxed);
    {
        let mut s = state.app_state.lock().unwrap();
        s.phone_connected = true;
    }

    // Virtual camera for this connection. Created lazily at first frame
    // once we know the negotiated size.
    let mut camera: Option<SoftcamCamera> = None;
    let mut current_size: (u32, u32) = (0, 0);
    let rotation = std::sync::Arc::new(RotationState::default());

    while let Some(Ok(msg)) = socket.recv().await {
        match msg {
            Message::Binary(bytes) => {
                state.live.frames.fetch_add(1, Ordering::Relaxed);
                state.live.bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);

                // Decode JPEG → RGB, apply rotation (server-side), feed camera
                match decode_jpeg_to_rgb(&bytes) {
                    Some((w, h, mut rgb)) => {
                        // Apply rotation + mirror server-side: the phone sends
                        // frames unrotated (fast) and we rotate here (cheap).
                        let (w, h) = apply_rotation(&mut rgb, w, h, rotation.load(), rotation.mirror());
                        // (Re)create camera if size changed or none yet
                        if current_size != (w, h) || camera.is_none() {
                            // framerate 0 = real-time: every frame sent immediately,
                            // pacing comes from the phone's capture rate.
                            camera = SoftcamCamera::new(w, h, 0.0);
                            current_size = (w, h);
                            *state.live.size.lock().unwrap() = (w, h);
                            {
                                let mut s = state.app_state.lock().unwrap();
                                s.resolution = format!("{w}x{h}");
                            }
                            info!(client = %id, "virtual camera {w}x{h}");
                        }
                        if let Some(cam) = &camera {
                            cam.send_frame(&rgb);
                        }

                        // Update GUI preview (scaled to ~480px wide)
                        let preview = make_preview(&rgb, w, h);
                        *state.live.preview.lock().unwrap() = Some(preview);
                    }
                    None => {
                        warn!(client = %id, "failed to decode JPEG frame");
                    }
                }
            }
            Message::Text(text) => {
                // Control message (JSON config)
                if let Ok(cfg) = serde_json::from_str::<PhoneConfig>(&text) {
                    if cfg.r#type == "config" {
                        if let Some(fps) = cfg.fps {
                            state.live.fps.store(fps, Ordering::Relaxed);
                        }
                        if let Some(r) = cfg.rotation {
                            rotation.store(r % 360);
                        }
                        if let Some(m) = cfg.mirror {
                            rotation.set_mirror(m);
                        }
                        if let (Some(w), Some(h)) = (cfg.width, cfg.height) {
                            info!(client = %id, "phone config: {w}x{h} @ {}fps rotation={:?}",
                                cfg.fps.unwrap_or(30), cfg.rotation);
                        }
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    // Cleanup
    state.live.phone_connected.store(false, Ordering::Relaxed);
    {
        let mut s = state.app_state.lock().unwrap();
        s.phone_connected = false;
    }
    drop(camera);
    info!(client = %id, "phone disconnected");
}

/// Decode JPEG bytes to RGB8. Returns (width, height, rgb).
fn decode_jpeg_to_rgb(jpeg: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(jpeg).ok()?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    Some((w, h, rgb.into_raw()))
}

/// Rotate an RGB frame by 90/180/270° and optionally mirror horizontally.
/// Returns (new_width, new_height, rgb).
fn apply_rotation(rgb: &mut Vec<u8>, w: u32, h: u32, rot: u32, mirror: bool) -> (u32, u32) {
    let rot = rot % 360;

    if rot == 90 || rot == 270 {
        // Rotate in place (90/270 need dimension swap).
        let mut o = vec![0u8; (w * h * 3) as usize];
        for y in 0..h {
            for x in 0..w {
                let src = ((y * w + x) * 3) as usize;
                let (dx, dy) = if rot == 90 {
                    (h - 1 - y, x)
                } else {
                    (y, w - 1 - x)
                };
                let dst = ((dy * h + dx) * 3) as usize;
                o[dst..dst + 3].copy_from_slice(&rgb[src..src + 3]);
            }
        }
        *rgb = o;
    } else if rot == 180 {
        for y in 0..h / 2 {
            for x in 0..w {
                let a = ((y * w + x) * 3) as usize;
                let b = (((h - 1 - y) * w + (w - 1 - x)) * 3) as usize;
                rgb.swap(a, b);
                rgb.swap(a + 1, b + 1);
                rgb.swap(a + 2, b + 2);
            }
        }
    }

    if mirror {
        let width = if rot == 90 || rot == 270 { h } else { w };
        let height = if rot == 90 || rot == 270 { w } else { h };
        for y in 0..height {
            for x in 0..(width / 2) {
                let left = ((y * width + x) * 3) as usize;
                let right = ((y * width + (width - 1 - x)) * 3) as usize;
                rgb.swap(left, right);
                rgb.swap(left + 1, right + 1);
                rgb.swap(left + 2, right + 2);
            }
        }
    }

    if rot == 90 || rot == 270 {
        (h, w)
    } else {
        (w, h)
    }
}

/// Build a small preview JPEG from an RGB frame.
fn make_preview(rgb: &[u8], w: u32, h: u32) -> Arc<Vec<u8>> {
    use image::codecs::jpeg::JpegEncoder;
    use image::imageops::resize;
    use std::io::Cursor;

    let img = image::RgbImage::from_raw(w, h, rgb.to_vec())
        .unwrap_or_else(|| image::RgbImage::new(1, 1));
    let scaled = resize(&img, 480, 480, image::imageops::FilterType::Triangle);

    let mut out = Cursor::new(Vec::new());
    let mut enc = JpegEncoder::new_with_quality(&mut out, 70);
    let _ = enc.encode_image(&scaled);
    Arc::new(out.into_inner())
}

/// Periodically push stats into the GUI state.
async fn stats_reporter(live: Arc<LiveState>, app_state: Arc<Mutex<AppState>>) {
    let mut last_frames = 0u64;
    let mut last_bytes = 0u64;
    let mut last_time = std::time::Instant::now();

    loop {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        let now = std::time::Instant::now();
        let dt = now.duration_since(last_time).as_secs_f32();
        if dt <= 0.0 {
            continue;
        }

        let frames = live.frames.load(Ordering::Relaxed);
        let bytes = live.bytes.load(Ordering::Relaxed);
        let fps = (frames - last_frames) as f32 / dt;
        let mbps = (bytes - last_bytes) as f32 * 8.0 / dt / 1_000_000.0;

        last_frames = frames;
        last_bytes = bytes;
        last_time = now;

        let preview = live.preview.lock().unwrap().clone();
        let (w, h) = *live.size.lock().unwrap();

        let mut s = app_state.lock().unwrap();
        s.fps = fps;
        s.bandwidth_mbps = mbps;
        if w > 0 {
            s.resolution = format!("{w}x{h}");
        }
        if let Some(p) = preview {
            s.preview_jpeg = Some(p);
        }

        // Clear resolved error after a while
        if !s.error.is_empty() && frames > 0 {
            // keep error visible until next explicit set
        }
    }
}

fn rand_u64() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64 ^ (d.as_secs() << 32))
        .unwrap_or(0)
}