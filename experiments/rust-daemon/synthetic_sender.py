#!/usr/bin/env python3
"""Emit raw 48 kHz mono s16le 20 ms PCM frames to stdout (synthetic only)."""

import argparse
import math
import os
import struct
import sys
import time

SAMPLE_RATE = 48000
FRAME_SAMPLES = 960
FRAME_BYTES = 1920
FRAMES_PER_SEC = 50
FRAME_PERIOD = 1.0 / FRAMES_PER_SEC
FREQUENCY_HZ = 440.0


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Write fixed 1920-byte synthetic PCM frames to stdout."
    )
    parser.add_argument(
        "--seconds",
        type=float,
        default=0,
        metavar="N",
        help="duration to send; 0 runs forever (default: 0)",
    )
    parser.add_argument(
        "--start-delay-ms",
        type=float,
        default=0,
        metavar="N",
        help="sleep before the first frame (default: 0)",
    )
    parser.add_argument(
        "--amplitude",
        type=int,
        default=8192,
        metavar="A",
        help="sine amplitude for int16 samples (default: 8192)",
    )
    return parser.parse_args()


def build_frame(phase: float, phase_step: float, amplitude: int) -> tuple[bytes, float]:
    samples = []
    for _ in range(FRAME_SAMPLES):
        value = int(round(amplitude * math.sin(phase)))
        if value > 32767:
            value = 32767
        elif value < -32768:
            value = -32768
        samples.append(value)
        phase += phase_step
        if phase >= 2.0 * math.pi:
            phase -= 2.0 * math.pi
    return struct.pack(f"<{FRAME_SAMPLES}h", *samples), phase


def main() -> int:
    args = parse_args()
    if args.seconds < 0:
        print("--seconds must be >= 0", file=sys.stderr)
        return 2
    if args.start_delay_ms < 0:
        print("--start-delay-ms must be >= 0", file=sys.stderr)
        return 2
    if args.amplitude < 0 or args.amplitude > 32768:
        print("--amplitude must be in 0..32768", file=sys.stderr)
        return 2

    if args.start_delay_ms > 0:
        time.sleep(args.start_delay_ms / 1000.0)

    total_frames = (
        None if args.seconds == 0 else max(0, int(round(args.seconds * FRAMES_PER_SEC)))
    )
    phase = 0.0
    phase_step = 2.0 * math.pi * FREQUENCY_HZ / SAMPLE_RATE
    out = sys.stdout.buffer
    frame_index = 0
    next_deadline = time.monotonic()

    try:
        while total_frames is None or frame_index < total_frames:
            frame, phase = build_frame(phase, phase_step, args.amplitude)
            if len(frame) != FRAME_BYTES:
                raise RuntimeError("internal frame size mismatch")
            out.write(frame)
            out.flush()
            frame_index += 1

            next_deadline += FRAME_PERIOD
            delay = next_deadline - time.monotonic()
            if delay > 0:
                time.sleep(delay)
    except BrokenPipeError:
        try:
            devnull = os.open(os.devnull, os.O_WRONLY)
            os.dup2(devnull, sys.stdout.fileno())
            os.close(devnull)
        except OSError:
            pass
        return 0
    except KeyboardInterrupt:
        return 0
    return 0


if __name__ == "__main__":
    sys.exit(main())
