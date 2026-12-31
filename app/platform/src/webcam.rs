//! Webcam frames on Windows (Media Foundation) and Linux (Video4Linux), through nokhwa.
use crate::camera::Frame;
use nokhwa::pixel_format::RgbFormat;
use nokhwa::utils::{ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType, Resolution};
use nokhwa::{Camera, query};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Instant;

pub fn names() -> Vec<String> {
    query(ApiBackend::Auto).map(|list| list.iter().map(|c| c.human_name()).collect()).unwrap_or_default()
}

/// Neither system asks apps for the camera the way macOS does: Windows has a switch in its
/// privacy settings, and opening the camera fails if it's off.
pub fn request_access(answer: impl Fn(bool) + Send + 'static) { answer(true) }
pub fn allowed() -> bool { true }

/// Stops the camera when dropped.
pub struct Session { stop: Arc<AtomicBool> }
impl Drop for Session { fn drop(&mut self) { self.stop.store(true, Ordering::Relaxed) } }

/// Starts the camera with that name, or the first one, on its own thread.
pub fn open(name: &str) -> Result<(Session, Receiver<Frame>), String> {
    let index = query(ApiBackend::Auto).ok()
        .and_then(|list| list.iter().find(|c| c.human_name() == name).map(|c| c.index().clone()))
        .unwrap_or(CameraIndex::Index(0));
    let (tx, rx) = sync_channel(1);
    let (opened_tx, opened) = sync_channel::<Result<(), String>>(1);
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::spawn(move || {
        // A small picture is plenty for hands, and keeps tracking quick.
        let wanted = CameraFormat::new(Resolution::new(640, 480), FrameFormat::MJPEG, 30);
        let camera = Camera::new(index, RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(wanted)))
            .and_then(|mut c| c.open_stream().map(|_| c));
        let mut camera = match camera {
            Ok(c) => { let _ = opened_tx.send(Ok(())); c }
            Err(e) => { let _ = opened_tx.send(Err(format!("Couldn't open the camera: {e}. Another app may be using it, or camera access may be off in the system's privacy settings"))); return }
        };
        while !stopped.load(Ordering::Relaxed) {
            let Ok(buffer) = camera.frame() else { break };
            let time = Instant::now();
            let size = buffer.resolution();
            let (width, height) = (size.width() as usize, size.height() as usize);
            let Some(rgb) = to_rgb(buffer.buffer(), buffer.source_frame_format(), width, height) else { continue };
            let _ = tx.try_send(Frame { rgb, width, height, time }); // if tracking is behind, drop the frame
        }
        let _ = camera.stop_stream();
    });
    opened.recv().map_err(|_| "The camera stopped".to_string())??;
    Ok((Session { stop }, rx))
}

/// A camera picture as RGB bytes, from whichever format the camera sends.
fn to_rgb(data: &[u8], format: FrameFormat, width: usize, height: usize) -> Option<Vec<u8>> {
    let pixels = width * height;
    let clamp = |v: f32| v.clamp(0.0, 255.0) as u8;
    let yuv = |y: u8, u: u8, v: u8| {
        let (y, u, v) = (y as f32 - 16.0, u as f32 - 128.0, v as f32 - 128.0);
        [clamp(1.164 * y + 1.596 * v), clamp(1.164 * y - 0.392 * u - 0.813 * v), clamp(1.164 * y + 2.017 * u)]
    };
    let rgb = match format {
        FrameFormat::MJPEG => image::load_from_memory_with_format(data, image::ImageFormat::Jpeg).ok()?.to_rgb8().into_raw(),
        FrameFormat::RAWRGB => data.get(..pixels * 3)?.to_vec(),
        FrameFormat::RAWBGR => data.get(..pixels * 3)?.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0]]).collect(),
        FrameFormat::GRAY => data.get(..pixels)?.iter().flat_map(|&g| [g, g, g]).collect(),
        // Two pixels share one U and one V: Y0 U Y1 V.
        FrameFormat::YUYV => data.get(..pixels * 2)?.chunks_exact(4)
            .flat_map(|q| { let (a, b) = (yuv(q[0], q[1], q[3]), yuv(q[2], q[1], q[3])); [a[0], a[1], a[2], b[0], b[1], b[2]] }).collect(),
        // A plane of Y, then U and V together at half size each way.
        FrameFormat::NV12 => {
            let (ys, uv) = (data.get(..pixels)?, data.get(pixels..pixels + pixels / 2)?);
            let mut out = Vec::with_capacity(pixels * 3);
            for row in 0..height {
                for col in 0..width {
                    let k = (row / 2) * width + (col / 2) * 2;
                    out.extend(yuv(ys[row * width + col], uv[k], uv[k + 1]));
                }
            }
            out
        }
    };
    (rgb.len() == pixels * 3).then_some(rgb)
}
