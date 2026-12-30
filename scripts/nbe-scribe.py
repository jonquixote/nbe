#!/usr/bin/env python3
"""Writes down what is said, a word at a time (SPEC v0.4.46 row 85).

The engine starts it and gives it the operator's microphone: 16-bit samples, one
channel, 16 kHz, on standard input, until that closes. It writes one JSON line
for each thing on standard output, all times in samples since the first:

  {"on": "ready"}                                       it listens
  {"on": "word", "word": "Good", "at": 16000, "len": 3200}
  {"on": "pause"}                                       a moment of silence
  {"on": "heard", "at": 32000}                          how far it is

The model decides once and takes no word back, so a word is written as soon as
the next one begins. One it heard where there was no sound at all is not. Nothing
is kept and nothing leaves this Mac.

  nbe-scribe.py MODEL_DIR

MODEL_DIR holds tokens.txt and one encoder*, decoder* and joiner* .onnx file.
"""
import glob
import json
import os
import sys

RATE = 16_000
# A tenth of a second at a time.
STEP = RATE // 10
# Quieter than a room is, as a share of full scale (-66 dB).
SILENT = 0.0005
# What a model writes before the first letters of a word.
NEW_WORD = ("\u2581", " ")


def say(**line):
    sys.stdout.write(json.dumps(line, ensure_ascii=False) + "\n")
    sys.stdout.flush()


class Words:
    """The words of one sentence, from the pieces a model writes."""

    def __init__(self):
        self.seen = 0
        self.word = ""
        self.at = self.last = 0

    def more(self, pieces, times):
        """The pieces so far, with when each began; the words that are whole."""
        whole = []
        for piece, at in zip(pieces[self.seen:], times[self.seen:]):
            text = piece.strip("".join(NEW_WORD))
            if piece.startswith(NEW_WORD) and self.word:
                whole.append(self.close(at))
            if text:
                if not self.word:
                    self.at = at
                self.word += text
                self.last = at
        self.seen = max(self.seen, len(pieces))
        return whole

    def close(self, until=None):
        """The word that is open, which lasted until `until`; no longer than it takes to say one."""
        end = self.last + RATE // 4 if until is None else min(until, self.last + RATE // 2)
        word, at, self.word = self.word, self.at, ""
        return word, at, max(end - at, 1)

    def end(self):
        rest = [self.close()] if self.word else []
        self.seen = 0
        return rest


class Loud:
    """How loud it was, a step at a time, for the last minute."""

    def __init__(self):
        self.first = 0
        self.steps = []

    def more(self, peak):
        self.steps.append(peak)
        if len(self.steps) > 600:
            self.steps.pop(0)
            self.first += 1

    def was(self, at, length):
        """Whether there was a sound then, or a step before or after."""
        from_ = max(0, at // STEP - 1 - self.first)
        return max(self.steps[from_:(at + length) // STEP + 2 - self.first], default=1) > SILENT


def pick(folder, part):
    found = sorted(glob.glob(os.path.join(folder, f"*{part}*.onnx")))
    # Of a small and a large form of the same, the small one: this Mac has a show to run.
    small = [f for f in found if "int8" in os.path.basename(f)]
    if not found:
        sys.exit(f"nbe-scribe: no {part}*.onnx in {folder}")
    return (small or found)[0]


def recognizer(folder):
    import sherpa_onnx

    return sherpa_onnx.OnlineRecognizer.from_transducer(
        tokens=os.path.join(folder, "tokens.txt"),
        encoder=pick(folder, "encoder"),
        decoder=pick(folder, "decoder"),
        joiner=pick(folder, "joiner"),
        num_threads=1,
        sample_rate=RATE,
        feature_dim=80,
        provider="cpu",
        decoding_method="greedy_search",
        enable_endpoint_detection=True,
        rule1_min_trailing_silence=1.2,
        rule2_min_trailing_silence=0.6,
        rule3_min_utterance_length=20,
    )


def listen(rec, sound):
    import numpy as np

    stream, words, loud = rec.create_stream(), Words(), Loud()
    heard = told = 0

    def write(whole):
        for word, at, length in whole:
            if loud.was(at, length):
                say(on="word", word=word, at=at, len=length)

    say(on="ready")
    while True:
        piece = sound.read(STEP * 2)
        if not piece:
            return
        samples = np.frombuffer(piece[: len(piece) // 2 * 2], np.int16).astype(np.float32) / 32768
        heard += len(samples)
        loud.more(float(np.abs(samples).max(initial=0)))
        stream.accept_waveform(RATE, samples)
        while rec.is_ready(stream):
            rec.decode_stream(stream)
        so_far = rec.get_result_all(stream)
        times = [round((so_far.start_time + t) * RATE) for t in so_far.timestamps]
        write(words.more(so_far.tokens, times))
        if rec.is_endpoint(stream):
            rest = words.end()
            write(rest)
            if rest or so_far.tokens:
                say(on="pause")
            rec.reset(stream)
        if heard - told >= RATE:
            told = heard
            say(on="heard", at=heard)


def main():
    if len(sys.argv) != 2 or not os.path.isdir(sys.argv[1]):
        sys.exit("nbe-scribe.py MODEL_DIR")
    listen(recognizer(sys.argv[1]), sys.stdin.buffer)


if __name__ == "__main__":
    main()
