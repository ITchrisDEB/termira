#![no_main]
//! cargo-fuzz target: see `termira_conformance::fuzz::parseur_vt`.

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    termira_conformance::fuzz::parseur_vt(data);
});
