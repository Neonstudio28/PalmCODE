# PalmCODE

A native macOS AI software studio: agent chat, code editing, terminal, git,
local models and voice input in one Rust app. PalmCODE is built with
[`egui`](https://github.com/emilk/egui), `eframe` and `wgpu`.

[![License: PolyForm Noncommercial 1.0.0](https://img.shields.io/badge/license-PolyForm--Noncommercial--1.0.0-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-macOS-lightgrey.svg)](assets/macos/Info.plist)
[![CI](https://github.com/Neonstudio28/PalmCODE/actions/workflows/ci.yml/badge.svg)](https://github.com/Neonstudio28/PalmCODE/actions/workflows/ci.yml)

> PalmCODE is the public product and project name. `Palm IDE` is the embedded
> VSCodium-based editor component; the 0.1 application binary and bundle are
> still technically named `palm`/`Palm.app`.

## Features

- **Agent workspace** — run agent threads beside the project explorer, editor,
  diff view, terminal and git controls.
- **Subscription agents** — use an existing Claude Code, Codex, OpenCode,
  Copilot CLI, Cursor agent or Grok Build sign-in through the vendor's own
  command-line tool. PalmCODE does not read or copy those tools' tokens.
- **API providers** — configure OpenAI-compatible, Anthropic, Gemini and other
  providers from the built-in model catalog. Keys are stored in the macOS
  Keychain.
- **Palm IDE** — build a Palm-branded editor from the MIT-licensed VSCodium
  distribution, with the Palm agent, themes and artwork integrated.
- **Local voice input** — download Whisper models and transcribe speech on the
  Mac through Metal acceleration.
- **Native Mac integration** — Keychain credentials, menu bar commands, native
  file dialogs, Trash-aware file operations, notifications and accessibility
  settings.

## Requirements

- macOS on Apple Silicon or Intel
- Rust 1.85 or newer
- Xcode Command Line Tools
- CMake (for the `whisper.cpp` build)
- Python 3 with Pillow when rebuilding Palm IDE artwork

On macOS with Homebrew:

```sh
xcode-select --install
brew install cmake rust
python3 -m pip install --user pillow
```

## Build and run

```sh
cargo run              # debug build
cargo test --locked    # parser and unit tests
cargo build --release  # optimized binary at target/release/palm
```

Build the installer (`Palm.app` + `Palm IDE.app` + DMG):

```sh
scripts/package-macos.sh
```

Pass `--fresh-ide` to rebuild Palm IDE from the latest VSCodium first. Signing
is ad hoc by default; set `SIGN_IDENTITY` and `NOTARY_PROFILE` to sign and
notarize for distribution. See [`scripts/package-macos.sh`](scripts/package-macos.sh)
and [`ide/README.md`](ide/README.md) for the full packaging flow.

## Repository layout

| Path | What it is |
| --- | --- |
| `src/` | PalmCODE app: UI, AI providers and agents, editor, terminal, git, voice |
| `ide/` | Palm IDE rebrand/build scripts and built-in agent extension |
| `assets/` | Brand, fonts, icons, provider logos, model catalog and macOS metadata |
| `scripts/` | macOS packaging (`package-macos.sh` → `dist/Palm-<version>.dmg`) |
| `splash/` | Standalone cold-boot title sequence (WebGL2, no build step) |
| `examples/` | Small standalone rendering examples |
| `tests/` | Fixtures for provider and agent stream parser tests |

`target/` and `dist/` are build output and are not tracked. The packaged DMG
is larger than GitHub's per-file limit, so distribute it as a GitHub release
asset rather than committing it.

## Security and privacy

PalmCODE stores provider API keys in the macOS Keychain. Vendor CLI accounts
remain signed in through those vendors' own tools; PalmCODE launches the tools
and parses their event streams without copying their tokens. Whisper speech
recognition runs locally after a model is downloaded.

Please report vulnerabilities privately as described in
[`SECURITY.md`](SECURITY.md). Release notes are tracked in
[`CHANGELOG.md`](CHANGELOG.md).

## Contributing

Contributions are welcome. Read [`CONTRIBUTING.md`](CONTRIBUTING.md) before
opening a pull request, and follow the [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md).

## License

PalmCODE is source-available under the [PolyForm Noncommercial License 1.0.0](LICENSE).
The license permits use, modification and distribution for noncommercial
purposes, subject to its notice conditions. Commercial use requires separate
permission from Neonstudio28.

PalmCODE, Palm and the palm logo are project identifiers and branding; the
PolyForm license applies to the code and does not grant trademark rights.
Third-party components and bundled assets remain under their own licenses;
see [`NOTICE`](NOTICE) and [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
