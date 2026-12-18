#!/bin/zsh
# Builds "Gesture Control.app" into app/dist. Needs rustup and Xcode's command line tools.
set -euo pipefail
cd "${0:A:h}"

wheel=https://files.pythonhosted.org/packages/7f/28/e8553478aa3690c3c6fe23ea8e75c997742facc8a534b39f978b69a7c01d/mediapipe-1.4.0-py3-none-macosx_11_0_arm64.whl
wheel_sha=375da7a3b4e4d5ffbcdbef53b849bc51e029c0d8a306da961df43a2964710b31
model=https://storage.googleapis.com/mediapipe-models/hand_landmarker/hand_landmarker/float16/1/hand_landmarker.task
model_sha=fbc2a30080c3c557093b5ddfc334698132eb341044ccee322ccf8bcf3607cde1
face=https://storage.googleapis.com/mediapipe-models/face_landmarker/face_landmarker/float16/1/face_landmarker.task
face_sha=64184e229b263107bc2b804c6625db1341ff2bb731874b0bcc2fe6544e0bc9ff

# get <url> <sha256> <file>: downloads once, and refuses anything that isn't the exact file expected.
get() {
  [[ -f $3 ]] || { echo "Downloading ${3:t}"; curl -fsSL -o "$3.part" "$1"; mv "$3.part" "$3"; }
  echo "$2  $3" | shasum -a 256 -c - >/dev/null || { echo "${3:t} isn't the expected file. Delete it and try again."; exit 1; }
}
mkdir -p vendor
get $wheel $wheel_sha vendor/mediapipe-1.4.0.whl
get $model $model_sha vendor/hand_landmarker.task
get $face $face_sha vendor/face_landmarker.task

cargo build --release -p gesture-control

app="dist/Gesture Control.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
# New files rather than overwritten ones, so a copy that is running isn't disturbed.
rm -f "$app/Contents/MacOS/gesture-control" "$app/Contents/Resources/libmediapipe.dylib"
cp "${CARGO_TARGET_DIR:-target}/release/gesture-control" "$app/Contents/MacOS/"
cp Info.plist "$app/Contents/"
cp assets/AppIcon.icns "$app/Contents/Resources/"
cp vendor/hand_landmarker.task vendor/face_landmarker.task "$app/Contents/Resources/"
unzip -p vendor/mediapipe-1.4.0.whl mediapipe/tasks/c/libmediapipe.dylib > "$app/Contents/Resources/libmediapipe.dylib"

# A real signing identity lets macOS remember Camera and Accessibility access between builds.
# Without one the app still runs, but you'll be asked again after each rebuild.
identity=${SIGN_IDENTITY:-$(security find-identity -v -p codesigning | awk '/Developer ID Application|Apple Development/ {print $2; exit}')}
for f in "$app/Contents/Resources/libmediapipe.dylib" "$app"; do codesign --force --sign "${identity:--}" "$f"; done
codesign --verify --deep --strict "$app"
echo "Built $PWD/$app"
[[ -n $identity ]] || echo "Signed without an identity."
