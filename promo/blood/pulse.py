"""An original 21-bar electronic score, rendered at picture speed."""

import wave

import numpy as np

RATE = 48000
TAU = 2 * np.pi
DURATION = 42


def render(path):
    rng = np.random.default_rng(1309)
    bus = np.zeros((DURATION * RATE, 2))
    echoes = np.zeros_like(bus)

    def play(start, x, volume, pan=0, send=0.18):
        i = round(start * RATE)
        dest = bus[i : i + len(x)]
        signal = volume * x[: len(dest), None] * np.sqrt([1 - pan, 1 + pan])
        dest += signal
        echoes[i : i + len(dest)] += signal * send

    def clock(length):
        return np.arange(round(length * RATE)) / RATE

    def note(s, midi, amp, pan=0, length=1.3, voice="glass"):
        t = clock(length)
        phase = t * TAU * 440 * 2 ** ((midi - 69) / 12)
        if voice == "glass":
            x = np.sin(phase + 1.85 * np.sin(phase * 3.003) * np.exp(-14 * t))
            x += 0.22 * np.sin(2.006 * phase) * np.exp(-6 * t)
            x *= (1 - np.exp(-600 * t)) * np.exp(-4.2 * t)
        elif voice == "bass":
            x = np.tanh(
                1.4 * np.sin(phase)
                + 0.37 * np.sin(2 * phase)
                + 0.19 * np.sin(3 * phase)
            )
            x *= (1 - np.exp(-80 * t)) * np.exp(-2.3 * t)
        else:
            x = sum(np.sin(phase * k) for k in (0.996, 1, 1.004)) / 3
            x *= np.sin(np.pi * t / length) ** 1.3
        play(
            s,
            x * np.minimum(1, (length - t) * 12),
            amp,
            pan,
            0.05 if voice == "bass" else 0.53,
        )

    # Bass and upper voices move separately. The motif opens out as the
    # regression line is drawn and goes up an octave for the final count.
    a = (38, [53, 57, 60, 64])
    b = (34, [53, 57, 60, 62])
    c = (41, [52, 57, 60, 67])
    d = (36, [52, 55, 62, 64])
    e = (31, [53, 58, 62, 69])
    f = (33, [52, 55, 61, 64])
    changes = [a, b, c, d, e, f, a, b, c, d, e, f, a, d, b, c, e, f, b, d, a]
    motif = [(0, 0), (0.375, 2), (0.75, 3), (1.375, 1), (1.75, 2)]
    for bar, (root, chord) in enumerate(changes):
        s = bar * 2
        sparse = bar in (0, 1, 5, 14, 18, 19, 20)
        for j, n in enumerate(chord):
            note(s + j * 0.025, n, 0.073, (-1) ** j * 0.48, 2.55, "pad")
        note(s, root, 0.26, 0, 1.72 if sparse else 0.84, "bass")
        if not sparse:
            note(s + 1.25, root + 7, 0.18, 0, 0.49, "bass")
        if bar == 20:
            for j, n in enumerate([50, 57, 64, 69, 74]):
                note(s + j * 0.055, n, 0.15, j * 0.22 - 0.45, 2.0)
            continue
        pattern = motif if bar % 2 == 0 else [(0, 3), (0.625, 2), (1, 0), (1.25, 1)]
        for j, (offset, k) in enumerate(pattern):
            if sparse and j > 2:
                break
            n = chord[k] + (12 if bar < 6 or bar >= 15 else 0)
            note(s + offset, n, 0.19 if j == 0 else 0.13, 0.35 * np.sin(j * 3.9 + bar))
        if sparse:
            continue
        for beat in (0, 1, 1.75):
            t = clock(0.38)
            kick = np.sin(TAU * (51 * t + 2.8 * (1 - np.exp(-t * 38)))) * np.exp(
                -12 * t
            )
            play(s + beat, kick, 0.32 if beat == 0 else 0.22, send=0)
        for step in range(8):
            t = clock(0.092)
            noise = np.diff(rng.normal(size=len(t) + 1))
            play(
                s + 0.25 * step,
                noise * np.exp(-65 * t),
                0.019 if step % 2 else 0.007,
                0.4,
            )
        for off in (0.5, 1.5):
            t = clock(0.18)
            hit = (0.48 * rng.normal(size=len(t)) + np.sin(TAU * 390 * t)) * np.exp(
                -31 * t
            )
            play(s + off, hit, 0.092, -0.24)
    # Soft reverse cymbals lead the chart and chapter changes.
    for cut in (4, 12, 18, 24, 30, 38):
        t = clock(0.95)
        swell = np.convolve(rng.normal(size=len(t)), np.hanning(13) / 6, "same")
        play(
            cut - 0.95,
            swell * (t / 0.95) ** 3 * np.minimum(1, (0.95 - t) * 36),
            0.22,
            0.14,
        )
    for delay, gain in [
        (0.375, 0.49),
        (0.75, 0.27),
        (1.125, 0.14),
        (0.046, 0.16),
        (0.071, 0.14),
    ]:
        i = round(delay * RATE)
        bus[i:] += gain * echoes[:-i, ::-1]
    master = np.tanh(1.36 * bus)
    master *= np.clip((DURATION - clock(DURATION)) / 0.75, 0, 1)[:, None]
    with wave.open(str(path), "wb") as out:
        out.setparams((2, 2, RATE, 0, "NONE", "NONE"))
        out.writeframes(
            (master * (26300 / np.max(abs(master)))).astype("<i2").tobytes()
        )
