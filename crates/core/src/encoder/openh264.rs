//! Software encoder: OpenH264, compiled from source. Works everywhere; the
//! fallback when no hardware encoder opens.

use super::{Image, VideoEncoder};
use ::openh264::{
    encoder::{BitRate, Encoder, EncoderConfig, FrameRate, Profile, RateControlMode, UsageType},
    formats::{RgbaSliceU8, YUVBuffer, YUVSource},
    OpenH264API,
};
use openh264_sys2::{
    SBitrateInfo, ENCODER_OPTION_BITRATE, ENCODER_OPTION_FRAME_RATE, ENCODER_OPTION_MAX_BITRATE, SPATIAL_LAYER_ALL,
};

pub struct OpenH264 {
    enc: Encoder,
    yuv: Option<YUVBuffer>,
}

impl OpenH264 {
    pub fn new(bps: u32, fps: u32) -> Result<Self, String> {
        Ok(Self { enc: Encoder::with_api_config(OpenH264API::from_source(), config(bps, fps)).map_err(|e| e.to_string())?, yuv: None })
    }
}

/// Bitrate mode without frame skipping: a big frame (a keyframe, a scroll
/// through a page) costs picture quality for a moment, not frames. With
/// skipping on, openh264 dropped up to 57 of the next 60 frames after each
/// big one to pay it back (2-3 fps while scrolling). The overshoot is small
/// and the rate controller in rate.rs handles a full link.
pub fn config(bps: u32, fps: u32) -> EncoderConfig {
    EncoderConfig::new()
        .bitrate(BitRate::from_bps(bps))
        .max_frame_rate(FrameRate::from_hz(fps as f32))
        .rate_control_mode(RateControlMode::Bitrate)
        .usage_type(UsageType::ScreenContentRealTime)
        .profile(Profile::Baseline)
        .skip_frames(false)
}

impl VideoEncoder for OpenH264 {
    fn name(&self) -> &str {
        "OpenH264"
    }

    fn hardware(&self) -> bool {
        false
    }

    fn encode(&mut self, img: &Image, keyframe: bool) -> Result<Vec<u8>, String> {
        let (w, h) = (img.width as usize, img.height as usize);
        let src = RgbaSliceU8::new(&img.rgba, (w, h));
        let yuv = match &mut self.yuv {
            Some(b) if b.dimensions() == (w, h) => b,
            slot => slot.insert(YUVBuffer::new(w, h)),
        };
        yuv.read_rgba8(src);
        if keyframe {
            self.enc.force_intra_frame();
        }
        Ok(self.enc.encode(&*yuv).map_err(|e| e.to_string())?.to_vec())
    }

    /// Without restarting the encoder (a restart would cost a keyframe).
    fn set_rate(&mut self, bps: u32, fps: u32) {
        let bps = bps.min(i32::MAX as u32 / 2) as i32;
        let mut fr = fps as f32;
        let mut target = SBitrateInfo { iLayer: SPATIAL_LAYER_ALL, iBitrate: bps };
        let mut max = SBitrateInfo { iLayer: SPATIAL_LAYER_ALL, iBitrate: bps + bps / 4 };
        // SAFETY: documented openh264 options with the matching argument
        // types; the pointers are valid for the duration of each call.
        unsafe {
            let api = self.enc.raw_api();
            api.set_option(ENCODER_OPTION_FRAME_RATE, (&mut fr as *mut f32).cast());
            // The target must stay under the maximum: set the maximum around it.
            api.set_option(ENCODER_OPTION_MAX_BITRATE, (&mut max as *mut SBitrateInfo).cast());
            api.set_option(ENCODER_OPTION_BITRATE, (&mut target as *mut SBitrateInfo).cast());
            api.set_option(ENCODER_OPTION_MAX_BITRATE, (&mut max as *mut SBitrateInfo).cast());
        }
    }
}
