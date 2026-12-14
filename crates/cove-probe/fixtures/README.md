# Probe media fixtures

These files are small synthetic test assets generated for the compatibility probe. They contain test patterns, color bars, or tones rather than personal media or copied third-party media.

| File | Purpose | Approximate shape |
| --- | --- | --- |
| `animated.gif` | GIF decode and animation-capability smoke test | 96 × 64 GIF |
| `image.heic` | Platform HEIC decode probe | 40 × 80 HEIC |
| `image.jpg` | Baseline JPEG decode and canvas probe | 96 × 64 JPEG |
| `image.png` | PNG decode, byte-range, and canvas probe | 96 × 64 PNG |
| `image.webp` | WebP decode and canvas probe | 96 × 64 WebP |
| `video-av1.webm` | AV1 playback support probe | 160 × 90 AV1 WebM |
| `video-h264.mp4` | H.264 playback and range-seek probe | 160 × 90, 2 seconds |
| `video-hevc.mp4` | HEVC playback and range-seek probe | 160 × 90, 2 seconds |
| `video-vp9.webm` | VP9 playback and range-seek probe | 160 × 90 VP9 WebM |
| `audio-aac.m4a` | AAC playback probe | 1 second AAC |
| `audio-mp3.mp3` | MP3 playback probe | 1 second MP3 |

The audio/video fixtures decode with FFmpeg locally. Decode support in FFmpeg is intentionally not evidence that the platform webview can play the same file; that difference is one of the behaviors the probe measures.

Do not replace these files with personal media, copied web media, or large high-resolution samples. If a format matrix needs a more realistic fixture, document its provenance and license before checking it in.
