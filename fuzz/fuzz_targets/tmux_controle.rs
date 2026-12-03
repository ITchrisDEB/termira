#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    termira_conformance::fuzz::tmux_controle(data);
});
