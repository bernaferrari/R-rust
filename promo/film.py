"""Render from this directory with Python 3.12, FFmpeg and the website fonts."""

import math
import os
import subprocess
import sys
from io import BytesIO
from pathlib import Path

import numpy as np
import skia as s
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

fps = 30
paper, ink, pine, orange, mint, peach = (
    0xFFF8F6EF,
    0xFF103D35,
    0xFF146357,
    0xFFD7522E,
    0xFFA7E4C9,
    0xFFFF966C,
)


def face(file):
    f = TTFont(Path(os.getenv("FONTS", "../website/node_modules")) / file)
    if "fvar" in f:
        f = instantiateVariableFont(f, {"wght": 580})
    data = BytesIO()
    f.flavor = None
    f.save(data)
    return s.Typeface.MakeFromData(s.Data.MakeWithCopy(data.getvalue()))


fonts = [
    face(
        "@fontsource/instrument-serif/files/instrument-serif-latin-400-"
        + style
        + ".woff2"
    )
    for style in ["normal", "italic"]
]
fonts.append(face("@fontsource-variable/inter/files/inter-latin-wght-normal.woff2"))
screen = s.Image.open("editor.png")
values, fit = np.loadtxt("signal.txt").reshape(2, 80)
paths = np.loadtxt("walks.txt")
surf = s.Surface(1920, 1080)
c = surf.getCanvas()


def clamp(v):
    return min(1, max(0, v))


def ease(v):
    u = clamp(v)
    return u * u * u * (10 - 15 * u + 6 * u * u)


def out(v):
    return 1 - (1 - clamp(v)) ** 4


def paint(col, a=1):
    p = s.Paint(Color=col, AntiAlias=True)
    p.setAlphaf(clamp(a))
    return p


def text(st, x, y, h, col=ink, k=0, a=1, align=0.5):
    f = s.Font(fonts[k], h)
    f.setSubpixel(True)
    f.setHinting(s.FontHinting.kNone)
    c.drawString(st, x - align * f.measureText(st), y, f, paint(col, a))


def dot(x, y, r, col, a=1):
    c.drawCircle(x, y, r, paint(col, a))


def line(points, w, col, a=1):
    p = paint(col, a)
    p.setStyle(s.Paint.kStroke_Style)
    p.setStrokeWidth(w)
    p.setStrokeCap(s.Paint.kRound_Cap)
    p.setStrokeJoin(s.Paint.kRound_Join)
    q = s.Path()
    q.addPoly(points, False)
    c.drawPath(q, p)


def box(x, y, w, h, r, col, a=1):
    c.drawRoundRect(s.Rect.MakeXYWH(x, y, w, h), r, r, paint(col, a))


def waves(t, amount):
    for i in range(36):
        v = i / 35
        pts = [
            (
                x,
                540
                + amount
                * (
                    430 * (2 * v - 1)
                    + 180 * math.sin(x * 0.004 + t * 1.6 + v * 4)
                    + 100 * math.sin(x * 0.006 - t + v * 3)
                ),
            )
            for x in range(-10, 1940, 10)
        ]
        for side in [-1, 1]:
            ribbon = [
                (
                    960
                    + side
                    * (
                        717
                        + 400 * (v - 0.5)
                        + 144 * math.sin(y * 0.004 + t * 1.22 + v * 2.1 + side)
                        + 36 * math.sin(y * 0.009 - t)
                    ),
                    y,
                )
                for y in range(-10, 1100, 7)
            ]
            if amount > 1:
                line(
                    ribbon,
                    6 if i == 17 else 2,
                    peach if i == 17 else mint,
                    (0.96 if i == 17 else 0.59) * (amount - 1) / 2.7,
                )
        line(
            pts,
            4 if i == 17 else 2,
            peach if i == 17 else mint,
            (0.94 if i == 17 else 0.48) * (1 - (amount - 1) / 2.7),
        )


def opening(t):
    zoom = ease((t - 5.78) / 1.04)
    # Introduce the product before demonstrating a plot.
    leave = ease((t - 1.96) / 0.65)
    intro = out((t + 0.25) / 0.92)
    text(
        "rove.",
        960,
        543 + 55 * (1 - intro) - 88 * leave,
        330,
        ink,
        0,
        intro * (1 - leave),
    )
    subtitle = out((t - 0.22) / 0.68)
    text(
        "A playground for R.",
        960,
        700 + 45 * (1 - subtitle) - 70 * leave,
        106,
        pine,
        1,
        subtitle * (1 - leave),
    )
    fade = 1 - ease((t - 5.75) / 0.47)
    a = out((t - 2.38) / 0.77) * fade
    text("Turn data into plots.", 960, 216 + 58 * (1 - a), 163, ink, 1, a)
    code = out((t - 2.15) / 0.48) * fade
    add_line = ease((t - 3.25) / 0.53)
    text("plot(x, y)", 960, 960 + 34 * (1 - code) - 36 * add_line, 50, pine, 2, code)
    text(
        "lines(x, predict(fit))",
        960,
        994 + 26 * (1 - add_line),
        50,
        orange,
        2,
        code * add_line,
    )
    # Register the full-frame curve to the plot inside the captured editor.
    scale = 0.57 + 0.014 * clamp((t - 6.8) / 3)
    left = 960 - 1280 * scale
    top = 606 - 770 * scale
    if zoom:
        c.save()
        c.translate(
            960 * (1 - zoom) + (left + 1892.5 * scale) * zoom,
            563 * (1 - zoom) + (top + 918 * scale) * zoom,
        )
        c.scale(1610 / 803 * (1 - zoom) + scale * zoom, 1 - zoom + scale * zoom)
        c.translate(-1892.5, -918)
        rect = s.Rect.MakeWH(2560, 1540)
        shade = ease((zoom - 0.68) * 3.125)
        for i in range(1, 22):
            box(
                -i * 2,
                12 - i * 2,
                2560 + 4 * i,
                1540 + 4 * i,
                30 + i * 2,
                ink,
                0.006 * shade**5,
            )
        box(-2, -2, 2564, 1544, 32, ink, 0.19 * shade**5)
        c.clipRRect(s.RRect.MakeRectXY(rect, 30, 30), True)
        c.drawImage(
            screen, 0, 0, s.SamplingOptions(s.FilterMode.kLinear), paint(paper, shade)
        )
        c.restore()

    def xy(i, y):
        return (
            (155 + 1610 * i / 79) * (1 - zoom)
            + (left + (1491 + 803 * i / 79) * scale) * zoom,
            (563 - 175 * y) * (1 - zoom) + (top + (918 - 175 * y) * scale) * zoom,
        )

    for i, val in enumerate(values):
        phase = i / 79
        u = out((t + 0.17 - abs(phase - 0.5) * 0.7) / 0.86)
        d = ease((t - 2.09 - 0.54 * phase) / 0.91)
        x, y = xy(i, val)
        # Two dotted arcs flank the title, then sweep into the scatterplot.
        side = -1 if i < 40 else 1
        angle = (i % 40 / 39 - 0.5) * 2.65
        start_x = 960 + side * (
            875 - 235 * (1 - math.cos(angle)) + 34 * math.sin(t * 2 + angle * 3)
        )
        start_y = 540 + 510 * math.sin(angle)
        dot(
            (1 - d) * start_x + d * x,
            (1 - d) * start_y + d * y,
            (6 + 5 * math.cos(angle * 2 + t * 1.8) ** 2) * (1 - d)
            + 10 * d * (1 - 0.75 * zoom),
            pine,
            u * (0.32 + 0.25 * d) * (1 - zoom**3),
        )
    progress = ease((t - 3.32) / 1.93) * 79
    if progress > 0 and zoom < 1:
        pts = [xy(i, fit[i]) for i in range(int(progress) + 1)]
        pts.append(xy(progress, np.interp(progress, np.arange(80), fit)))
        line(pts, 10 - 7 * zoom, orange, 1 - zoom**4)
        dot(*pts[-1], 17, orange, 1 - ease((t - 5.04) / 0.42))
    if t > 6:
        u = out((t - 6.71) / 0.7)
        text("Run R in your browser.", 960, 116 + 45 * (1 - u), 94, ink, 0, u)


def demo(t):
    c.clear(ink)
    u = t - 10
    change = ease((u - 2.61) / 0.68)
    for j, (a, b, cap) in enumerate(
        [
            ("Simulate", "futures.", "70 random walks"),
            ("Spot", "correlations.", "4 variables"),
        ]
    ):
        v = out((u + 0.16 - j * 3) / 0.72)
        alpha = v * (1 - change if j == 0 else 1)
        x = 140 + 85 * (1 - v)
        text(a, x, 465, 157, paper, 0, alpha, 0)
        text(b, x, 625, 157, peach, 1, alpha, 0)
        text(cap, x, 737, 37, mint, 2, alpha, 0)
    if change < 1:
        for i, path in enumerate(paths):
            d = 80 * ease((u + 0.2 - i * 0.009) / 1.74)
            pts = [(933 + k * 10.8, 759 - y * 8) for k, y in enumerate(path) if k <= d]
            pts.append((933 + d * 10.8, 759 - np.interp(d, range(81), path) * 8))
            line(pts, 2, mint, 0.36 * (1 - change))
        d = ease((u - 0.56) / 1.36) * (1 - change)
        line([(933, 759), (933 + 864 * d, 759 - 224 * d)], 7, peach)
    if u > 2.73:
        names = ["Sun", "Water", "Growth", "Stress"]
        matrix = [
            [1, 0.05, 0.67, -0.07],
            [0.05, 1, 0.5, -0.8],
            [0.67, 0.5, 1, -0.44],
            [-0.07, -0.8, -0.44, 1],
        ]
        colors = [pine, 0xFF5EAA94, 0xFF97CEBA, paper, 0xFFF4C1AE, 0xFFDB715B]
        for i, name in enumerate(names):
            text(name, 1150 + i * 182, 158, 29, paper, 2, change)
            text(name, 1030, 285 + i * 182, 29, paper, 2, change, 1)
            for j, val in enumerate(matrix[i]):
                v = out((u - 2.78 - 0.092 * (i + j)) / 0.72)
                x, y = 1150 + j * 182, 275 + i * 182 + 65 * (1 - v)
                k = np.searchsorted([-0.6, -0.2, 0.2, 0.6, 0.9], val)
                box(x - 85, y - 85, 170, 170, 12, colors[5 - k], v)
                text(str(val), x, y + 14, 39, paper if k in (0, 5) else ink, 2, v)


def frame(t):
    c.clear(paper)
    if t < 10.32:
        opening(t)
    if 9.5 < t < 16.5:
        c.save()
        c.clipRect(s.Rect.MakeXYWH(0, 1080 * (1 - ease((t - 9.5) / 0.75)), 1920, 1080))
        demo(t)
        c.restore()
    if t > 15.58:
        c.save()
        c.clipRect(s.Rect.MakeWH(1920, 1080 * ease((t - 15.58) / 0.78)))
        c.clear(paper)
        for i, msg in enumerate(["R at heart.", "Rust underneath."]):
            a = out((t - 15.95 - i * 0.86) / 0.77)
            text(msg, 960, 492 + i * 211 + 75 * (1 - a), 212, [ink, orange][i], i, a)
        c.restore()
    if t > 19:
        u = ease((t - 19) / 1.06)
        c.save()
        c.clipRect(s.Rect.MakeXYWH(0, 540 - 541 * u, 1920, 1082 * u))
        c.clear(ink)
        waves(t, 1 + ease((t - 19.76) / 1.2) * 2.7)
        c.restore()
        v = out((t - 19.79) / 0.93)
        if v:
            dot(960, 540, 415 * v, ink)
            text("rove.", 960, 549 + 80 * (1 - v), 342, paper, 0, v)
            text(
                "R belongs everywhere.", 960, 695, 82, peach, 1, out((t - 20.35) / 0.74)
            )
            text(
                "github.com/bernaferrari/R-rust",
                960,
                825,
                33,
                mint,
                2,
                out((t - 20.83) / 0.65),
            )
    return surf.makeImageSnapshot()


if __name__ == "__main__":
    if len(sys.argv) > 1:
        for t in sys.argv[1:]:
            frame(float(t)).resize(640, 360).save("/tmp/f" + t + ".png", s.kPNG)
    else:
        with subprocess.Popen(
            [
                "ffmpeg",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba"
                if surf.imageInfo().colorType() == s.kRGBA_8888_ColorType
                else "bgra",
                "-s",
                "1920x1080",
                "-r",
                "30",
                "-i",
                "-",
                "-i",
                "score.wav",
                "-c:v",
                "libx264",
                "-preset",
                "fast",
                "-crf",
                "15",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "256k",
                "-movflags",
                "+faststart",
                "Rove.mp4",
            ],
            stdin=subprocess.PIPE,
        ) as proc:
            for i in range(24 * fps):
                proc.stdin.write(frame(i / fps).tobytes())
            proc.stdin.close()
            sys.exit(proc.wait())
