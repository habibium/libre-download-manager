#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| ldm_torrent::fuzzing::conversation(data));
