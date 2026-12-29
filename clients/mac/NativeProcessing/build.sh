#!/bin/bash
# Builds the native photo processing of the Mac app into an existing private folder.
#   build.sh /ABSOLUTE/FOLDER
set -euo pipefail
umask 077
project_dir=$(cd "$(dirname "$0")/.." && pwd -P)
[[ $# == 1 && "$1" == /* && -d "$1" && ! -L "$1" ]] || { printf 'Provide an existing private native output directory.\n' >&2; exit 1; }
output=$(cd "$1" && pwd -P)
[[ "$output" == "$1" && $(stat -f '%u' "$output") == $(id -u) && $(stat -f '%Lp' "$output") == 700 ]] \
  || { printf 'Native output must be a canonical owner-only directory.\n' >&2; exit 1; }
cd "$project_dir"
[[ -n "${ORT_ROOT:-}" && "$ORT_ROOT" == /* && -d "$ORT_ROOT/include" && -f "$ORT_ROOT/lib/libonnxruntime.dylib" ]] \
  || { printf 'ORT_ROOT must identify the pinned native runtime package.\n' >&2; exit 1; }
shared="$project_dir/../shared-processing"
codec_root=${CODEC_ROOT:-"$project_dir/.native"}
includes=(-I "$shared" -isystem "$ORT_ROOT/include" -I "$codec_root/jpeg/include" -I "$codec_root/png/include")
arch=${MUSELENS_NATIVE_ARCH:-arm64}
[[ "$arch" == arm64 ]] || exit 1
/usr/bin/lipo "$ORT_ROOT/lib/libonnxruntime.dylib" -verify_arch "$arch"
flags=(-std=c++17 -fobjc-arc -fobjc-arc-exceptions -O2 -arch "$arch" -mmacosx-version-min=14.0 -Werror -Wall -Wextra)
for source in NativeDetector NativeImageInspector StrictJSON ImageAnalysis Processor; do
  source_flags=("${flags[@]}")
  xcrun clang++ "${source_flags[@]}" "${includes[@]}" \
    -c "NativeProcessing/$source.mm" -o "$output/$source.o"
done
xcrun clang++ -std=c++17 -O2 -arch "$arch" -mmacosx-version-min=14.0 -Werror -Wall -Wextra \
  "${includes[@]}" -c "$shared/YoloDetector.cpp" -o "$output/YoloDetector.o"
[[ ! -L "$output/runtime" ]] || exit 1
mkdir -p -m 700 "$output/runtime"
cp -L "$ORT_ROOT/lib/libonnxruntime.dylib" "$output/runtime/libonnxruntime.dylib"
if codesign -dv "$output/runtime/libonnxruntime.dylib" >/dev/null 2>&1; then
  codesign --remove-signature "$output/runtime/libonnxruntime.dylib"
fi
install_name_tool -id @rpath/libonnxruntime.dylib "$output/runtime/libonnxruntime.dylib"
codesign --force --sign - "$output/runtime/libonnxruntime.dylib"
xcrun clang++ "${flags[@]}" "$output/NativeDetector.o" "$output/NativeImageInspector.o" \
  "$output/StrictJSON.o" "$output/ImageAnalysis.o" "$output/Processor.o" "$output/YoloDetector.o" \
  -L "$output/runtime" -lonnxruntime -Wl,-rpath,@loader_path/../Frameworks/Processing \
  "$codec_root/jpeg/lib/libturbojpeg.a" "$codec_root/png/lib/libpng16.a" -lz -Wl,-fatal_warnings \
  -framework Foundation -framework CoreGraphics -framework ImageIO -framework UniformTypeIdentifiers \
  -o "$output/muselens-processor"
/usr/bin/lipo "$output/muselens-processor" -verify_arch "$arch"
printf 'Native processor built for macOS %s.\n' "$arch"
