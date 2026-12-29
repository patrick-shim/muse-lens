# Native image fixtures

| Fixture | Upstream source |
|---|---|
| `person-nasa.jpg` | NASA portrait of Eileen Collins, public domain, cropped and scaled from scikit-image 0.24.0 `data/astronaut.png` |
| `object-fruits.jpg` | OpenCV 4.14.0 `samples/data/fruits.jpg` |

The fruit photo is an unmodified public sample from the
[OpenCV release](https://github.com/opencv/opencv/tree/4.14.0).
[OpenCV.LICENSE](OpenCV.LICENSE) covers their provenance; OpenCV is not a runtime
inference dependency.

[The harness of the Mac](../../../mac/Tests/native-processing.mjs) and
[`Build-Processing.ps1 -Verify`](../../../windows/Scripts/Build-Processing.ps1) use the
person/object samples for actual YOLO11n execution and decision routing. Other inputs are made
in a private folder and removed afterward. These samples are not an accuracy benchmark.
