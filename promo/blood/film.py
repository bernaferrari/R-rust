"""Render the R in Blood benchmark short, or preview individual seconds."""

import argparse
from functools import lru_cache
from io import BytesIO
import json
from math import cos, sin, pi, ceil
import os
from pathlib import Path
from statistics import median
import subprocess

from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
import numpy as np
import skia as sk

import pulse

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
TEMP = ROOT / "target/blood-film"
TEMP.mkdir(parents=True, exist_ok=True)
FPS, W, H = 30, 1920, 1080
NIGHT, CREAM, PINK, HOT = 0xFF250C19, 0xFFFFF4E5, 0xFFFFADAC, 0xFFFF534B
RED, PLUM, GRAY, RULE = 0xFFCA243B, 0xFF602142, 0xFF764957, 0xFFE2C7BA
GOLD = 0xFFFFD789
surface = sk.Surface(W, H)
c = surface.getCanvas()


def face(filename, weight=None):
    font = TTFont(Path(os.getenv("FONTS", ROOT / "website/node_modules")) / filename)
    if weight:
        font = instantiateVariableFont(font, {"wght": weight})
    buf = BytesIO()
    font.flavor = None
    font.save(buf)
    return sk.Typeface.MakeFromData(sk.Data.MakeWithCopy(buf.getvalue()))


serif = "@fontsource/instrument-serif/files/instrument-serif-latin-400-"
sans = "@fontsource-variable/inter/files/inter-latin-wght-normal.woff2"
faces = [face(serif + s + ".woff2") for s in ("normal", "italic")]
faces += [face(sans, w) for w in (480, 660)]
faces.append(sk.FontMgr.RefDefault().matchFamilyStyle("Menlo", sk.FontStyle.Normal()))


@lru_cache(maxsize=100)
def font(size, style):
    f = sk.Font(faces[style], size)
    f.setSubpixel(True)
    f.setHinting(sk.FontHinting.kNone)
    return f


def sat(x):
    return max(0, min(1, x))


def ease(x):
    x = sat(x)
    return x**3 * (10 - 15 * x + 6 * x * x)


def enter(x):
    return 1 - (1 - sat(x)) ** 4


def mix(a, b, x):
    return a + (b - a) * x


def paint(color, a=1):
    p = sk.Paint(AntiAlias=True, Color=int(color))
    p.setAlphaf(sat(a))
    return p


def text(s, x, y, size, color=NIGHT, style=2, a=1, align=0):
    f = font(size, style)
    w = f.measureText(s)
    left = x - align * w
    if a > 0:
        c.drawString(s, left, y, f, paint(color, a))
    return left + w


def line(x, y, u, v, width, col, a=1):
    p = paint(col, a)
    p.setStrokeWidth(width)
    c.drawLine(x, y, u, v, p)


def dot(x, y, r, col, a=1):
    if r > 0:
        c.drawCircle(x, y, r, paint(col, a))


def top(label, dark=False):
    ink = PINK if dark else RED
    for j in range(3):
        dot(122 + j * 21, 94, 5 + 2 * j, ink)
    text(label, 200, 105, 28, ink, 3)


def normalize(x):
    return x / np.linalg.norm(x, axis=1, keepdims=True)


def knot(t, scale):
    # Parallel rings around a trefoil centerline. Project the lit surface
    # samples back to front, retaining the gaps between individual beads.
    u = np.arange(256)[:, None] * (2 * pi / 256) + t * 0.14
    spine = np.hstack(
        [np.sin(u) + 2 * np.sin(2 * u), np.cos(u) - 2 * np.cos(2 * u), -np.sin(3 * u)]
    )
    tangent = normalize(np.roll(spine, -1, 0) - np.roll(spine, 1, 0))
    n = normalize(np.cross(tangent, [0, 0, 1]))
    b = np.cross(n, tangent)
    v = np.arange(44)[None, :, None] * (2 * pi / 44) + u[:, :, None] * 2 + t * 0.46
    normal = np.cos(v) * n[:, None, :] + np.sin(v) * b[:, None, :]
    xyz = spine[:, None, :] + normal * (0.62 + 0.09 * np.cos(u[:, :, None] * 3 - 2 * t))
    a = 0.24 * sin(t * 0.84) + 0.22
    rot = np.array([[1, 0, 0], [0, cos(a), sin(a)], [0, -sin(a), cos(a)]])
    a = t * 0.22 - 0.35
    rot = rot @ np.array([[cos(a), sin(a), 0], [-sin(a), cos(a), 0], [0, 0, 1]])
    x, y, z = (xyz.reshape(-1, 3) @ rot).T
    normal = normal.reshape(-1, 3) @ rot
    light = np.clip(normal @ [-0.46, -0.64, 0.61], 0, 1)
    key = np.clip(0.26 + 0.145 * z + 0.53 * light + 0.22 * light**8, 0, 1)
    colors = np.array(
        [[77, 11, 41], [177, 22, 54], [249, 49, 58], [255, 115, 98], [255, 220, 181]]
    )
    rgb = np.array(
        [np.interp(key, np.linspace(0, 1, 5), col) for col in colors.T]
    ).astype(np.uint32)
    pixels = 0xFF000000 + (rgb[0] << 16) + (rgb[1] << 8) + rgb[2]
    k = scale * 143 / (1 - z * 0.065)
    x = 1435 + x * k
    y = 540 + y * k
    radii = (0.026 + 0.009 * key) * k
    p = paint(RED)
    for i in z.argsort():
        p.setColor(int(pixels[i]))
        c.drawCircle(x[i], y[i], radii[i], p)


def title(t, end=False):
    c.clear(NIGHT)
    knot(t + 4 * end, 0.86 + 0.12 * (1 - enter(t / 1.65)) + 0.018 * t)
    top("BLOOD  0.0.25", True)
    for j, (msg, x, y, size, style, col) in enumerate(
        [
            ("R", 111, 469, 356, 0, CREAM),
            ("in", 340, 466, 207, 1, CREAM),
            ("Blood", 101, 781, 378, 1, HOT),
        ]
    ):
        a = enter((t + 0.12 - j * 0.105) / 0.92)
        text(msg, x, y + 86 * (1 - a), size, col, style, a)
    a = enter((t - 0.48) / 0.84)
    if end:
        text(
            "github.com/bernaferrari/R-rust/tree/main/blood", 120, 942, 29, CREAM, 4, a
        )
    else:
        text("An R interpreter written in Blood", 120, 938, 46, CREAM, 2, a)


def regression(t, data):
    c.clear(CREAM)
    top("THE MODEL     /     MTCARS")
    wt, mpg = [list(map(float, s.split())) for s in data["data"].splitlines()]
    intercept, slope = map(float, data["cases"][1]["stdout"].split())
    assert len(wt) == len(mpg) == 32
    text("32 cars", 109, 353, 175, NIGHT, 0)
    text("lm(mpg ~ wt, mtcars)", 120, 451, 43, RED, 4, enter((t - 0.25) / 0.65))
    a = enter((t - 3.1) / 0.94)
    text(f"−{abs(slope):.2f}", 105, 727 + 50 * (1 - a), 202, RED, 0, a)
    text("mpg per 1,000 lb of added weight", 120, 811, 39, NIGHT, 2, a)
    text(
        "Blood and GNU R agree to four decimal places.",
        120,
        966,
        32,
        GRAY,
        2,
        enter((t - 4.2) / 0.75),
    )

    def X(w):
        return 936 + (w - 1) * 190

    def Y(m):
        return 747 - (m - 10) * 21

    for m in range(10, 36, 5):
        y = Y(m)
        line(937, y, 1796, y, 2, RULE)
        text(str(m), 908, y + 10, 30, GRAY, 2, 1, 1)
    for w in range(1, 6):
        text(str(w), X(w), 847, 30, GRAY, 2, 1, 0.5)
    text("Miles per gallon", 936, 179, 34, NIGHT, 3)
    text("Weight (1,000 lb)", 1365, 924, 32, NIGHT, 3, 1, 0.5)
    for j, (w, m) in enumerate(zip(wt, mpg)):
        a = enter((t - 0.18 - j * 0.045) / 0.79)
        dot(X(w), mix(747, Y(m), a), a * 12, PLUM, 0.86)
    a = ease((t - 1.97) / 1.6)
    w = mix(1.16, 5.49, a)
    line(X(1.16), Y(intercept + slope * 1.16), X(w), Y(intercept + slope * w), 6, RED)
    if a > 0:
        dot(X(w), Y(intercept + slope * w), 9, RED)


def times(data, index):
    return [
        median(r["cpu_ms"] for r in rows)
        for rows in data["cases"][index]["samples"].values()
    ]


def benchmark(t, data):
    c.clear(CREAM)
    idx = int(t // 6)
    local = t % 6
    top("CLI BENCHMARKS     /     APPLE M2 MAX")
    text("Median CPU time   ·   11 runs", 1800, 105, 31, GRAY, 2, 1, 1)
    titles = [
        "Start R and print 1",
        "One linear model",
        "1,000 fits in one process",
    ]
    code = [
        "cat(1)",
        "lm(mpg ~ wt, mtcars)",
        "for (i in 1:1000) fit <- lm(mpg ~ wt, mtcars)",
    ]
    a = enter(local / 0.68)
    if idx < 2:
        a *= 1 - ease((local - 5.6) / 0.4)
    text(titles[idx], 112, 290 + 30 * (1 - a), 147, NIGHT, 0, a)
    text(code[idx], 120, 380, 40, RED, 4, a)
    prior = times(data, max(0, idx - 1)) if idx else [0, 0]
    current = times(data, idx)

    if idx == 2:
        gain = round(100 * (1 - current[0] / current[1]))
        a = enter((local - 2.6) / 0.84)
        text(f"{gain}% less", 1798, 290 + 40 * (1 - a), 111, RED, 1, a, 1)
        text("CPU time with Blood", 1798, 380, 38, NIGHT, 2, a, 1)

    # The baseline and single fit share a scale. The thousand-fit chart
    # rescales the axis as the bars change length.
    def extent(i):
        peak = max(
            row["cpu_ms"]
            for sample in (data["cases"][:2] if i < 2 else data["cases"][2:])
            for rows in sample["samples"].values()
            for row in rows
        )
        step = 10 if peak < 225 else 25
        return 5 * step * ceil(peak / (step * 5))

    move = ease((local - 0.1) / 1.34)
    limit = mix(extent(idx - 1), extent(idx), move)
    for j in range(6):
        x = 465 + j * 210
        line(x, 479, x, 843, 2, RULE)
        text(f"{round(j * limit / 5)}", x, 895, 30, GRAY, 2, 1, 0.5)
    text("ms", 1574, 895, 30, GRAY)
    for j, (name, shade) in enumerate([("R in Blood", RED), ("GNU R 4.6.2", PLUM)]):
        y = 565 + j * 187
        text(name, 120, y + 16, 48, NIGHT, 3)
        value = mix(prior[j], current[j], move)
        width = 1050 * value / limit
        c.drawRect(sk.Rect.MakeXYWH(465, y - 40, width, 80), paint(shade))
        samples = list(data["cases"][idx]["samples"].values())[j]
        for k, run in enumerate(samples):
            a = enter((local - 1.2 - 0.13 * k) / 0.48)
            if idx < 2:
                a *= 1 - ease((local - 5.55) / 0.45)
            point = 465 + 1050 * run["cpu_ms"] / limit
            dot(mix(465 + width, point, a), y + 68, 9 * a, shade, 0.55)
        text(f"{value:.1f} ms", 501 + width, y + 20, 53, shade, 3)
    text("Each dot is a fresh process. CPU time includes startup.", 120, 997, 34, GRAY)
    for j in range(3):
        dot(1700 + j * 43, 981, 12 if j == idx else 7, RED if j == idx else RULE)


def suite(t):
    c.clear(NIGHT)
    top("CONFORMANCE     /     SHARED R TEST CASES", True)
    a = ease((t - 0.1) / 2.4)
    number = round(1307 * a)
    text(f"{number:,}", 522, 348, 238, CREAM, 0, 1, 1)
    text("of 1,309 matched", 572, 338, 116, PINK, 1)
    for i in range(1309):
        row, col = divmod(i, 77)
        x, y = 124 + col * 22, 444 + row * 22
        shade = HOT if i < 1211 else GOLD if i < 1307 else CREAM
        reveal = enter((t - 0.05 - col * 0.024 - row * 0.015) / 0.49)
        if i >= 1307:
            line(x - 6, y - 6, x + 6, y + 6, 4, CREAM, reveal)
            line(x + 6, y - 6, x - 6, y + 6, 4, CREAM, reveal)
        else:
            wave = 2 * max(
                0, 1 - abs(t - (2.22 if i < 1211 else 3.56) - col * 0.012) / 0.32
            )
            dot(x, y, 3 + 4 * reveal + wave, shade, 0.2 + 0.8 * reveal)
    for i, (x, n, label, col) in enumerate(
        [
            (120, 1211, "byte for byte", HOT),
            (695, 96, "after whitespace cleanup", GOLD),
            (1485, 2, "differed", CREAM),
        ]
    ):
        a = enter((t - 2.0 - i * 1.34) / 0.68)
        dot(x + 10, 897, 10, col, a)
        end = text(f"{n:,}", x + 41, 917, 59, col, 3, a)
        text(label, end + 20, 915, 37, CREAM, 2, a)


def frame(t, data):
    if t < 4:
        title(t)
    elif t < 12:
        regression(t - 4, data)
    elif t < 30:
        benchmark(t - 12, data)
    elif t < 38:
        suite(t - 30)
    else:
        title(t - 38, True)
    for cut in (4, 12, 30, 38):
        if abs(t - cut) < 0.4:
            left = -W + 2 * W * ease((t - cut + 0.4) / 0.8)
            c.drawRect(sk.Rect.MakeXYWH(left, 0, W, H), paint(HOT))
    if t > 41.47:
        c.drawPaint(paint(NIGHT, ease((t - 41.47) / 0.5)))
    return surface.makeImageSnapshot()


def captions(data):
    def comparison(i):
        x, y = times(data, i)
        return f"R in Blood used {x:.1f} ms of CPU time. GNU R used {y:.1f} ms."

    rows = [
        (0, 4, "[Electronic music] R in Blood, an independent R interpreter."),
        (4, 8, "We fit fuel economy against weight for 32 cars in mtcars."),
        (
            8,
            12,
            "Both fits predict 5.34 fewer miles per gallon per extra 1,000 pounds.",
        ),
        (12, 15, "Apple M2 Max. Median of 11 fresh processes, including startup."),
        (15, 18, "Printing 1. " + comparison(0)),
        (18, 24, "One linear model. " + comparison(1)),
        (24, 30, "1,000 fits in a single process. " + comparison(2)),
        (30, 34, "1,307 of 1,309 shared conformance cases matched."),
        (
            34,
            38,
            "1,211 matched byte for byte, 96 after whitespace cleanup. Two differed.",
        ),
        (
            38,
            42,
            "R in Blood. See the blood directory in bernaferrari/R-rust on GitHub.",
        ),
    ]
    body = "WEBVTT\n\n" + "\n\n".join(
        f"00:00:{start:02d}.000 --> 00:00:{end:02d}.000\n{cue}"
        for start, end, cue in rows
    )
    (HERE / "R-in-Blood.vtt").write_text(body + "\n")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("seconds", nargs="*", type=float)
    args = parser.parse_args()
    data = json.loads((HERE / "results.json").read_text())
    if args.seconds:
        for t in args.seconds:
            frame(t, data).resize(
                960, 540, sk.SamplingOptions(sk.FilterMode.kLinear)
            ).save(str(TEMP / f"{t:g}.png"), sk.kPNG)
        return
    captions(data)
    frame(2, data).resize(1280, 720, sk.SamplingOptions(sk.FilterMode.kLinear)).save(
        str(HERE / "Cover.png"), sk.kPNG
    )
    pulse.render(TEMP / "pulse.wav")
    fmt = (
        "rgba" if surface.imageInfo().colorType() == sk.kRGBA_8888_ColorType else "bgra"
    )
    cmd = [
        "ffmpeg",
        "-v",
        "error",
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        fmt,
        "-s",
        "1920x1080",
        "-r",
        str(FPS),
        "-i",
        "-",
        "-i",
        str(TEMP / "pulse.wav"),
        "-i",
        str(HERE / "R-in-Blood.vtt"),
        "-map",
        "0:v",
        "-map",
        "1:a",
        "-map",
        "2:s",
        "-c:s",
        "mov_text",
        "-metadata:s:s:0",
        "language=eng",
        "-disposition:s:0",
        "0",
        "-c:v",
        "libx264",
        "-threads",
        "4",
        "-preset",
        "fast",
        "-crf",
        "16",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-b:a",
        "224k",
        "-metadata",
        "title=R in Blood | A linear regression benchmark",
        "-movflags",
        "+faststart",
        str(HERE / "R-in-Blood.mp4"),
    ]
    with subprocess.Popen(cmd, stdin=subprocess.PIPE) as proc:
        for i in range(pulse.DURATION * FPS):
            if i % 150 == 0:
                print(i // FPS, "seconds", flush=True)
            proc.stdin.write(frame(i / FPS, data).tobytes())
        proc.stdin.close()
        raise SystemExit(proc.wait())


if __name__ == "__main__":
    main()
