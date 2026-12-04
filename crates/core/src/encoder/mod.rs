//! H.264 encoders behind one trait: the platform's hardware encoder where
//! there is one (VideoToolbox on macOS, a Media Foundation MFT on Windows),
//! OpenH264 everywhere else and as the fallback.
//!
//! Every encoder emits Annex-B H.264 the viewer's WebRTC stack decodes as
//! negotiated in `rtc.rs` (Constrained Baseline, no B-frames), with SPS/PPS
//! in front of every keyframe and keyframes only on request.

mod openh264;
#[cfg(target_os = "macos")]
mod videotoolbox;
#[cfg(windows)]
mod mediafoundation;

#[cfg(test)]
pub use self::openh264::config as openh264_config;
pub use self::openh264::OpenH264;
use tracing::{info, warn};

/// A frame ready to encode: tightly packed RGBA, even width and height.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub trait VideoEncoder {
    /// Short name for logs ("VideoToolbox", "OpenH264", the MFT's name...).
    fn name(&self) -> &str;
    /// True for a hardware encoder (one that can fail mid-session and be
    /// replaced by OpenH264).
    fn hardware(&self) -> bool;
    /// Encode one frame to Annex-B. An empty result means nothing came out
    /// for this frame (it may come out with the next one).
    fn encode(&mut self, img: &Image, keyframe: bool) -> Result<Vec<u8>, String>;
    /// Change the target bitrate (bit/s) and frame rate without a restart.
    fn set_rate(&mut self, bps: u32, fps: u32);
}

/// Which encoders [`open`] may try.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    /// Hardware first, OpenH264 when none opens.
    Auto,
    /// OpenH264 only.
    Software,
    /// Hardware only: an error when none opens (tests and benchmarks).
    Hardware,
}

impl Choice {
    /// `RF_ENCODER=software` (or `openh264`) turns hardware encoding off,
    /// `RF_ENCODER=hardware` refuses the fallback.
    pub fn from_env() -> Self {
        match std::env::var("RF_ENCODER").unwrap_or_default().to_ascii_lowercase().as_str() {
            "software" | "openh264" | "sw" => Choice::Software,
            "hardware" | "hw" => Choice::Hardware,
            _ => Choice::Auto,
        }
    }
}

/// Open an encoder for `width` x `height` frames.
pub fn open(width: u32, height: u32, bps: u32, fps: u32, choice: Choice) -> Result<Box<dyn VideoEncoder>, String> {
    if choice != Choice::Software {
        match open_hardware(width, height, bps, fps) {
            Ok(enc) => {
                info!("encoder: {} (hardware) {width}x{height}", enc.name());
                return Ok(enc);
            }
            Err(e) if choice == Choice::Hardware => return Err(e),
            Err(e) => warn!("no hardware encoder, using OpenH264: {e}"),
        }
    }
    let enc = OpenH264::new(bps, fps)?;
    info!("encoder: OpenH264 {width}x{height}");
    Ok(Box::new(enc))
}

#[allow(unused_variables)]
fn open_hardware(width: u32, height: u32, bps: u32, fps: u32) -> Result<Box<dyn VideoEncoder>, String> {
    #[cfg(target_os = "macos")]
    return videotoolbox::VideoToolbox::new(width, height, bps, fps).map(|e| Box::new(e) as Box<dyn VideoEncoder>);
    #[cfg(windows)]
    return mediafoundation::MediaFoundation::new(width, height, bps, fps).map(|e| Box::new(e) as Box<dyn VideoEncoder>);
    #[cfg(not(any(target_os = "macos", windows)))]
    Err("no hardware encoder on this platform".into())
}

/// RGBA -> NV12 (BT.601, limited range: what OpenH264's input gets too),
/// chroma from the average of each 2x2 block. `y` has `y_stride` bytes per
/// row and `height` rows; `uv` has `uv_stride` bytes per row and
/// `height / 2` rows.
#[allow(dead_code)] // used by the Media Foundation encoder and the tests
pub fn rgba_to_nv12(img: &Image, y: &mut [u8], y_stride: usize, uv: &mut [u8], uv_stride: usize) {
    let (w, h) = (img.width as usize, img.height as usize);
    let src = &img.rgba;
    for row in (0..h).step_by(2) {
        let r0 = &src[row * w * 4..(row + 1) * w * 4];
        let r1 = &src[(row + 1) * w * 4..(row + 2) * w * 4];
        let (ya, yb) = y[row * y_stride..].split_at_mut(y_stride);
        let uvr = &mut uv[(row / 2) * uv_stride..];
        for col in (0..w).step_by(2) {
            let mut sum = [0i32; 3];
            for (k, px) in [&r0[col * 4..], &r0[col * 4 + 4..], &r1[col * 4..], &r1[col * 4 + 4..]].into_iter().enumerate() {
                let (r, g, b) = (px[0] as i32, px[1] as i32, px[2] as i32);
                let luma = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
                match k {
                    0 => ya[col] = luma,
                    1 => ya[col + 1] = luma,
                    2 => yb[col] = luma,
                    _ => yb[col + 1] = luma,
                }
                sum[0] += r;
                sum[1] += g;
                sum[2] += b;
            }
            let (r, g, b) = ((sum[0] + 2) >> 2, (sum[1] + 2) >> 2, (sum[2] + 2) >> 2);
            uvr[col] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(0, 255) as u8;
            uvr[col + 1] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(0, 255) as u8;
        }
    }
}

/// Split an Annex-B stream into NAL units (without start codes).
#[cfg(test)]
pub fn nal_units(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (k, &s) in starts.iter().enumerate() {
        let mut e = starts.get(k + 1).map_or(data.len(), |&n| n - 3);
        while e > s && data[e - 1] == 0 {
            e -= 1;
        }
        out.push(&data[s..e]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn test_image(w: u32, h: u32, n: u32) -> Image {
        let mut rgba = vec![255u8; (w * h * 4) as usize];
        for (i, px) in rgba.chunks_mut(4).enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            if (x + n * 8) % 64 < 32 && y % 20 < 14 {
                px[..3].copy_from_slice(&[(x % 256) as u8, (y % 256) as u8, 40]);
            }
        }
        Image { width: w, height: h, rgba }
    }

    #[test]
    fn nv12_matches_known_values() {
        let mut img = Image { width: 2, height: 2, rgba: vec![0; 16] };
        for px in img.rgba.chunks_mut(4) {
            px.copy_from_slice(&[255, 255, 255, 255]);
        }
        let (mut y, mut uv) = ([0u8; 4], [0u8; 2]);
        rgba_to_nv12(&img, &mut y, 2, &mut uv, 2);
        assert_eq!(y, [235; 4]);
        assert_eq!(uv, [128, 128]);
        for px in img.rgba.chunks_mut(4) {
            px.copy_from_slice(&[255, 0, 0, 255]);
        }
        rgba_to_nv12(&img, &mut y, 2, &mut uv, 2);
        assert_eq!(y, [82; 4]);
        assert_eq!(uv, [90, 240]);
    }

    /// Whatever encoder this machine opens (hardware on a Mac or a PC with a
    /// GPU encoder, OpenH264 on CI runners without one) must produce a
    /// stream OpenH264's decoder (Constrained Baseline only) can read, with
    /// a keyframe first and on request.
    #[test]
    fn auto_encoder_output_decodes() {
        check_output(Choice::Auto);
    }

    #[test]
    fn openh264_output_decodes() {
        check_output(Choice::Software);
    }

    fn check_output(choice: Choice) {
        let (w, h) = (640u32, 360u32);
        let mut enc = open(w, h, 2_000_000, 30, choice).unwrap();
        println!("encoder under test: {} (hardware: {})", enc.name(), enc.hardware());
        let mut dec = ::openh264::decoder::Decoder::new().unwrap();
        let mut decoded = 0;
        for n in 0..12u32 {
            let keyframe = n == 6;
            let data = enc.encode(&test_image(w, h, n), keyframe).unwrap();
            if data.is_empty() {
                continue;
            }
            let types: Vec<u8> = nal_units(&data).iter().map(|nal| nal[0] & 0x1f).collect();
            if n == 0 || keyframe {
                assert!(types.contains(&7) && types.contains(&8) && types.contains(&5), "frame {n}: no SPS/PPS/IDR in {types:?}");
            }
            let sps = nal_units(&data).into_iter().find(|nal| nal[0] & 0x1f == 7);
            if let Some(sps) = sps {
                // profile_idc 66 (Baseline) with constraint_set1 (Constrained).
                assert_eq!(sps[1], 66, "profile_idc");
                assert!(sps[2] & 0x40 != 0, "constraint_set1_flag not set");
            }
            if let Ok(Some(yuv)) = dec.decode(&data) {
                use ::openh264::formats::YUVSource;
                assert_eq!(yuv.dimensions(), (w as usize, h as usize));
                decoded += 1;
            }
            if n == 3 {
                enc.set_rate(1_000_000, 20);
            }
        }
        assert!(decoded >= 10, "decoded only {decoded} of 12 frames");
    }
}
