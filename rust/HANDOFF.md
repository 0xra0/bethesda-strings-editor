# Bethesda Strings Editor — Rust port handoff

Autonomous port of the Python/PySide6 app to **egui + wgpu + eframe**. Goal:
full-feature parity, not a skeleton.

## Build & test

```bash
cd rust
cargo build --release          # zero warnings
cargo test                     # 593 tests, 0 failures; clippy --all-targets silent
xvfb-run -a env WINIT_UNIX_BACKEND=x11 WGPU_BACKEND=vulkan target/release/bs-gui
```

## Layout

```
crates/bs-core/     pure parsing library (no GUI)
  strings_file, encoding, esp_handler, vmad_handler, ba2_handler, txt_handler,
  triplet, xml_handler, version_diff, esp_diff, strings_validator,
  official_tm_miner, swf, font_checker, swf_widgets, width_fit, wwise_voice
crates/bs-gui/      eframe app
  app, prompts, claude, glossary, quality, strata, term_protector, ko_particles,
  estimator, gender_checker, spell_checker, lore, chat, macro_recorder, audit_log,
  nexusmods, nexusmods_browser, nexusmods_upload, session, diff_view,
  file_associations, speaker_map, settings, settings_window, tools_window,
  translation_memory, fuzzy_match, string_type, theme, preview, updater,
  gpu_monitor, tts_engine, audio_panel, desktop_notify, log_setup, main
```

## What is ported

**bs-core (17 modules)** — every parser carries Python's provenance
distinctions rather than flattening them:
- `.strings`/`.dlstrings`/`.ilstrings` read/write; independent per-extension ID
  spaces are never merged (`triplet`).
- ESP/ESM extraction + write-back **aligned by occurrence** through the shared
  `_field_translatable_text` predicate; VMAD parse/classify/byte-splice;
  BA2 GNRL read/repack; TXT UTF-16.
- `version_diff` (ID-keyed) and `esp_diff` (FormID-keyed mod-update migration).
- `strings_validator`, `official_tm_miner` (zero-AI official TM + glossary).
- Fonts/UI: `swf` twips primitives, `font_checker` (DefineFont2/3 + TTF hmtx +
  fontconfig), `swf_widgets` (DefineEditText, DECLARED/DERIVED font sizes,
  large-font `VariantOutcome`), `width_fit` (exact EM-advance measurement,
  `Confidence` Measured/Derived/Estimated).

**bs-gui**
- Table editing: open/save strings+dlstrings+ilstrings+TXT+ESP, filterable
  table with content-type icons, editor pane, Approve (Ctrl+Enter), Clear,
  F7 next-untranslated, Ctrl+Alt+D apply-to-identical.
- **Full prompt system** (`prompts`): per-target-language style rule, source/
  pair notes, per-pair examples, tuning dials, style override, addendum,
  player-gender directive, fix-mode proofreader prompt, bracket rules.
- **Term protector** (v3 semantics) wired into the per-string pipeline:
  protect → call → restore → strip AI noise.
- Quality checker subset + mechanical auto-fix; `GLOSSARY_MISMATCH` check.
- Translation memory (ID → source → fuzzy) with JSON snapshot; fuzzy index with
  digit-run guard.
- **Backend: Strata** (`strata.rs`) — the local `/mnt/ssd/Strata` server serving
  `qwen4-35b` for translation *and* the AI quality check. OpenAI-compatible
  `/v1/chat/completions`; `enable_thinking=false` for translations, thinking left
  on for QA (the VERDICT follows the reasoning); `/health` + `/v1/models` probes
  back the settings "Test connection" button. Ollama is gone; only `claude-*`
  model names route elsewhere (**Claude API**, **Claude Code CLI**).
- **Glossary** manager: JSON/CSV/TBX I/O, chunked word-boundary search, project
  shadowing, prompt snippets, validation.
- **Settings window**: Strata URL/model + connection probe, knobs, Claude key + CLI
  discovery, languages, encoding, player gender, prompt dials/override/addendum,
  theme/font size — persisted to JSON.
- **Tools window**: UI width-fit (real font advances), glyph coverage,
  translation-folder validation, VMAD script properties (scan + byte-splice
  apply), version diff, official-TM mining (import TM/glossary), ESP migration,
  voice/speaker lookup (FormID → clip via vgmstream).
- **Sessions + crash recovery**: named sessions (filter/selection/translations)
  and a rolling autosave offered back after an unclean exit.
- **Quality results window** (jump-to-row, severity filter, auto-fix),
  **consistency checker** (make-canonical), **word/char diff viewer**.
- **Korean particle checker** (조사): both-form placeholder check (no dictionary)
  and 받침 stem check (silent without the word list), auto-fixable.
- **Speaker map**: voice-type → name/gender/faction/category.
- **Desktop integration**: `--register-file-types` / `--unregister-file-types`
  writes the desktop entry, MIME XML and icons per user; `[package.metadata.deb]`
  block for `cargo deb`.

- **Estimator, gender checker, spelling, lore, chat, macros, audit log,
  NexusMods client, AI quality check** — all ported since the first handoff.
- Version-diff CSV/HTML report export wired into the Tools window.

## Backend: Strata only

The local backend is **Strata** (`/mnt/ssd/Strata`), serving **qwen4-35b** for
translation *and* the AI quality check. Ollama is gone from the codebase.

```bash
/mnt/ssd/Strata/run-strata-qwen4.sh          # serves http://127.0.0.1:8087
target/release/bs-gui                        # status bar shows a Strata liveness dot
```

Settings → Backend has a **Test connection** button (GETs `/health` and
`/v1/models`). Old configs are migrated: the `serde` aliases load
`ollama_url`/`ollama_model` without error and `AppSettings::migrate()` then
replaces them with the Strata defaults (`CONFIG_VERSION = 2`).

`strata.rs` notes that matter:

* it is OpenAI-shaped — `POST /v1/chat/completions`, answer at
  `choices[0].message.content`;
* `chat_template_kwargs.enable_thinking=false` on translations, so the reasoning
  pass cannot prefix the output; the QA path leaves thinking **on**, because the
  VERDICT block follows the reasoning;
* a reply with only `reasoning_content` is reported as an error, never used as
  the translation;
* the server runs one sequence behind a FIFO, so `strata_workers` (default 2)
  primes its queue rather than adding throughput.

## Live validation (real game files, real server)

Ran against the `_ru` DeepL deliverables in
`~/Downloads/Compressed/documents_deeptrans 1357 …/Data/Strings`
(ru → uk, `qwen4-35b-a3b`, `enable_thinking=false`): 6/6 strings QC-clean, ~3 s
each on the first pass and <1 s once the prompt cache warms, and Strata's own
`/v1/chat/completions` verdicts reported no issues.

`examples/strata_smoke.rs` is the harness:

```bash
cargo run --release --example strata_smoke -- "<file>.ILSTRINGS" 5
```

It found four real bugs, all fixed and pinned by tests:

1. **Placeholder leak (fatal).** `term_protector::collect_markers` returned
   **byte** offsets while the template splicer indexed a `Vec<char>`. The two
   units agree only for ASCII, so *every Cyrillic translation* was cut
   mid-token: `Назначить <Alias.CurrentName=Crew08>` came back as
   `Призначити [[TK_51319`, losing the term and shipping literal garbage.
   Now char indices; `scrub_residual_tokens` repairs a truncated placeholder by
   unambiguous prefix match and deletes what it cannot resolve.
2. **No QA net for a leaked token.** Nothing caught `[[TK_…]]` — its shape is
   neither a tag nor a number. New `PLACEHOLDER_LEAK` error, in
   `RETRANSLATE_CODES` (only a fresh translation can recover the term).
3. **Coverage false positive.** `LOW_UKRAINIAN_COVERAGE` counted tag letters as
   Latin, so a short label before a long `<Alias…>` read as untranslated.
   `strip_markup` + a 12-letter floor (Python returns early for the same
   reason); genuinely untranslated prose is still caught.
4. **Transient 503 killed a string.** Strata's 503 is `GpuBusy` (model swap /
   VRAM taken) and carries `Retry-After`. `chat_once` now retries 429/5xx up to
   4 attempts honouring it, and the error text says the server is busy instead
   of showing a bare status code.

`tests/test_strata_live.rs` (`#[ignore]`d — needs the server *and* the game
files, so it never runs in CI) keeps the diagnosis reproducible.

## GUI validation (driven for real, headless)

`scripts/drive_gui.py` drives the actual window under Xvfb: it screenshots with
ImageMagick, reads the pixels with **tesseract** (there is no vision model in the
loop), and clicks what it found. It needs `xz`/`xvfb-run`, `imagemagick`,
`tesseract-ocr` and `xdotool`.

```bash
# note the env: this shell has WAYLAND_DISPLAY set, and winit prefers Wayland,
# so an X11 capture of a Wayland window is empty — force X11 or you will debug a
# window that was never on that display
pkill -x bs-gui; pkill -x Xvfb
setsid Xvfb :99 -screen 0 1400x900x24 >/dev/null 2>&1 &
setsid env -u WAYLAND_DISPLAY DISPLAY=:99 WINIT_UNIX_BACKEND=x11 \
    WGPU_BACKEND=vulkan XDG_CONFIG_HOME=/tmp/gt/config \
    target/release/bs-gui /tmp/gt/subset_ru.STRINGS >/dev/null 2>&1 &
```

Verified end to end on a 15-string subset of a real `_ru` mod file:
Translation → *Translate All Pending (Ukrainian)* → progress 0/15 → 15/15 →
File → *Save* → "Saved …", and the saved file reloads with every ID in order, no
placeholder leak and 0 Russian-only letters. Also verified: the status-bar
`Strata · qwen4-35b` indicator, the autosave snapshot (`14 translations`,
`clean_exit: false`), `audit.jsonl` (`TRANSLATION_START`/`TRANSLATION_COMPLETE`)
and crash recovery (kill -9 → relaunch → *Recover unsaved work?* → **Restore** →
"Recovered 15 translation(s)").

It found three more bugs that only a real window could expose:

1. **Infinite recursion in `LoreDb::search` → stack overflow, process died.**
   The "no phrase hit, retry tokens" fallback called `search()` again with
   `terms.join(" ")` — the same query — so a miss recursed until the stack blew.
   The batch crashed the WHOLE app the first time a lore DB existed (the field
   had never been constructed, so nothing had ever run it). Now a phrase pass
   (intersection of every term's documents) followed by an OR pass, no
   re-entry; `test_lore.rs` pins both.
2. **Five ported features were never constructed** — `lore`, `sessions`,
   `autosave`, `audit` and `estimator` were left `None` by
   `EditorApp::new`, so lore retrieval, named sessions, crash recovery, the
   audit log and the difficulty estimator all silently did nothing. Worse,
   the sessions window uses `self.sessions.as_ref().unwrap()`, so opening it
   would have panicked. All five are wired at startup now (and the audit log
   has a real file to write to).
3. **A `_ru` file was translated as if it were English.** The source language is
   a global setting and nothing looked at the file name, so the first GUI run
   sent Russian text through an `en → uk` prompt. `settings::locale_from_file_name`
   now adopts the declared locale (`…_ru.ILSTRINGS` → `ru`) on open, leaving
   `my_mod_2024.STRINGS` alone.

## ESP/ESM validation (StarbornPrime.esm, 49 MB, 5123 fields)

Real plugin: TES4 v3455, **not localized** (text in field buffers — the
`EspFile` path), 5123 translatable fields (INFO/NAM1 dialogue 4226, FULL 520,
DESC 126 …), 1010 records with VMAD but 0 string properties, 7 parse warnings.

* `examples/inspect_esp` — record/field histogram, localized flag, VMAD scan.
* `examples/e2e_esp` — load → translate a sample through the production
  pipeline → **save a translated copy** → re-open → compare every field against
  the original, so occurrence drift ("did the Nth FULL get the Nth
  translation?") is caught mechanically. 40/40 **PASSED, 0 misplaced**.
* `examples/diff_esp` — field-by-field diff of two plugins.

It found one more bug — the worst kind, the one that looks like success:

4.  **The plugin was saved in an encoding with no Cyrillic.** `save_file` used
    `settings.target_encoding` (default `windows-1251` in the port, `windows-1252`
    in the first harness), and the verification read back
    `"STBP 100 ?? ?? ????????????"` where it had written
    `"STBP 100 ОЗ за замовчуванням"` — 25 translated fields of literal `?`.
    The Python app derives the encoding from the **target language**
    (`EncodingConverter.get_encodings_for_locale`); the port now does the same
    (`encoding_pair_for_key(target)` → UTF-8 for every Starfield locale, with
    the codepage as pair member), falling back to `target_encoding` only for an
    unknown language. Pinned in `test_esp_handler.rs`.

Also confirmed on the real file: the GUI loads it in Esp mode (`FormID`,
`RECORD:FIELD` columns), the right panel shows `CLAS:FULL · 19 chars`, and
Translate Selected + Save run. Note the GUI Save writes **next to the loaded
file** — keep a pristine copy before experimenting on a mod you care about
(I overwrote the extracted StarbornPrime.esm once and restored it from the
user's .rar).

## Newly ported (this pass)

* **Translation cache** (`translation_cache.rs`, port of `translation_cache.py`)
  — SHA-256 over (model, source, target, text), LRU eviction, JSON persistence,
  autosave every 200 new entries. Wired into `StrataConfig.cache`, consulted
  before any model call; the mock-server test proves the second identical
  request never reaches the server and a changed pair misses. The app loads and
  saves it as `<config>/translation-cache.json`.
* **Plugin validator** (`bs_core::plugin_validator`, port of `validate_plugin`
  + `patch_localized_flag`, xEdit-derived) — Localized flag, DIAL/SCEN/INFO
  overrides, ONAM overrides, master checks; Tools window tab **Plugin
  Validator** with a backs-up-first flag patcher. On the real StarbornPrime.esm
  it correctly diagnoses 1921 DIAL + 4037 INFO + 175 SCEN overrides, 627 ONAM
  and the missing Localized flag.
* **Batch Folder** (`bs_core::batch_folder` + `bs_gui::batch_folder`,
  port of `batch_translate_dialog.py`) — scans a folder of target files, pairs
  them to a source folder by module key (`foo_ru` ↔ `foo_uk`), classifies rows
  (untranslated / leak / keep), translates through the production pipeline with
  cache + protector + QC + auto-fix, writes in place, live log + Stop. Tools
  window tab **Batch Folder**.
* **Advanced search** (`advanced_search.rs`) — ID (0x-hex, decimal, or the
  displayed 8-hex), source/translation/both/all, literal or regex, case toggle,
  whole word, status filter; invalid regex matches nothing instead of
  everything; replace writes the translation column only.
* **Term discoverer** (`term_discoverer.rs`) — mid-sentence proper nouns,
  cross-match boost, stopwords/tags filtered (parity pinned by tests).
* Library fix: `BethesdaStringFile::rebuild()` used to return early when a file
  had no `raw_buffer`, so programmatically-built files serialized as 0 bytes
  with `Ok(())`. It now always rebuilds.

**Strata stability:** the server died three times mid-session. Not our bug and
not OOM of RAM — the log ends with `session state allocation failed`, and
`/sys/class/drm/card0/device/mem_info_vram_used` shows ~14 of 16 GB VRAM held
by an unrelated **ComfyUI** process. When ComfyUI runs, Strata cannot start;
retry after it exits. `strata_once`'s 503 retry already covers the transient
window while it loads.

## Newly ported (second pass)

* **Dialogue tree** (`bs_core::dialogue_tree`, port of `dialogue_tree.py`) —
  QUST/DIAL/INFO hierarchy read from plugin bytes: `QNAM` quest linkage,
  `NAM1`/`RNAM` text, `PNAM` chain ordering (first child wins, extra children
  become new roots), compressed records, localized `[StringID:…]` stubs.
  Tools tab **Dialogue Tree** with a filter and a **Jump** button that selects
  the matching row in the main table. On the real StarbornPrime.esm: 13 quests,
  1921 topics, 4037 responses, 0 orphans, 0.5 s.
* **Command palette** (`command_palette.rs` + `Ctrl+K`) — searchable launcher
  over a central action registry (matching against name/category/keywords, as
  the Python `KeyboardManager.search` does); arrow keys + Enter run, Escape
  closes.
* **Claude MCP connector** (`claude.rs`, port of the Messages-API beta path) —
  `mcp_request_kwargs` builds the server/toolset pairing (incomplete rows are
  skipped, they would 400), `chat_mcp` runs the multi-turn tool loop with
  `pause_turn` resume, falling back to plain chat when unconfigured. Settings →
  Claude has the server table; **authorization tokens are XOR+base64-obfuscated
  in the settings file** and plaintext in memory, and the chat panel uses the
  servers only when `enable_mcp` is on. Chat only — the translation pipeline
  never issues tool calls.
* **NexusMods SSO** (`nexusmods_sso.rs`, port of `nexusmods_sso.py`) — pure
  RFC 6455 frame codec (masked client frames, 16/64-bit lengths, partial-read
  safe), UUID-v4 correlation ids, the registered slug default
  (`0xra-bethesdastringseditor`) with the `NEXUSMODS_SSO_SLUG` override, and a
  rustls WebSocket client. Not yet wired into the settings UI.

## Newly ported (third pass)

* **TTS engine** (`tts_engine.rs`, port of `tts_engine.py`) — Piper (stdin
  utterance, .onnx model required) falling back to eSpeak-NG (`-v <voice> -s
  130 -w out.wav`), WAV duration parsed from the RIFF header, syllable-based
  `estimate_duration` (markup stripped first), cache key, availability probes.
  Live-tested: espeak-ng synthesizes a Ukrainian line whose measured duration
  matches the estimate. Not yet wired into a panel — the audio preview panel
  (original .wem playback + TTS side-by-side) is the remaining piece.
* **NexusMods SSO, wired** (`nexusmods_sso.rs` + Settings → NexusMods) — Sign
  in with browser runs the protocol-2 flow on a background thread, opens the
  authorisation URL with `xdg-open`, stores the issued key and the reusable
  connection token (both XOR+base64-obfuscated on disk, plaintext in memory),
  and reports progress/errors including the unregistered-slug case. Sign out
  clears both. Env-var config tests now take a shared lock (they read
  `XDG_CONFIG_HOME` at call time and raced under parallel `cargo test`).
* **Focus overlay** (Zen mode) — full-screen dark surface, one string at a
  time, edits write straight into the row; Prev / Next-untranslated /
  Approve&Next (Ctrl+Enter), Shift+F7 previous, Escape exits; also in the
  command palette.

## Newly ported (fourth pass)

* **Audio preview panel** (`audio_panel.rs`, port of `audio_preview_panel.py`)
  — Translation menu → *Audio Preview…*. Plays the original voice clip for a
  FormID (`VoiceIndex` built on a background thread, `.wem` decoded through
  `vgmstream-cli` into a cached WAV) and a TTS read-out of the translation
  (`rodio` playback), shows the speaker behind the voice type, and draws a
  **timing bar**: the TTS duration as a share of the estimated original
  duration, green/amber/red, with an explicit "much longer — consider a shorter
  phrasing" warning. In ESP mode the row's FormID pre-fills the panel. The
  engine keeps the rodio `OutputStream` alive across plays and `■ Stop` cuts
  both. Not yet driven against a real game Data folder (needs the game
  installed and vgmstream-cli present).

## Newly ported (fifth pass)

* **Pre-flight estimate** — before a batch starts, a window shows how many
  strings, how much source text, and which backend will run. The Claude API
  gets the prompt-caching-aware dollar estimate from `estimate_batch_cost`;
  the local Strata server and the CLI say "no cost beyond electricity" /
  "tokens, not billed dollars" instead of a misleading figure. Start/Cancel;
  confirmed batches skip the second prompt.
* **Detached table window** — a second top-level egui viewport sharing the
  app's row state, so a click selects the same row in both windows
  (multi-monitor pop-out). Ctrl+K → *Detach string list*.
* **Windows/macOS file associations, plan ported** — `PROG_IDS` mirrors the
  Python `FILE_TYPES`; `windows_registry_plan` emits the HKCU
  `Software\Classes` triples (ProgID description, DefaultIcon, quoted
  `shell\open\command`, `OpenWithProgids` for every extension) and claims the
  extension default **only** when `set_default` is asked — Windows 10+
  UserChoice hashes cannot be forged, and silently stealing `.esp` from a
  modding tool is worse than not being default. Pure data, unit-tested on
  Linux CI like the Python plan. The `winreg` apply step remains Windows-only.

## Newly ported (sixth pass)

- **Visual context preview** (`preview.rs` + `draw_preview`): the selected
  string rendered inside a recreation of its in-game widget (dialogue subtitle
  panel with stage-proportional geometry, quest/book/note/terminal/UI/general
  presets — the same table as the Python `_PRESETS`), with live line counts and
  an overflow verdict. Auto-picks the preset from the string type; egui paints
  it immediately, so there is no pixmap cache to invalidate.
- **NexusMods upload** (`nexusmods_upload.rs`): the six-step v3 multipart
  flow (initiate → presigned part PUTs with bounded parallelism → XML complete
  → finalise → poll-until-available → attach version metadata). Deliberately
  *not* wired into the UI — same as Python, the release workflow drives it via
  a script; it is a library module. The poll step is what catches a truncated
  upload: an incomplete transfer never reaches `state == available`.
- **NexusMods browser** (`nexusmods_browser.rs`): the card-grid Translation
  Browser — GraphQL search over the `GAMES` table, 3-column card grid with
  disk-cached thumbnails (MD5-of-URL, like the Python `_ThumbnailLoader`),
  detail panel with banner + version + file table (translation-like files in
  green), and the three download actions: open-plugin-in-editor, import-as-TM,
  merge-into-current. Zip extraction is native; 7z/rar fall back to the `7z`
  CLI exactly as the Python helpers did. Wired under Translation → *Browse
  NexusMods…* and the command palette.
- Update checks wired into the command palette (background thread, status-bar
  result); tests for the browser/upload helpers pin the `GAMES` table, the
  formatting helpers, UTC date rendering (incl. a leap day) and zip extraction.

## Packaging

- `scripts/package.sh [target]` — portable zip (binary + `data/fonts` + docs);
  verified for the host triple.
- `packaging/windows/installer.nsi` — per-user NSIS installer; built clean with
  makensis on Linux against a mingw cross-compile. Registry plan mirrors
  `file_associations::PROG_IDS` (OpenWithProgids always; the default handler
  only behind the opt-in "Set as default handler" component — the same
  UserChoice-guard reasoning as the desktop integration module).
- `packaging/macos/make_app.sh` — `.app` bundle, Info.plist declares the five
  document types; `codesign` only on macOS.
- Release CI wired **and rehearsed for real**: a `workflow_dispatch` dry run on
  the `rust-port` branch completed end to end — the draft release carries all
  three Rust zips, the NSIS setup.exe, and the GPG-signed SHA256SUMS (checksums
  re-verified against the published files after download).
  Hard-won CI facts baked into the workflow: runners need `libasound2-dev`
  (rodio) and `mingw-w64` + `nsis` (cross-build/installer) on Linux; the
  Windows runners' `zip` on PATH is a broken shim (python zipfile packs
  instead); `runner.os` is `'macOS'` not `'Macos'`; NSIS **hangs** on Windows
  runners, so the installer is built by native `makensis` on Linux against a
  mingw cross-compiled exe; `VIProductVersion` needs a digits-only X.X.X.X
  (`VINUM`, separate from the display version); `upload-artifact` rejects `..`
  paths; the macOS matrix leg randomly cancels at 0 steps — re-run --failed.
- Test-target-only warnings are gone; `cargo clippy --workspace --all-targets`
  is silent.

## Conventions

- `encoding_rs` for Python codecs; byte-slice helpers instead of `struct`.
- Provenance enums (`Confidence`, `FontSizeSource`, `VariantOutcome`,
  `RowStatus`) — never flattened to a bool.
- `fancy-regex` where Python needs lookbehind; `regex` elsewhere.
- Module-level prompt state mirrors Python; the settings window installs it.
