//! Windows hardware encoder: the GPU vendor's H.264 encoder MFT (NVENC,
//! Quick Sync, AMF), found with `MFTEnumEx`, low-latency mode, CBR.
//!
//! Hardware MFTs are asynchronous: they ask for input and announce output
//! with events. `encode` turns that into one call per frame: wait until the
//! MFT wants input, feed the frame, wait (a bounded time) for its output.
//! Frames go in as NV12 in system memory.

use super::{rgba_to_nv12, Image, VideoEncoder};
use std::{
    mem::ManuallyDrop,
    time::{Duration, Instant},
};
use tracing::{debug, warn};
use windows::{
    core::{Interface, PWSTR},
    Win32::{
        Foundation::{E_NOTIMPL, VARIANT_TRUE},
        Media::MediaFoundation::*,
        System::{
            Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED},
            Variant::{VARIANT, VT_BOOL, VT_UI4},
        },
    },
};

/// How long to wait for the MFT to take a frame or to return one.
const STEP_TIMEOUT: Duration = Duration::from_millis(250);
/// Give up on the MFT after this many frames in a row without output.
const MAX_SILENT_FRAMES: u32 = 30;

pub struct MediaFoundation {
    activate: IMFActivate,
    mft: IMFTransform,
    /// Some for an asynchronous MFT (every hardware one).
    events: Option<IMFMediaEventGenerator>,
    codec: Option<ICodecAPI>,
    name: String,
    width: u32,
    height: u32,
    in_id: u32,
    out_id: u32,
    /// The MFT allocates output samples itself; otherwise their size.
    provides_samples: bool,
    out_size: u32,
    /// METransformNeedInput events not yet answered.
    need_input: u32,
    silent: u32,
    fps: u32,
    start: Instant,
    /// Last: Media Foundation and COM shut down after every object above
    /// has been released.
    _mf: Option<MfGuard>,
}

/// Media Foundation (and COM, if this call started it) for this thread.
struct MfGuard {
    com: bool,
}

impl MfGuard {
    fn start() -> Result<Self, String> {
        // SAFETY: COM and Media Foundation start-up on this (capture)
        // thread, balanced in Drop.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_LITE) {
                if com {
                    CoUninitialize();
                }
                return Err(format!("MFStartup: {e}"));
            }
            Ok(Self { com })
        }
    }
}

impl Drop for MfGuard {
    fn drop(&mut self) {
        // SAFETY: balances `start`.
        unsafe {
            let _ = MFShutdown();
            if self.com {
                CoUninitialize();
            }
        }
    }
}

fn variant_u32(v: u32) -> VARIANT {
    let mut var = VARIANT::default();
    // SAFETY: writing the active union members of a zeroed VARIANT.
    unsafe {
        (*var.Anonymous.Anonymous).vt = VT_UI4;
        (*var.Anonymous.Anonymous).Anonymous.ulVal = v;
    }
    var
}

fn variant_true() -> VARIANT {
    let mut var = VARIANT::default();
    // SAFETY: as above.
    unsafe {
        (*var.Anonymous.Anonymous).vt = VT_BOOL;
        (*var.Anonymous.Anonymous).Anonymous.boolVal = VARIANT_TRUE;
    }
    var
}

impl MediaFoundation {
    pub fn new(width: u32, height: u32, bps: u32, fps: u32) -> Result<Self, String> {
        let mf = MfGuard::start()?;
        // Every COM object `find` touches is released before `mf` drops.
        let mut enc = Self::find(width, height, bps, fps)?;
        enc._mf = Some(mf);
        Ok(enc)
    }

    fn find(width: u32, height: u32, bps: u32, fps: u32) -> Result<Self, String> {
        let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
        let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        // SAFETY: out-pointers valid; the array is freed below.
        unsafe {
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                None,
                Some(&output),
                &mut list,
                &mut count,
            )
            .map_err(|e| format!("MFTEnumEx: {e}"))?;
        }
        let activates: Vec<IMFActivate> = if list.is_null() {
            Vec::new()
        } else {
            // SAFETY: MFTEnumEx returned `count` entries; each is moved out
            // once, then the array itself is freed.
            unsafe {
                let v = (0..count as usize).filter_map(|i| std::ptr::read(list.add(i))).collect();
                CoTaskMemFree(Some(list as *const _));
                v
            }
        };
        if activates.is_empty() {
            return Err("no hardware H.264 encoder MFT".into());
        }
        let mut errors = Vec::new();
        for activate in &activates {
            let name = friendly_name(activate);
            match Self::open(activate.clone(), name.clone(), width, height, bps, fps) {
                Ok(enc) => return Ok(enc),
                Err(e) => {
                    debug!("MFT {name}: {e}");
                    errors.push(format!("{name}: {e}"));
                    unsafe {
                        let _ = activate.ShutdownObject();
                    }
                }
            }
        }
        Err(errors.join("; "))
    }

    fn open(activate: IMFActivate, name: String, width: u32, height: u32, bps: u32, fps: u32) -> Result<Self, String> {
        let e = |what: &str| {
            let what = what.to_owned();
            move |err: windows::core::Error| format!("{what}: {err}")
        };
        let fps = fps.max(1);
        // SAFETY: plain COM calls on objects we own; out-parameters valid.
        unsafe {
            let mft: IMFTransform = activate.ActivateObject().map_err(e("ActivateObject"))?;
            let attrs = mft.GetAttributes().map_err(e("GetAttributes"))?;
            let is_async = attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0;
            if is_async {
                attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1).map_err(e("MF_TRANSFORM_ASYNC_UNLOCK"))?;
            }
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);

            let (mut in_ids, mut out_ids) = ([0u32], [0u32]);
            match mft.GetStreamIDs(&mut in_ids, &mut out_ids) {
                Ok(()) => {}
                Err(err) if err.code() == E_NOTIMPL => (in_ids, out_ids) = ([0], [0]),
                Err(err) => return Err(format!("GetStreamIDs: {err}")),
            }
            let (in_id, out_id) = (in_ids[0], out_ids[0]);

            // Rate control and latency before the media types: some MFTs
            // read them when the output type is set.
            let codec: Option<ICodecAPI> = mft.cast().ok();
            if let Some(c) = &codec {
                let _ = c.SetValue(&CODECAPI_AVLowLatencyMode, &variant_true());
                let _ = c.SetValue(&CODECAPI_AVEncCommonRateControlMode, &variant_u32(eAVEncCommonRateControlMode_CBR.0 as u32));
                let _ = c.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &variant_u32(bps));
                let _ = c.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &variant_u32(0));
                // 0: no periodic keyframes; they come on request.
                let _ = c.SetValue(&CODECAPI_AVEncMPVGOPSize, &variant_u32(0));
            }

            let size = ((width as u64) << 32) | height as u64;
            let rate = ((fps as u64) << 32) | 1;
            let set_output = |profile: eAVEncH264VProfile| -> windows::core::Result<()> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
                t.SetUINT32(&MF_MT_AVG_BITRATE, bps)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
                t.SetUINT64(&MF_MT_FRAME_RATE, rate)?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                t.SetUINT32(&MF_MT_MPEG2_PROFILE, profile.0 as u32)?;
                mft.SetOutputType(out_id, &t, 0)
            };
            // Constrained Baseline is what the viewer negotiated; an MFT
            // that does not list it still encodes Baseline without B-frames,
            // which every WebRTC decoder takes.
            if let Err(err) = set_output(eAVEncH264VProfile_ConstrainedBase) {
                debug!("MFT {name}: Constrained Baseline refused ({err}), trying Baseline");
                set_output(eAVEncH264VProfile_Base).map_err(e("SetOutputType"))?;
            }

            let t = MFCreateMediaType().map_err(e("MFCreateMediaType"))?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(e("input type"))?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).map_err(e("input type"))?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, size).map_err(e("input type"))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, rate).map_err(e("input type"))?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(e("input type"))?;
            mft.SetInputType(in_id, &t, 0).map_err(e("SetInputType"))?;

            let info = mft.GetOutputStreamInfo(out_id).map_err(e("GetOutputStreamInfo"))?;
            let provides_samples = info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32
                != 0;
            let out_size = info.cbSize.max(width * height * 2);

            let events = if is_async { Some(mft.cast::<IMFMediaEventGenerator>().map_err(e("IMFMediaEventGenerator"))?) } else { None };
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0).map_err(e("BEGIN_STREAMING"))?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0).map_err(e("START_OF_STREAM"))?;

            Ok(Self {
                activate,
                mft,
                events,
                codec,
                name,
                width,
                height,
                in_id,
                out_id,
                provides_samples,
                out_size,
                need_input: 0,
                silent: 0,
                fps,
                start: Instant::now(),
                _mf: None,
            })
        }
    }

    fn input_sample(&self, img: &Image) -> windows::core::Result<IMFSample> {
        let (w, h) = (img.width as usize, img.height as usize);
        let len = w * h * 3 / 2;
        // SAFETY: the buffer is locked while written and holds `len` bytes.
        unsafe {
            let buffer = MFCreateMemoryBuffer(len as u32)?;
            let mut p = std::ptr::null_mut();
            buffer.Lock(&mut p, None, None)?;
            let data = std::slice::from_raw_parts_mut(p, len);
            let (y, uv) = data.split_at_mut(w * h);
            rgba_to_nv12(img, y, w, uv, w);
            buffer.Unlock()?;
            buffer.SetCurrentLength(len as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            // 100 ns units.
            sample.SetSampleTime(self.start.elapsed().as_nanos() as i64 / 100)?;
            sample.SetSampleDuration(10_000_000 / self.fps as i64)?;
            Ok(sample)
        }
    }

    /// Take one output sample. Ok(false) when the MFT had none.
    fn process_output(&mut self, dst: &mut Vec<u8>) -> Result<bool, String> {
        // SAFETY: the output buffer struct follows the ProcessOutput
        // contract; the sample and event collection it returns are taken
        // back out of the ManuallyDrop fields and released.
        unsafe {
            let own = if self.provides_samples {
                None
            } else {
                let s = MFCreateSample().map_err(|e| e.to_string())?;
                let b = MFCreateMemoryBuffer(self.out_size).map_err(|e| e.to_string())?;
                s.AddBuffer(&b).map_err(|e| e.to_string())?;
                Some(s)
            };
            let mut buf = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: self.out_id,
                pSample: ManuallyDrop::new(own),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0u32;
            let result = self.mft.ProcessOutput(0, &mut buf, &mut status);
            let sample = ManuallyDrop::take(&mut buf[0].pSample);
            drop(ManuallyDrop::take(&mut buf[0].pEvents));
            match result {
                Ok(()) => {}
                Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(false),
                Err(err) if err.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    // The MFT changed its output format: accept the new one.
                    let t = self.mft.GetOutputAvailableType(self.out_id, 0).map_err(|e| format!("GetOutputAvailableType: {e}"))?;
                    self.mft.SetOutputType(self.out_id, &t, 0).map_err(|e| format!("SetOutputType: {e}"))?;
                    let info = self.mft.GetOutputStreamInfo(self.out_id).map_err(|e| e.to_string())?;
                    self.provides_samples = info.dwFlags
                        & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32
                        != 0;
                    return Ok(false);
                }
                Err(err) => return Err(format!("ProcessOutput: {err}")),
            }
            let Some(sample) = sample else { return Ok(false) };
            let buffer = sample.ConvertToContiguousBuffer().map_err(|e| e.to_string())?;
            let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
            buffer.Lock(&mut p, None, Some(&mut len)).map_err(|e| e.to_string())?;
            dst.extend_from_slice(std::slice::from_raw_parts(p, len as usize));
            let _ = buffer.Unlock();
            Ok(true)
        }
    }

    /// Handle the queued events of an async MFT, waiting up to `deadline`
    /// until `done` holds. Returns whether it did.
    fn pump(&mut self, dst: &mut Vec<u8>, deadline: Instant, done: impl Fn(&Self, &[u8]) -> bool) -> Result<bool, String> {
        let events = self.events.clone().expect("async MFT");
        loop {
            if done(self, dst) {
                return Ok(true);
            }
            // SAFETY: plain COM call.
            match unsafe { events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
                Ok(ev) => {
                    let kind = unsafe { ev.GetType() }.map_err(|e| e.to_string())?;
                    let status = unsafe { ev.GetStatus() }.map_err(|e| e.to_string())?;
                    if status.is_err() {
                        return Err(format!("MFT event {kind}: {status}"));
                    }
                    if kind == METransformNeedInput.0 as u32 {
                        self.need_input += 1;
                    } else if kind == METransformHaveOutput.0 as u32 {
                        self.process_output(dst)?;
                    }
                }
                Err(err) if err.code() == MF_E_NO_EVENTS_AVAILABLE => {
                    if Instant::now() >= deadline {
                        return Ok(false);
                    }
                    std::thread::sleep(Duration::from_micros(500));
                }
                Err(err) => return Err(format!("GetEvent: {err}")),
            }
        }
    }
}

fn friendly_name(activate: &IMFActivate) -> String {
    let mut p = PWSTR::null();
    let mut len = 0u32;
    // SAFETY: the returned string is copied, then freed.
    unsafe {
        if activate.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut p, &mut len).is_ok() && !p.is_null() {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            return s;
        }
    }
    "hardware MFT".into()
}

impl VideoEncoder for MediaFoundation {
    fn name(&self) -> &str {
        &self.name
    }

    fn hardware(&self) -> bool {
        true
    }

    fn encode(&mut self, img: &Image, keyframe: bool) -> Result<Vec<u8>, String> {
        if (img.width, img.height) != (self.width, self.height) {
            return Err("frame size changed".into());
        }
        let sample = self.input_sample(img).map_err(|e| format!("input sample: {e}"))?;
        if keyframe {
            if let Some(c) = &self.codec {
                // SAFETY: plain COM call with a valid VARIANT.
                if let Err(e) = unsafe { c.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &variant_u32(1)) } {
                    warn!("MFT {}: force keyframe: {e}", self.name);
                }
            }
        }
        let mut out = Vec::new();
        if self.events.is_none() {
            // Synchronous MFT: feed, then drain.
            // SAFETY: plain COM call.
            unsafe { self.mft.ProcessInput(self.in_id, &sample, 0) }.map_err(|e| format!("ProcessInput: {e}"))?;
            while self.process_output(&mut out)? {}
        } else {
            let deadline = Instant::now() + STEP_TIMEOUT;
            if !self.pump(&mut out, deadline, |s, _| s.need_input > 0)? {
                return Err(format!("MFT {} asked for no input in {STEP_TIMEOUT:?}", self.name));
            }
            // SAFETY: plain COM call.
            unsafe { self.mft.ProcessInput(self.in_id, &sample, 0) }.map_err(|e| format!("ProcessInput: {e}"))?;
            self.need_input -= 1;
            let before = out.len();
            // Low-latency mode gives the frame back right away; if it is
            // late it goes out with the next one.
            self.pump(&mut out, Instant::now() + STEP_TIMEOUT, move |_, d| d.len() > before)?;
        }
        if out.is_empty() {
            self.silent += 1;
            if self.silent >= MAX_SILENT_FRAMES {
                return Err(format!("MFT {} returned nothing for {MAX_SILENT_FRAMES} frames", self.name));
            }
        } else {
            self.silent = 0;
        }
        Ok(out)
    }

    /// The bitrate changes live. The frame rate the MFT budgets with stays
    /// the one it was opened with; the rate controller corrects the
    /// difference through the bitrate it measures.
    fn set_rate(&mut self, bps: u32, _fps: u32) {
        if let Some(c) = &self.codec {
            // SAFETY: plain COM call with a valid VARIANT.
            if let Err(e) = unsafe { c.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &variant_u32(bps)) } {
                debug!("MFT {}: set bitrate: {e}", self.name);
            }
        }
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        // SAFETY: shutting down objects we own; MF and COM go after (the
        // `_mf` field drops last).
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.activate.ShutdownObject();
        }
    }
}

