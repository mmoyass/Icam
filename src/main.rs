//! Icam GUI — launcher + main app window.
//!
//! Launcher: picks backend (auto/MF/DShow) based on detected OS.
//! Main: preview, phone URL + QR, driver install/uninstall, settings, stats.

mod certs;
mod common;
mod phone_page;
mod server;
mod softcam_ffi;

use eframe::egui;
use std::sync::{Arc, Mutex};

/// Shared state between the GUI thread and the server task.
#[derive(Default)]
pub struct AppState {
    pub server_running: bool,
    pub server_url: String,
    pub phone_connected: bool,
    pub fps: f32,
    pub bandwidth_mbps: f32,
    pub resolution: String,
    pub error: String,
    pub preview_jpeg: Option<Arc<Vec<u8>>>,
    pub status_msg: String,
}

pub struct IcamApp {
    state: Arc<Mutex<AppState>>,
    settings: common::Settings,
    backend: common::Backend,
    show_launcher: bool,
    show_settings: bool,
    _runtime: tokio::runtime::Runtime,
    server_handle: Option<tokio::task::JoinHandle<()>>,
    qr_texture: Option<egui::TextureHandle>,
    last_qr_url: String,
}

impl IcamApp {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let settings = common::Settings::load();
        let backend = settings.backend_choice.resolve();
        let state = Arc::new(Mutex::new(AppState::default()));

        Self {
            state: state.clone(),
            settings,
            backend,
            show_launcher: true,
            show_settings: false,
            _runtime: tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime"),
            server_handle: None,
            qr_texture: None,
            last_qr_url: String::new(),
        }
    }

    fn start_server(&mut self) {
        if self.state.lock().unwrap().server_running {
            return;
        }
        let state = self.state.clone();
        let port = self.settings.port;
        let settings = self.settings.clone();
        let _backend = self.backend;

        let handle = self._runtime.spawn(async move {
            if let Err(e) = server::run(state.clone(), port, settings).await {
                let mut s = state.lock().unwrap();
                s.error = format!("Server error: {e}");
                s.server_running = false;
            }
        });
        self.server_handle = Some(handle);
    }

    fn stop_server(&mut self) {
        if let Some(h) = self.server_handle.take() {
            h.abort();
        }
        let mut s = self.state.lock().unwrap();
        s.server_running = false;
        s.phone_connected = false;
    }

    fn update_qr(&mut self, ctx: &egui::Context, url: &str) {
        if url == &self.last_qr_url {
            return;
        }
        self.last_qr_url = url.to_string();

        // Generate QR as RGBA pixels
        let qr = match qrcode::QrCode::new(url.as_bytes()) {
            Ok(q) => q,
            Err(_) => return,
        };
        let modules = qr.width();
        let scale = 6usize;
        let border = 2usize;
        let size = (modules + border * 2) * scale;

        let mut rgba = vec![255u8; size * size * 4]; // white background
        for y in 0..modules {
            for x in 0..modules {
                if qr[(x, y)] == qrcode::types::Color::Dark {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let px = (x + border) * scale + dx;
                            let py = (y + border) * scale + dy;
                            let idx = (py * size + px) * 4;
                            rgba[idx] = 0;
                            rgba[idx + 1] = 0;
                            rgba[idx + 2] = 0;
                            rgba[idx + 3] = 255;
                        }
                    }
                }
            }
        }

        let color_image = egui::ColorImage::from_rgba_unmultiplied([size, size], &rgba);
        self.qr_texture = Some(ctx.load_texture("phone-qr", color_image, egui::TextureOptions::LINEAR));
    }
}

impl eframe::App for IcamApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Poll shared state
        let (server_running, server_url, phone_connected, fps, bandwidth, resolution, error, preview, status_msg) = {
            let s = self.state.lock().unwrap();
            (
                s.server_running.clone(),
                s.server_url.clone(),
                s.phone_connected,
                s.fps,
                s.bandwidth_mbps,
                s.resolution.clone(),
                s.error.clone(),
                s.preview_jpeg.clone(),
                s.status_msg.clone(),
            )
        };

        // ── Launcher window ──
        if self.show_launcher {
            let mut open = self.show_launcher;
            egui::Window::new("Icam — Choose how Icam works")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.add_space(8.0);
                    ui.label(format!(
                        "Detected OS: Windows build {}",
                        common::windows_build()
                    ));
                    ui.add_space(4.0);

                    let recommended = common::detect_backend();
                    ui.radio_value(&mut self.settings.backend_choice, common::BackendChoice::Auto,
                        format!("Auto-recommended ({})", recommended.label()));
                    ui.radio_value(&mut self.settings.backend_choice, common::BackendChoice::Mf,
                        "Force Media Foundation (Windows 11)");
                    ui.radio_value(&mut self.settings.backend_choice, common::BackendChoice::Dshow,
                        "Force DirectShow (Softcam)");

                    ui.add_space(12.0);
                    if ui.button("Start Icam").clicked() {
                        self.backend = self.settings.backend_choice.resolve();
                        self.settings.save();
                        open = false;
                        if self.settings.autostart_server {
                            self.start_server();
                        }
                    }
                });
            if !open {
                self.show_launcher = false;
            }
        }

        // ── Settings window ──
        if self.show_settings {
            let mut open = self.show_settings;
            egui::Window::new("Icam — Settings")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.add_space(4.0);

                    ui.heading("Server");
                    ui.horizontal(|ui| {
                        ui.label("Port:");
                        let mut port = self.settings.port.to_string();
                        if ui.text_edit_singleline(&mut port).changed() {
                            if let Ok(p) = port.parse::<u16>() {
                                self.settings.port = p;
                            }
                        }
                    });
                    ui.checkbox(&mut self.settings.autostart_server,
                        "Start server automatically");

                    ui.add_space(10.0);
                    ui.heading("Camera driver");
                    let registered = common::is_driver_registered();
                    ui.label(if registered {
                        "Status: installed ✓"
                    } else {
                        "Status: not installed"
                    });
                    if let Some(dll) = common::find_softcam_dll() {
                        ui.monospace(dll.to_string_lossy().to_string());
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Install").clicked() {
                            if let Some(dll) = common::find_softcam_dll() {
                                match common::register_driver(&dll) {
                                    Ok(()) => {
                                        let mut s = self.state.lock().unwrap();
                                        s.status_msg = "Driver installed.".into();
                                    }
                                    Err(e) => {
                                        let mut s = self.state.lock().unwrap();
                                        s.error = format!("Install failed: {e}. Run as administrator.");
                                    }
                                }
                            }
                        }
                        if ui.button("Uninstall").clicked() {
                            match common::unregister_driver() {
                                Ok(()) => {
                                    let mut s = self.state.lock().unwrap();
                                    s.status_msg = "Driver unregistered.".into();
                                }
                                Err(e) => {
                                    let mut s = self.state.lock().unwrap();
                                    s.error = format!("Uninstall failed: {e}");
                                }
                            }
                        }
                    });

                    ui.add_space(10.0);
                    ui.heading("Backend");
                    ui.radio_value(&mut self.settings.backend_choice, common::BackendChoice::Auto,
                        format!("Auto ({})", common::detect_backend().label()));
                    ui.radio_value(&mut self.settings.backend_choice, common::BackendChoice::Mf,
                        "Media Foundation (Win11)");
                    ui.radio_value(&mut self.settings.backend_choice, common::BackendChoice::Dshow,
                        "DirectShow (Softcam)");

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Save & restart server").clicked() {
                            self.settings.save();
                            self.backend = self.settings.backend_choice.resolve();
                            self.stop_server();
                            self.start_server();
                            open = false;
                        }
                        if ui.button("Close").clicked() {
                            open = false;
                        }
                    });
                });
            if !open {
                self.show_settings = false;
            }
        }

        // ── Main window ──
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("📱 Icam");
                ui.separator();
                if server_running {
                    ui.colored_label(egui::Color32::from_rgb(80, 200, 120), "● Server running");
                } else {
                    ui.colored_label(egui::Color32::from_rgb(200, 80, 80), "○ Server stopped");
                }
                if phone_connected {
                    ui.colored_label(egui::Color32::from_rgb(80, 200, 120), "● Phone connected");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("⚙ Settings").clicked() {
                        self.show_settings = !self.show_settings;
                    }
                });
            });
        });

        egui::SidePanel::left("left").default_width(340.0).show(ctx, |ui| {
            // ── Connection ──
            ui.group(|ui| {
                ui.heading("📡 Connection");
                ui.add_space(4.0);

                if server_running {
                    ui.monospace(&server_url);
                    ui.add_space(4.0);

                    // QR code
                    if let Some(tex) = &self.qr_texture {
                        let [w, h] = tex.size();
                        let display = w.min(240) as f32;
                        let scale = display / w as f32;
                        ui.add(
                            egui::Image::from_texture(tex)
                                .fit_to_exact_size(egui::vec2(w as f32 * scale, h as f32 * scale)),
                        );
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button("📋 Copy URL").clicked() {
                            ui.ctx().copy_text(server_url.clone());
                        }
                        if ui.button("🔄 Regenerate").clicked() {
                            self.stop_server();
                            self.start_server();
                        }
                    });
                } else {
                    ui.label("Server is not running.");
                    if ui.button("▶ Start server").clicked() {
                        self.start_server();
                    }
                }
            });

            ui.add_space(8.0);

            // ── Driver ──
            ui.group(|ui| {
                ui.heading("🎥 Virtual camera driver");
                let registered = common::is_driver_registered();
                if registered {
                    ui.colored_label(egui::Color32::from_rgb(80, 200, 120), "● Driver installed");
                } else {
                    ui.colored_label(egui::Color32::from_rgb(230, 160, 60), "○ Driver not installed");
                }

                ui.add_space(4.0);
                if let Some(dll) = common::find_softcam_dll() {
                    ui.monospace(dll.to_string_lossy().to_string());
                } else {
                    ui.label("softcam.dll not found next to icam.exe");
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Install driver").clicked() {
                        if let Some(dll) = common::find_softcam_dll() {
                            match common::register_driver(&dll) {
                                Ok(()) => {
                                    let mut s = self.state.lock().unwrap();
                                    s.status_msg = "Driver installed. Restart camera apps to see it.".into();
                                }
                                Err(e) => {
                                    let mut s = self.state.lock().unwrap();
                                    s.error = format!("Install failed: {e}. Run Icam as administrator.");
                                }
                            }
                        }
                    }
                    if ui.button("Uninstall").clicked() {
                        match common::unregister_driver() {
                            Ok(()) => {
                                let mut s = self.state.lock().unwrap();
                                s.status_msg = "Driver unregistered.".into();
                            }
                            Err(e) => {
                                let mut s = self.state.lock().unwrap();
                                s.error = format!("Uninstall failed: {e}");
                            }
                        }
                    }
                });
                ui.label("Note: admin rights may be required.");
            });

            ui.add_space(8.0);

            // ── Info ──
            ui.group(|ui| {
                ui.heading("ℹ About");
                ui.label(format!("Backend: {}", self.backend.label()));
                ui.label(format!("Windows build: {}", common::windows_build()));
                ui.label("Use ⚙ Settings (top right) to change options.");
            });
        });

        // ── Center: preview + stats ──
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button(if server_running { "⏹ Stop server" } else { "▶ Start server" }).clicked() {
                    if server_running { self.stop_server(); } else { self.start_server(); }
                }
                ui.separator();
                ui.label(format!("Backend: {}", self.backend.label()));
                ui.separator();
                if !resolution.is_empty() {
                    ui.label(format!("Stream: {resolution}"));
                }
                if fps > 0.0 {
                    ui.label(format!("{fps:.1} fps"));
                }
                if bandwidth > 0.0 {
                    ui.label(format!("{bandwidth:.1} Mbps"));
                }
            });

            ui.separator();

            // Preview image
            if let Some(jpeg) = preview {
                let img = egui::ColorImage::from_rgb([0, 0], &[]); // placeholder
                let _ = img;
                if let Ok(img) = image::load_from_memory(&jpeg) {
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let color_img = egui::ColorImage::from_rgba_unmultiplied(
                        [w as usize, h as usize],
                        rgba.as_raw(),
                    );
                    let tex = ctx.load_texture("preview", color_img, egui::TextureOptions::LINEAR);
                    let avail = ui.available_size();
                    let scale = (avail.x / w as f32).min(avail.y / h as f32).min(1.0);
                    ui.add(
                        egui::Image::from_texture(&tex)
                            .fit_to_exact_size(egui::vec2(w as f32 * scale, h as f32 * scale)),
                    );
                }
            } else if phone_connected {
                ui.spinner();
                ui.label("Waiting for first frame…");
            } else {
                ui.vertical_centered(|ui| {
                    ui.add_space(40.0);
                    ui.label("📱");
                    ui.label("No phone connected.");
                    ui.label("Scan the QR code on the left with your iPhone,");
                    ui.label("or open the URL in Safari.");
                });
            }

            // Status / error messages
            if !error.is_empty() {
                ui.colored_label(egui::Color32::from_rgb(255, 100, 100), &error);
            }
            if !status_msg.is_empty() {
                ui.colored_label(egui::Color32::from_rgb(120, 200, 255), &status_msg);
            }
        });

        // Update QR when URL changes
        if server_running && !server_url.is_empty() {
            self.update_qr(ctx, &server_url);
        }

        // Keep polling
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
}

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    // CLI: --demo runs headless test camera (no GUI)
    if std::env::args().any(|a| a == "--demo") {
        return run_demo();
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([900.0, 620.0])
            .with_min_inner_size([700.0, 480.0])
            .with_title("Icam"),
        ..Default::default()
    };

    eframe::run_native(
        "Icam",
        options,
        Box::new(|cc| Ok(Box::new(IcamApp::new(cc)))),
    )
}

/// Headless demo camera (no GUI) for testing the virtual camera driver.
fn run_demo() -> eframe::Result<()> {
    run_demo_impl();
    Ok(())
}

fn run_demo_impl() {
    use softcam_ffi::SoftcamCamera;
    use std::time::{Duration, Instant};

    println!("[demo] Starting 320x240 test camera…");
    let cam = match SoftcamCamera::new(320, 240, 30.0) {
        Some(c) => c,
        None => {
            eprintln!("[demo] Failed to create camera. Is softcam.dll next to icam.exe?");
            std::process::exit(1);
        }
    };
    println!("[demo] Camera created. Waiting for an app to connect…");

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        cam.wait_for_connection(0.0);
        println!("[demo] Connected! Sending frames (Ctrl+C to stop).");

        let mut frame = vec![0u8; (320 * 240 * 3) as usize];
        let start = Instant::now();
        let mut i: u64 = 0;
        loop {
            let t = start.elapsed().as_secs_f32();
            for y in 0..240u32 {
                for x in 0..320u32 {
                    let idx = ((y * 320 + x) * 3) as usize;
                    let bx1 = 80.0 + 160.0 * ((t * 0.7).sin() * 0.5 + 0.5);
                    let by1 = 120.0;
                    let d1 = (((x as f32 - bx1).powi(2) + (y as f32 - by1).powi(2)).sqrt()) as f32;
                    let bx2 = 240.0;
                    let by2 = 120.0 + 70.0 * (t * 1.1).sin();
                    let d2 = (((x as f32 - bx2).powi(2) + (y as f32 - by2).powi(2)).sqrt()) as f32;

                    if d1 < 30.0 {
                        frame[idx] = 255; frame[idx+1] = 100; frame[idx+2] = 50;
                    } else if d2 < 25.0 {
                        frame[idx] = 50; frame[idx+1] = 200; frame[idx+2] = 255;
                    } else {
                        frame[idx] = 20; frame[idx+1] = 20; frame[idx+2] = 20;
                    }
                }
            }
            cam.send_frame(&frame);
            i += 1;
            if i % 300 == 0 { println!("[demo] {i} frames sent"); }
            tokio::time::sleep(Duration::from_millis(33)).await;
        }
    });
}