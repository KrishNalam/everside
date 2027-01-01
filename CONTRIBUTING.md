# Contributing

Bug reports, fixes, docs and packages (Homebrew, winget, AUR…) are all welcome. For a small fix, just open a pull request. For a new feature, open an issue first so nobody builds something that won't be merged.

**Trying it on Windows or macOS with a real iPhone** is especially useful, even if everything works: only Linux has been tested that way so far.

## Build and test

You need [Rust](https://rustup.rs) and [uv](https://docs.astral.sh/uv/getting-started/installation/).

```sh
cargo test
uv run --no-project --python 3.13 --with pymobiledevice3==11.82.0 python -I tests/phone_check.py scripts/phone.py
cargo build --release
./target/release/ipa-renew --force   # a real renewal: needs a paired iPhone and an .ipa in the apps folder
```

The README's [How it's built](README.md#how-its-built) section says what each file does. `scripts/phone.py` is compiled into the binary, so rebuild after changing it.

## Pull requests

- Keep each one to a single change, and say why it's needed.
- Say what you tested: which OS, which iOS version, USB or Wi-Fi. "Not tested with a phone" is fine, just say so.
- CI must pass on Linux, macOS and Windows.
- Changes to `src/sign.rs` get a closer review, because it handles Apple ID passwords. Never log passwords, 2FA codes or tokens, and never revoke certificates automatically.

By contributing, you agree that your work is released under the [MIT license](LICENSE).
