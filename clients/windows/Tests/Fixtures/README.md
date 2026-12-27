# Native image fixtures

| Fixture | Upstream source |
|---|---|
| `person-nasa.jpg` | NASA portrait of Eileen Collins, public domain, cropped and scaled from scikit-image 0.24.0 `data/astronaut.png` |
| `object-fruits.jpg` | OpenCV 4.14.0 `samples/data/fruits.jpg` |

The fruit photo is an unmodified public sample from the
[OpenCV release](https://github.com/opencv/opencv/tree/4.14.0).
[OpenCV.LICENSE](OpenCV.LICENSE) covers their provenance; OpenCV is not a runtime
inference dependency.

[`Build-Processing.ps1 -Verify`](../../Scripts/Build-Processing.ps1) uses the
samples to check actual WIC decoding and CPU person/no-person decisions. The
build stages these inputs and generated integrity fixtures privately and removes
them afterward. The samples measure fixture behavior only.
