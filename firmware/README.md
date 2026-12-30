# The glow, in Rust

Bare-metal Rust on [esp-hal](https://github.com/esp-rs/esp-hal) 1.3 for the XIAO ESP32-S3
Started from an `esp-generate` template (`-o esp32s3 -o unstable-hal -o esp-backtrace -o log`).

You need the Xtensa Rust toolchain (`espup install`, then `. ~/export-esp.sh`) and `espflash`.

```bash
cargo build --release     # builds only
cargo run --release       # flashes over USB-C and shows the status lines
```

The status lines come over the USB-C port, twice a second:
`on=… off=… diff=… ref=… blocked=0|1 lit=0|1 level=0..100`.
