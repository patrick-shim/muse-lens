#!/bin/bash
# Builds the libraries that the native photo processing of the Mac app needs.
#   prepare-native-dependencies.sh /ABSOLUTE/FOLDER
set -euo pipefail
umask 077

[[ $# == 1 && "$1" == /* && -d "$1" && ! -L "$1" ]] || {
  printf 'Provide an existing private dependency output directory.\n' >&2; exit 1;
}
native_dir=$(cd "$1" && pwd -P)
[[ "$native_dir" == "$1" && $(stat -f '%u' "$native_dir") == $(id -u) && $(stat -f '%Lp' "$native_dir") == 700 ]] || exit 1
[[ $(uname -s) == Darwin && $(uname -m) == arm64 ]] || {
  printf 'This codec adapter build requires macOS arm64; shared inference uses CMake on other platforms.\n' >&2; exit 1;
}
mkdir -p "$native_dir/downloads" "$native_dir/source"
active_download=''
trap 'if [[ -n "$active_download" ]]; then rm -f "$active_download"; fi' EXIT
fetch() {
  local url=$1 file=$2 digest=$3
  [[ ! -L "$file" ]] || exit 1
  if [[ ! -f "$file" ]]; then
    active_download=$(mktemp "$native_dir/downloads/download.XXXXXXXX")
    curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' "$url" -o "$active_download"
    [[ $(shasum -a 256 "$active_download" | awk '{print $1}') == "$digest" ]] || exit 1
    mv "$active_download" "$file"
    active_download=''
  fi
  [[ $(shasum -a 256 "$file" | awk '{print $1}') == "$digest" ]] || exit 1
}
unpack() {
  local archive=$1 directory=$2
  if [[ ! -d "$directory" ]]; then
    # All archives are pinned before extraction into the private owned output.
    tar -tzf "$archive" | awk 'BEGIN {ok=1} /^\// {ok=0} /(^|\/)\.\.(\/|$)/ {ok=0} END {exit !ok}'
    tar -xzf "$archive" -C "$native_dir/source"
  fi
  [[ ! -L "$directory" && -d "$directory" ]] || exit 1
}

arch=${MUSELENS_NATIVE_ARCH:-arm64}
[[ "$arch" == arm64 ]] || exit 1
runtime_archive="$native_dir/downloads/onnxruntime-osx-arm64-1.31.1.tgz"
fetch https://github.com/microsoft/onnxruntime/releases/download/v1.31.1/onnxruntime-osx-arm64-1.31.1.tgz \
  "$runtime_archive" 2e1344a1926ee50eb25b38153cb6992c3567515aef0e677a1a520a1798896d6f
runtime_source="$native_dir/source/onnxruntime-osx-arm64-1.31.1"
unpack "$runtime_archive" "$runtime_source"

jpeg_archive="$native_dir/downloads/libjpeg-turbo-3.2.0.tar.gz"
fetch https://github.com/libjpeg-turbo/libjpeg-turbo/releases/download/3.2.0/libjpeg-turbo-3.2.0.tar.gz \
  "$jpeg_archive" 6f30092cef9fb839779646608f4ee14ae3cbac989c47fa05e841b0841f09878e
jpeg_source="$native_dir/source/libjpeg-turbo-3.2.0"
unpack "$jpeg_archive" "$jpeg_source"
jpeg_configure=(cmake -S "$jpeg_source" -B "$native_dir/jpeg-build" -G Ninja
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$native_dir/jpeg" \
  -DCMAKE_OSX_ARCHITECTURES="$arch" -DCMAKE_OSX_DEPLOYMENT_TARGET=14.0 \
  -DENABLE_SHARED=OFF -DENABLE_STATIC=ON -DWITH_SIMD=OFF -DWITH_TURBOJPEG=ON)
if cmake --help-policy CMP0219 >/dev/null 2>&1; then
  jpeg_configure+=(-DCMAKE_POLICY_DEFAULT_CMP0219=NEW)
fi
"${jpeg_configure[@]}"
cmake --build "$native_dir/jpeg-build" --parallel 4
cmake --install "$native_dir/jpeg-build"

png_archive="$native_dir/downloads/libpng-1.6.57.tar.gz"
fetch https://codeload.github.com/pnggroup/libpng/tar.gz/95ab3fdca83ea294efd3b092e9a53c5a39886444 \
  "$png_archive" 94545cd40229f31bb2edc48843a2697adf27bc8c8e979ae3d22f83f39915ad96
png_source="$native_dir/source/libpng-95ab3fdca83ea294efd3b092e9a53c5a39886444"
unpack "$png_archive" "$png_source"
mkdir -p "$native_dir/png-build" "$native_dir/png/include" "$native_dir/png/lib"
cp "$png_source/scripts/pnglibconf.h.prebuilt" "$native_dir/png/include/pnglibconf.h"
png_objects=()
for unit in png pngerror pngget pngmem pngpread pngread pngrio pngrtran pngrutil pngset pngtrans pngwio pngwrite pngwtran pngwutil; do
  object="$native_dir/png-build/$unit.o"
  xcrun clang -O2 -arch "$arch" -mmacosx-version-min=14.0 -Werror -DPNG_ARM_NEON_OPT=0 \
    -I "$native_dir/png/include" -I "$png_source" -c "$png_source/$unit.c" -o "$object"
  png_objects+=("$object")
done
xcrun ar rcs "$native_dir/png/lib/libpng16.a" "${png_objects[@]}"
cp "$png_source/png.h" "$png_source/pngconf.h" "$native_dir/png/include/"
printf 'Pinned native dependencies prepared. Set ORT_ROOT=%s and CODEC_ROOT=%s for NativeProcessing/build.sh.\n' "$runtime_source" "$native_dir"
