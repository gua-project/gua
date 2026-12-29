#!/usr/bin/env bash
# Pass a booted, disposable iPhone simulator. No physical-device install.
set -euo pipefail
device=${1:?pass a simulator UDID or - for non-simulator builds}
out=${2:?pass a new output directory}
case "${3:-all}" in
  all) sdks=(macosx iphoneos iphonesimulator) ;;
  macosx|iphoneos|iphonesimulator) sdks=("$3") ;;
  *) exit 2 ;;
esac
commit=$(git rev-parse HEAD)
mkdir -p "$out"
out=$(cd "$out" && pwd)
echo "Swift acceptance $commit"
sw_vers
swift --version
xcodebuild -version
if [[ $device != - ]]; then xcrun simctl list devices available | grep -F "$device"; fi

run_app() {
  python3 -c 'import subprocess, sys
sys.exit(subprocess.run(sys.argv[1:], timeout=120).returncode)' "$@"
}

for mode in off player testing; do
  root="$out/$mode"
  args=(-S bindings/swift -B "$root")
  if [[ $mode != off ]]; then args+=("-DGUA_SWIFT_MODE=$mode"); fi
  cmake "${args[@]}"
  cp -R examples/swift-game "$root/consumer"
  for sdk in "${sdks[@]}"; do
    case "$sdk" in
      macosx) destination="platform=macOS,arch=$(uname -m)"; suffix=''; executable=Contents/MacOS/Beacon ;;
      iphonesimulator) destination="platform=iOS Simulator,id=$device"; suffix=-iphonesimulator; executable=Beacon ;;
      iphoneos) destination='generic/platform=iOS'; suffix=-iphoneos; executable=Beacon ;;
    esac
    settings=(CODE_SIGNING_ALLOWED=NO)
    # Build the normal interactive application for device. Only hosts which
    # actually run the contract checks need the test entry point.
    if [[ $sdk != iphoneos ]]; then settings+=('SWIFT_ACTIVE_COMPILATION_CONDITIONS=$(inherited) GUA_VERIFY'); fi
    build_log="$root/$sdk-build.log"
    echo "Building $sdk $(xcrun --sdk "$sdk" --show-sdk-version) $mode $commit" | tee "$build_log"
    build=(xcodebuild -quiet -project "$root/consumer/Beacon.xcodeproj" -scheme Beacon
      -configuration Release -derivedDataPath "$root/Derived" -destination "$destination" -sdk "$sdk")
    if [[ $sdk == macosx ]]; then
      # Also compile the normal WindowGroup entry point before the test host.
      "${build[@]}" CODE_SIGNING_ALLOWED=NO build 2>&1 | tee -a "$build_log"
      echo "Interactive macOS build passed $mode $commit" | tee -a "$build_log"
    fi
    "${build[@]}" "${settings[@]}" build 2>&1 | tee -a "$build_log"
    app="$root/Derived/Build/Products/Release$suffix/Beacon.app"
    test -x "$app/$executable"
    otool -L "$app/$executable" > "$root/$sdk-linked.txt"
    if grep -Ei '/(lib)?gua[^/]*\.(dylib|framework)' "$root/$sdk-linked.txt"; then exit 1; fi
    echo "Swift build passed $sdk $mode $commit $(lipo -archs "$app/$executable")" | tee -a "$build_log"
    log="$root/$sdk.log"
    case "$sdk" in
      iphoneos) echo 'Unsigned device build only. No physical-device run.' | tee -a "$build_log"; continue ;;
      iphonesimulator)
        xcrun simctl install "$device" "$app"
        run_app xcrun simctl launch --console "$device" org.gua-project.swift-beacon --verify "$mode" "$commit" | tee "$log"
        ;;
      macosx)
        # Launch the bundle in a normal application session through Launch Services.
        : > "$log"
        : > "$root/stderr.log"
        status=0
        run_app open -n -W -F --stdout "$log" --stderr "$root/stderr.log" "$app" \
          --args --verify "$mode" "$commit" || status=$?
        cat "$log" "$root/stderr.log"
        if [[ $status != 0 ]]; then exit "$status"; fi
        ;;
    esac
    grep -F "Native Swift passed: click 1, frame 2, ship 40" "$log"
    grep -F "Swift contracts passed $mode $commit" "$log"
    grep -F "SwiftUI passed $mode $commit" "$log"
  done
done
