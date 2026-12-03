# Palm

A native macOS AI software studio — an AI chat/agent panel, a code editor, a
terminal and git, in one app. Written in Rust with [`egui`](https://github.com/emilk/egui)
on top of `eframe`/`wgpu`.

## What's in here

| Path | What it is |
| --- | --- |
| `src/` | The Palm app: UI, AI providers and agents, editor, terminal, git, voice |
| `ide/` | Palm IDE — a rebrand of VSCodium, shipped inside `Palm.app` |
| `splash/` | Standalone cold-boot title sequence (WebGL2, no build step) |
| `assets/` | Brand, fonts, icons, provider logos, app bundle metadata |
| `scripts/` | macOS packaging (`package-macos.sh` → `dist/Palm-<version>.dmg`) |
| `examples/` | Small standalone render examples |
| `tests/` | Fixtures and tests for the provider/agent stream parsers |

## Requirements

- macOS (Apple Silicon or Intel)
- Rust 1.85+

`whisper.cpp` is built with Metal support for local speech-to-text, and the app
uses the macOS keychain for API keys.

## Build and run

```sh
cargo run              # debug build
cargo build --release  # optimised binary at target/release/palm
```

Build the installer (Palm.app + Palm IDE + DMG):

```sh
scripts/package-macos.sh
```

Pass `--fresh-ide` to rebuild Palm IDE from the latest VSCodium first. Signing
is ad hoc by default; set `SIGN_IDENTITY` and `NOTARY_PROFILE` to sign and
notarize for distribution.

## Notes

- `target/` and `dist/` are build output and are not tracked. The packaged DMG
  is larger than GitHub's 100 MB per-file limit, so it lives outside the repo.
- `splash/` is a standalone artifact and is deliberately not wired into the
  Rust app. Open `splash/index.html` directly to view it.

## License

Source-available under the Novaya Zemlya License (NZL-1.0) — personal use and
private modification only; no redistribution or commercial use. See [LICENSE](LICENSE).
