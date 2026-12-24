"""The Apartment's music: three layers of one piece, and the stinger heard when the
Stalker wakes.

    python3 test_level/tools/make_music.py      (needs numpy)

Writes `assets/Sounds/Music/apartment_calm.wav`, `apartment_tense.wav` and
`apartment_chase.wav` (16 s loops on the same beat, 60 a minute, so the Music class can
start them together and bring one up while the others go down), and
`stinger_wake.wav` (3.5 s, once). Everything is made here from sines and noise, the
same file on every run (fixed seeds, no downloads): 22050 Hz, mono, 16 bits, as the
Apartment's other sounds. Each loop ends where it starts: its tones go round a whole
number of times in 16 s, its noise is shaped round the loop, and its notes' tails come
round to its start.
"""
import math
import wave

import numpy as np

from assets import ASSETS

RATE = 22050
LOOP = 16.0  # seconds: 4 bars of 4 beats
BEAT = 1.0
N = int(RATE * LOOP)
T = np.arange(N) / RATE
OUT = ASSETS / "Sounds/Music"


def hz(frequency):
    """The nearest tone that goes round a whole number of times in a loop."""
    return round(frequency * LOOP) / LOOP


def note(name):
    """A note's frequency: "A2", "C#3"."""
    steps = {"C": -9, "C#": -8, "D": -7, "D#": -6, "E": -5, "F": -4, "F#": -3, "G": -2, "G#": -1, "A": 0, "A#": 1, "B": 2}
    pitch, octave = name[:-1], int(name[-1])
    return 440.0 * 2 ** ((steps[pitch] + 12 * (octave - 4)) / 12)


def tone(frequency, strength=1.0, harmonics=((1, 1.0),)):
    f = hz(frequency)
    return strength * sum(level * np.sin(math.tau * f * times * T) for times, level in harmonics)


def slow(period, low=0.0, high=1.0, phase=0.0):
    """Goes from `low` to `high` and back over `period` seconds (a whole number of
    them in a loop)."""
    period = LOOP / max(1, round(LOOP / period))
    return low + (high - low) * 0.5 * (1 - np.cos(math.tau * (T / period + phase)))


def noise(rng, low, high):
    """Noise between `low` and `high` hertz, round the loop (shaped in one piece, so
    its end runs into its start)."""
    spectrum = np.fft.rfft(rng.standard_normal(N))
    frequencies = np.fft.rfftfreq(N, 1 / RATE)
    spectrum[(frequencies < low) | (frequencies > high)] = 0
    out = np.fft.irfft(spectrum, N)
    return out / np.abs(out).max()


def hit(at, length, make, layer):
    """Adds `make(t)` (t seconds from `at`, for `length`) into `layer`, its tail coming
    round to the loop's start."""
    count = int(length * RATE)
    t = np.arange(count) / RATE
    place = (int(at * RATE) + np.arange(count)) % N
    np.add.at(layer, place, make(t))


def thump(frequency, dies, drop=0.0):
    """A low hit: a sine falling in pitch by `drop`, dying away."""
    return lambda t: np.sin(math.tau * np.cumsum(frequency * (1 + drop * np.exp(-t * 30))) / RATE) * np.exp(-t * dies)


def bell(frequency, dies):
    """A soft, slightly out-of-tune bell: a few tones above the note."""
    parts = ((1.0, 1.0), (2.76, 0.35), (5.4, 0.12))
    return lambda t: sum(level * np.sin(math.tau * frequency * times * t) for times, level in parts) * np.exp(-t * dies) * np.minimum(1, t * 200)


def calm():
    """A low drone on A with its fifth, breathing slowly; air; a few far bells."""
    rng = np.random.default_rng(1)
    layer = tone(note("A1"), 0.5, ((1, 1.0), (2, 0.3), (3, 0.1))) * slow(8, 0.6, 1.0)
    layer += tone(note("E2"), 0.25, ((1, 1.0), (2, 0.2))) * slow(16, 0.3, 1.0, 0.5)
    layer += tone(note("A1") + 0.25, 0.3) * slow(4, 0.4, 1.0)  # beats slowly against the first
    layer += 0.08 * noise(rng, 300, 1800) * slow(8, 0.4, 1.0, 0.25)
    for at, name in ((0.0, "E4"), (4.0, "C4"), (8.5, "B3"), (12.0, "A3")):
        hit(at, 4.0, bell(note(name), 1.2), layer)
        echo = bell(note(name), 1.6)
        hit(at + 0.5, 4.0, lambda t, echo=echo: 0.25 * echo(t), layer)
    return layer


def tense():
    """A rubbing low cluster, a heartbeat on every beat, high strings that won't settle."""
    rng = np.random.default_rng(2)
    layer = tone(note("A1"), 0.45, ((1, 1.0), (2, 0.4))) + tone(note("A#1"), 0.35, ((1, 1.0), (3, 0.2)))
    layer *= slow(4, 0.6, 1.0)
    shimmer = slow(0.125, 0.5, 1.0)  # a tremolo, 8 a second
    layer += (tone(note("E5"), 0.12) + tone(note("F5"), 0.10) + tone(note("F5") * 1.004, 0.08)) * shimmer * slow(16, 0.3, 1.0)
    layer += 0.06 * noise(rng, 2000, 6000) * slow(2, 0.0, 1.0)
    for beat in range(int(LOOP / BEAT)):
        at = beat * BEAT
        hit(at, 0.4, lambda t: 0.9 * thump(55, 14, 0.6)(t), layer)
        hit(at + 0.22, 0.4, lambda t: 0.6 * thump(50, 16, 0.5)(t), layer)
    return layer


def chase():
    """Driving: a kick on every half beat, a bass running in eighths, metal struck on
    the off-beats, and a screech that rises through each bar."""
    rng = np.random.default_rng(3)
    layer = np.zeros(N)
    half = BEAT / 2
    for step in range(int(LOOP / half)):
        hit(step * half, 0.3, lambda t: thump(60, 18, 1.2)(t), layer)
    eighth = BEAT / 4
    run = ["A1", "A2", "A1", "C2", "A1", "A2", "A1", "A#1"]
    for step in range(int(LOOP / eighth)):
        f = note(run[step % len(run)])
        bass = lambda t, f=f: 0.45 * np.sign(np.sin(math.tau * f * t)) * np.exp(-t * 9) * np.minimum(1, t * 300)
        hit(step * eighth, 0.24, bass, layer)
    metal = noise(rng, 3000, 8000)
    for step in range(int(LOOP / half)):
        if step % 2 == 1:
            start = int(step * half * RATE)
            clang = lambda t, start=start: 0.35 * metal[(start + np.arange(len(t))) % N] * np.exp(-t * 25)
            hit(step * half, 0.2, clang, layer)
    bar = 4 * BEAT
    rise = (T % bar) / bar
    screech = np.sin(math.tau * np.cumsum(hz(note("E5")) * (1 + 0.06 * rise)) / RATE)
    layer += 0.12 * screech * rise ** 2
    return layer


def stinger():
    """The scare: a crack of noise, a boom falling away, and a cluster that shrieks and
    dies over three seconds."""
    rng = np.random.default_rng(4)
    length = 3.5
    t = np.arange(int(RATE * length)) / RATE
    crack = rng.standard_normal(len(t)) * np.exp(-t * 18)
    boom = thump(70, 1.8, 1.5)(t)
    shriek = sum(np.sin(math.tau * f * t + phase) for f, phase in ((1244.5, 0.0), (1318.5, 1.0), (1396.9, 2.0), (1480.0, 0.5)))
    shriek *= np.exp(-t * 1.1) * np.minimum(1, t * 40) * 0.3
    low = sum(np.sin(math.tau * f * t) for f in (55.0, 58.3)) * np.exp(-t * 1.4) * 0.5
    out = 0.8 * crack + 1.2 * boom + shriek + low
    fade = np.minimum(1.0, (len(t) - np.arange(len(t))) / (0.3 * RATE))
    return out * fade


def write(name, samples, loudest):
    samples = samples / np.abs(samples).max() * loudest
    data = np.round(samples * 32767).astype("<i2").tobytes()
    OUT.mkdir(parents=True, exist_ok=True)
    with wave.open(str(OUT / name), "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(RATE)
        file.writeframes(data)
    rms = math.sqrt(float(np.mean(samples ** 2)))
    print(f"{OUT / name}: {len(samples) / RATE:.2f} s, peak {loudest:.2f}, rms {rms:.3f}")


if __name__ == "__main__":
    # The layers about as loud as each other; the stinger louder.
    write("apartment_calm.wav", calm(), 0.55)
    write("apartment_tense.wav", tense(), 0.7)
    write("apartment_chase.wav", chase(), 0.8)
    write("stinger_wake.wav", stinger(), 0.9)
