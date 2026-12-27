# jazelle_demo

This is a tiny demo of a Java hardware accelerator, described in my [article](https://fractalfir.github.io/generated_html/jazelle.html).

It runs on a Raspberry Pi 1 - specifically, a Raspberry Pi Model B Plus Rev 1.2.

The demo is supposed to showcase Jazelle's quickened opcodes, and allow other people to independently reproduce the results from the article.

## Running the demo

Either do `cargo run` on your Raspberry Pi, or run the exact binary I built and ran on my Pi: `jazelle_demo.elf`.

## Reproducing the binary

`jazelle_demo.elf` was built with:

- `nightly-2026-08-31` (rustc 908501772)
- target `arm-unknown-linux-musleabihf`, linked with `rust-lld`

```
cargo build --release --target arm-unknown-linux-musleabihf
sha256sum target/arm-unknown-linux-musleabihf/release/jazelle_demo
42bd2c1fb3a9e5f741b4b348515429e61d6e3c4763743b692245f562c4d9f9b5
```
