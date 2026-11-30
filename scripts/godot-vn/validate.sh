#!/bin/sh
# validate.sh PROJECT_DIR
#
# Full validation gate for a Dialogic-on-Godot VN project:
#   0. headless editor import — lets the Dialogic plugin register the
#      resource directories into project.godot and builds .godot/;
#   1. static layer (validate.py) — grammar, speakers, jump targets,
#      directory registration;
#   2. engine layer (probe_validate.gd) — Dialogic's own loaders parse
#      every .dtl/.dch under game-mode conditions.
# Exit 0 only if all layers pass. The probe file is removed afterwards.
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
project=${1:?usage: validate.sh PROJECT_DIR}
project=$(CDPATH= cd -- "$project" && pwd)
godot_bin=${GODOT:-godot}

[ -d "$project/addons/dialogic" ] || {
    echo "validate: addons/dialogic missing — run install-dialogic.sh first" >&2
    exit 2
}

echo "== import (headless editor) =="
# --quit-after, not --quit: with an immediate quit the Dialogic plugin
# exits before its directory scan finishes and project.godot keeps
# empty dialogic/directories/* (measured on the trial title).
"$godot_bin" --headless --editor --quit-after 300 --path "$project" >/dev/null 2>&1 || {
    echo "validate: headless editor import failed" >&2
    exit 1
}

echo "== layer 1: static =="
python3 "$here/validate.py" "$project"

echo "== layer 2: engine =="
probe_dir="$project/.meister_validate"
mkdir -p "$probe_dir"
cp "$here/probe_validate.gd" "$probe_dir/probe_validate.gd"
trap 'rm -rf "$probe_dir"' EXIT INT TERM
files=$(cd "$project" && find . -path ./addons -prune -o -path ./.godot -prune -o \
    \( -name '*.dtl' -o -name '*.dch' \) -print | sed 's|^\./|res://|' | paste -sd, -)
"$godot_bin" --headless --path "$project" \
    --script "res://.meister_validate/probe_validate.gd" -- --files="$files"
echo "validate: PASS $project"
