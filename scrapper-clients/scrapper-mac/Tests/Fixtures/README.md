# Native image fixtures

| Fixture | Upstream source |
|---|---|
| `person-nasa.jpg` | NASA portrait of Eileen Collins, public domain, cropped and scaled from scikit-image 0.24.0 `data/astronaut.png` |
| `object-fruits.jpg` | OpenCV 4.14.0 `samples/data/fruits.jpg` |

The fruit photo is an unmodified public sample from the
[OpenCV release](https://github.com/opencv/opencv/tree/4.14.0).
[OpenCV.LICENSE](OpenCV.LICENSE) covers their provenance; OpenCV is not a runtime
inference dependency.

[The native harness](../native-processing.mjs) uses the person/object samples for
actual YOLO11n/provider execution and decision routing. Its named `inference`,
`integrity` and `protocol` groups select different boundaries. Blank, orientation
and corruption inputs are generated inside a caller-owned private directory and
removed afterward. These samples are not an accuracy benchmark or proof of
production browser/download behavior. Record only the groups actually executed.
