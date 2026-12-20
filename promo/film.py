"""Draw the 42-second R.rs film from the sample analyzed by R.rs."""

import argparse
import csv
from statistics import median
from functools import lru_cache
from io import BytesIO
from math import cos, sin
import os
from pathlib import Path
import subprocess

from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
import skia as sk

HERE = Path(__file__).resolve().parent
OUTPUT = HERE.parent / "website/public/film"
FPS, DURATION = 30, 42
PAPER, INK, PINE = 0xFFF9F7EE, 0xFF0A352F, 0xFF156657
MINT, PEACH, ORANGE = 0xFF9DEACC, 0xFFFFB38C, 0xFFE45228
WHITE, DEEP = 0xFFFFFFFF, 0xFF062620
W, H = 1920, 1080
steps, by_day, weeks, comparison = [
    list(map(int, row.split()))
    for row in (HERE / "analysis.txt").read_text().splitlines()
]
before, after, gain = comparison
days = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]


def comparison_stats(name, candidate, reference):
    # Equal weight per task, using each engine's three-run median.
    with (HERE.parent / "docs" / name).open(newline="") as f:
        rows = csv.reader(f)
        next(rows)
        ratios = [float(row[candidate]) / float(row[reference]) for row in rows]
    return round(100 * (1 - median(ratios))), sum(r < 1 for r in ratios), len(ratios)


native = comparison_stats("native-benchmarks.csv", 1, 2)
browser = comparison_stats("webr-benchmarks.csv", 2, 4)
if (native, browser) != ((8, 51, 83), (26, 55, 57)):
    raise ValueError("Update the captions and transcript for new benchmark results")


def face(file):
    root = Path(os.getenv("FONTS", HERE.parent / "website/node_modules"))
    font = TTFont(root / file)
    if "fvar" in font:
        font = instantiateVariableFont(font, {"wght": 560})
    data = BytesIO()
    font.flavor = None
    font.save(data)
    return sk.Typeface.MakeFromData(sk.Data.MakeWithCopy(data.getvalue()))


fonts = [
    face(f"@fontsource/instrument-serif/files/instrument-serif-latin-400-{style}.woff2")
    for style in ("normal", "italic")
]
fonts.append(face("@fontsource-variable/inter/files/inter-latin-wght-normal.woff2"))
surface = sk.Surface(W, H)
c = surface.getCanvas()


def clamp(x):
    return max(0, min(x, 1))


def ease(x):
    u = clamp(x)
    return u**3 * (10 - 15 * u + 6 * u**2)


def enter(x):
    return 1 - (1 - clamp(x)) ** 4


def mix(a, b, u):
    return a + (b - a) * u


def paint(color, a=1):
    p = sk.Paint(Color=color, AntiAlias=True)
    p.setAlphaf(clamp(a))
    return p


@lru_cache(maxsize=80)
def font(style, size):
    f = sk.Font(fonts[style], size)
    f.setSubpixel(True)
    f.setHinting(sk.FontHinting.kNone)
    return f


def text(msg, x, y, size, color=INK, style=0, a=1, align=0.5):
    if a <= 0:
        return
    f = font(style, size)
    c.drawString(msg, x - align * f.measureText(msg), y, f, paint(color, a))


def dot(x, y, r, col, a=1):
    if a > 0 and r > 0:
        c.drawCircle(x, y, r, paint(col, a))


def box(x, y, w, h, r, col, a=1):
    if a > 0:
        c.drawRoundRect(sk.Rect.MakeXYWH(x, y, w, h), r, r, paint(col, a))


def line(points, width, color, a=1):
    if a <= 0:
        return
    p = paint(color, a)
    p.setStyle(sk.Paint.kStroke_Style)
    p.setStrokeWidth(width)
    p.setStrokeCap(sk.Paint.kRound_Cap)
    p.setStrokeJoin(sk.Paint.kRound_Join)
    path = sk.Path()
    path.addPoly(points, False)
    c.drawPath(path, p)


def trace(points, u, width, col, a=1, tip=0):
    # The leading point moves continuously, even between weekly observations.
    if u <= 0:
        return
    pos = clamp(u) * (len(points) - 1)
    i = min(int(pos), len(points) - 2)
    last = tuple(mix(x, y, pos - i) for x, y in zip(points[i], points[i + 1]))
    line(points[: i + 1] + [last], width, col, a)
    dot(*last, tip, col, a)


def wordmark(x, y, size, color, accent, a=1):
    f = font(0, size)
    x -= f.measureText("R.rs") / 2
    for ch in "R.rs":
        text(ch, x, y, size, accent if ch == "." else color, 0, a, 0)
        x += f.measureText(ch)


def strands(t, a, center=730):
    for side in (-1, 1):
        for i in range(24):
            v = i / 23
            phase = 0.67 * t + v * 2.4 + side
            points = [
                (
                    960
                    + side
                    * (
                        center
                        + (v - 0.5) * 357
                        + 83 * sin(0.0045 * y + phase)
                        + 25 * sin(0.009 * y - phase * 0.77)
                    ),
                    y,
                )
                for y in range(-12, 1100, 10)
            ]
            line(
                points,
                5 if i == 10 else 2,
                PEACH if i == 10 else MINT,
                a * (0.96 if i == 10 else 0.42),
            )


def chart(x, y, w, h):
    return [
        (x + w * (i + 0.5) / 12, y + h * (12000 - v) / 9000)
        for i, v in enumerate(weeks)
    ]


def shell(x, y, w, h, r, a):
    for n in range(1, 13):
        box(x - 2 * n, y + 17 - 2 * n, w + 4 * n, h + 4 * n, r + 2 * n, INK, 0.007 * a)
    box(x - 2, y - 2, w + 4, h + 4, r + 2, INK, 0.18 * a)
    box(x, y, w, h, r, WHITE, a)


def platforms(t):
    # First the title is flanked by 84 observations. Each travels to its
    # actual position in the browser plot. The phone uses the very same data.
    turn = ease((t - 3.15) / 0.95)
    a = enter((t + 0.3) / 1.1) * (1 - turn)
    wordmark(960, 568 + 54 * (1 - a) - 60 * turn, 344, INK, ORANGE, a)
    b = enter((t - 0.29) / 0.88) * (1 - turn)
    text("R, written in Rust.", 960, 738 + 44 * (1 - b) - 44 * turn, 116, PINE, 1, b)
    browser = enter((t - 3.68) / 1.05)
    phone = enter((t - 5.24) / 1.08)
    left = 708
    bx, by, bw, bh = 239, 456, 922, 336
    if browser:
        c.save()
        c.translate(0, (1 - browser) * 70)
        text("In the browser", left, 187, 112, INK, 0, browser)
        text("WebAssembly", left, 261, 48, PINE, 2, browser)
        shell(126, 345, 1164, 593, 34, browser)
        for i, color in enumerate([ORANGE, 0xFFF0B75F, 0xFF5DB299]):
            dot(179 + i * 33, 396, 10, color, browser)
        box(359, 370, 708, 52, 26, PINE, 0.07 * browser)
        wordmark(left, 412, 45, INK, ORANGE, browser)
        for v in (4000, 8000, 12000):
            y = by + bh * (12000 - v) / 9000
            line([(bx, y), (bx + bw, y)], 2, PINE, 0.13 * browser)
            text(f"{v // 1000}k", bx - 22, y + 9, 24, PINE, 2, 0.86 * browser, 1)
        text("Daily steps", bx, 875, 34, INK, 2, browser, 0)
        line([(813, 864), (863, 864)], 7, ORANGE, browser)
        text("Weekly average", 885, 875, 34, INK, 2, browser, 0)
        c.restore()
    if phone:
        c.save()
        c.translate(0, 100 * (1 - phone))
        text("On Android", 1556, 187, 112, INK, 0, phone)
        text("Native Rust", 1556, 261, 48, PINE, 2, phone)
        shell(1370, 311, 372, 688, 54, phone)
        box(1370, 311, 372, 688, 54, DEEP, phone)
        box(1381, 322, 350, 666, 45, INK, phone)
        dot(1556, 349, 10, 0xFF00120F, phone)
        wordmark(1556, 449, 74, PAPER, PEACH, phone)
        text("Daily steps", 1556, 529, 35, PAPER, 2, phone)
        for k in range(3):
            line([(1417, 576 + 101 * k), (1695, 576 + 101 * k)], 2, MINT, 0.16 * phone)
        for i, v in enumerate(steps):
            dot(
                1417 + 278 * (i + 0.5) / 84,
                576 + 229 * (12000 - v) / 9000,
                3.8,
                MINT,
                0.65 * phone,
            )
        trace(chart(1417, 576, 278, 229), ease((t - 6.02) / 2.13), 6, PEACH, phone, 7)
        text("12 weeks", 1556, 892, 32, MINT, 2, phone)
        box(1498, 960, 116, 6, 3, PAPER, 0.75 * phone)
        c.restore()
    for i, v in enumerate(steps):
        side = -1 if i < 42 else 1
        f = (i % 42) / 41
        ang = (f - 0.5) * 2.76
        pos = ease((t - 3.05 - i * 0.009) / 1.33)
        radius = 820 - 247 * (1 - cos(ang)) + 41 * sin(ang * 3 + t * 1.65)
        x = mix(960 + side * radius, bx + bw * (i + 0.5) / 84, pos)
        y = mix(540 + 502 * sin(ang), by + bh * (12000 - v) / 9000, pos)
        size = mix(7 + 6 * cos(t * 1.9 + 3 * ang) ** 2, 7, pos)
        dot(
            x,
            y,
            size,
            PINE,
            enter((t + 0.1 - abs(0.5 - f) * 0.72) / 0.7) * (0.28 + 0.43 * f),
        )
    trace(chart(bx, by, bw, bh), ease((t - 5.15) / 2.4), 10, ORANGE, 1, 13)
    if t > 9:
        # Expand the last data point into the background of the next scene.
        dot(*chart(bx, by, bw, bh)[-1], 1430 * ease((t - 9.14) / 0.86), INK)


def benchmarks(t):
    u = t - 10
    c.clear(INK)
    a = enter(u / 0.77)
    text("R.rs performance", 960, 184 + 48 * (1 - a), 128, PAPER, 0, a)
    line([(960, 296), (960, 296 + 515 * ease((u - 0.35) / 0.86))], 2, MINT, 0.3 * a)
    for i, (platform, ref, (pct, wins, total), color) in enumerate(
        [("Native", "GNU R", native, MINT), ("Browser", "webR", browser, PEACH)]
    ):
        x = 520 + i * 880
        v = u - 0.42 - i * 0.84
        show = enter(v / 0.84)
        text(platform, x, 338 + (1 - show) * 36, 49, PAPER, 2, show)
        text(f"{pct}%", x, 562 + (1 - show) * 78, 243, color, 0, show)
        text(f"less time than {ref}", x, 651 + (1 - show) * 42, 58, PAPER, 2, show)
        # Each mark represents a task. The colored marks count lower medians.
        sweep = ease((v - 0.32) / 1.58)
        for k in range(total):
            w = 638 / total
            lit = clamp(sweep * wins - k)
            box(x - 319 + k * w, 720, w * 0.67, 42, 3, PAPER, 0.19 * show)
            box(x - 319 + k * w, 720, w * 0.67, 42, 3, color, lit * show)
        text(
            f"Faster on {wins} of {total} tasks",
            x,
            835,
            46,
            color,
            2,
            enter((v - 0.86) / 0.7),
        )
    text(
        "Median time saved per task   ·   3 runs   ·   Apple M2 Max",
        960,
        989,
        36,
        PAPER,
        2,
        0.8 * enter((u - 0.91) / 0.65),
    )


def safety(t):
    # A grid of 256 cells illustrates the WebAssembly linear memory ceiling.
    u = t - 18
    c.clear(PAPER)
    a = enter((u + 0.12) / 0.72)
    text("Memory safety", 119, 307 + 40 * (1 - a), 151, INK, 0, a, 0)
    text("in Rust.", 119, 459 + 40 * (1 - a), 155, PINE, 1, a, 0)
    for i, st in enumerate(
        [
            "The core forbids unsafe Rust.",
            "Rust catches errors like reading",
            "memory after it’s freed.",
        ]
    ):
        f = enter((u - 0.32 - 0.12 * i) / 0.86)
        text(st, 125, 592 + i * 67 + 35 * (1 - f), 51, INK, 2, f, 0)
    text(
        "Untrusted scripts still need isolation.",
        125,
        910,
        40,
        PINE,
        2,
        enter((u - 1.75) / 0.88),
        0,
    )
    for row in range(16):
        for col in range(16):
            v = enter((u + 0.18 - 0.05 * (row + col)) / 0.73)
            shade = (PINE, 0xFF3D9680, 0xFF76C1A9, 0xFFADDCC6)[
                min(3, int(2 + 1.4 * sin(u * 1.3 + row * 0.35 - col * 0.22)))
            ]
            r = v * 14.6
            box(1168 + col * 37 - r, 153 + row * 37 - r, 2 * r, 2 * r, 7, shade, v)
    b = enter((u - 0.98) / 0.72)
    text("256 MiB", 1446, 827 + 30 * (1 - b), 99, INK, 0, b)
    text("Wasm linear memory limit", 1446, 900 + 30 * (1 - b), 39, PINE, 2, b)


def premise(t):
    u = t - 24
    c.clear(INK)
    r = 1 - ease((u - 5.02) / 0.55)
    strands(u, enter((u + 0.19) / 1.25) * r, 1080 - 118 * enter((u + 0.19) / 1.25))
    for i, (st, h, k, col) in enumerate(
        [
            ("Your data can stay", 152, 0, PAPER),
            ("on your phone.", 162, 1, PEACH),
        ]
    ):
        a = enter((u - 0.31 * i) / 0.85)
        text(st, 960, 419 + i * 174 + 65 * (1 - a) - 62 * (1 - r), h, col, k, a * r)
    a = enter((u - 1.48) / 0.84)
    for i, st in enumerate(
        [
            "A local AI agent could use R instead of",
            "JavaScript to analyze data and draw charts.",
        ]
    ):
        text(st, 960, 738 + 65 * i + 35 * (1 - a), 46, MINT, 2, a * r)


def arrow(x, y, col, a):
    line([(x, y + 26), (x + 28, y - 2)], 5, col, a)
    line([(x + 5, y - 2), (x + 28, y - 2), (x + 28, y + 21)], 5, col, a)


def analysis(t):
    u = t - 30
    change = ease((u - 1.91) / 0.68)
    arrive = enter((u + 0.42) / 0.85)
    text("On-device AI concept", 125, 164 + 26 * (1 - arrive), 39, MINT, 2, arrive, 0)
    for i, st in enumerate(["Am I walking", "more lately?"]):
        a = enter((u + 0.11 - 0.15 * i) / 0.84)
        text(st, 120, 365 + i * 132 + 44 * (1 - a), 125, PAPER, i, a, 0)
    answer = enter((u - 4.21) / 0.91)
    text(f"{gain}% more", 118, 778 + 48 * (1 - answer), 153, PEACH, 0, answer, 0)
    text("steps per day", 125, 866 + 34 * (1 - answer), 43, MINT, 2, answer, 0)
    # Calendar cells for each week converge on that week's mean.
    base = 1050
    top = 315
    points = [(base + 64 * i, 770 - (v - 5700) * 0.155) for i, v in enumerate(weeks)]
    calendar = arrive * (1 - change)
    text("12 weeks of daily steps", 1366, 219, 46, PAPER, 2, calendar)
    for i, day in enumerate(days):
        y = top + 72 * i
        text(day[:3], 986, y + 12, 34, MINT, 2, calendar, 1)
    text("Week 1", 1023, 858, 30, MINT, 2, calendar, 0)
    text("Week 12", 1781, 858, 30, MINT, 2, calendar, 1)
    palette = [
        0xFF24564D,
        0xFF2A7261,
        0xFF378D76,
        0xFF54B399,
        0xFF80D7B8,
        0xFFA9EACF,
        0xFFD6F6DC,
    ]
    for i, v in enumerate(steps):
        col, row = divmod(i, 7)
        intro = enter((u + 0.08 - col * 0.083 - row * 0.038) / 0.68)
        merge = ease((u - 1.86 - col * 0.036) / 1.04)
        x, y = points[col]
        y = mix(top + row * 72 + 45 * (1 - intro), y, merge)
        r = mix(26, 7, merge) * intro
        color = palette[min(6, (v - 3500) // 1150)]
        box(
            x - r,
            y - r,
            2 * r,
            2 * r,
            8,
            color,
            intro * (1 - merge),
        )
        dot(x, y, 7, MINT, merge * 0.21)
    # The comparison is between complete four-week periods.
    v = enter((u - 2.58) / 0.65)
    text("Daily steps by week", 1380, 219 + 23 * (1 - v), 46, PAPER, 2, v)
    for level in (6000, 7000, 8000):
        y = 770 - (level - 5700) * 0.155
        text(f"{level:,}", 998, y + 10, 30, MINT, 2, v, 1)
        line([(1030, y), (1774, y)], 2, MINT, 0.21 * v)
    progress = ease((u - 2.73) / 1.64)
    trace(points, progress, 8, PEACH, v, 12)
    for i, (x, y) in enumerate(points):
        a = enter((progress * 11 - i + 0.22) / 0.42) * v
        dot(x, y, 11, PEACH, a)
        dot(x, y, 5, INK, a)
    for i, (val, name) in enumerate(
        [(before, "Previous 4 weeks"), (after, "Last 4 weeks")]
    ):
        a = enter((u - 3.69 - 0.38 * i) / 0.63)
        x = 1166 + 420 * i
        text(f"{val:,}", x, 874 + 30 * (1 - a), 76, PEACH if i else PAPER, 2, a)
        text(name, x, 936 + 30 * (1 - a), 31, MINT, 2, a)
    arrow(1359, 836, PEACH, answer)
    text("Illustrative data", 125, 1003, 28, MINT, 2, arrive * 0.7, 0)


def closing(t):
    u = t - 38
    c.clear(INK)
    strands(t, enter((u + 0.58) / 1.15), 920 - 96 * ease(u / 2.5))
    a = enter((u + 0.06) / 0.95)
    wordmark(960, 530 + 55 * (1 - a), 312, PAPER, PEACH, a)
    b = enter((u - 0.34) / 0.76)
    text("R in Rust. On your device.", 960, 687 + 40 * (1 - b), 91, PEACH, 1, b)
    text(
        "github.com/bernaferrari/R-rust", 960, 819, 40, MINT, 2, enter((u - 0.75) / 0.7)
    )


def frame(t):
    c.clear(PAPER)
    if t < 10:
        platforms(t)
    if 10 <= t < 18:
        benchmarks(t)
    if 17.29 < t < 24:
        c.save()
        c.clipRect(sk.Rect.MakeXYWH(0, H * (1 - ease((t - 17.29) / 0.71)), W, H))
        safety(t)
        c.restore()
    if 23.32 < t < 30:
        c.save()
        c.clipRect(sk.Rect.MakeWH(W, H * ease((t - 23.32) / 0.68)))
        premise(t)
        c.restore()
    if 29.58 < t < 38:
        if t >= 30:
            c.clear(INK)
        analysis(t)
    if 37.24 < t < 38:
        box(0, 0, W, H, 0, INK, ease((t - 37.24) / 0.76))
    if 37.42 < t < 38:
        strands(t, enter((t - 37.42) / 1.15), 920)
    if t >= 38:
        closing(t)
    return surface.makeImageSnapshot()


def cover():
    # Leave space for the player's accessible play button below the title.
    c.clear(INK)
    strands(30, 1, 830)
    wordmark(960, 462, 340, PAPER, PEACH)
    text("R in Rust. On your device.", 960, 627, 93, PEACH, 1)
    surface.makeImageSnapshot().save(str(OUTPUT / "Cover.png"), sk.kPNG)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("times", nargs="*", type=float)
    args = parser.parse_args()
    if args.times:
        dest = HERE.parent / "target/promo"
        dest.mkdir(parents=True, exist_ok=True)
        for t in args.times:
            frame(t).resize(800, 450).save(str(dest / f"{t:g}.png"), sk.kPNG)
    else:
        cover()
        fmt = (
            "rgba"
            if surface.imageInfo().colorType() == sk.kRGBA_8888_ColorType
            else "bgra"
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
            "score.wav",
            "-i",
            str(OUTPUT / "R-rust.vtt"),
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
            "title=R.rs — R in Rust. On your device.",
            "-metadata",
            "comment=R in pure Rust for WebAssembly and native Android. A future local AI use case, illustrated with sample data.",
            "-movflags",
            "+faststart",
            str(OUTPUT / "R-rust.mp4"),
        ]
        with subprocess.Popen(cmd, cwd=HERE, stdin=subprocess.PIPE) as process:
            for i in range(DURATION * FPS):
                process.stdin.write(frame(i / FPS).tobytes())
            process.stdin.close()
            raise SystemExit(process.wait())
