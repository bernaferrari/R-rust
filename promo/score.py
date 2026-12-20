"""Twelve Weeks. An original chamber score for the 42-second R.rs film."""

from pathlib import Path
import wave

import numpy as np

HERE = Path(__file__).resolve().parent
RATE = 48000
TAU = 2 * np.pi
rng = np.random.default_rng(2112)
mix = np.zeros((42 * RATE, 2))
room = np.zeros_like(mix)
weeks = np.fromstring((HERE / "analysis.txt").read_text().splitlines()[2], sep=" ")
# Map the twelve weekly means onto a D minor scale, low C to high D.
scale = np.array([60, 62, 64, 65, 67, 69, 70, 72, 74])
theme = scale[np.searchsorted([6200, 6480, 6750, 6900, 7250, 7600, 7780, 8100], weeks)]


def clock(duration):
    return np.arange(round(RATE * duration)) / RATE


def hz(note):
    return 440 * 2 ** ((note - 69) / 12)


def put(start, sound, gain, pan, send):
    i = round(start * RATE)
    dry = mix[i : i + len(sound)]
    stereo = sound[: len(dry), None] * gain * np.sqrt([1 - pan, 1 + pan])
    dry += stereo
    room[i : i + len(dry)] += send * stereo


def grain(t, low, high):
    # Restrict the spectrum of each hammer, bow or footstep independently.
    f = np.fft.rfftfreq(len(t), 1 / RATE)
    band = np.exp(-((f / high) ** 2)) - np.exp(-((f / low) ** 2))
    x = np.fft.irfft(np.fft.rfft(rng.standard_normal(len(t))) * band, n=len(t))
    return x / x.std()


# Optional local GarageBand instrument. These offsets (centiseconds) address
# the softer velocity layer in Apple's 2013 stereo bank. No bank is bundled.
PIANO = Path(
    "/Library/Application Support/Logic/EXS Factory Samples/01 Acoustic Pianos/Steinway Piano_consolidated.caf"
)
starts = {
    36: 89065,
    39: 13497,
    42: 89473,
    45: 89882,
    48: 19423,
    51: 90599,
    54: 91008,
    57: 91317,
    60: 91626,
    63: 91934,
    66: 92236,
    69: 92638,
    72: 92940,
    75: 93242,
    78: 93544,
    81: 93845,
    84: 94148,
    87: 94449,
}
bank = None
if PIANO.is_file() and PIANO.stat().st_size == 183959552:
    bank = np.memmap(PIANO, dtype=">i2", mode="r", offset=4096).reshape(-1, 2)


def felt(n, t):
    base = min(starts, key=lambda k: abs(n - k))
    pos = 44100 * t * hz(n - 0.064) / hz(base)
    i = (starts[base] - 1) * 441
    mono = bank[i : i + round(44100 * 2.89)].mean(axis=1)
    x = np.interp(pos, np.arange(len(mono)), mono, right=0)
    # Round off the upper harmonics, keep the attack and quiet the pedal noise.
    x = np.convolve(x, np.hanning(15) / 7, "same")
    return (
        x
        * 0.296
        / np.std(x[:11520])
        * np.exp(-0.37 * t)
        * np.clip((2.82 - pos / 44100) * 4, 0, 1)
    )


def key(s, n, g=0.32, pan=0, d=2.1, reverse=False):
    """Felt hammers, two slightly detuned strings and a wooden soundboard."""
    t = clock(d)
    f = hz(n)
    phase = TAU * f * t
    x = np.zeros_like(t)
    for h, a in enumerate(
        [1, 0.52, 0.31, 0.095, 0.12, 0.064, 0.056, 0.031, 0.025, 0.019], 1
    ):
        p = phase * h * np.sqrt(1 + 0.000095 * h * h)
        partial = np.sin(p) + 0.58 * np.sin(p * 1.00135)
        x += a * partial * np.exp(-t * (1.14 + 0.26 * h + 0.027 * h * h))
    x *= 0.52 * (1 - np.exp(-190 * t)) * np.minimum(1, (d - t) * 22)
    if bank is not None:
        x = 0.095 * x + 0.95 * felt(n, t) * np.minimum(1, (d - t) * 9)
    attack = clock(min(d, 0.11))
    x[: len(attack)] += (
        (grain(attack, 340, 2700) * 0.066 + np.sin(attack * TAU * 152) * 0.105)
        * np.exp(-attack * 56)
        * np.minimum(1, attack * 950)
    )
    put(s, x[::-1] if reverse else x, g, pan, 0.37)


def wood(s, n, g, pan=0, d=0.65, glass=False):
    """A tuned, damped wooden tine or its longer glass overtone."""
    t = clock(d)
    f = hz(n)
    ratios = [1, 2.71, 5.17, 8.29] if glass else [1, 3.96, 9.17, 12.8]
    x = sum(
        a * np.sin(TAU * f * r * t) * np.exp(-k * t / d)
        for a, r, k in zip([1, 0.30, 0.18, 0.066], ratios, [5, 10, 26, 34])
        if f * r < 16500
    )
    x *= 1 - np.exp(-750 * t)
    x *= np.minimum(1, (d - t) * 90)
    put(s, x, g, pan, 0.56 if glass else 0.18)


def bow(s, n, d, g, pan=0, slide=0):
    """A single bowed voice. Each entry has its own speed and intonation."""
    t = clock(d)
    f = hz(n)
    vibrato = np.sin(TAU * rng.uniform(4.25, 5.0) * t + 0.24 * np.sin(11 * t))
    pitch = 0.0039 * vibrato * (1 - np.exp(-2.3 * t)) + slide * np.exp(-14 * t) / 12
    phase = TAU * f * np.cumsum(1 + pitch) / RATE
    x = np.zeros_like(t)
    for i in range(1, 16):
        # Body resonance, low-pass rolloff and a dark, near-bridge tone.
        a = (
            (1 + 0.68 * np.exp(-(((i * f - 440) / 125) ** 2)))
            * np.exp(-((i * f / 1450) ** 2))
            / i**1.21
        )
        x += (
            a * np.sin(i * phase + rng.uniform(-0.42, 0.42)) * (1 - np.exp(-t * 29 / i))
        )
    x += 0.027 * grain(t, 280, 3700)
    swell = np.sin(np.pi * t / d) ** 0.84 * (0.93 + 0.07 * np.sin(8 * t))
    put(s, x * swell, g * 0.68, pan, 0.62)


def step(s, left, g):
    """Dull heel, then a lighter scuff. Leave the space between pairs empty."""
    t = clock(0.33)
    pan = -0.34 if left else 0.34
    x = (0.48 * grain(t, 40, 240) + 0.12 * grain(t, 320, 2300)) * np.exp(-t * 28)
    x += 0.19 * np.sin(TAU * (98 if left else 123.47) * t) * np.exp(-t * 14)
    x += 0.033 * grain(t, 1500, 6300) * np.exp(-(((t - 0.068) / 0.029) ** 2))
    put(
        s,
        x * np.minimum(1, t * 310) * np.minimum(1, (0.33 - t) * 60),
        g * 0.60,
        pan,
        0.18,
    )


def chord(s, notes, g, d=2.5):
    for i, n in enumerate(notes):
        key(s + 0.026 * i, n, g / (1 + 0.19 * i), -0.25 + 0.14 * i, d)


# A close first statement. The strings arrive after the question in the keys.
for i, s in enumerate([0.10, 0.75, 1.09, 1.72, 2.72, 3.08, 3.49, 3.68]):
    key(
        s,
        theme[i],
        [0.42, 0.29, 0.33, 0.39, 0.25, 0.28, 0.22, 0.16][i],
        -0.23 + 0.05 * i,
    )
bow(0.32, 38, 4.26, 0.20, -0.17)
bow(1.04, 57, 3.03, 0.103, 0.32)
key(2.54, 50, 0.23, 0.33, 1.51, True)
# Eighty-four grains split in stereo as the points settle into the browser.
for i in range(84):
    wood(
        3.26 + i * 0.0125,
        theme[i // 7] + 12,
        0.004 + 0.010 * i / 84,
        (-1 if i < 42 else 1) * 0.64,
        0.112,
    )
chord(4.05, [34, 53, 57, 60], 0.32)
for i, s in enumerate([4.23, 4.92, 5.31, 5.84]):
    key(s, theme[8 + i], 0.32, -0.34)
    wood(s + 1.84, theme[8 + i] - 12, 0.134, 0.38, 0.91)
bow(4.23, 53, 3.15, 0.115, -0.46)
bow(5.39, 41, 4.48, 0.22, 0.05)
chord(6.05, [41, 48, 57, 64], 0.245)
key(7.92, 55, 0.26, 0.23)
key(8.26, 57, 0.21, 0.08)
wood(8.65, 76, 0.135, 0.38, 1.64, True)
key(8.82, 45, 0.31, -0.09, 1.18, True)


def trace_times(values):
    """Invert film.py's smootherstep to strike as the line reaches each point."""
    u = np.linspace(0, 1, 1001)
    return np.interp(values, u**3 * (10 - 15 * u + 6 * u**2), u)


# A pair of wooden counting mechanisms follows the two performance bars.
for s, count, pan, n in [(10.74, 51, -0.55, 62), (11.58, 55, 0.55, 69)]:
    for i in range(count):
        p = (i + 0.5) / count
        pos = trace_times(p)
        wood(
            s + 1.58 * pos,
            n + rng.uniform(-0.65, 0.65),
            0.023 if i % 5 else 0.053,
            pan,
            0.033,
        )
        t = clock(0.025)
        put(
            s + 1.58 * pos,
            grain(t, 670, 4100) * np.exp(-t * 220) * np.minimum(1, t * 3500),
            0.015,
            pan,
            0.18,
        )
for i, (s, n) in enumerate(
    [
        (10, 38),
        (10.72, 50),
        (11.16, 57),
        (11.57, 60),
        (12.08, 52),
        (12.84, 45),
        (13.34, 34),
        (13.99, 53),
        (14.40, 60),
        (14.79, 64),
        (15.36, 57),
        (16, 36),
        (16.57, 48),
        (16.96, 55),
    ]
):
    key(s, n, 0.37 if n < 48 else 0.24, 0.17 * (-1) ** i, 1.3 if n >= 48 else 2.25)
for s in [9.98, 11.55, 13.34, 14.78, 16.0]:
    step(s, True, 0.32)
    step(s + 0.43, False, 0.2)
# A moving pizzicato counterline answers the bass in groups of three, three, two.
for start, pitches in [
    (10.06, [69, 64, 62, 69, 64, 65, 72, 69]),
    (11.67, [67, 64, 60, 69, 64, 62, 67, 64]),
    (13.31, [65, 60, 57, 65, 60, 57, 69, 67]),
    (14.92, [64, 60, 57, 67, 62, 60, 69, 64]),
]:
    for i, pitch in enumerate(pitches):
        accent = i in (0, 3, 6)
        wood(
            start + 0.204 * i + rng.uniform(-0.012, 0.012),
            pitch,
            0.108 if accent else 0.06,
            0.39 if accent else -0.24,
            0.44 if accent else 0.22,
        )
bow(10.39, 45, 3.39, 0.128, 0.32)
bow(12.87, 41, 3.53, 0.22, -0.15, -0.45)
bow(14.52, 64, 2.96, 0.096, -0.44)
bow(15.42, 43, 2.46, 0.166, 0.33)

# Let the mechanism stop. Every other diagonal of the grid sounds like glass.
for i in range(16):
    wood(
        17.93 + i * 0.099,
        [62, 69, 72, 76, 77, 81, 84, 88][i // 2],
        0.021 if i % 2 else 0.044,
        0.59 - i * 0.074,
        1.38,
        True,
    )
key(18.06, 38, 0.38, 0.18, 3.5)
bow(18.38, 50, 4.3, 0.185, -0.24)
bow(18.96, 57, 3.64, 0.13, 0.38)
for s, n in [(19.83, 65), (20.56, 60), (20.92, 64), (21.66, 67)]:
    key(s, n, 0.305, -0.25)
for i, n in enumerate([41, 48, 57, 64]):
    key(22.03 + i * 0.12, n, 0.245, (i - 2) * 0.27, 1.97 - i * 0.12, True)

# A wide, bowed answer to the dry opening. Leave a breath before the calendar.
chord(24.01, [34, 41, 53, 57, 64], 0.36, 3.4)
for s, n, d, g, pan in [
    (23.61, 46, 3.69, 0.21, -0.27),
    (23.84, 60, 2.74, 0.113, 0.41),
    (24.17, 69, 2.42, 0.092, -0.5),
    (25.48, 41, 4.0, 0.22, 0.14),
    (25.96, 55, 3.19, 0.137, -0.48),
    (26.56, 64, 2.52, 0.121, 0.46),
    (27.10, 67, 2.35, 0.085, -0.13),
]:
    bow(s, n, d, g, pan)
chord(26.42, [36, 43, 52, 62], 0.29)
key(27.78, 60, 0.22, 0.3)
wood(28.53, 67, 0.16, 0.16, 1.27, True)

# Twelve weeks. The closing phrase follows the exact arrival of each vertex.
step(29.96, True, 0.38)
step(30.44, False, 0.24)
key(30.02, 38, 0.36, 0.08, 3.5)
key(30.46, 57, 0.24, -0.31)
key(31.11, 60, 0.26, 0.16)
key(31.57, 64, 0.27, -0.12)
bow(30.39, 45, 4.28, 0.20, 0.33)
bow(31.30, 53, 3.26, 0.118, -0.53)
arrivals = 32.73 + 1.64 * trace_times(np.arange(12) / 11)
for i, (s, n) in enumerate(zip(arrivals, theme)):
    wood(s, n, 0.25 if i in (0, 3, 8, 11) else 0.16, i / 16 - 0.34, 0.54)
    key(s + 0.008, n + 12, 0.13, i / 19 - 0.32, 0.47)
chord(34.37, [38, 45, 54, 61, 64], 0.42, 3.69)
bow(33.98, 50, 3.95, 0.235, -0.36)
bow(34.08, 57, 3.47, 0.132, 0.31)
bow(34.18, 66, 3.51, 0.117, 0.55)
for i, s in enumerate([34.45, 35.24, 35.78, 36.52]):
    key(s, theme[8 + i], 0.27, -0.22 + 0.11 * i)
# The opening interval returns, with the third raised at the logo.
chord(38.06, [38, 45, 57, 64], 0.30, 3.42)
for s, n, g in [
    (38.1, 66, 0.34),
    (38.73, 61, 0.24),
    (39.09, 64, 0.29),
    (39.73, 62, 0.35),
]:
    key(s, n, g, -0.13, 2.08)
wood(39.737, 74, 0.124, 0.28, 2.14, True)


def finish():
    # A small stereo room with independent early reflections and a dark tail.
    t = clock(1.72)
    size = 1 << (len(mix) + len(t) - 1).bit_length()
    for side in range(2):
        ir = grain(t, 80, 5400) * np.exp(-t * 8.8) + grain(t, 60, 1650) * np.exp(
            -t * 4.7
        )
        ir *= np.clip((t - 0.019) * 85, 0, 1)
        ir *= 0.19 / np.linalg.norm(ir)
        for delay, g in [(0.021, 0.39), (0.032, 0.24), (0.056, 0.21), (0.087, 0.18)]:
            ir[round(RATE * (delay + rng.uniform(-0.004, 0.004)))] += g
        send = room[:, side] * 0.69 + room[:, 1 - side] * 0.31
        wet = np.fft.irfft(np.fft.rfft(send, size) * np.fft.rfft(ir, size), size)
        mix[:, side] += wet[: len(mix)]
    mix[:] *= np.clip((42 - clock(42)) / 0.73, 0, 1)[:, None]
    master = np.tanh(mix * 0.93)
    with wave.open(str(HERE / "score.wav"), "wb") as f:
        f.setparams((2, 2, RATE, 0, "NONE", "NONE"))
        f.writeframes((master * (24000 / np.max(abs(master)))).astype("<i2").tobytes())


finish()
