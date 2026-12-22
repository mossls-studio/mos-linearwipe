#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# Copyright (C) 2026 MOSSLS

"""Verification suite for `effectcraft-helper-mos-linearwipe` (`mos.linearwipe`).

Tests:
1. Protocol v1 `hello` + `describe` under both `MOS_LANG=zh` and `MOS_LANG=en`.
2. Manifest API 2 schema integrity (types, ranges, popup option parity, zh/en parity).
3. `padding` + `ping` + `render` across key modes:
   - `completion=0%`, `35%`, `100%`
   - `angle=0°`, `90°`, `45°`
   - `feather=0`, `40`
   - `edge_glow_width` / `edge_glow_intensity` / `edge_glow_color` (verifying non-zero
     premultiplied alpha overflow in the erased region and alpha gating)
   - All 3 `wave_shape` modes (Sine / Triangle / Jagged Noise) + `time` animation
   - `invert=True`
   - `mix=0%` bit-exact identity
   - `scale=0.5` preview resolution consistency
   - `NaN`/`Inf` safety
4. Visual sample PNGs written to `tests/out/`.
5. Real `effectcraft-cli` end-to-end render using `EFFECTCRAFT_HELPERS=1` and
   `EFFECTCRAFT_HELPER_PATH=<binary>`.
"""

import json
import math
import os
import struct
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Dict, List, Optional, Tuple

from PIL import Image

MAGIC = "@ec-helper "
EFFECT_ID = "mos.linearwipe"
CLI_PATH = Path("/run/media/koggua/43B58C294509EAD9/ruanjian/EffectCraft/effectcraft-cli")
REPO_ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = REPO_ROOT / "tests" / "out"


def pack_flat(
    completion: float = 35.0,
    angle: float = 90.0,
    feather: float = 20.0,
    edge_glow_width: float = 0.0,
    edge_glow_intensity: float = 100.0,
    edge_glow_color: Tuple[float, float, float, float] = (1.0, 0.72, 0.28, 1.0),
    wave_amp: float = 0.0,
    wave_freq: float = 6.0,
    wave_speed: float = 0.0,
    wave_shape: int = 0,
    invert: bool = False,
    mix: float = 100.0,
) -> List[float]:
    return [
        float(completion),
        float(angle),
        float(feather),
        float(edge_glow_width),
        float(edge_glow_intensity),
        float(edge_glow_color[0]),
        float(edge_glow_color[1]),
        float(edge_glow_color[2]),
        float(edge_glow_color[3]),
        float(wave_amp),
        float(wave_freq),
        float(wave_speed),
        float(wave_shape),
        1.0 if invert else 0.0,
        float(mix),
    ]


class HelperClient:
    def __init__(self, binary: Path, lang: str, frames_path: Path):
        env = os.environ.copy()
        env["MOS_LANG"] = lang
        env.pop("MOS_NAMES_LANG", None)
        env.pop("MOS_PARAMS_LANG", None)
        self.frames_path = frames_path
        self.proc = subprocess.Popen(
            [str(binary), "--effectcraft-helper"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env=env,
        )

    def send(self, obj: Dict) -> None:
        assert self.proc.stdin is not None
        self.proc.stdin.write(json.dumps(obj) + "\n")
        self.proc.stdin.flush()

    def recv(self) -> Dict:
        assert self.proc.stdout is not None
        while True:
            line = self.proc.stdout.readline()
            if not line:
                stderr = self.proc.stderr.read() if self.proc.stderr else ""
                raise RuntimeError(f"helper exited unexpectedly; stderr={stderr}")
            if line.startswith(MAGIC):
                return json.loads(line[len(MAGIC) :])

    def call(self, obj: Dict) -> Dict:
        self.send(obj)
        return self.recv()

    def close(self) -> None:
        try:
            self.send({"op": "shutdown"})
            self.proc.wait(timeout=5)
        except Exception:
            self.proc.kill()
            self.proc.wait(timeout=5)

    def render_image(
        self,
        pixels: List[float],
        width: int,
        height: int,
        flat: List[float],
        time: float = 0.0,
        scale: float = 1.0,
        origin: Tuple[float, float] = (0.0, 0.0),
        layer_size: Optional[Tuple[float, float]] = None,
    ) -> List[float]:
        expected = width * height * 4
        assert len(pixels) == expected
        lw, lh = layer_size if layer_size is not None else (width / scale, height / scale)
        raw = struct.pack(f"<{expected}f", *pixels)
        with open(self.frames_path, "r+b") as f:
            f.seek(0)
            f.write(raw)
            f.truncate(len(raw))
        resp = self.call(
            {
                "op": "render",
                "effect": EFFECT_ID,
                "instance": 1,
                "time": time,
                "frame": {
                    "offset": 0,
                    "width": width,
                    "height": height,
                    "origin": [origin[0], origin[1]],
                    "scale": scale,
                },
                "layer_size": [lw, lh],
                "flat": flat,
                "texts": [],
                "frame_rate": 30.0,
                "frame_range": [0.0, 10.0],
            }
        )
        assert resp.get("op") == "done", f"render failed: {resp}"
        with open(self.frames_path, "rb") as f:
            out_raw = f.read(len(raw))
        return list(struct.unpack(f"<{expected}f", out_raw))


def make_test_card(width: int, height: int) -> List[float]:
    """Gradient + subtle checkerboard + transparent corner notch for alpha-gate test."""
    out = [0.0] * (width * height * 4)
    for y in range(height):
        for x in range(width):
            i = (y * width + x) * 4
            # Small transparent rectangle at top center to verify alpha gating.
            if int(width * 0.44) <= x < int(width * 0.56) and int(height * 0.06) <= y < int(height * 0.18):
                out[i : i + 4] = [0.0, 0.0, 0.0, 0.0]
                continue
            u = x / max(1, width - 1)
            v = y / max(1, height - 1)
            checker = 0.08 if ((x // 24) + (y // 24)) % 2 == 0 else -0.04
            r = max(0.0, min(1.0, 0.18 + 0.65 * u + checker))
            g = max(0.0, min(1.0, 0.25 + 0.55 * (1.0 - v) + checker))
            b = max(0.0, min(1.0, 0.42 + 0.48 * v + checker))
            out[i : i + 4] = [r, g, b, 1.0]
    return out


def save_premul_png(pixels: List[float], width: int, height: int, path: Path) -> None:
    """Saves premultiplied RGBA f32 buffer composited cleanly over dark slate bg as PNG."""
    bg = (0.09, 0.10, 0.13)
    data = bytearray(width * height * 4)
    for p in range(width * height):
        r, g, b, a = pixels[p * 4 : p * 4 + 4]
        a_c = max(0.0, min(1.0, a))
        # Direct RGBA PNG export (unpremultiply safely for visual inspection).
        if a_c > 1e-6:
            sr = max(0.0, min(1.0, r / a_c))
            sg = max(0.0, min(1.0, g / a_c))
            sb = max(0.0, min(1.0, b / a_c))
        else:
            sr = sg = sb = 0.0
        # Show transparent area faintly over checkerboard via RGB alpha blend for easy viewing.
        _ = bg
        data[p * 4] = int(round(sr * 255.0))
        data[p * 4 + 1] = int(round(sg * 255.0))
        data[p * 4 + 2] = int(round(sb * 255.0))
        data[p * 4 + 3] = int(round(a_c * 255.0))
    img = Image.frombytes("RGBA", (width, height), bytes(data))
    path.parent.mkdir(parents=True, exist_ok=True)
    img.save(path)


def validate_manifest(binary: Path, frames_path: Path, lang: str, expected_cat: str, expected_name: str) -> Dict:
    c = HelperClient(binary, lang, frames_path)
    try:
        hello = c.call({"op": "hello", "version": 1, "frames": str(frames_path)})
        assert hello["op"] == "hello" and hello["version"] == 1
        assert hello["name"] == expected_name, f"{lang}: expected name {expected_name}, got {hello['name']}"

        desc = c.call({"op": "describe"})
        assert desc["op"] == "effects" and desc["errors"] == []
        assert len(desc["effects"]) == 1
        eff = desc["effects"][0]
        assert eff["padding"] is False, "padding must be false"

        m = eff["manifest"]
        assert m["api"] == 2
        assert m["id"] == EFFECT_ID
        assert m["category"] == expected_cat, f"{lang}: expected cat {expected_cat}, got {m['category']}"
        assert m["name"] == expected_name
        assert m["description"]

        for p in m["params"]:
            assert p["id"] and p["name"]
            if p["type"] == "slider":
                assert p["min"] <= p["default"] <= p["max"], f"bad slider default for {p['id']}"
                if "sliderMin" in p and "sliderMax" in p:
                    assert p["sliderMin"] <= p["sliderMax"]
            elif p["type"] == "popup":
                opts = p["options"]
                assert len(opts) >= 2
                assert 0 <= p["default"] < len(opts)
        return m
    finally:
        c.close()


def px_at(buf: List[float], w: int, x: int, y: int) -> Tuple[float, float, float, float]:
    i = (y * w + x) * 4
    return (buf[i], buf[i + 1], buf[i + 2], buf[i + 3])


def all_finite(buf: List[float]) -> bool:
    return all(math.isfinite(v) for v in buf)


def mean_alpha(buf: List[float]) -> float:
    n = len(buf) // 4
    return sum(buf[i * 4 + 3] for i in range(n)) / n


def run_functional_tests(binary: Path, frames_path: Path) -> None:
    zh_m = validate_manifest(binary, frames_path, "zh", "MOS 形变", "mos_线性擦除")
    en_m = validate_manifest(binary, frames_path, "en", "MOS Deform", "mos_linearwipe")
    assert len(zh_m["params"]) == len(en_m["params"]) == 12
    for zp, ep in zip(zh_m["params"], en_m["params"]):
        assert zp["id"] == ep["id"] and zp["type"] == ep["type"]
        assert zp.get("group") != ep.get("group") or "group" not in zp
        if zp["type"] == "popup":
            assert len(zp["options"]) == len(ep["options"])
    print("[PASS] hello + describe + zh/en manifest parity (12 params)")

    c = HelperClient(binary, "en", frames_path)
    try:
        c.call({"op": "hello", "version": 1, "frames": str(frames_path)})
        assert c.call({"op": "ping"})["op"] == "pong"
        pad = c.call(
            {
                "op": "padding",
                "effect": EFFECT_ID,
                "instance": 1,
                "time": 0.0,
                "scale": 1.0,
                "layer_size": [320, 180],
                "flat": pack_flat(),
                "texts": [],
            }
        )
        assert pad == {"op": "padding", "pixels": 0}, f"unexpected padding: {pad}"
        print("[PASS] ping + padding==0")

        w, h = 320, 180
        card = make_test_card(w, h)

        # 1. completion = 0 / 35 / 100
        out0 = c.render_image(card, w, h, pack_flat(completion=0.0, angle=45.0, feather=40.0, edge_glow_width=30.0, wave_amp=25.0))
        assert all_finite(out0) and max(abs(a - b) for a, b in zip(out0, card)) < 1e-6, "completion=0 must reveal 100%"

        out35 = c.render_image(card, w, h, pack_flat(completion=35.0, angle=90.0, feather=20.0))
        assert all_finite(out35)
        assert px_at(out35, w, 10, 90)[3] == 0.0 and px_at(out35, w, 300, 90)[3] == 1.0
        save_premul_png(out35, w, h, OUT_DIR / "linearwipe_default_35.png")

        out100 = c.render_image(card, w, h, pack_flat(completion=100.0, angle=137.0, feather=40.0, edge_glow_width=30.0, wave_amp=25.0))
        assert all_finite(out100) and all(v == 0.0 for v in out100), "completion=100 must wipe 100%"
        print("[PASS] completion 0% / 35% / 100% clean endpoints")

        # 2. angles: 0 / 90 / 45
        a0 = c.render_image(card, w, h, pack_flat(completion=50.0, angle=0.0, feather=0.0))
        assert px_at(a0, w, 160, 170)[3] == 0.0 and px_at(a0, w, 60, 10)[3] == 1.0

        a90 = c.render_image(card, w, h, pack_flat(completion=50.0, angle=90.0, feather=0.0))
        assert px_at(a90, w, 10, 90)[3] == 0.0 and px_at(a90, w, 310, 90)[3] == 1.0

        a45 = c.render_image(card, w, h, pack_flat(completion=50.0, angle=45.0, feather=0.0))
        assert px_at(a45, w, 15, 165)[3] == 0.0 and px_at(a45, w, 305, 15)[3] == 1.0
        save_premul_png(a45, w, h, OUT_DIR / "linearwipe_angle_45.png")
        print("[PASS] angles 0° / 90° / 45°")

        # 3. feather
        f0 = c.render_image(card, w, h, pack_flat(completion=50.0, angle=90.0, feather=0.0))
        f40 = c.render_image(card, w, h, pack_flat(completion=50.0, angle=90.0, feather=40.0))
        soft_f0 = sum(1 for x in range(w) if 0.01 < px_at(f0, w, x, 90)[3] < 0.99)
        soft_f40 = sum(1 for x in range(w) if 0.01 < px_at(f40, w, x, 90)[3] < 0.99)
        assert soft_f40 > soft_f0 + 20, f"expected wider feather: {soft_f40} vs {soft_f0}"
        print(f"[PASS] feather ramp ({soft_f0}px -> {soft_f40}px)")

        # 4. edge glow overflow into erased region + alpha gate
        glow = c.render_image(
            card,
            w,
            h,
            pack_flat(
                completion=50.0,
                angle=90.0,
                feather=4.0,
                edge_glow_width=28.0,
                edge_glow_intensity=140.0,
                edge_glow_color=(1.0, 0.72, 0.28, 1.0),
            ),
        )
        assert all_finite(glow)
        gp = px_at(glow, w, 148, 90)
        assert gp[3] > 0.1 and gp[0] > gp[1] > gp[2], f"expected glowing erased edge pixel, got {gp}"
        # Inside transparent notch (y=20, x=158): must remain zero.
        assert px_at(glow, w, 158, 20) == (0.0, 0.0, 0.0, 0.0)
        save_premul_png(glow, w, h, OUT_DIR / "linearwipe_edge_glow.png")
        print("[PASS] edge glow overflow non-zero premul alpha + alpha gate")

        # 5. All 3 wave shapes + time animation
        waves = []
        for idx, label in [(0, "sine"), (1, "triangle"), (2, "jagged")]:
            b0 = c.render_image(
                card,
                w,
                h,
                pack_flat(
                    completion=50.0,
                    angle=90.0,
                    feather=3.0,
                    edge_glow_width=14.0,
                    edge_glow_intensity=120.0,
                    wave_amp=22.0,
                    wave_freq=5.0,
                    wave_speed=1.0,
                    wave_shape=idx,
                ),
                time=0.0,
            )
            bt = c.render_image(
                card,
                w,
                h,
                pack_flat(
                    completion=50.0,
                    angle=90.0,
                    feather=3.0,
                    edge_glow_width=14.0,
                    edge_glow_intensity=120.0,
                    wave_amp=22.0,
                    wave_freq=5.0,
                    wave_speed=1.0,
                    wave_shape=idx,
                ),
                time=0.33,
            )
            assert all_finite(b0) and all_finite(bt)
            assert b0 != bt, f"wave {label} did not animate with time"
            save_premul_png(b0, w, h, OUT_DIR / f"linearwipe_wave_{label}.png")
            waves.append(b0)
        assert waves[0] != waves[1] and waves[0] != waves[2] and waves[1] != waves[2]
        print("[PASS] wave_shape Sine / Triangle / Jagged Noise + time animation")

        # 6. invert
        inv = c.render_image(card, w, h, pack_flat(completion=35.0, angle=90.0, feather=0.0, invert=True))
        nrm = c.render_image(card, w, h, pack_flat(completion=35.0, angle=90.0, feather=0.0, invert=False))
        assert abs(px_at(nrm, w, 20, 90)[3] + px_at(inv, w, 20, 90)[3] - 1.0) < 1e-5
        assert abs(px_at(nrm, w, 280, 90)[3] + px_at(inv, w, 280, 90)[3] - 1.0) < 1e-5
        print("[PASS] invert swaps kept and erased regions")

        # 7. mix=0 bit-exact identity
        mix0 = c.render_image(
            card,
            w,
            h,
            pack_flat(completion=75.0, angle=33.0, edge_glow_width=40.0, wave_amp=30.0, mix=0.0),
        )
        assert struct.pack(f"<{len(card)}f", *mix0) == struct.pack(f"<{len(card)}f", *card)
        print("[PASS] mix=0 bit-exact identity")

        # 8. scale=0.5 preview consistency
        full_s = c.render_image(
            card,
            w,
            h,
            pack_flat(completion=45.0, angle=70.0, feather=24.0, edge_glow_width=18.0, wave_amp=14.0),
            scale=1.0,
            layer_size=(w, h),
        )
        half_card = make_test_card(w // 2, h // 2)
        half_s = c.render_image(
            half_card,
            w // 2,
            h // 2,
            pack_flat(completion=45.0, angle=70.0, feather=24.0, edge_glow_width=18.0, wave_amp=14.0),
            scale=0.5,
            layer_size=(w, h),
        )
        drift = abs(mean_alpha(full_s) - mean_alpha(half_s))
        assert drift < 0.03, f"scale=0.5 alpha drift too high: {drift}"
        print(f"[PASS] scale=0.5 preview consistency (drift={drift:.4f})")

        # 9. NaN / Inf safety
        poison = card[:]
        poison[0] = float("nan")
        poison[1] = float("inf")
        poison[2] = float("-inf")
        poison[3] = 1.0
        poison[4] = 1.0
        poison[7] = float("nan")
        safe = c.render_image(
            poison,
            w,
            h,
            pack_flat(completion=20.0, angle=90.0, feather=10.0, edge_glow_width=16.0),
        )
        assert all_finite(safe), "NaN/Inf leaked into output"
        print("[PASS] NaN/Inf safety")
    finally:
        c.close()


def run_cli_e2e(binary: Path) -> None:
    if not CLI_PATH.is_file():
        raise RuntimeError(f"effectcraft-cli not found at {CLI_PATH}")

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    e2e_base = OUT_DIR / "e2e_linearwipe"
    e2e_png = OUT_DIR / "e2e_linearwipe_00000.png"
    for old in [e2e_png, OUT_DIR / "e2e_linearwipe.png"]:
        if old.exists():
            old.unlink()

    commands = [
        {"command": "comp.new", "params": {"name": "LWTest", "width": 640, "height": 360, "frameRate": 25, "duration": 2.0, "background": [0.08, 0.12, 0.18]}},
        {"command": "layer.newSolid", "params": {"name": "Card", "color": [0.22, 0.68, 0.92], "width": 640, "height": 360}},
        {"command": "effect.apply", "params": {"effect": EFFECT_ID}},
        {
            "command": "prop.set",
            "params": {
                "comp": "LWTest",
                "layer": "Card",
                "path": "effects/#1/completion",
                "value": 42.0,
            },
        },
        {
            "command": "prop.set",
            "params": {
                "comp": "LWTest",
                "layer": "Card",
                "path": "effects/#1/Edge Glow/edge_glow_width",
                "value": 28.0,
            },
        },
        {
            "command": "prop.set",
            "params": {
                "comp": "LWTest",
                "layer": "Card",
                "path": "effects/#1/Wave Edge/wave_amp",
                "value": 24.0,
            },
        },
        {
            "command": "renderQueue.add",
            "params": {
                "comp": "LWTest",
                "format": "png",
                "channels": "rgba",
                "timeSpan": "custom",
                "start": 0.0,
                "end": 0.04,
                "output": str(e2e_base) + ".png",
            },
        },
        {"command": "renderQueue.render", "params": {"wait": True}},
    ]

    env = os.environ.copy()
    env["EFFECTCRAFT_HELPERS"] = "1"
    env["EFFECTCRAFT_HELPER_PATH"] = str(binary)
    env["MOS_LANG"] = "en"

    proc = subprocess.run(
        [str(CLI_PATH), "--empty", "run", "--commands", "-"],
        input="\n".join(json.dumps(c) for c in commands) + "\n",
        text=True,
        capture_output=True,
        env=env,
        timeout=60,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"effectcraft-cli failed (rc={proc.returncode})\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
        )

    actual = e2e_png if e2e_png.is_file() else (OUT_DIR / "e2e_linearwipe.png")
    assert actual.is_file() and actual.stat().st_size > 0, (
        f"E2E PNG missing at {actual}; stdout={proc.stdout}; stderr={proc.stderr}"
    )
    img = Image.open(actual).convert("RGBA")
    assert img.size == (640, 360), f"unexpected E2E PNG size: {img.size}"
    left_px = img.getpixel((40, 180))
    right_px = img.getpixel((600, 180))
    assert left_px != right_px, f"E2E wipe did not change left vs right: {left_px} vs {right_px}"
    # Left side should show comp dark slate background, right side should show cyan solid.
    assert right_px[2] > left_px[2] + 80, f"unexpected E2E colors: left={left_px}, right={right_px}"
    print(f"[PASS] effectcraft-cli E2E render: {actual.name} ({actual.stat().st_size} bytes, left={left_px}, right={right_px})")


def main() -> int:
    if len(sys.argv) != 2:
        print(f"usage: {sys.argv[0]} <path-to-helper-binary>", file=sys.stderr)
        return 2
    binary = Path(sys.argv[1]).resolve()
    if not binary.is_file():
        print(f"binary not found: {binary}", file=sys.stderr)
        return 2

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(suffix=".frames", delete=False) as tf:
        frames_path = Path(tf.name)
    try:
        run_functional_tests(binary, frames_path)
    finally:
        if frames_path.exists():
            frames_path.unlink()

    run_cli_e2e(binary)
    print("[PASS] ALL CHECKS PASSED")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
