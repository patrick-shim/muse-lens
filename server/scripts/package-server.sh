#!/usr/bin/env bash
# The server package of a release: the image, its Compose file, the host programs and the
# scripts that change the database from one release to another and back.
#   scripts/package-server.sh BUILD OUTPUT.tar
# `muselens-ops update` on the server unpacks it. Nothing in it is private.
set -Eeuo pipefail
build=${1:?usage: package-server.sh BUILD OUTPUT.tar}
output=$(realpath -m -- "${2:?usage: package-server.sh BUILD OUTPUT.tar}")
cd "$(dirname -- "$0")/.."
[[ $build =~ ^[1-9][0-9]*$ ]] || { echo 'The build is a number.' >&2; exit 1; }
image=muselens-backend:build-$build
package=$(mktemp -d)
trap 'rm -rf -- "$package"' EXIT
mkdir "$package"/{bin,database}
# What runs says where it comes from: in the labels of the image, /healthz and --version.
told=(--build-arg "MUSELENS_COMMIT=$(git describe --always --abbrev=40 --exclude '*' --dirty)")
build_with=("${told[@]}" --build-arg "MUSELENS_BUILD_JOBS=${MUSELENS_BUILD_JOBS:-2}")
docker build --target unified "${build_with[@]}" --build-arg "MUSELENS_BUILD=$build" \
    --build-arg "MUSELENS_VERSION=$(sed -n 's/^  "version": "\(.*\)",$/\1/p' ../release.json)" --tag "$image" .
docker build --target compact-operations "${build_with[@]}" --output "type=local,dest=$package/bin" .
# The container has the same folders everywhere, so nothing in it names one of this computer.
here=(-e "$(git rev-parse --show-toplevel)/")
# The home folder of GitHub's machines is nobody's, and others make their programs there too.
[[ ${GITHUB_ACTIONS:-} == true || $HOME == /root ]] || here+=(-e "$HOME/")
container=$(docker create "$image")
found=0
docker export "$container" | grep -aqF "${here[@]}" || found=$?
docker rm "$container" >/dev/null
if grep -rqaF "${here[@]}" "$package/bin"; then found=0; fi
[[ $found == 1 ]] || { echo 'The package names a folder of this computer.' >&2; exit 1; }
docker save "$image" | gzip > "$package/image.tar.gz"
cp compose.unified.yaml "$package/"
cp operations/sql/product-release.sql "$package/database/"
find operations/sql/changes -name '*.sql' -exec cp -t "$package/database" {} +
chmod -R u=rwX,go= "$package"
chmod 700 "$package"/bin/*
mkdir -p -- "$(dirname -- "$output")"
tar --sort=name --owner=0 --group=0 --numeric-owner -cf "$output" -C "$package" .
