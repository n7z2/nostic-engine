"""The player's voice in the intro: two takes of a frightened "Hello?", recorded by a
person, and their subtitle lines.

    python3 test_level/tools/make_voice.py <recording>      (needs numpy and ffmpeg)

The recording is "Fearing Hello" by qubodup, CC0 (public domain), from Freesound:
https://freesound.org/people/qubodup/sounds/50940/ ("I pretend to asking "hello?" while
being afraid", a Zoom H2, 2008). Its page's preview is enough
(https://cdn.freesound.org/previews/50/50940_71257-hq.mp3, no login: the line was
made from it); the original file (behind a login) wasn't tried. Nothing is downloaded
here.

Writes `assets/Sounds/Voice/hello.wav` (22050 Hz, mono, 16 bits, as the Apartment's
other voice and music) and its import settings (`hello.wav.import.ron`) with a
subtitle line for each take, from where its word starts to a moment after it ends.
The takes are put where the old stand-in's two lines were, so the intro's timing is
the same: the first as the room is seen, the second as the view goes to the TV.
"""
import subprocess
import sys
import wave
from pathlib import Path

import numpy as np

from assets import ASSETS

OUT = ASSETS / "Sounds/Voice/hello.wav"
RATE = 22050
# (from, to) in the recording, seconds: its 6th take (quieter) and its 8th (louder),
# a little wider than their words; and what each says.
TAKES = [((7.2, 7.95), "Hello?"), ((12.47, 13.27), "Hello?")]
PLACED_AT = [0.15, 4.15]  # where each take's word starts in the line, seconds
FADE = 0.01  # seconds faded in and out at a take's ends, so they don't click
TAIL = 0.25  # seconds of quiet after the last word, at least
LINGER = 0.6  # seconds a line stays on after its word
PEAK = 0.7  # each take's loudest moment, as the Apartment's other sounds were evened out


def decode(path: Path) -> np.ndarray:
    """The recording as mono samples at RATE, rumble under 90 Hz taken out (ffmpeg)."""
    out = subprocess.run(
        ["ffmpeg", "-nostdin", "-v", "error", "-i", str(path), "-ac", "1", "-ar", str(RATE),
         "-af", "highpass=f=90", "-f", "f32le", "-"],
        check=True, capture_output=True,
    ).stdout
    return np.frombuffer(out, dtype="<f4").astype(np.float32)


def words_in(take: np.ndarray, window: int = RATE // 100) -> tuple:
    """(first, last) sample of the word in a take: where it's well above its quietest."""
    count = len(take) // window
    rms = np.sqrt(np.mean(take[: count * window].reshape(count, window) ** 2, axis=1))
    loud = np.nonzero(rms > 4 * np.percentile(rms, 10))[0]
    return loud[0] * window, (loud[-1] + 1) * window


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    recording = decode(Path(sys.argv[1]))
    ramp = np.linspace(0.0, 1.0, int(FADE * RATE), dtype=np.float32)
    pieces = []  # (where its word starts in the line, the take, its word's first and last sample)
    for ((start, end), _), placed in zip(TAKES, PLACED_AT):
        take = recording[int(start * RATE) : int(end * RATE)].copy()
        take[: len(ramp)] *= ramp
        take[-len(ramp) :] *= ramp[::-1]
        take *= PEAK / max(1e-6, np.abs(take).max())  # each take as loud as the other
        pieces.append((placed, take, *words_in(take)))
    # To TAIL after the last word, and never cutting the last take short (its fade kept).
    placed, take, first, last = pieces[-1]
    at = int(placed * RATE) - first
    length = at + max(len(take), last + int(TAIL * RATE))
    line = np.zeros(length, dtype=np.float32)
    lines = []
    for (placed, take, first, last), (_, text) in zip(pieces, TAKES):
        at = int(placed * RATE) - first
        line[at : at + len(take)] += take
        lines.append((placed, float((last - first) / RATE + LINGER), text))

    OUT.parent.mkdir(parents=True, exist_ok=True)
    with wave.open(str(OUT), "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(RATE)
        file.writeframes((np.clip(line, -1.0, 1.0) * 32767).astype("<i2").tobytes())
    rows = "".join(
        f'        (\n            time: {round(time, 2)},\n            text: "{text}",\n            seconds: {round(seconds, 2)},\n        ),\n'
        for time, seconds, text in lines
    )
    Path(str(OUT) + ".import.ron").write_text(f"(\n    subtitles: [\n{rows}    ],\n)\n")
    print(f"{OUT.name}: {len(line) / RATE:.2f} s, lines at {[(round(t, 2), round(s, 2)) for t, s, _ in lines]}")


if __name__ == "__main__":
    main()
