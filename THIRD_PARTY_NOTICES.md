# Third-party notices

PalmCODE is built on open-source libraries and includes or generates output
from the third-party material below. These components remain under their own
licenses; inclusion here does not change those terms. This file lists bundled
assets and notable components; `Cargo.lock` is the authoritative dependency
inventory for Rust crates.

## Bundled assets and data

| Component | Use in PalmCODE | License / notice |
| --- | --- | --- |
| [Lucide](https://lucide.dev) icons | SVG icons in `assets/icons/` | ISC; license text in [`assets/icons/LICENSE`](assets/icons/LICENSE) |
| [models.dev](https://models.dev) | Provider/model data in `assets/catalog/catalog.json` and provider logo data in `assets/catalog/logos.json` | MIT; license text in [`assets/catalog/LICENSE-models-dev`](assets/catalog/LICENSE-models-dev) |
| [Lobe Icons](https://github.com/lobehub/lobe-icons) | Monochrome provider SVGs in `assets/providers/` | MIT; license text in [`assets/providers/LICENSE`](assets/providers/LICENSE). Logos are trademarks of their respective owners and are used only to identify providers. |
| [Simple Icons](https://simpleicons.org) | Brand SVGs in `assets/mcp/` | CC0 1.0 Universal. Brand logos are trademarks of their respective owners and are used only to identify services. |
| Redaction 35 | Fonts in `assets/fonts/` | SIL Open Font License 1.1; see [`assets/fonts/Redaction-OFL.txt`](assets/fonts/Redaction-OFL.txt) |
| Funnel Display | Fonts in `assets/fonts/` | SIL Open Font License 1.1; see [`assets/fonts/FunnelDisplay-OFL.txt`](assets/fonts/FunnelDisplay-OFL.txt) |
| Geist | Fonts in `assets/fonts/` | SIL Open Font License 1.1; see [`assets/fonts/Geist-OFL.txt`](assets/fonts/Geist-OFL.txt) |
| Open Sans | Fonts in `assets/fonts/` | SIL Open Font License 1.1; see [`assets/fonts/OpenSans-OFL.txt`](assets/fonts/OpenSans-OFL.txt) |
| ASCII landscape artwork by [Alim Joldaspayev](https://x.com/alimdesigner_/status/2125890614646722855) | Wallpaper/reference artwork in `assets/ascii-backgrounds/` | Included with permission licensed to Neonstudio28 for PalmCODE; not covered by PalmCODE's AGPL-3.0-only license. See [`assets/ascii-backgrounds/README.md`](assets/ascii-backgrounds/README.md). |

## Build-time and runtime components

| Component | Use in PalmCODE | License / notice |
| --- | --- | --- |
| [VSCodium](https://github.com/VSCodium/vscodium) | Base application for the generated Palm IDE bundle | MIT. VSCodium is downloaded at build time; its bundled licenses remain inside the copied application bundle. |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | Local speech-to-text through `whisper-rs` | MIT. Model files are downloaded separately from Hugging Face at runtime. |
| Rust crates in `Cargo.lock` | Application dependencies | Each crate remains under the license declared by its authors. Review `Cargo.lock` and the crates' license files before redistributing binaries. |
| [egui](https://github.com/emilk/egui), `eframe` and `wgpu` | User interface and rendering | MIT or Apache-2.0, as declared by those projects. |

## PalmCODE branding

The AGPL covers the original project source code, not a grant of trademark
rights. See [TRADEMARK.md](TRADEMARK.md) for the branding policy.

## Provider names and logos

AI provider, editor, service and company names/logos are trademarks of their
respective owners. PalmCODE uses them only to identify compatible providers,
tools and services; no endorsement or affiliation is implied.
