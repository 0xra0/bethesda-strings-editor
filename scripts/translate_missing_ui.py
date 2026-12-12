#!/usr/bin/env python3
"""Translate strings newly wrapped in `tr()` that are absent from the catalogs.

Uses the local OpenAI-compatible Strata endpoint (qwen4-35b by default).
Only UI-looking strings are sent: XML fragments, config keys, hex ids and URLs
are left alone. Regenerate the catalogs from .ts files first with
`scripts/export_ui_translations.py`.
"""
from __future__ import annotations

import ast
import json
import os
import re
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "rust" / "crates" / "bs-gui" / "src"
I18N = ROOT / "rust" / "crates" / "bs-gui" / "i18n"
LOCALES = ["uk_UA", "de_DE", "es_ES", "fr_FR", "ko_KR", "pl_PL", "cs_CZ"]
LANG_NAMES = {
    "uk_UA": "Ukrainian", "de_DE": "German", "es_ES": "Spanish",
    "fr_FR": "French", "ko_KR": "Korean", "pl_PL": "Polish", "cs_CZ": "Czech",
}
URL = os.environ.get("STRATA_URL", "http://127.0.0.1:8087/v1")
MODEL = os.environ.get("STRATA_MODEL", "qwen4-35b-a3b")
CHUNK = 30

SYSTEM = """You translate software UI strings into {lang}.
Return ONLY a JSON object whose keys are the numeric indices from the input and whose values are the translations.
Rules:
- Keep the same register: short, natural, imperative where appropriate.
- Do NOT translate or alter placeholders: <Alias=...>, {{...}}, %s, %1$s, [[TK_...]], Ctrl+..., F1, IDs, URLs, product names (Strata, Claude, NexusMods, Bethesda), or emoji/symbols.
- Keep trailing ellipsis "..."/"…" if present.
- Never add explanations or markdown fences.
"""


def tr_literals() -> set[str]:
    rx = re.compile(r'tr\("((?:[^"\\]|\\.)*)"\)')
    rx_fmt = re.compile(r'trf[p]?!\(\s*"((?:[^"\\]|\\.)*)"')
    out: set[str] = set()
    for path in SRC.glob("*.rs"):
        text = path.read_text(encoding="utf-8")
        for pattern in (rx, rx_fmt):
            for match in pattern.finditer(text):
                try:
                    out.add(ast.literal_eval('"' + match.group(1) + '"'))
                except Exception:
                    out.add(match.group(1))
    return out


def ui_like(text: str) -> bool:
    s = text.strip()
    if not s or not re.search(r"[A-Za-z]", s):
        return False
    if re.fullmatch(r"[0-9A-Fa-fx]+", s):
        return False
    if "_" in s and " " not in s and s == s.lower():
        return False
    if s.startswith(("<", "# Format", "http")) or "</" in s:
        return False
    # Filenames, paths, URLs-with-templates and regex fragments are code, not UI.
    if " " not in s and any(x in s for x in (".wav", ".png", ".json", ".txt", "~/.claude", "SSO_", "WORD_")):
        return False
    if " " not in s and ("/" in s or s.startswith(("enc:", "bse-", "user-"))):
        return False
    if "{: " in s or "{:" in s:
        return False
    if s == "string with no translation" or len(s) > 200:
        return False
    return True


def call_model(locale: str, items: list[str]) -> dict[str, str]:
    body = json.dumps({
        "model": MODEL,
        "messages": [
            {"role": "system", "content": SYSTEM.format(lang=LANG_NAMES[locale])},
            {"role": "user", "content": json.dumps(
                {str(i): s for i, s in enumerate(items)}, ensure_ascii=False)},
        ],
        "temperature": 0,
        "max_tokens": 4096,
        "chat_template_kwargs": {"enable_thinking": False},
    }).encode("utf-8")
    request = urllib.request.Request(
        URL + "/chat/completions", body,
        {"Content-Type": "application/json"}, method="POST")
    for attempt in range(4):
        try:
            with urllib.request.urlopen(request, timeout=300) as response:
                data = json.loads(response.read())
            content = data["choices"][0]["message"].get("content") or ""
            content = content.strip().removeprefix("```json").removesuffix("```").strip()
            result = json.loads(content)
            if not isinstance(result, dict):
                raise ValueError("model did not return a JSON object")
            return {str(k): str(v) for k, v in result.items()}
        except (urllib.error.HTTPError, urllib.error.URLError, ValueError, KeyError) as e:
            if attempt == 3:
                raise
            print(f"  retry {attempt + 1}: {e}", file=sys.stderr)
            time.sleep(2 + attempt * 2)
    return {}


def main() -> int:
    locales = sys.argv[1:] or LOCALES
    literals = {s for s in tr_literals() if ui_like(s)}
    for locale in locales:
        catalog_path = I18N / f"{locale}.json"
        catalog = json.loads(catalog_path.read_text(encoding="utf-8"))
        missing = sorted(s for s in literals if s not in catalog)
        print(f"{locale}: {len(missing)} missing UI string(s)", flush=True)
        for start in range(0, len(missing), CHUNK):
            chunk = missing[start:start + CHUNK]
            translated = call_model(locale, chunk)
            for i, source in enumerate(chunk):
                value = translated.get(str(i), "").strip()
                if value:
                    catalog[source] = value
            print(f"  {min(start + CHUNK, len(missing))}/{len(missing)}", flush=True)
        catalog_path.write_text(
            json.dumps(catalog, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
            encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
