# Contributing to PalmCODE

Thanks for helping improve PalmCODE. This project is developed in the open on
GitHub; bugs, feature requests, documentation fixes and pull requests are all
welcome.

## Before you start

- Search existing issues and pull requests to avoid duplicate work.
- For large features or architectural changes, open an issue first so the
  design can be discussed before you invest in implementation.
- Do not commit API keys, tokens, local paths, personal data, generated DMGs,
  downloaded VSCodium bundles or build output.
- Only contribute code and assets you have the right to submit. By opening a
  pull request, you agree that your contribution is provided under the
  repository's GNU Affero General Public License v3.0 only (AGPL-3.0-only).
  Clearly identify third-party material and its applicable license. See
  [TRADEMARK.md](TRADEMARK.md) for the project's branding policy.

## Development setup

Requirements are listed in [`README.md`](README.md). The short version:

```sh
rustup update stable
brew install cmake
python3 -m pip install --user pillow
cargo test --locked
```

PalmCODE is macOS-specific. Please develop and test on macOS even if parts of
the crate happen to compile elsewhere.

## Making changes

1. Fork the repository and create a focused branch.
2. Make the smallest complete change that solves the problem.
3. Follow the surrounding Rust, shell, Python and Markdown style.
4. Do not reformat unrelated files; this tree is not globally rustfmt-normalized.
5. Update documentation when behavior, setup, packaging or licensing changes.
6. Add or update parser fixtures/tests when changing agent stream handling.

Useful checks before opening a PR:

```sh
cargo test --locked
bash -n scripts/*.sh ide/*.sh assets/brand/*.sh
python3 -m py_compile scripts/*.py ide/*.py assets/catalog/*.py assets/macos/dmg/*.py splash/tools/*.py
```

## Pull requests

- Fill in the pull-request template.
- Explain user-facing behavior and any migration or compatibility impact.
- Include screenshots or recordings for UI changes.
- Keep generated binaries out of the diff unless they are intentional source
  assets with documented licensing.
- Expect maintainers to ask for changes before merging.

## Reporting security issues

Do not open a public issue for a vulnerability. Use the private process in
[`SECURITY.md`](SECURITY.md).
