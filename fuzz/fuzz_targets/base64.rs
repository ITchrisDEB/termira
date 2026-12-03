#![no_main]
//! cargo-fuzz target: see `termira_conformance::fuzz::base64`.

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    termira_conformance::fuzz::base64(data);
});
