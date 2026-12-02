# Security policy

RemoteFerry gives full control of a computer, so security reports have top priority.

## Reporting a vulnerability

Please **do not open a public issue**. Use GitHub's private vulnerability reporting
("Security" tab → "Report a vulnerability") with:

- a description of the issue and its impact,
- steps to reproduce or a proof of concept,
- the affected version.

We aim to acknowledge reports within 72 hours and to ship a fix as soon as possible.

## Scope

- The protocol and cryptography (`crates/proto`)
- The rendezvous server (`crates/server`)
- The client engine and the desktop app (`crates/core`, `app/`)

## Supported versions

Only the latest release receives security fixes.
