"""Original 12-bar score, 120 BPM. Synthesize all voices and percussion."""

import wave

import numpy as np

rate = 48000
mix = np.zeros((24 * rate, 2))
rng = np.random.default_rng(8)


def time(d):
    return np.arange(round(d * rate)) / rate


def add(start, x, pan=0):
    i = round(start * rate)
    if i >= len(mix):
        return
    y = mix[i : i + len(x)]
    y += x[: len(y), None] * np.sqrt([1 - pan, 1 + pan])


def note(start, n, level, pan=0, d=1.7, bass=False):
    t = time(d)
    a = 2 * np.pi * 440 * 2 ** ((n - 69) / 12) * t
    x = np.sin(a + (0.36 if bass else 1.4) * np.sin(2 * a) * np.exp(-12 * t))
    x += 0.20 * np.sin(2.003 * a) + 0.09 * np.sin(3.01 * a)
    x *= (
        np.exp(-4 * t / d)
        * (1 - np.exp(-230 * t))
        * np.minimum(1, (d - t) * 30)
        * level
    )
    add(start, x, pan)
    if not bass:
        add(start + 0.375, x * 0.19, -pan)
        add(start + 0.75, x * 0.075, pan)


chords = [
    [50, 57, 61, 64, 66],
    [49, 56, 59, 64, 68],
    [47, 54, 57, 61, 66],
    [45, 52, 59, 61, 64],
    [50, 57, 61, 64, 69],
    [52, 59, 62, 66, 68],
    [49, 56, 59, 64, 68],
    [47, 54, 57, 61, 66],
    [50, 57, 61, 64, 66],
    [52, 59, 62, 66, 68],
    [45, 52, 56, 59, 61],
    [45, 52, 56, 59, 64],
]
for bar, ch in enumerate(chords):
    s = bar * 2
    for j, n in enumerate(ch):
        note(s + j * 0.028, n, 0.105, (j - 2) * 0.27, 3.6)
    note(s, ch[0] - 12, 0.27, 0, 2.5, True)
    if 1 <= bar < 10:
        note(s + 1.25, ch[0] - 5, 0.18, 0, 0.86, True)
    for j, k in enumerate([[3, 4, 2, 1], [2, 1, 3, 4], [4, 3, 2, 3]][bar % 3]):
        if bar >= 10 and j > 1:
            break
        note(
            s + [0.25, 0.625, 1, 1.75][j],
            ch[k] + 12,
            0.108 if j != 2 else 0.15,
            (-1) ** j * 0.36,
            1.26,
        )
    if bar >= 10:
        continue
    for offset in [0, 1, 1.75] if bar in (3, 5, 6, 7) else [0, 1]:
        t = time(0.42)
        add(
            s + offset,
            0.38
            * np.sin(2 * np.pi * (49 * t + 2.45 * (1 - np.exp(-42 * t))))
            * np.exp(-12 * t),
        )
    for j in range(8):
        t = time(0.09)
        hiss = np.diff(rng.normal(size=len(t) + 1))
        add(
            s + j * 0.25,
            hiss * np.exp(-t * 68) * (0.021 if j % 2 else 0.006),
            0.45 * (-1) ** j,
        )
    for off in [0.5, 1.5]:
        t = time(0.22)
        add(
            s + off,
            (0.089 * rng.normal(size=len(t)) + 0.15 * np.sin(1180 * t))
            * np.exp(-t * 27),
            -0.18,
        )
for end in [2, 3.5, 6.5, 10, 13, 16, 20]:
    t = time(0.82)
    noise = np.convolve(rng.normal(size=len(t)), np.ones(28) / 28, "same")
    add(
        end - 0.82,
        noise * 0.38 * (t / 0.82) ** 3 * np.minimum(1, (0.82 - t) * 24),
        0.15,
    )
for i in range(4):
    delay = int(rate * (0.083 + i * 0.067))
    mix[delay:] += mix[:-delay, ::-1] * (0.083 - 0.01 * i)
mix *= np.clip((24 - time(24)) * 1.14, 0, 1)[:, None]
mix = np.tanh(1.5 * mix)
with wave.open("score.wav", "wb") as f:
    f.setparams((2, 2, rate, 0, "NONE", "NONE"))
    f.writeframes((mix * (21300 / np.max(abs(mix)))).astype("<i2").tobytes())
