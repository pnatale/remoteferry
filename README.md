<p align="center">
  <img src="assets/logo.svg" width="96" alt="RemoteFerry logo" />
</p>

<h1 align="center">RemoteFerry</h1>
<p align="center"><b>Free, open-source remote desktop for Windows and macOS.</b><br/>
No session limits, no time limits, no accounts. Run your own server in five minutes.</p>

---

## Features

- **ID + password**: every device gets a permanent 9-digit ID and a one-time password.
- **See and control** a remote computer: mouse, keyboard (any layout), scroll.
- **Adaptive quality**: bitrate and frame rate follow the connection, up to 60 fps, with an automatic, speed or smoothness setting and live statistics.
- **Unattended access**: a permanent password lets you connect when nobody is in front of the computer; the app starts automatically at login.
- **Reconnects by itself**: if the remote computer restarts or the link drops, the session window connects again when the computer is back.
- **Multiple monitors**: switch between the remote screens from the toolbar.
- **Shared clipboard**: copy on one computer, paste on the other, both ways.
- **File transfer**: drop files on the session window to send them, or browse the remote computer and download from it.
- **Sound** from the remote computer (Windows, and macOS 13 or later).
- **Chat** between the person controlling and the person in front of the computer.
- **Privacy mode**: black out the remote screens while you work.
- **Address book** with recent devices and their online status.
- **Tabs** on macOS: further sessions open as tabs of the session window.
- **English and Italian**, chosen on first start (more languages welcome).
- **Self-hosted**: one `docker compose up` gives you the rendezvous server, the TURN relay, TLS and an admin dashboard.

## Security

RemoteFerry is designed so that **the server cannot see or take over your sessions**.

| Layer | How |
|---|---|
| Device identity | Each install has an Ed25519 key; the server binds the ID to that key, so IDs cannot be hijacked. |
| Password check | Argon2id + SPAKE2 (a password-authenticated key exchange). The password never leaves the viewer, the host only stores an Argon2 verifier, and an eavesdropper (server included) cannot run an offline dictionary attack. |
| Session setup | After the key exchange, the WebRTC offer/answer travel in a ChaCha20-Poly1305 channel. This pins the DTLS fingerprints to the authenticated session: no man in the middle. |
| Media and input | WebRTC (DTLS-SRTP and SCTP over DTLS), end-to-end encrypted, peer-to-peer when possible, otherwise through your own TURN relay. |
| Brute force | Per-viewer exponential lockout after 3 wrong passwords, a global lockout after 20 failures in 10 minutes, plus server-side rate limits. |
| Visibility | When someone connects with the one-time password, the window comes to the front with a banner and a **Disconnect** button. |

Found a vulnerability? Please read [SECURITY.md](SECURITY.md).

## Download

Installers for Windows (`.msi` / `.exe`) and macOS (`.dmg`, Apple Silicon and Intel) are published on the [Releases](../../releases) page.

On macOS, grant **Screen Recording** and **Accessibility** to RemoteFerry (System Settings → Privacy & Security) so the Mac can be controlled.

## Run your own server

You need a Linux machine with a public IP, Docker, and a DNS name pointing to it.

```bash
git clone https://github.com/pnatale/remoteferry.git
cd remoteferry/deploy
cp .env.example .env        # set RF_DOMAIN and RF_TURN_SECRET (openssl rand -hex 32)
docker compose up -d
```

Open these ports: TCP 80, 443 (WebSocket over TLS), TCP+UDP 3478 (STUN/TURN) and UDP 49160-49200 (TURN relay).

Then in the app go to **Settings → Server** and enter `wss://your-domain/ws`, or build the app with your server baked in:

```bash
RF_DEFAULT_SERVER=wss://your-domain/ws npm run build --prefix app
```

### Admin dashboard

Set `RF_ADMIN_TOKEN` in `.env` (`openssl rand -hex 32`) and open `https://your-domain/admin`. It shows online devices, active sessions, the server load and bandwidth over the last 24 hours, and lets you close a session or disconnect and block a device. To also see the TURN relay, start coturn with `--prometheus --prometheus-address=<docker bridge IP>` and set `RF_TURN_METRICS_URL=http://<docker bridge IP>:9641/metrics` (keep port 9641 closed to the internet).

From the dashboard you can also publish notices (info, warning or critical, in Italian and optionally English): every app connected to the server shows them under its bell icon. They are served publicly at `/api/notices`.

## Build from source

Requirements: Rust (stable), Node.js 20+, and on Windows the MSVC build tools; on macOS Xcode command-line tools.

```bash
npm install --prefix app
npm run dev --prefix app            # run the app
cargo run -p rf-server              # run a local server on :21118
RF_SERVER=ws://127.0.0.1:21118/ws npm run dev --prefix app
cargo test                          # tests
```

## Architecture

```
crates/proto   Protocol messages and cryptography (shared)
crates/server  Rendezvous server: ID registry, relay of the encrypted handshake, TURN credentials
crates/core    Client engine: signaling, host sessions (capture, H.264, audio, WebRTC, input, clipboard, files), viewer handshake
app/           Desktop app (Tauri): UI, settings, viewer window (the browser engine decodes the video)
deploy/        Docker Compose for the server stack
website/       Landing page
```

The host captures the screen (ScreenCaptureKit on macOS, DXGI on Windows), encodes it with the hardware H.264 encoder (VideoToolbox on macOS, the GPU's Media Foundation encoder on Windows: NVENC, Quick Sync or AMF), or with OpenH264 where there is none (Linux, or `RF_ENCODER=software`), and sends it over WebRTC, together with the system sound (Opus). The viewer window plays the stream with the system web engine and sends input back over a WebRTC data channel.

## Known limitations

- No Linux client yet. An iOS viewer is in progress.
- Windows: the lock screen, the login screen and UAC prompts cannot be controlled yet (this needs a Windows service, planned).
- Windows: the installers are not code-signed yet, so SmartScreen asks for confirmation (choose **More info** → **Run anyway**). The macOS builds are signed and notarized.
- Privacy mode hides the screen but does not block the local mouse and keyboard.
- Session tabs are macOS only; on Windows each session has its own window.
- The security design has not had an external audit yet. Reviews are welcome, see [SECURITY.md](SECURITY.md).
- Elevated (administrator) windows on Windows only accept input if RemoteFerry also runs elevated.
- OpenH264 is compiled from source; see the [OpenH264 license notes](https://www.openh264.org/BINARY_LICENSE.txt) about H.264 patents. A hardware encoder that fails mid-session is replaced by OpenH264 without ending the session.

## Contributing

Pull requests are welcome. Please run `cargo test` and keep the UI strings in `app/ui/i18n.js` translated in every language.

## License

[Apache License 2.0](LICENSE).
