//! WebRTC peer connection setup (host side; the viewer uses the browser engine).
#![cfg_attr(not(feature = "host"), allow(unused_imports))]

use rf_proto::signal::IceConfig;
use std::{sync::Arc, time::Duration};
use webrtc::{
    api::{interceptor_registry::register_default_interceptors, media_engine::{MediaEngine, MIME_TYPE_H264, MIME_TYPE_OPUS}, APIBuilder},
    ice_transport::ice_server::RTCIceServer,
    interceptor::registry::Registry,
    peer_connection::{configuration::RTCConfiguration, RTCPeerConnection},
    rtp_transceiver::{rtp_codec::RTCRtpCodecCapability, rtp_sender::RTCRtpSender},
    track::track_local::{track_local_static_sample::TrackLocalStaticSample, TrackLocal},
};

pub fn ice_servers(ice: &IceConfig) -> Vec<RTCIceServer> {
    ice.servers
        .iter()
        .map(|s| RTCIceServer {
            urls: s.urls.clone(),
            username: s.username.clone().unwrap_or_default(),
            credential: s.credential.clone().unwrap_or_default(),
        })
        .collect()
}

/// The host's tracks: the screen (H.264) and its system audio (Opus).
#[cfg(feature = "host")]
pub struct HostPeer {
    pub pc: Arc<RTCPeerConnection>,
    pub video: Arc<TrackLocalStaticSample>,
    pub video_sender: Arc<RTCRtpSender>,
    pub audio: Arc<TrackLocalStaticSample>,
}

#[cfg(feature = "host")]
pub async fn host_peer(ice: &IceConfig) -> webrtc::error::Result<HostPeer> {
    let mut media = MediaEngine::default();
    media.register_default_codecs()?;
    let registry = register_default_interceptors(Registry::new(), &mut media)?;
    let api = APIBuilder::new().with_media_engine(media).with_interceptor_registry(registry).build();
    let pc = Arc::new(
        api.new_peer_connection(RTCConfiguration { ice_servers: ice_servers(ice), ..Default::default() })
            .await?,
    );
    let track = Arc::new(TrackLocalStaticSample::new(
        RTCRtpCodecCapability {
            mime_type: MIME_TYPE_H264.to_owned(),
            clock_rate: 90000,
            channels: 0,
            sdp_fmtp_line: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f".into(),
            rtcp_feedback: vec![],
        },
        "screen".into(),
        "remoteferry".into(),
    ));
    let sender = pc.add_track(track.clone() as Arc<dyn TrackLocal + Send + Sync>).await?;
    let audio = Arc::new(TrackLocalStaticSample::new(
        RTCRtpCodecCapability {
            mime_type: MIME_TYPE_OPUS.to_owned(),
            clock_rate: crate::audio::RATE,
            channels: crate::audio::CHANNELS as u16,
            sdp_fmtp_line: "minptime=10;useinbandfec=1;stereo=1;sprop-stereo=1".into(),
            rtcp_feedback: vec![],
        },
        "audio".into(),
        "remoteferry".into(),
    ));
    let audio_sender = pc.add_track(audio.clone() as Arc<dyn TrackLocal + Send + Sync>).await?;
    // RTCP must be read for the interceptors to work; nothing in it is needed.
    tokio::spawn(async move { while audio_sender.read_rtcp().await.is_ok() {} });
    Ok(HostPeer { pc, video: track, video_sender: sender, audio })
}

/// Create the offer and wait for ICE gathering (non-trickle), so the SDP sent
/// to the viewer is complete.
pub async fn local_offer(pc: &RTCPeerConnection) -> webrtc::error::Result<String> {
    let offer = pc.create_offer(None).await?;
    let mut gathered = pc.gathering_complete_promise().await;
    pc.set_local_description(offer).await?;
    let _ = tokio::time::timeout(Duration::from_secs(5), gathered.recv()).await;
    Ok(pc.local_description().await.map(|d| d.sdp).unwrap_or_default())
}
