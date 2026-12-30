#!/usr/bin/env bash
# The server package of a release: the image, its Compose file, the host programs, their units and
# the scripts that change the database from one release to another and back. With it goes the script
# that installs it on an empty computer, which publish.sh also puts beside the package.
#   scripts/package-server.sh OUTPUT.tar
# `muselens-ops update` on the server unpacks it. Nothing in it is private.
set -Eeuo pipefail
usage() { sed -n '2,/^set /{/^set /!p;}' "$0" >&2; exit 2; }
[[ $# == 1 && $1 != -* ]] || usage
output=$(realpath -m -- "$1")
cd "$(dirname -- "$0")/.."
# The programs look for the image under the build that they have themselves.
build=$(sed -n 's/^pub const SERVER_BUILD: i64 = \([0-9]*\);$/\1/p' crates/core/src/base/product.rs)
[[ -n $build ]] || { echo 'The build of this server could not be read.' >&2; exit 1; }
image=muselens-backend:build-$build
package=$(mktemp -d)
trap 'rm -rf -- "$package"' EXIT
mkdir "$package"/{bin,database,systemd}
# What runs says where it comes from: in the labels of the image, /healthz and --version.
told=(--build-arg "MUSELENS_COMMIT=$(bash ../scripts/commit.sh)")
build_with=("${told[@]}" --build-arg "MUSELENS_BUILD_JOBS=${MUSELENS_BUILD_JOBS:-2}")
docker build --target unified "${build_with[@]}" --build-arg "MUSELENS_BUILD=$build" --build-arg "MUSELENS_MADE=$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
    --build-arg "MUSELENS_VERSION=$(sed -n 's/^pub const SERVER_VERSION: &str = "\(.*\)";$/\1/p' crates/core/src/base/product.rs)" --tag "$image" .
docker build --target compact-operations "${build_with[@]}" --output "type=local,dest=$package/bin" .
# The container has the same folders everywhere, so nothing in it names one of this computer.
here=(-e "$(cd .. && pwd -P)/")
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
cp operations/systemd/muselens-* "$package/systemd/"
repository=$(sed -n 's/^  "repository": "\(.*\)",$/\1/p' ../release.json)
[[ -n $repository ]] || { echo 'The place of the releases could not be read.' >&2; exit 1; }
sed "s|@RELEASES@|https://github.com/$repository/releases|" scripts/install-server.sh > "$package/install-server.sh"
cp operations/sql/product-release.sql "$package/database/"
find operations/sql/changes -name '*.sql' -exec cp -t "$package/database" {} +
chmod -R u=rwX,go= "$package"
chmod 700 "$package"/bin/*
mkdir -p -- "$(dirname -- "$output")"
tar --sort=name --owner=0 --group=0 --numeric-owner -cf "$output" -C "$package" .
