# Dependencies

Goal: as few as possible, and never for what is simple to write.

| Crate | Role | Own dependencies |
|---|---|---|
| `termira-layout` | split tree, tabs, layouts | `serde` |
| `termira-term` | PTY, emulation, search, hints, regex, keyboard/mouse | **`libc` only** |
| `termira-config` | configuration, themes, shortcuts, Terminator import | `serde`, `toml` |
| `termira-vte` | VT parser and ANSI handler (OSC/CSI/DCS/APC hooks), split out of `termira-term` | none |
| `termira-ipc` | control protocol (JSON per line) | `serde`, `serde_json` |
| `termira-cli` | command line, manual pages, completions | none (parsing, help, manual and completions: `termira-args`) |
| `termira-plugin` | in-process script plugins (sandbox, limits, host API) | **`rhai`** (see below) |
| `termira` | window and rendering | `winit`, `softbuffer`, `fontdue`, `skrifa` + `tiny-skia` (COLRv1 colour glyphs); GPU renderer (default feature `gpu`): `wgpu`, `naga` (shader validation); Wayland blur: `wayland-client`, `wayland-protocols` (already in the tree through winit); optional (`--features cosmic`): `cosmic-text` |

Deliberate choices:

* **Vendored and adapted** (no longer a dependency): `alacritty_terminal` (grid, terminal, selection, vi mode),
  `vte` (ANSI parser and dispatch), `portable-pty` (opening the PTY). Replaced by in-house code: `bitflags`, `log`,
  `base64`, `memchr`, `parking_lot`, `polling`, `regex-automata` (search), `unicode-width`, `cursor-icon`, `dirs`,
  `thiserror`, `regex`.
* **`cosmic-text` 0.19** (MIT OR Apache-2.0, pure Rust, no C code) behind the **`cosmic` feature** of `termira`, selected at run time by
  `appearance.text_engine = "cosmic"` (default `fontdue`). `default-features = false, features = ["std", "swash"]`: no `fontconfig` feature (we already
  resolve font files ourselves), no `vi`/`syntect`. It brings 26 crates (`harfrust`, `skrifa`/`read-fonts`, `swash`, `fontdb`, `unicode-*`, `self_cell`...):
  187 to 213 in `cargo tree`; release binary 13.3 MB to 15.5 MB (+2.2 MB). `cargo deny check` passes (`self_cell` is `Apache-2.0 OR GPL-2.0-only`: the
  Apache-2.0 side is used). Not vendored: it is large and moves often. `glyphon` (wgpu text renderer) is **not** used: it draws whole `cosmic-text` buffers with its own atlas,
  while `gpu.rs` draws a cell grid from `GlyphCache` (one atlas shared with the software renderer), which the new engine already feeds.
* **Kept**: `winit` + `softbuffer` (talking to Wayland/X11 without writing a full protocol client), `fontdue`
  (glyph rasterization), `serde`/`toml`
  (documented configuration format), and `arboard` (system clipboard and primary selection: Wayland data-control with an X11
  fallback). It was added on 2026-11-30 because a hand-written client was too large and the `wl-copy`/`xclip` tools are not installed
  everywhere: without them, pasting text copied in another program did nothing. It runs on its own worker thread with a timeout, so the
  UI never waits for the compositor; the tools and an in-process copy remain as fallbacks.

* **`rhai` 1.x** (MIT OR Apache-2.0, pure Rust, no C code, no `unsafe` needed by us) for the plugin runtime, added on 2026-11-30 as a **plain dependency**,
  not vendored: it is large (about 40k lines), moves often and a sandboxed interpreter is not worth maintaining twice; vendoring would also copy
  its macros and tests and split us from its security fixes. Features: `default-features = false` + `std`, `no_module` (no `import`), `no_optimize`;
  the `serde`, `metadata`, `decimal`, `debugging`, `internals` and file-loading code are not compiled. The subtree of `termira-plugin` is 28 crates
  (`cargo tree -p termira-plugin`), of which many are already in the tree (`libc`, `syn`, `proc-macro2`, `quote`, `cfg-if`, `bitflags`...); the new ones are
  `rhai`, `rhai_codegen`, `ahash` (+ `const-random`, `crunchy`, `tiny-keccak`), `smartstring`, `smallvec`, `thin-vec`, `num-traits`, `static_assertions`,
  `portable-atomic`. `cargo deny check` passes with the existing allow-list (all MIT/Apache-2.0). The cost: about 12 more crates and a few seconds of compile time;
  the terminal core (`termira-term`) is untouched. Kept off the hot path: no script runs unless a `.rhai` file exists.

* **`rustls` 0.23 + `rustls-rustcrypto` 0.1.0-pre.0 (pure-Rust provider)** (Apache-2.0 OR ISC OR MIT / MIT OR Apache-2.0) for the TLS transport of `termira-mux` (`docs/MUX.md`)
  and the HTTPS client of `termira-assistant`. `rustls` was added on 2026-11-30 by the user's decision (the most used permissively licensed TLS library); on 2026-12-01 its crypto
  provider moved from `ring` (C + assembly) to **`rustls-rustcrypto`** (RustCrypto: `aes-gcm`, `chacha20poly1305`,
  `p256`/`p384`/`ecdsa`, `ed25519-dalek` 3, `x25519-dalek` 3, `rsa` 0.10, `sha2` 0.11, `hmac`/`hkdf`, `getrandom` 0.4). `rustls` stays `default-features = false` + `std` (+ `tls12` for the assistant only;
  the mux is TLS 1.3 only). The provider version is pinned (`=0.1.0-pre.0`). Direct dependencies of `termira-mux`: `p256`, `sha2`, `getrandom` (SHA-256 fingerprints, ECDSA P-256 key of the generated certificates; still no `rcgen`:
  certificates are written by the ~60-line DER encoder in `tls.rs`). **The provider is a pre-release; its README says "do not use in production" and no independent audit exists** (see `docs/SECURITY.md`).
  **`ring` was removed from the product (user decision, 2026-12-01): there is no switch back.** The only remaining use is the test-only cargo feature `interop-ring` of `termira-mux` and `termira-assistant` (optional `ring` dependency + `rustls/ring`, off by default),
  used to check the pure-Rust provider against an independent implementation (rustls + `ring` as the peer). It is never enabled by a normal build, so `ring` is in no shipped binary and `cargo tree -i ring` prints nothing; it is still listed in `Cargo.lock`
  (optional dependency) and seen by `cargo deny` (`all-features = true`), which stays green.
  Evaluation (2026-12-01): see below. `cargo deny check` stays green with the existing `deny.toml` (all new crates are MIT / Apache-2.0 / BSD / ISC / Unicode; `deny.toml` unchanged).
  * *Coverage* (`provider_matrix_key_types_and_versions`, `tests/tls_interop.rs`): TLS 1.3 and TLS 1.2 handshakes of the assistant client against a `ring` server and a RustCrypto server with ECDSA P-256, ECDSA P-384, Ed25519 and RSA-2048
    leaf certificates and CAs (also mixed RSA/ECDSA chains): all pass. Cipher suites: TLS 1.3 AES-128/256-GCM and ChaCha20-Poly1305; TLS 1.2 ECDHE-ECDSA/RSA with the same AEADs. Key exchange: X25519 and secp256r1/secp384r1.
    Signature verification: ECDSA P-256/P-384, Ed25519, RSA PKCS#1 and PSS (SHA-256/384/512). ECDSA P-521 / SHA-512 verification is added by the assistant (`crates/termira-assistant/src/p521.rs`, RustCrypto `p521`, MIT or Apache-2.0): unit-tested with real P-521 signatures (valid, wrong message, wrong key, damaged), but no TLS handshake test (neither `ring` nor `rustls-rustcrypto` can present a P-521 certificate to test against); the mux uses P-256 only. **Gaps** versus `ring`: no post-quantum hybrid (neither has it in this configuration), no 0-RTT/QUIC use here.
    Not run against a public server (no internet in tests): real-world roots/chains are only exercised through the OS store loader, not handshaken.
  * *Interop*, both directions against rustls + `ring`: mux client (RustCrypto) to a `ring` server (pin accepted, wrong pin refused), `ring` client to the real daemon (certificate and CertificateVerify generated by the pure-Rust code accepted),
    assistant client (RustCrypto) to a `ring` server (`cargo test -p termira-mux -p termira-assistant --features termira-mux/interop-ring,termira-assistant/interop-ring`).
  * *Cost* (release, thin LTO, Linux x86_64): `termira` stripped **14,533,528 bytes (RustCrypto) vs 14,216,008 (ring): +317,520 bytes, +2.2 %**; about 50 more crates in the tree (80 vs about 30 for the two TLS crates, all small and `no_std`-style).
    Full local connection (`handshake_timing`, TLS 1.3 handshake + `Hello`, client and daemon in one process, 200 runs): **38.5 ms (RustCrypto) vs 25.8 ms (ring)**, i.e. about 13 ms more per connection (the rest is fixed overhead
    of the relay, not crypto); identity generation 474 us vs 33 us. Irrelevant for an interactive terminal (one handshake per connection), but RustCrypto is clearly slower than `ring` for bulk and asymmetric work.
  * The measured `ring` numbers above are from the comparison made before its removal.
* **`rustls-native-certs` 0.8** (Apache-2.0 OR ISC OR MIT) for the HTTPS client of `termira-assistant` (`docs/ASSISTANT.md`), added on 2026-12-01:
  loads the operating system's root certificates (OpenSSL-style files on Linux, Security framework on macOS). `rustls` 0.23 (with the RustCrypto provider, TLS 1.2 + 1.3) is reused, no second TLS stack. Certificate and host name are always verified. `webpki-roots` / `webpki-root-certs`
  were rejected: their data is CDLA-Permissive-2.0, absent from `deny.toml`. New crates in the lock file: only `rustls-native-certs` and its
  platform helpers (`openssl-probe`, `schannel`, `security-framework`...; see `Cargo.lock`). Test certificates of the assistant are generated with `p256`, `p384`, `ed25519-dalek`, `rsa` (dev-dependencies).
  The terminal core is untouched.

**No toolkit requirement**: no GTK, Qt or libadwaita. `readelf -d target/debug/termira` lists only `libc`, `libm`, `libgcc_s` and the loader as
shared libraries (display libraries, if any, are loaded at run time by `winit`), so the binary runs on any distribution with a recent enough glibc
(baseline in `docs/PACKAGING.md`) and needs no desktop toolkit version.

`cargo tree -p termira` counts about 290 lines, almost all coming from `winit`/`softbuffer`, and `arboard` for about a third of the new ones.
The terminal core has only one.
