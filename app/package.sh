#!/usr/bin/env bash
# Builds Gesture Control for Windows or Linux into app/dist, as a folder and a .zip or .tar.gz.
# On Windows, run it from Git Bash. Needs rustup, curl and python3. (On a Mac, use bundle.sh.)
set -euo pipefail
cd "$(dirname "$0")"

model=https://storage.googleapis.com/mediapipe-models/hand_landmarker/hand_landmarker/float16/1/hand_landmarker.task
model_sha=fbc2a30080c3c557093b5ddfc334698132eb341044ccee322ccf8bcf3607cde1
face=https://storage.googleapis.com/mediapipe-models/face_landmarker/face_landmarker/float16/1/face_landmarker.task
face_sha=64184e229b263107bc2b804c6625db1341ff2bb731874b0bcc2fe6544e0bc9ff
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64)
    system=linux-x86_64 exe=gesture-control libs=libmediapipe.so
    wheel=https://files.pythonhosted.org/packages/14/e0/bbdf6948cc8013ba8fd694c3ea91759b2d077d1fb91fe71eef91e19cb6cf/mediapipe-1.4.0-py3-none-manylinux_2_28_x86_64.whl
    wheel_sha=cb7847db594a20f00b057105000508492d00af1036824528c9a206e29a8f6b76 ;;
  Linux-aarch64)
    system=linux-arm64 exe=gesture-control libs=libmediapipe.so
    wheel=https://files.pythonhosted.org/packages/c8/e1/f2382e6b0fc13d9224d2c6b93a8d95b127e81fe7bb9e3ffc2534d8f7a573/mediapipe-1.4.0-py3-none-manylinux_2_28_aarch64.whl
    wheel_sha=ade464874424f2ac2b6562f20fa66e28b9107792bfa123073fe29e6bd698a835 ;;
  MINGW*-x86_64 | MSYS*-x86_64 | CYGWIN*-x86_64)
    system=windows-x64 exe=gesture-control.exe libs="libmediapipe.dll dxcompiler.dll"
    wheel=https://files.pythonhosted.org/packages/e2/d7/39833dd73c62f82802000b98c579a7e0beabb0b0a67b26c2536ccb0f1582/mediapipe-1.4.0-py3-none-win_amd64.whl
    wheel_sha=584822d48995141ba4ee0611b710258dfbe06ec8e413ccbe0de52a903d20daef ;;
  *) echo "Gesture Control doesn't build on $(uname -s) $(uname -m) yet."; exit 1 ;;
esac
python=$(command -v python3 || command -v python)

# get <url> <sha256> <file>: downloads once, and refuses anything that isn't the exact file expected.
get() {
  [[ -f $3 ]] || { echo "Downloading $(basename "$3")"; curl -fsSL -o "$3.part" "$1"; mv "$3.part" "$3"; }
  "$python" - "$2" "$3" <<'PY' || { echo "$(basename "$3") isn't the expected file. Delete it and try again."; exit 1; }
import hashlib, sys
sys.exit(hashlib.sha256(open(sys.argv[2], "rb").read()).hexdigest() != sys.argv[1])
PY
}
mkdir -p vendor
get "$wheel" "$wheel_sha" "vendor/mediapipe-1.4.0-$system.whl"
get "$model" "$model_sha" vendor/hand_landmarker.task
get "$face" "$face_sha" vendor/face_landmarker.task

cargo build --release -p gesture-control

version=$(sed -n 's/^version = "\(.*\)"/\1/p' ui/Cargo.toml | head -1)
name="Gesture-Control-$version-$system"
out="dist/$name"
rm -rf "$out" && mkdir -p "$out"
cp "${CARGO_TARGET_DIR:-target}/release/$exe" "$out/"
cp vendor/hand_landmarker.task vendor/face_landmarker.task "$out/"
"$python" - "vendor/mediapipe-1.4.0-$system.whl" "$out" $libs <<'PY'
import sys, zipfile
wheel, out, names = sys.argv[1], sys.argv[2], sys.argv[3:]
with zipfile.ZipFile(wheel) as z:
    for n in names:
        with open(f"{out}/{n}", "wb") as f: f.write(z.read(f"mediapipe/tasks/c/{n}"))
PY

cd dist
if [[ $system == windows-* ]]; then
  rm -f "$name.zip"
  "$python" -c "import shutil, sys; shutil.make_archive(sys.argv[1], 'zip', '.', sys.argv[1])" "$name"
  echo "Built $PWD/$name.zip"
else
  cat > "$name/gesture-control.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Gesture Control
Comment=Hand and face gestures for any app
Exec=gesture-control
Categories=Utility;Accessibility;
DESKTOP
  tar -czf "$name.tar.gz" "$name"
  echo "Built $PWD/$name.tar.gz"
fi
