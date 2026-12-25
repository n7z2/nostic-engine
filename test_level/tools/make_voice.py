"""The player's thought in the intro: a voice line and its subtitle lines.

Writes `assets/Sounds/Voice/tv_on_again.wav` and its import settings
(`tv_on_again.wav.import.ron`) with a subtitle line for each of LINES, from where
it starts to a moment after it ends.
The voice is Windows' own speech synthesis (System.Speech, "Microsoft David
Desktop"), written to a file through PowerShell: nothing is played aloud. A
stand-in until a recorded line: change LINES and run it again (from WSL or
Windows, with numpy), and the subtitles follow.
"""
import os
import subprocess
import tempfile
import wave
from pathlib import Path

import numpy as np

from assets import ASSETS

VOICE = "Microsoft David Desktop"
# The lines, said one after another with a pause between: each its own subtitle line.
LINES = ["Somebody left the TV on again.", "I live alone."]
PAUSE_MS = 900
OUT = ASSETS / "Sounds/Voice/tv_on_again.wav"
RATE = 22050
LEAD_IN = 0.15  # seconds of quiet before the first word
LINGER = 0.6  # seconds a line stays on after its last word


def windows_path(path: Path) -> str:
    """The path as Windows' PowerShell takes it (the same when run on Windows)."""
    if os.name == "nt":
        return str(path)
    return subprocess.run(["wslpath", "-w", str(path)], check=True, capture_output=True, text=True).stdout.strip()


def powershell() -> str:
    if os.name == "nt":
        return "powershell.exe"
    return "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe"


def speak(to: Path):
    breaks = f'<break time="{PAUSE_MS}ms"/>'.join(f"<s>{line}</s>" for line in LINES)
    ssml = (
        '<speak version="1.0" xmlns="http://www.w3.org/2001/10/synthesis" xml:lang="en-US">'
        f'<voice name="{VOICE}"><prosody rate="-15%" pitch="-2st">{breaks}</prosody></voice></speak>'
    )
    script = (
        "Add-Type -AssemblyName System.Speech;"
        "$s = New-Object System.Speech.Synthesis.SpeechSynthesizer;"
        f"$s.SetOutputToWaveFile('{windows_path(to)}', "
        f"(New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo({RATE}, 'Sixteen', 'Mono')));"
        f"$s.SpeakSsml(@'\n{ssml}\n'@);"
        "$s.Dispose()"
    )
    subprocess.run([powershell(), "-NoProfile", "-NonInteractive", "-Command", script], check=True)


def read(path: Path) -> np.ndarray:
    with wave.open(str(path), "rb") as file:
        assert file.getnchannels() == 1 and file.getsampwidth() == 2, "mono, 16-bit"
        assert file.getframerate() == RATE
        return np.frombuffer(file.readframes(file.getnframes()), dtype="<i2").astype(np.float32) / 32768.0


def loud(samples: np.ndarray, window: int = RATE // 50) -> np.ndarray:
    """Whether each 20 ms window has words in it."""
    count = len(samples) // window
    rms = np.sqrt(np.mean(samples[: count * window].reshape(count, window) ** 2, axis=1))
    return rms > 0.02 * rms.max()


def lines_at(samples: np.ndarray) -> list:
    """(start, seconds) of each line: from its first word (the first, then after each of
    the longest gaps) to a moment after its last."""
    window = RATE // 50
    on = loud(samples, window)
    gaps = []  # (length, where it starts, where it ends) of each quiet stretch between words
    start = None
    for i, words in enumerate(on):
        if not words and start is None:
            start = i
        elif words and start is not None:
            if start > 0:
                gaps.append((i - start, start, i))
            start = None
    longest = sorted(sorted(gaps, reverse=True)[: len(LINES) - 1], key=lambda g: g[2])
    starts = [int(np.argmax(on))] + [end for _, _, end in longest]
    ends = [quiet for _, quiet, _ in longest] + [len(on)]
    return [(s * window / RATE, (e - s) * window / RATE + LINGER) for s, e in zip(starts, ends)]


def main():
    OUT.parent.mkdir(parents=True, exist_ok=True)
    # Beside the assets, where Windows reaches it as a plain path.
    with tempfile.TemporaryDirectory(dir=ASSETS.parent) as folder:
        said = Path(folder) / "said.wav"
        speak(said)
        samples = read(said)
    # Its words from just before the first to just after the last, evened out.
    on = np.nonzero(loud(samples))[0]
    window = RATE // 50
    first, last = on[0] * window, (on[-1] + 1) * window
    samples = samples[max(0, first - int(LEAD_IN * RATE)) : last + RATE // 4]
    samples = samples / max(1e-6, np.abs(samples).max()) * 0.7
    with wave.open(str(OUT), "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(RATE)
        file.writeframes((samples * 32767).astype("<i2").tobytes())

    lines = lines_at(samples)
    rows = "".join(
        f'        (\n            time: {round(time, 2)},\n            text: "{text}",\n            seconds: {round(seconds, 2)},\n        ),\n'
        for (time, seconds), text in zip(lines, LINES)
    )
    settings = Path(str(OUT) + ".import.ron")
    settings.write_text(f"(\n    subtitles: [\n{rows}    ],\n)\n")
    print(f"{OUT.name}: {len(samples) / RATE:.2f} s, lines at {[(round(t, 2), round(d, 2)) for t, d in lines]}")


if __name__ == "__main__":
    main()
