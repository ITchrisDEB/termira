#![no_main]
//! cargo-fuzz target: see `termira_conformance::fuzz::flux_complet`.

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    termira_conformance::fuzz::flux_complet(data);
});
