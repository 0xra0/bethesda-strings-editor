# Bethesda Strings Editor

[![Rust](https://img.shields.io/badge/Rust-stable-DEA584?style=for-the-badge&logo=rust&logoColor=white)](https://rust-lang.org)
[![egui](https://img.shields.io/badge/UI-egui%20%2F%20wgpu-EC5A29?style=for-the-badge)](https://github.com/emilk/egui)
[![License](https://img.shields.io/badge/License-MIT-F59E0B?style=for-the-badge)](LICENSE)
[![NexusMods](https://img.shields.io/badge/NexusMods-Starfield-D98F40?style=for-the-badge&logo=nexusmods&logoColor=white)](https://www.nexusmods.com/starfield/mods/17158)

A fast, offline-first **AI-assisted localization editor for Bethesda Starfield**,
built in Rust with **egui + wgpu**. It translates `.strings`, `.dlstrings`,
`.ilstrings`, BA2 archives, ESP/ESM plugins and interface TXT files across 13
locales (EN/DE/ES/FR/IT/JA/KO/PL/CS/PT-BR/ZH/RU/UK) using local Strata, an
Ollama server through its OpenAI-compatible `/v1` API, or Claude. Every batch
runs through a full quality-check and review workflow before you save.

![Bethesda Strings Editor banner](resources/github-banner.png)

> **As of v0.4.0 this repository tracks the Rust application only.** The former
> Python/PySide6 edition has been removed from version control. See
> [Migrating from the Python edition](#migrating-from-the-python-edition).

---

## Install

Download a ready-to-run package from the [latest release](https://github.com/0xra0/bethesda-strings-editor/releases/latest):

| Platform | Package |
|---|---|
| Linux x64 | `bethesda-strings-editor-rust-linux-x64.zip` |
| Windows x64 | `bethesda-strings-editor-rust-windows-x64-setup.exe` or portable zip |
| macOS Apple Silicon | `bethesda-strings-editor-rust-macos-arm64.zip` |

Every release includes `SHA256SUMS` and `SHA256SUMS.asc`; verify with
`gpg --verify SHA256SUMS.asc SHA256SUMS && sha256sum -c SHA256SUMS`.

Or build from source:

```bash
git clone https://github.com/0xra0/bethesda-strings-editor
cd bethesda-strings-editor/rust
cargo build --release
./target/release/bs-gui
```

Rust 1.82+ is required; Linux needs `libasound2-dev` and `pkg-config` for the
audio preview.

---

## Backends

### Local AI — Strata

The default local backend is [Strata](https://github.com/strata-org/strata), an
OpenAI-compatible inference server. Run it locally, then point **Settings →
Backend** at its URL (`http://127.0.0.1:8087/v1` by default) and enter any model
id it exposes, for example `qwen4-35b-a3b`. The app speaks plain
`/v1/chat/completions`; no bespoke server integration or cloud account is needed.
Thinking/reasoning output is disabled for translation calls.

### Claude API / Claude Code CLI

**Ollama is still usable through this client.** Ollama serves the OpenAI
chat-completions protocol at `http://127.0.0.1:11434/v1`; Settings → Backend →
Strata server → **Use Ollama** sets that URL. The separate native `/api/chat`
path is deliberately not restored. See
[Ollama's OpenAI compatibility docs](https://docs.ollama.com/api/openai-compatibility).

Model names beginning with `claude-` are routed away from Strata:

- `claude-code:haiku`, `claude-code:sonnet`, `claude-code:opus` shell out to the
  local `claude` CLI and use your subscription — no API key, no per-token bill.
- `claude-haiku-4-5`, `claude-sonnet-4-6`, `claude-opus-4-8` use the metered
  Anthropic API with a key stored in the app's encrypted secret store.

Both paths share the same three-layer prompt system and term/placeholder
protection as Strata.

---

## Features

### File support

- `.strings`, `.dlstrings`, `.ilstrings` — read/write with correct encoding
  detection and independent ID spaces per extension.
- BA2 archives (GNRL, Fallout 4 v1 and Starfield v2) and TXT interface files.
- ESP/ESM/ESL plugins — extraction and write-back aligned by field occurrence,
  including `GPOF`/`GPOG` menu settings and QUST title context notes.
- VMAD script properties — parse, risk-classify and byte-splice edits without
  touching script names or fragment data.
- XML import/export (xTranslator SST), TXT import/export, CSV/HTML reports.

### Translation workflow

- Parallel batch translation with configurable concurrency and a persistent
  translation cache.
- Translation memory by string ID **and** source text, fuzzy matching with a
  digit guard, glossary suggestions, protected terms and character profiles.
- Full prompt editor: tuning dials, per-language style/register overrides and a
  global addendum, with a live preview of the assembled system prompt.
- Player-gender-aware translation for inflecting targets, with a pre-batch
  warning when a batch actually contains player-referring lines.
- AI fix mode sends the flawed translation plus QC issues back to the model
  instead of retranslating from scratch.

### Quality assurance

- Mechanical QC: tags, placeholders, encoding, length ratios, source-language
  leakage, Russian-in-Ukrainian leakage, newline/whitespace mismatches, AI
  repetition artifacts and Korean 조사 agreement.
- AI-assisted QC through a separate model call with a strict `VERDICT` parser.
- Width-fit simulator using real Starfield font advances and SWF widget
  geometry, including the large-font accessibility variants.
- Font glyph coverage, UI validation against game ID sets, plugin validator,
  official-terminology miner from the game's own localized archives.

### User interface

- Fast table editing with filters, advanced regex/fuzzy search, side-by-side
  diff, command palette (`Ctrl+K`), focus mode and detached table window.
- Visual context preview, audio/TTS preview and native Starfield voice playback
  mapped from FormID to Wwise `.wem` clips.
- Seven UI locales: Ukrainian, German, Spanish, French, Korean, Polish, Czech.
- A **Windows** menu toggles every tool window; **What's This mode** switches
  hover text to longer explanations. Custom Qt `.qss` files can be imported
  into JSON themes from Theme Editor.
- Per-user file associations for `.strings`, `.esp`, `.ba2` and related types.

---

## Supported translation languages

`en`, `de`, `es`, `fr`, `it`, `ja`, `ko`, `pl`, `ptbr`, `zhhans`, `ru`, `uk`.

Each pair has dedicated prompt rules for register, script conventions and
native examples. Adding a language is mostly table entries rather than a
rewrite.

---

## Development

```bash
cd rust
cargo test --workspace          # 678 passed, 2 ignored
cargo clippy --workspace --all-targets
cargo fmt --all
cargo doc --workspace --no-deps
```

UI catalogs are generated from `rust/i18n-source/*.ts`:

```bash
python3 scripts/export_ui_translations.py
python3 scripts/translate_missing_ui.py   # optional, uses local Strata
```

Packaging scripts live in `rust/scripts/` and `packaging/`; releases are built
by `.github/workflows/release.yml` on `v*` tags.

---

## Migrating from the Python edition

The Python source is no longer tracked. Its configuration format is still
read: point the Rust app at the old config file to import shared settings,
workflow toggles, shortcuts and thresholds. The v1→v43 migration chain is
ported, including display-name→locale-code repair and the old fuzzy-score
scale. The Rust app writes its own config version (3) after import. A Claude
API key stored by the Python app is picked up from the OS keyring or its
PBKDF2-protected `secrets.bss` file.

UI translations were carried forward: the old `gui/translations/*.ts` files now
live at `rust/i18n-source/*.ts`.

---

[Full Rust documentation](rust/README.md) · [Contributing](CONTRIBUTING.md) ·
[Security](SECURITY.md) · [Changelog](CHANGELOG.md)
