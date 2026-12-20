"""Same Steps. A 21-bar bossa nova miniature for the R.rs film, in D major."""

from pathlib import Path
import wave

import numpy as np

HERE = Path(__file__).resolve().parent
RATE = 48000
TAU = 2 * np.pi
rng = np.random.default_rng(2112)
mix = np.zeros((42 * RATE, 2))
room = np.zeros_like(mix)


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
    # Restrict the spectrum of the piano action and brushes independently.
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
    x = np.convolve(x, np.hanning(11) / 5, "same")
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
        x = 0.08 * x + 0.95 * felt(n, t) * np.minimum(1, (d - t) * 9)
    attack = clock(min(d, 0.11))
    x[: len(attack)] += (
        (grain(attack, 340, 2700) * 0.066 + np.sin(attack * TAU * 152) * 0.105)
        * np.exp(-attack * 56)
        * np.minimum(1, attack * 950)
    )
    put(s, x[::-1] if reverse else x, g, pan, 0.37)


def pluck(s, n, g, d, low=False):
    """A finger rolls off the string. The bridge damps the higher partials first."""
    t = clock(d)
    f = hz(n)
    phase = TAU * f * (t + 0.00044 * (1 - np.exp(-t * 34)))
    place = 0.225 if low else 0.172
    x = np.zeros_like(t)
    for k in range(1, 14):
        colour = np.sin(np.pi * k * place) / k**1.51
        x += (
            colour
            * np.sin(k * phase * (1 + 0.000025 * k * k))
            * np.exp(-t * (1.6 + 0.48 * k + 0.056 * k * k))
        )
    attack = clock(0.062)
    x[: len(attack)] += (
        0.044 * grain(attack, 220, 1700 if low else 4500) * np.exp(-58 * attack)
    )
    x *= np.minimum(1, t * 370) * np.minimum(1, (d - t) * 17)
    put(s, x, g, 0 if low else -0.39, 0.17 if low else 0.44)


def brush(s, accent):
    t = clock(0.172)
    # A pair of short inward strokes answers a longer outward stroke.
    hiss = grain(t, 1250, 7100)
    env = np.sin(np.pi * t / 0.172) ** 1.8 * np.exp(-t * 11)
    put(s, hiss * env, accent * 0.48, 0.37, 0.13)


def stick(s, g):
    t = clock(0.101)
    x = 0.55 * grain(t, 600, 4200) * np.exp(-t * 172)
    for f, a in [(476, 0.73), (1163, 0.42), (1784, 0.51), (2831, 0.19)]:
        x += a * np.sin(TAU * f * t) * np.exp(-t * 79)
    put(
        s, x * np.minimum(1, t * 1200) * np.minimum(1, (0.101 - t) * 60), g, -0.16, 0.26
    )


# Each bar lasts two seconds. Bass, fifth and inner voices are written
# separately so the melody stays audible on small speakers.
D = (38, 45, [54, 57, 61, 64])
G = (31, 38, [55, 59, 62, 64])
Bm = (35, 42, [54, 57, 61, 62])
E9 = (40, 35, [52, 56, 62, 66])
Em = (40, 35, [55, 59, 62, 66])
A = (33, 40, [55, 59, 61, 66])
Fsm = (42, 37, [52, 57, 61, 64])
home = (38, 45, [54, 57, 59, 64])
# Logo | same idea on two screens | measurements | memory | local AI |
# the walking question and answer | logo.
chart = [
    D,
    G,
    D,
    G,
    (Em, A),
    Bm,
    E9,
    Em,
    A,
    D,
    G,
    (Em, A),
    Bm,
    Fsm,
    (Em, A),
    D,
    G,
    (Bm, A),
    home,
    (G, A),
    home,
]
levels = [
    0.53,
    0.61,
    0.87,
    0.86,
    0.83,
    1,
    0.97,
    1,
    0.98,
    0.43,
    0.59,
    0.68,
    0.69,
    0.80,
    0.76,
    0.66,
    0.84,
    1,
    0.91,
    0.39,
    0.62,
]


def strum(s, voicing, g, hold):
    for i, n in enumerate(voicing):
        pluck(s + i * 0.011, n, 0.81 * g * [0.89, 0.74, 0.82, 1][i], hold)


def rhythm(bar, harmony, level):
    time = 2 * bar
    split = len(harmony) == 2
    first, second = harmony if split else (harmony, harmony)
    if bar in (0, 9, 19, 20):
        strum(time + 0.016, first[2], 0.138 * level, 1.82)
        pluck(time + 0.008, first[0], 0.38 * level, 1.7, True)
        if split:
            strum(time + 1.02, second[2], 0.115 * level, 0.87)
        return
    # Alternate two halves of a bossa pattern, anticipating the next bar.
    hits = (
        [(0, 0.39), (0.754, 0.162), (1.266, 0.35), (1.764, 0.18)]
        if bar % 2
        else [(0, 0.28), (0.516, 0.36), (1.018, 0.21), (1.762, 0.18)]
    )
    if bar in (4, 8, 11, 14, 18):
        hits = hits[:-1]
    for i, (offset, hold) in enumerate(hits):
        chord = first if offset < 1 else second
        strum(
            time + offset,
            chord[2],
            level * (0.133 if i in (0, 2) else 0.102),
            hold * 1.33,
        )
    pluck(time + 0.009, first[0], level * 0.374, 0.81, True)
    pluck(time + 1.014, second[0] if split else first[1], level * 0.295, 0.69, True)
    if bar in (3, 6, 10, 13, 16, 17):
        pluck(
            time + 1.745,
            chart[bar + 1][0] - 1 if len(chart[bar + 1]) == 3 else second[0] + 1,
            level * 0.167,
            0.23,
            True,
        )
    if bar in (1, 10, 15, 18):
        return
    for j, g in enumerate([0.018, 0.029, 0.014, 0.035, 0.016, 0.026, 0.013, 0.031]):
        if j > 5 and bar in (8, 14, 18):
            break
        brush(time + j * 0.25 - 0.028 + (0.011 if j % 2 else 0), g * level)
    for off, g in (
        [(0.502, 0.09), (1.252, 0.076)]
        if bar % 2
        else [(0, 0.067), (0.756, 0.105), (1.506, 0.068)]
    ):
        if bar not in (8, 14, 18) or off < 1:
            stick(time + off, g * level * 0.56)


for bar, (harmony, level) in enumerate(zip(chart, levels)):
    rhythm(bar, harmony, level)


# Two related phrases, a rising sixth and a stepwise answer. Durations
# and offsets are in quarter notes. The pickup leans behind the beat.
call = [(0, 66, 1.27), (1.48, 69, 0.44), (2, 74, 1.36), (3.48, 73, 0.41)]
answer = [(0, 71, 1.35), (1.50, 69, 0.42), (2, 66, 0.78), (3, 64, 0.91)]
turn = [(0, 67, 0.83), (1, 66, 0.44), (1.5, 64, 1.22), (3, 61, 0.83)]


def phrase(bar, notes, level=1, lower=None):
    for i, (beat, n, length) in enumerate(notes):
        s = bar * 2 + beat * 0.5 + 0.032 + (0.012 if i % 2 else 0)
        d = length * 0.5 + 0.24
        g = (0.373 if i == 0 else 0.326 if length >= 0.7 else 0.241) * level
        key(s, n, g, 0.12, d)
        if lower:
            key(s + 0.012, lower[i], g * 0.48, -0.13, d)


# Expose the tune, then repeat it in harmony when the second screen opens.
phrase(0, call)
phrase(1, answer)
phrase(2, call, 0.98, [62, 66, 69, 69])
phrase(3, answer, 0.96, [67, 66, 62, 59])
phrase(4, turn, 0.87)
# Move the piano into a lower register under the numbers.
phrase(5, [(0, 62, 1.34), (1.5, 64, 0.45), (2, 66, 1.82)], 0.85)
phrase(6, [(0.5, 64, 0.41), (1, 62, 0.78), (2, 59, 1.6)], 0.83)
phrase(7, [(0, 59, 1.32), (1.5, 62, 0.45), (2, 67, 1.33), (3.5, 66, 0.39)], 0.92)
phrase(8, [(0, 64, 1.55), (2, 61, 0.76)], 0.90)
# An exposed reply over the grid before the rhythm returns.
phrase(9, [(0, 62, 2.56), (3, 64, 0.66)], 0.86)
phrase(10, [(0, 67, 1.35), (1.5, 69, 0.44), (2, 71, 1.68)], 0.85)
phrase(11, turn, 0.79)
# Broaden the melody, then pause before the calendar.
phrase(12, [(0, 74, 2.38), (2.5, 73, 0.43), (3, 71, 0.85)], 0.88, [66, 69, 66])
phrase(13, [(0, 69, 2.33), (2.5, 66, 0.46), (3, 64, 0.79)], 0.85, [61, 62, 61])
phrase(14, [(0, 67, 0.82), (1, 66, 0.4), (1.5, 64, 1.22)], 0.78)
# The question recalls the opening. The answer climbs as the chart appears.
phrase(15, call, 0.91)
phrase(16, [(0, 71, 1.42), (1.5, 69, 0.46), (2, 71, 0.83), (3, 73, 0.84)], 0.96)
phrase(
    17,
    [(0, 74, 1.34), (1.5, 76, 0.42), (2, 78, 1.3), (3.5, 76, 0.46)],
    1,
    [66, 69, 73, 69],
)
phrase(18, [(0, 74, 2.8)], 0.94, [69])
# Logo. The opening pickup now resolves onto a sustained D6/9.
phrase(19, [(0, 66, 1.27), (1.48, 69, 1.08), (3, 73, 0.66)], 0.84)
phrase(20, [(0, 74, 3.43)], 0.86, [66])
key(40.021, 50, 0.20, -0.18, 1.95)
# Let the guitar echo the piano at each reveal. Break the rhythm under
# the last chord and let the strings ring into the cut.
for s, level in [
    (1.05, 0.074),
    (5.05, 0.064),
    (19.05, 0.063),
    (35.05, 0.074),
    (40.05, 0.074),
]:
    for i, n in enumerate([66, 69, 74]):
        pluck(s + i * 0.118, n, level, 1.24)
key(36.03, 50, 0.148, -0.17, 1.81)
key(36.058, 57, 0.114, -0.08, 1.84)


def finish():
    # A small stereo room with independent early reflections and a dark tail.
    t = clock(1.72)
    size = 1 << (len(mix) + len(t) - 1).bit_length()
    for side in range(2):
        ir = grain(t, 80, 5400) * np.exp(-t * 8.8) + grain(t, 60, 1650) * np.exp(
            -t * 4.7
        )
        ir *= np.clip((t - 0.019) * 85, 0, 1)
        ir *= 0.204 / np.linalg.norm(ir)
        for delay, g in [(0.021, 0.39), (0.032, 0.24), (0.056, 0.21), (0.087, 0.18)]:
            ir[round(RATE * (delay + rng.uniform(-0.004, 0.004)))] += g
        send = room[:, side] * 0.69 + room[:, 1 - side] * 0.31
        wet = np.fft.irfft(np.fft.rfft(send, size) * np.fft.rfft(ir, size), size)
        mix[:, side] += wet[: len(mix)]
    mix[:] *= np.clip((42 - clock(42)) / 0.73, 0, 1)[:, None]
    master = np.tanh(mix * 1.73)
    with wave.open(str(HERE / "score.wav"), "wb") as f:
        f.setparams((2, 2, RATE, 0, "NONE", "NONE"))
        f.writeframes((master * (24000 / np.max(abs(master)))).astype("<i2").tobytes())


finish()
