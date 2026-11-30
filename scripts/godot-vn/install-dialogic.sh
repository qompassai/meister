#!/bin/sh
# install-dialogic.sh PROJECT_DIR
#
# Installs the pinned Dialogic 2 addon into PROJECT_DIR/addons/dialogic.
# The addon is a pinned dependency, never vendored into a title repo:
# the release zip is fetched once into the pin cache and its sha256 is
# verified on every install. See dialogic-pin.env.
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# shellcheck disable=SC1091
. "$here/dialogic-pin.env"

project=${1:?usage: install-dialogic.sh PROJECT_DIR}
[ -f "$project/project.godot" ] || { echo "install-dialogic: no project.godot in $project" >&2; exit 2; }

cache="$DIALOGIC_PIN_CACHE/$DIALOGIC_VERSION"
zip="$cache/dialogic-$DIALOGIC_TAG.zip"
mkdir -p "$cache"
if [ ! -f "$zip" ]; then
    echo "install-dialogic: fetching $DIALOGIC_ZIP_URL"
    curl -fsSL -o "$zip.tmp" "$DIALOGIC_ZIP_URL"
    mv "$zip.tmp" "$zip"
fi
echo "$DIALOGIC_ZIP_SHA256  $zip" | sha256sum -c - >/dev/null \
    || { echo "install-dialogic: sha256 mismatch for $zip — pin cache poisoned, refusing" >&2; exit 1; }

if [ ! -d "$cache/addon/dialogic" ]; then
    rm -rf "$cache/extract" "$cache/addon"
    mkdir -p "$cache/extract" "$cache/addon"
    unzip -qo "$zip" -d "$cache/extract"
    cp -r "$cache/extract/dialogic-$DIALOGIC_TAG/addons/dialogic" "$cache/addon/dialogic"
    rm -rf "$cache/extract"
fi

mkdir -p "$project/addons"
rm -rf "$project/addons/dialogic"
cp -r "$cache/addon/dialogic" "$project/addons/dialogic"
version=$(sed -n 's/^version="\(.*\)"/\1/p' "$project/addons/dialogic/plugin.cfg")
echo "install-dialogic: installed Dialogic $version into $project/addons/dialogic"
