#!/usr/bin/env python3
"""Drive the real GUI under Xvfb: locate widgets by OCR, click them, and report.

No vision model is used: the window is screenshotted with ImageMagick and read
with tesseract, so every click coordinate comes from pixels that are actually
on screen.
"""
import json
import os
import re
import subprocess
import sys
import time

DISPLAY = ":99"
SHOT = "/tmp/gui_test/ui.png"


def shot() -> str:
    subprocess.run(["import", "-window", "root", SHOT], check=True,
                   env={**os.environ, "DISPLAY": DISPLAY})
    return SHOT


def words(png: str, scale: float = 1.5, crop: str | None = None) -> list[dict]:
    """Return OCR words with real-window pixel boxes."""
    tmp = "/tmp/gui_test/ocr.png"
    cmd = ["magick", png]
    if crop:
        cmd += ["-crop", crop, "+repage"]
    cmd += ["-resize", f"{int(scale*100)}%", "-colorspace", "Gray",
            "-normalize", tmp]
    subprocess.run(cmd, check=True)
    out = subprocess.run(["tesseract", tmp, "-", "--psm", "11", "tsv"],
                         capture_output=True, text=True).stdout
    found = []
    for line in out.splitlines()[1:]:
        parts = line.split("\t")
        if len(parts) < 12 or not parts[11].strip():
            continue
        try:
            conf = float(parts[10])
        except ValueError:
            continue
        if conf < 30:
            continue
        found.append({
            "text": parts[11],
            "x": int(parts[6]) / scale,
            "y": int(parts[7]) / scale,
            "w": int(parts[8]) / scale,
            "h": int(parts[9]) / scale,
            "conf": conf,
        })
    return found


def find(found, pattern, *, min_y=0, max_y=10_000, min_x=0, max_x=10_000):
    rx = re.compile(pattern, re.I)
    hits = [w for w in found
            if rx.search(w["text"]) and min_y <= w["y"] <= max_y
            and min_x <= w["x"] <= max_x]
    return hits


def click(x, y, double=False):
    args = ["xdotool", "mousemove", str(int(x)), str(int(y)), "click"]
    args.append("1" if not double else "1")
    subprocess.run(args, check=True, env={**os.environ, "DISPLAY": DISPLAY})
    if double:
        time.sleep(0.08)
        subprocess.run(["xdotool", "click", "1"], check=True,
                       env={**os.environ, "DISPLAY": DISPLAY})


def key(*keys):
    for k in keys:
        subprocess.run(["xdotool", "key", k], check=True,
                       env={**os.environ, "DISPLAY": DISPLAY})


def step(msg):
    print(f"[{time.strftime('%H:%M:%S')}] {msg}", flush=True)


def autosave_rows(path):
    try:
        with open(path) as fh:
            data = json.load(fh)
    except Exception:
        return 0
    return len(data.get("translations", {}))


def main():
    autosave = os.environ["AUTOSAVE_PATH"]
    step("screenshot before anything")
    words(shot())

    # 1. open the Translation menu
    top = words(shot(), crop="1280x40+0+0")
    hit = find(top, r"^Trans")
    if not hit:
        print("could not find the Translation menu; OCR saw:",
              [w["text"] for w in top][:20], flush=True)
        return 1
    menu = hit[0]
    cx, cy = menu["x"] + menu["w"] / 2, menu["y"] + menu["h"] / 2
    step(f"clicking Translation menu at ({cx:.0f},{cy:.0f})")
    click(cx, cy)
    time.sleep(1.2)

    # 2. find the "Translate All Pending" item in the popup
    popup = words(shot(), crop="1280x700+0+30")
    items = find(popup, r"Translate\s*All|Pending|Translate\s*Selected")
    if not items:
        print("popup items not found; OCR saw:", [w["text"] for w in popup][:25],
              flush=True)
        key("Escape")
        return 1
    step("popup items: " + " | ".join(w["text"] for w in items))
    target = find(popup, r"Translate\s*All") or items
    item = target[0]
    ix, iy = item["x"] + item["w"] / 2, item["y"] + 30 + item["h"] / 2
    step(f"clicking '{item['text']}' at ({ix:.0f},{iy:.0f})")
    click(ix, iy)
    time.sleep(2.0)

    # 3. wait for the batch: watch the autosave grow
    step("waiting for the batch (autosave row counts below)")
    deadline = time.time() + 900
    last = -1
    while time.time() < deadline:
        time.sleep(10)
        n = autosave_rows(autosave)
        if n != last:
            step(f"  autosave has {n} translated row(s)")
            last = n
        status = words(shot(), crop="1280x60+0+740")
        line = " ".join(w["text"] for w in status)
        if "Translat" in line:
            step(f"  status bar: {line[:110]}")
        if n >= 50:
            step("all 50 rows translated")
            break
    else:
        step("timed out waiting for the batch")

    # 4. save through the File menu (writes back to the opened subset file)
    top = words(shot(), crop="1280x40+0+0")
    filemenu = find(top, r"^File")
    if filemenu:
        fx = filemenu[0]["x"] + filemenu[0]["w"] / 2
        fy = filemenu[0]["y"] + filemenu[0]["h"] / 2
        step(f"clicking File menu at ({fx:.0f},{fy:.0f})")
        click(fx, fy)
        time.sleep(1.0)
        popup = words(shot(), crop="1280x400+0+30")
        save = find(popup, r"^Save$") or find(popup, r"^Save(?!\s*As)")
        if save:
            sx = save[0]["x"] + save[0]["w"] / 2
            sy = save[0]["y"] + 30 + save[0]["h"] / 2
            step(f"clicking '{save[0]['text']}' at ({sx:.0f},{sy:.0f})")
            click(sx, sy)
            time.sleep(2.0)
        else:
            step("Save item not found: " + " | ".join(w["text"] for w in popup[:15]))
            key("Escape")
    else:
        step("File menu not found")

    step("final status line")
    status = words(shot(), crop="1280x60+0+740")
    print("  " + " ".join(w["text"] for w in status)[:200], flush=True)
    print(f"autosave rows at exit: {autosave_rows(autosave)}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
