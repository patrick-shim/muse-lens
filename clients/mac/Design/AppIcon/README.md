# App icon sources

[master-instagram.png](master-instagram.png) is the approved 1254×1254 gradient
artwork. [master.png](master.png) is the retained 1254×1254 reference artwork.
They are design sources, not additional application builds.

The ten production PNG slots in [Assets/AppIcon.iconset](../../Assets/AppIcon.iconset)
cover macOS sizes from 16×16 through 1024×1024. Packaging compiles them into
`MuseLens.icns` using macOS `iconutil`; the UI asset uses
`icon_512x512.png`. Exact packaged assets belong to signed inventory qualification.
No Xcode asset catalog is used.

Keep the masters and production slots. Generated review images, icon compilations
and build/check logs are owned disposable outputs, not required design source.
