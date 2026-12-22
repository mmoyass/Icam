//! Rust FFI bindings for the Softcam virtual camera DLL.
//!
//! The DLL must be loaded at runtime (loaded alongside icam.exe or from
//! a known path). This module provides safe wrappers around the C API.

use std::ffi::c_void;

/// Type alias for the softcam camera handle.
pub type ScCamera = *mut c_void;

// The softcam DLL exports these with __cdecl calling convention.
// We use #[link(name = "softcam")] so the linker resolves them at build time
// if the .lib is available, or we use dlopen/dlsym at runtime as fallback.

extern "C" {
    fn scCreateCamera(width: i32, height: i32, framerate: f32) -> ScCamera;
    fn scDeleteCamera(camera: ScCamera);
    fn scSendFrame(camera: ScCamera, image_bits: *const c_void);
    fn scWaitForConnection(camera: ScCamera, timeout: f32) -> bool;
    fn scIsConnected(camera: ScCamera) -> bool;
}

/// A virtual camera instance backed by softcam.
pub struct SoftcamCamera {
    handle: ScCamera,
    width: u32,
    height: u32,
}

// SoftcamCamera holds a raw pointer (not Send/Sync by default).
// The softcam sender API is thread-safe (frames are copied into shared
// memory under a mutex), and in Icam the camera is only ever used from
// the single task that owns the WebSocket connection, so asserting Send
// is sound here.
unsafe impl Send for SoftcamCamera {}

impl SoftcamCamera {
    /// Create a new softcam virtual camera.
    ///
    /// `width` and `height` must be positive and multiples of 4.
    /// `framerate` caps the send rate; use 0.0 for variable-rate (real-time).
    pub fn new(width: u32, height: u32, framerate: f32) -> Option<Self> {
        if width == 0 || height == 0 || width % 4 != 0 || height % 4 != 0 {
            return None;
        }
        let handle = unsafe { scCreateCamera(width as i32, height as i32, framerate) };
        if handle.is_null() {
            return None;
        }
        Some(Self {
            handle,
            width,
            height,
        })
    }

    /// Send an RGB frame. The slice must be exactly `width * height * 3` bytes,
    /// in **BGR** order (DirectShow convention, not RGB).
    pub fn send_frame(&self, bgr_data: &[u8]) {
        debug_assert_eq!(
            bgr_data.len(),
            (self.width * self.height * 3) as usize,
            "frame size mismatch: expected {} bytes, got {}",
            self.width * self.height * 3,
            bgr_data.len()
        );
        unsafe {
            scSendFrame(self.handle, bgr_data.as_ptr() as *const c_void);
        }
    }

    /// Wait for an application to connect to this camera (blocking).
    pub fn wait_for_connection(&self, timeout_secs: f32) -> bool {
        unsafe { scWaitForConnection(self.handle, timeout_secs) }
    }

    /// Check if any app is currently receiving from this camera.
    pub fn is_connected(&self) -> bool {
        unsafe { scIsConnected(self.handle) }
    }

    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
}

impl Drop for SoftcamCamera {
    fn drop(&mut self) {
        unsafe { scDeleteCamera(self.handle) };
    }
}