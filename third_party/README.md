# Patched dependencies

- `nix-0.26.4`: webrtc-util 0.11 (used by webrtc 0.13) depends on nix 0.26,
  which refers to `libc::sockaddr_ctl` on iOS; libc 0.2.191 defines it for
  macOS only, so the iOS build failed. The only change: the macOS kernel
  control (`SysControlAddr`, `SYSPROTO_*`) items are compiled for macOS only.
  Drop this patch once webrtc-rs moves to a newer nix.
