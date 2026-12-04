//! macOS hardware encoder: a VideoToolbox compression session, real time,
//! no frame reordering, low-latency rate control where the OS has it.
//!
//! Frames go in as BGRA pixel buffers from the session's own IOSurface pool
//! (the GPU converts to YUV); every frame is completed before `encode`
//! returns, so there is one frame in, one frame out, as with OpenH264.

use super::{Image, VideoEncoder};
use core_foundation::{
    array::CFArray,
    base::{CFType, TCFType},
    boolean::CFBoolean,
    dictionary::CFDictionary,
    number::CFNumber,
    string::{CFString, CFStringRef},
};
use core_foundation_sys::{
    array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef},
    base::{CFRelease, CFTypeRef, OSStatus},
    dictionary::{CFDictionaryGetValue, CFDictionaryRef},
    number::{CFBooleanGetValue, CFBooleanRef},
};
use std::{
    ffi::c_void,
    ptr,
    sync::Mutex,
    time::Instant,
};

type VTCompressionSessionRef = *mut c_void;
type CMSampleBufferRef = *mut c_void;
type CMBlockBufferRef = *mut c_void;
type CMFormatDescriptionRef = *mut c_void;
type CVPixelBufferRef = *mut c_void;
type CVPixelBufferPoolRef = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

const CM_TIME_INVALID: CMTime = CMTime { value: 0, timescale: 0, flags: 0, epoch: 0 };
const CM_TIME_VALID: u32 = 1;
const CODEC_H264: u32 = u32::from_be_bytes(*b"avc1");
const PIXEL_BGRA: u32 = u32::from_be_bytes(*b"BGRA");

type OutputCallback = extern "C" fn(*mut c_void, *mut c_void, OSStatus, u32, CMSampleBufferRef);

#[link(name = "VideoToolbox", kind = "framework")]
extern "C" {
    static kVTCompressionPropertyKey_RealTime: CFStringRef;
    static kVTCompressionPropertyKey_ProfileLevel: CFStringRef;
    static kVTCompressionPropertyKey_AllowFrameReordering: CFStringRef;
    static kVTCompressionPropertyKey_AverageBitRate: CFStringRef;
    static kVTCompressionPropertyKey_DataRateLimits: CFStringRef;
    static kVTCompressionPropertyKey_ExpectedFrameRate: CFStringRef;
    static kVTCompressionPropertyKey_MaxKeyFrameInterval: CFStringRef;
    static kVTCompressionPropertyKey_ColorPrimaries: CFStringRef;
    static kVTCompressionPropertyKey_TransferFunction: CFStringRef;
    static kVTCompressionPropertyKey_YCbCrMatrix: CFStringRef;
    static kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder: CFStringRef;
    static kVTProfileLevel_H264_ConstrainedBaseline_AutoLevel: CFStringRef;
    static kVTEncodeFrameOptionKey_ForceKeyFrame: CFStringRef;
    static kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: CFStringRef;
    static kVTVideoEncoderSpecification_EnableLowLatencyRateControl: CFStringRef;

    fn VTCompressionSessionCreate(
        allocator: *const c_void,
        width: i32,
        height: i32,
        codec: u32,
        encoder_spec: CFDictionaryRef,
        source_attrs: CFDictionaryRef,
        compressed_allocator: *const c_void,
        callback: OutputCallback,
        refcon: *mut c_void,
        out: *mut VTCompressionSessionRef,
    ) -> OSStatus;
    fn VTSessionSetProperty(session: VTCompressionSessionRef, key: CFStringRef, value: CFTypeRef) -> OSStatus;
    fn VTSessionCopyProperty(session: VTCompressionSessionRef, key: CFStringRef, allocator: *const c_void, out: *mut CFTypeRef) -> OSStatus;
    fn VTCompressionSessionPrepareToEncodeFrames(session: VTCompressionSessionRef) -> OSStatus;
    fn VTCompressionSessionGetPixelBufferPool(session: VTCompressionSessionRef) -> CVPixelBufferPoolRef;
    fn VTCompressionSessionEncodeFrame(
        session: VTCompressionSessionRef,
        image: CVPixelBufferRef,
        pts: CMTime,
        duration: CMTime,
        frame_props: CFDictionaryRef,
        frame_refcon: *mut c_void,
        info_out: *mut u32,
    ) -> OSStatus;
    fn VTCompressionSessionCompleteFrames(session: VTCompressionSessionRef, until: CMTime) -> OSStatus;
    fn VTCompressionSessionInvalidate(session: VTCompressionSessionRef);
}

#[link(name = "CoreMedia", kind = "framework")]
extern "C" {
    static kCMSampleAttachmentKey_NotSync: CFStringRef;
    static kCMFormatDescriptionColorPrimaries_ITU_R_709_2: CFStringRef;
    static kCMFormatDescriptionTransferFunction_ITU_R_709_2: CFStringRef;
    static kCMFormatDescriptionYCbCrMatrix_ITU_R_709_2: CFStringRef;

    fn CMSampleBufferGetDataBuffer(sbuf: CMSampleBufferRef) -> CMBlockBufferRef;
    fn CMSampleBufferGetFormatDescription(sbuf: CMSampleBufferRef) -> CMFormatDescriptionRef;
    fn CMSampleBufferGetSampleAttachmentsArray(sbuf: CMSampleBufferRef, create: u8) -> CFArrayRef;
    fn CMBlockBufferGetDataLength(bb: CMBlockBufferRef) -> usize;
    fn CMBlockBufferCopyDataBytes(bb: CMBlockBufferRef, offset: usize, len: usize, dest: *mut c_void) -> OSStatus;
    fn CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
        desc: CMFormatDescriptionRef,
        index: usize,
        ptr: *mut *const u8,
        size: *mut usize,
        count: *mut usize,
        nal_header_len: *mut i32,
    ) -> OSStatus;
}

#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: CFStringRef;
    static kCVPixelBufferWidthKey: CFStringRef;
    static kCVPixelBufferHeightKey: CFStringRef;
    static kCVPixelBufferIOSurfacePropertiesKey: CFStringRef;

    fn CVPixelBufferPoolCreatePixelBuffer(allocator: *const c_void, pool: CVPixelBufferPoolRef, out: *mut CVPixelBufferRef) -> i32;
    fn CVPixelBufferLockBaseAddress(pb: CVPixelBufferRef, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(pb: CVPixelBufferRef, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(pb: CVPixelBufferRef) -> *mut u8;
    fn CVPixelBufferGetBytesPerRow(pb: CVPixelBufferRef) -> usize;
}

fn key(k: CFStringRef) -> CFString {
    // SAFETY: framework constants are valid, immortal CFStrings.
    unsafe { CFString::wrap_under_get_rule(k) }
}

/// What the output callback collected for the frame being encoded.
#[derive(Default)]
struct Output {
    data: Vec<u8>,
    error: Option<OSStatus>,
}

pub struct VideoToolbox {
    session: VTCompressionSessionRef,
    /// Boxed so its address, given to VideoToolbox as the callback's refcon,
    /// stays put.
    out: Box<Mutex<Output>>,
    width: u32,
    height: u32,
    start: Instant,
    keyframe_props: CFDictionary<CFString, CFType>,
}

impl VideoToolbox {
    pub fn new(width: u32, height: u32, bps: u32, fps: u32) -> Result<Self, String> {
        // Low-latency rate control (macOS 11.3+) is the mode Apple made for
        // video calls; when it does not open, a plain real-time hardware
        // session does.
        match Self::create(width, height, bps, fps, true) {
            Ok(s) => Ok(s),
            Err(e) => {
                tracing::debug!("VideoToolbox low-latency mode: {e}");
                Self::create(width, height, bps, fps, false)
            }
        }
    }

    fn create(width: u32, height: u32, bps: u32, fps: u32, low_latency: bool) -> Result<Self, String> {
        let mut spec = vec![(
            key(unsafe { kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder }),
            CFBoolean::true_value().as_CFType(),
        )];
        if low_latency {
            spec.push((key(unsafe { kVTVideoEncoderSpecification_EnableLowLatencyRateControl }), CFBoolean::true_value().as_CFType()));
        }
        let spec = CFDictionary::from_CFType_pairs(&spec);
        let empty: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[]);
        let attrs = CFDictionary::from_CFType_pairs(&[
            (key(unsafe { kCVPixelBufferPixelFormatTypeKey }), CFNumber::from(PIXEL_BGRA as i32).as_CFType()),
            (key(unsafe { kCVPixelBufferWidthKey }), CFNumber::from(width as i32).as_CFType()),
            (key(unsafe { kCVPixelBufferHeightKey }), CFNumber::from(height as i32).as_CFType()),
            (key(unsafe { kCVPixelBufferIOSurfacePropertiesKey }), empty.as_CFType()),
        ]);
        let out = Box::new(Mutex::new(Output::default()));
        let mut session: VTCompressionSessionRef = ptr::null_mut();
        // SAFETY: valid dictionaries; the refcon outlives the session (the
        // session is invalidated in Drop before `out` is freed).
        let status = unsafe {
            VTCompressionSessionCreate(
                ptr::null(),
                width as i32,
                height as i32,
                CODEC_H264,
                spec.as_concrete_TypeRef(),
                attrs.as_concrete_TypeRef(),
                ptr::null(),
                on_output,
                &*out as *const Mutex<Output> as *mut c_void,
                &mut session,
            )
        };
        if status != 0 || session.is_null() {
            return Err(format!("VTCompressionSessionCreate: {status}"));
        }
        let keyframe_props =
            CFDictionary::from_CFType_pairs(&[(key(unsafe { kVTEncodeFrameOptionKey_ForceKeyFrame }), CFBoolean::true_value().as_CFType())]);
        let mut enc = Self { session, out, width, height, start: Instant::now(), keyframe_props };

        unsafe {
            enc.set(kVTCompressionPropertyKey_RealTime, CFBoolean::true_value().as_CFType())?;
            enc.set(kVTCompressionPropertyKey_ProfileLevel, key(kVTProfileLevel_H264_ConstrainedBaseline_AutoLevel).as_CFType())?;
            enc.set(kVTCompressionPropertyKey_AllowFrameReordering, CFBoolean::false_value().as_CFType())?;
            // Keyframes only on request (the viewer asks after a loss), as
            // with OpenH264.
            let _ = enc.set(kVTCompressionPropertyKey_MaxKeyFrameInterval, CFNumber::from(i32::MAX).as_CFType());
            // Tag the colours so every decoder converts back the way the GPU
            // converted the BGRA input.
            let _ = enc.set(kVTCompressionPropertyKey_ColorPrimaries, key(kCMFormatDescriptionColorPrimaries_ITU_R_709_2).as_CFType());
            let _ = enc.set(kVTCompressionPropertyKey_TransferFunction, key(kCMFormatDescriptionTransferFunction_ITU_R_709_2).as_CFType());
            let _ = enc.set(kVTCompressionPropertyKey_YCbCrMatrix, key(kCMFormatDescriptionYCbCrMatrix_ITU_R_709_2).as_CFType());
        }
        enc.set_rate(bps, fps);
        // SAFETY: valid session.
        let status = unsafe { VTCompressionSessionPrepareToEncodeFrames(enc.session) };
        if status != 0 {
            return Err(format!("VTCompressionSessionPrepareToEncodeFrames: {status}"));
        }
        if !enc.using_hardware() {
            return Err("VideoToolbox opened a software encoder".into());
        }
        Ok(enc)
    }

    /// # Safety
    /// `k` must be a VideoToolbox property key.
    unsafe fn set(&self, k: CFStringRef, value: CFType) -> Result<(), String> {
        let status = VTSessionSetProperty(self.session, k, value.as_CFTypeRef());
        if status == 0 {
            Ok(())
        } else {
            Err(format!("VTSessionSetProperty {}: {status}", key(k)))
        }
    }

    fn using_hardware(&self) -> bool {
        let mut v: CFTypeRef = ptr::null();
        // SAFETY: valid session and key; the copied value is released.
        unsafe {
            let status = VTSessionCopyProperty(self.session, kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder, ptr::null(), &mut v);
            if status != 0 || v.is_null() {
                // Older systems do not report it; RequireHardware... already
                // made session creation fail without a hardware encoder.
                return true;
            }
            let hw = CFBooleanGetValue(v as CFBooleanRef);
            CFRelease(v);
            hw
        }
    }

    /// Copy `img` into a pixel buffer from the session's pool, RGBA -> BGRA.
    fn pixel_buffer(&self, img: &Image) -> Result<CVPixelBufferRef, String> {
        // SAFETY: the pool belongs to the live session; the buffer is locked
        // while written and has at least height rows of bytes_per_row bytes.
        unsafe {
            let pool = VTCompressionSessionGetPixelBufferPool(self.session);
            if pool.is_null() {
                return Err("VideoToolbox session has no pixel buffer pool (invalidated?)".into());
            }
            let mut pb: CVPixelBufferRef = ptr::null_mut();
            let status = CVPixelBufferPoolCreatePixelBuffer(ptr::null(), pool, &mut pb);
            if status != 0 || pb.is_null() {
                return Err(format!("CVPixelBufferPoolCreatePixelBuffer: {status}"));
            }
            CVPixelBufferLockBaseAddress(pb, 0);
            let base = CVPixelBufferGetBaseAddress(pb);
            let stride = CVPixelBufferGetBytesPerRow(pb);
            let row_bytes = img.width as usize * 4;
            for y in 0..img.height as usize {
                let src = &img.rgba[y * row_bytes..(y + 1) * row_bytes];
                let dst = std::slice::from_raw_parts_mut(base.add(y * stride), row_bytes);
                swap_red_blue(src, dst);
            }
            CVPixelBufferUnlockBaseAddress(pb, 0);
            Ok(pb)
        }
    }
}

fn swap_red_blue(src: &[u8], dst: &mut [u8]) {
    for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
}

impl VideoEncoder for VideoToolbox {
    fn name(&self) -> &str {
        "VideoToolbox"
    }

    fn hardware(&self) -> bool {
        true
    }

    fn encode(&mut self, img: &Image, keyframe: bool) -> Result<Vec<u8>, String> {
        if (img.width, img.height) != (self.width, self.height) {
            return Err("frame size changed".into());
        }
        let pb = self.pixel_buffer(img)?;
        let pts = CMTime { value: self.start.elapsed().as_micros() as i64, timescale: 1_000_000, flags: CM_TIME_VALID, epoch: 0 };
        let props = if keyframe { self.keyframe_props.as_concrete_TypeRef() } else { ptr::null() };
        // SAFETY: live session and pixel buffer; the buffer is retained by
        // VideoToolbox as needed and released here.
        let status = unsafe {
            let s = VTCompressionSessionEncodeFrame(self.session, pb, pts, CM_TIME_INVALID, props, ptr::null_mut(), ptr::null_mut());
            CFRelease(pb as CFTypeRef);
            if s == 0 {
                VTCompressionSessionCompleteFrames(self.session, CM_TIME_INVALID)
            } else {
                s
            }
        };
        let out = std::mem::take(&mut *self.out.lock().unwrap());
        if status != 0 {
            return Err(format!("VTCompressionSessionEncodeFrame: {status}"));
        }
        if let Some(e) = out.error {
            return Err(format!("VideoToolbox output: {e}"));
        }
        Ok(out.data)
    }

    fn set_rate(&mut self, bps: u32, fps: u32) {
        let bps = bps.min(i32::MAX as u32 / 2) as i64;
        // SAFETY: valid session and keys.
        unsafe {
            let _ = self.set(kVTCompressionPropertyKey_AverageBitRate, CFNumber::from(bps).as_CFType());
            let _ = self.set(kVTCompressionPropertyKey_ExpectedFrameRate, CFNumber::from(fps as i32).as_CFType());
            // Hard cap: 1.5x the target over any second, so one big frame
            // cannot flood the link the rate controller is measuring.
            let limits = CFArray::from_CFTypes(&[CFNumber::from(bps * 3 / 16).as_CFType(), CFNumber::from(1.0f64).as_CFType()]);
            let _ = self.set(kVTCompressionPropertyKey_DataRateLimits, limits.as_CFType());
        }
    }
}

impl Drop for VideoToolbox {
    fn drop(&mut self) {
        // SAFETY: the session is ours; after Invalidate no callback runs, so
        // `out` can be freed.
        unsafe {
            VTCompressionSessionInvalidate(self.session);
            CFRelease(self.session as CFTypeRef);
        }
    }
}

extern "C" fn on_output(refcon: *mut c_void, _frame: *mut c_void, status: OSStatus, _flags: u32, sbuf: CMSampleBufferRef) {
    // SAFETY: refcon is the session's `Mutex<Output>` (see `create`).
    let out = unsafe { &*(refcon as *const Mutex<Output>) };
    let Ok(mut out) = out.lock() else { return };
    if status != 0 {
        out.error = Some(status);
        return;
    }
    if sbuf.is_null() {
        // The encoder dropped the frame.
        return;
    }
    // SAFETY: a valid sample buffer for the duration of the callback.
    if let Err(e) = unsafe { annex_b(sbuf, &mut out.data) } {
        out.error = Some(e);
    }
}

/// Append the sample's NAL units as Annex-B, with SPS and PPS before a
/// keyframe.
unsafe fn annex_b(sbuf: CMSampleBufferRef, dst: &mut Vec<u8>) -> Result<(), OSStatus> {
    const START: [u8; 4] = [0, 0, 0, 1];
    let desc = CMSampleBufferGetFormatDescription(sbuf);
    let mut count = 0usize;
    let mut nal_len = 4i32;
    let status = CMVideoFormatDescriptionGetH264ParameterSetAtIndex(desc, 0, ptr::null_mut(), ptr::null_mut(), &mut count, &mut nal_len);
    if status != 0 {
        return Err(status);
    }
    if is_keyframe(sbuf) {
        for i in 0..count {
            let (mut p, mut size) = (ptr::null(), 0usize);
            let status = CMVideoFormatDescriptionGetH264ParameterSetAtIndex(desc, i, &mut p, &mut size, ptr::null_mut(), ptr::null_mut());
            if status != 0 {
                return Err(status);
            }
            dst.extend_from_slice(&START);
            dst.extend_from_slice(std::slice::from_raw_parts(p, size));
        }
    }
    let bb = CMSampleBufferGetDataBuffer(sbuf);
    if bb.is_null() {
        return Ok(());
    }
    let len = CMBlockBufferGetDataLength(bb);
    let mut avcc = vec![0u8; len];
    let status = CMBlockBufferCopyDataBytes(bb, 0, len, avcc.as_mut_ptr().cast());
    if status != 0 {
        return Err(status);
    }
    // Length-prefixed NAL units -> start codes.
    let n = nal_len.clamp(1, 4) as usize;
    let mut i = 0;
    while i + n <= avcc.len() {
        let size = avcc[i..i + n].iter().fold(0usize, |acc, &b| (acc << 8) | b as usize);
        i += n;
        let end = (i + size).min(avcc.len());
        dst.extend_from_slice(&START);
        dst.extend_from_slice(&avcc[i..end]);
        i = end;
    }
    Ok(())
}

/// A sample is a keyframe unless its attachments say NotSync.
unsafe fn is_keyframe(sbuf: CMSampleBufferRef) -> bool {
    let attachments = CMSampleBufferGetSampleAttachmentsArray(sbuf, 0);
    if attachments.is_null() || CFArrayGetCount(attachments) == 0 {
        return true;
    }
    let dict = CFArrayGetValueAtIndex(attachments, 0) as CFDictionaryRef;
    let v = CFDictionaryGetValue(dict, kCMSampleAttachmentKey_NotSync as *const c_void);
    v.is_null() || !CFBooleanGetValue(v as CFBooleanRef)
}
