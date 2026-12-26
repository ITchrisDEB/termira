# Fuzzing termira

Targets (bodies in `crates/termira-conformance/src/fuzz.rs`, shared with the deterministic fuzzer):

| Target | Contents |
|---|---|
| `parseur_vt` | VT parser alone, in one block then in chunks |
| `flux_complet` | stream into a `Term`, resizes driven by the data (`0xFF` + 2 bytes) |
| `osc_52_8_133` | crafted OSC 52 / 8 / 133 / 7, BEL and ST terminators |
| `base64` | decoder without panics, exact round trip |
| `minire` | mini-regex (pattern up to the first `\0`, text after) |
| `tmux_controle` | tmux control-mode parser, fed in chunks |
| `transfert` | parsing of file-transfer commands (OSC 5113) |
| `mux_cadres` | multiplexer daemon frames and messages, round trip |
| `graphiques` | Kitty command, PNG, base64 |
| `toml_json` | TOML and JSON parsers |
| `modeles` | title and status bar templates (template, then `\0`, then the value of every variable), kitty `tab_title_template` |

`corpus/<target>/` holds a few starter seeds (also replayed by `cargo test -p termira-conformance`).

## With cargo-fuzz (nightly)

    cargo install cargo-fuzz          # absent from the development machine at the time of writing
    cargo +nightly fuzz run flux_complet fuzz/corpus/flux_complet   # from the root, or `cd fuzz`

`libfuzzer-sys` is a tooling dependency of `fuzz/` only (separate workspace), never shipped.

## Without cargo-fuzz (tested here)

From `fuzz/`, with nightly and clang++:

    RUSTFLAGS="--cfg fuzzing -Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 \
      -Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table -Cdebug-assertions" \
      cargo +nightly build --release --target x86_64-unknown-linux-gnu
    <target>/release/<name> -max_total_time=60 <copied corpus directory>

Run once: 40 s per target, no panic or crash (from 0.39 to 49 million executions depending on the target).
This duration is very short: it is not proof of robustness.

## Deterministic fuzzer

`cargo test -p termira-conformance --test fuzz_deterministe`: 6 fixed seeds, 1500 to 4000 iterations per target.
