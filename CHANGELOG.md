# Changelog

All notable changes to PalmCODE are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project uses semantic versioning once it reaches 1.0.0.

## [Unreleased]

### Changed

- Relicensed PalmCODE's original source code under AGPL-3.0-only and added a
  trademark and branding policy for community forks. Existing third-party
  licenses and permissions remain unchanged.

## [0.1.0] - 2026-12-16

### Added

- Initial public source release of PalmCODE for macOS.
- Native Rust/egui workspace with agent chat, project explorer, editor, diff,
  terminal and git surfaces.
- Subscription agent integrations through vendor command-line tools.
- API provider catalog with macOS Keychain credential storage.
- Palm IDE build system based on VSCodium, including the integrated Palm agent.
- Local Whisper speech transcription with Metal acceleration.
- macOS packaging script for `Palm.app` and a distributable DMG.
- Standalone WebGL2 cold-boot splash sequence.
