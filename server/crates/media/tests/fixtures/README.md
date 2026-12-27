# Synthetic image sequences

These fixtures contain two 16 × 16 generated test-pattern frames. They contain no
external images, user photographs, credentials, or downloaded third-party assets.
Reading these three committed sequence fixtures requires no FFmpeg or encoder.
Other decoder tests generate static fixtures using native test-only encoders,
as described below.

They were generated with FFmpeg 8.0.1 using the following shared input:

```
-f lavfi -i testsrc2=size=16x16:rate=2:duration=1 -frames:v 2
```

The format-specific encoder/muxer arguments were:

- AVIF: `-c:v libaom-av1 -cpu-used 8 -threads 1 -still-picture 0 -f avif`
- PNG: `-c:v apng -threads 1 -plays 0 -f apng`
- WebP: `-c:v libwebp_anim -lossless 1 -threads 1 -f webp`

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| two-frame.avif | 1203 | 8f5083f28cc56082839d972a7d59d5c67a3753da9e2569db52f08fa2c5d1cfd1 |
| two-frame.png | 537 | 7c2ae8b90c4cc39117453830cf1741c66fb30e5cc339a215b98ef855f9c38681 |
| two-frame.webp | 918 | 0ec91f714cb8d90d1bb26b9d46b5b97f4b7d0dccd06d96ff1a3c3ff3583d70fc |

Static HEIC/HEIF and AVIF fixtures are generated from synthetic RGB pixels by the
native test code using the qualification image's test-only encoders. Production
worker images install decoder plugins only.
