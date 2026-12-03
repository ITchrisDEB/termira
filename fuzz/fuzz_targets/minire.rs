#![no_main]
//! cargo-fuzz target: see `termira_conformance::fuzz::minire`.

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    termira_conformance::fuzz::minire(data);
});
