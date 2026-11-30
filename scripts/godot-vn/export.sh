#!/bin/sh
# export.sh PROJECT_DIR PRESET OUTPUT_PATH
#
# Build/export invocation through the slipway Godot route
# (~/workspace/slipway-build-20261027/profiles/godot.md): headless
# import, then --export-release with the project's committed
# export_presets.cfg. PRESET is a preset name from that file
# (the trial title ships "Linux" and "Android").
#
# Android: slipway's signing split applies — proof builds sign with a
# build-local debug keystore only; releases use the Matt-only keystore
# ceremony or slipway_sign, never this script. If no debug keystore is
# configured in the Godot editor settings, one is generated and the
# editor settings are pointed at it (build-local, primo only).
set -eu
project=${1:?usage: export.sh PROJECT_DIR PRESET OUTPUT_PATH}
preset=${2:?usage: export.sh PROJECT_DIR PRESET OUTPUT_PATH}
output=${3:?usage: export.sh PROJECT_DIR PRESET OUTPUT_PATH}
project=$(CDPATH= cd -- "$project" && pwd)
godot_bin=${GODOT:-godot}
export JAVA_HOME=${JAVA_HOME:-/usr/lib/jvm/java-17-openjdk}
export ANDROID_HOME=${ANDROID_HOME:-/opt/android-sdk}

if [ "$preset" = "Android" ]; then
    settings="$HOME/.config/godot/editor_settings-4.7.tres"
    ks_dir="$HOME/.local/share/godot/keystores"
    ks="$ks_dir/debug.keystore"
    mkdir -p "$ks_dir"
    if [ ! -f "$ks" ]; then
        keytool -genkeypair -keystore "$ks" -alias androiddebugkey \
            -keyalg RSA -keysize 2048 -validity 10000 \
            -storepass android -keypass android \
            -dname "CN=Android Debug,O=Android,C=US" >/dev/null 2>&1
        echo "export: generated build-local debug keystore $ks"
    fi
    if [ -f "$settings" ]; then
        # The headless exporter reads SDK/keystore paths from the
        # editor settings only (ANDROID_HOME is not consulted), and
        # primo's settings carried a stale ~/Android/Sdk path. Repair
        # exactly the entries that are missing or unusable.
        python3 - "$settings" "$ks" "$ANDROID_HOME" "$JAVA_HOME" <<'PYEOF'
import os, re, sys
path, ks, sdk, java = sys.argv[1:5]
with open(path) as f:
    body = f.read()

def current(key):
    m = re.search(rf'^{re.escape(key)} = "(.*)"$', body, re.M)
    return m.group(1) if m else None

def put(key, value):
    global body
    line = f'{key} = "{value}"'
    if re.search(rf'^{re.escape(key)} = .*$', body, re.M):
        body = re.sub(rf'^{re.escape(key)} = .*$', line, body, flags=re.M)
    else:
        body += line + "\n"
    print(f"export: editor setting {key} -> {value}")

if current("export/android/debug_keystore") != ks:
    put("export/android/debug_keystore", ks)
sdk_now = current("export/android/android_sdk_path")
if not sdk_now or not os.access(os.path.join(sdk_now, "platform-tools", "adb"), os.X_OK):
    put("export/android/android_sdk_path", sdk)
java_now = current("export/android/java_sdk_path")
if not java_now or not os.path.isdir(java_now):
    put("export/android/java_sdk_path", java)
with open(path, "w") as f:
    f.write(body)
PYEOF
    fi
fi

mkdir -p "$(dirname -- "$output")"
"$godot_bin" --headless --path "$project" --import >/dev/null 2>&1 || true
"$godot_bin" --headless --path "$project" --export-release "$preset" "$output"
echo "export: wrote $output"
