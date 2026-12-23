# Fuzzing

Everything that reads what strangers send has a target here: torrent files, magnet links, the messages of
other users, trackers, the DHT, and the saved state. The functions are in `../src/fuzzing.rs`; every test run
also tries them for a moment with random changes.

```sh
cargo install cargo-fuzz
cargo test -p ldm-torrent --lib write_seeds -- --ignored    # something to start with
cd crates/ldm-torrent && cargo +nightly fuzz run wire -- -max_total_time=300 -rss_limit_mb=1024
```

Overflow checks and debug assertions are on. An input that fails lands in `artifacts`; add it to the seeds in
`../src/fuzzing.rs`, so that every test run repeats it.
