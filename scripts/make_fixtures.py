"""Generates binary test fixtures (run once; outputs are committed under tests/fixtures)."""
import math
import struct
import wave

with wave.open('tests/fixtures/tone.wav', 'wb') as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(8000)
    frames = b''.join(
        struct.pack('<h', int(12000 * math.sin(2 * math.pi * 440 * i / 8000))) for i in range(8000)
    )
    w.writeframes(frames)
print('tone.wav written')
