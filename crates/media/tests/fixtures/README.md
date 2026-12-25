<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Media test fixtures

Synthetic 0.25-second, 16 kHz mono AAC-LC sine-tone files used by the native
decoder tests. They are generated test data (no third-party content) and are
checked in so the test suite does not require `ffmpeg`:

```powershell
ffmpeg -y -f lavfi -i "sine=frequency=440:duration=0.25:sample_rate=16000" `
  -ac 1 -c:a aac -b:a 16k aac-lc-16k-mono.m4a
ffmpeg -y -f lavfi -i "sine=frequency=440:duration=0.25:sample_rate=16000" `
  -ac 1 -c:a aac -b:a 16k aac-lc-16k-mono.mkv
```
