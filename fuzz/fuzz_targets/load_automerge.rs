#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| proseframe_fuzz::load_automerge(data));
