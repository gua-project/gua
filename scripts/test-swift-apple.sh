#!/usr/bin/env bash
# Pass a booted, disposable iPhone simulator. No physical-device install.
set -euo pipefail
device=${1:?pass a simulator UDID}
out=${2:?pass a new output directory}
commit=$(git rev-parse HEAD)
mkdir -p "$out"
out=$(cd "$out" && pwd)
echo "Swift acceptance $commit"
sw_vers
swift --version
xcodebuild -version
xcrun simctl list devices available | grep -F "$device"

for mode in off player testing; do
  root="$out/$mode"
  args=()
  if [[ $mode != off ]]; then args+=("-DGUA_SWIFT_MODE=$mode"); fi
  cmake -S bindings/swift -B "$root" ${args[@]+"${args[@]}"}
  cp -R examples/swift-game "$root/consumer"
  for sdk in macosx iphonesimulator iphoneos; do
    case "$sdk" in
      macosx) destination='platform=macOS,arch=arm64'; suffix=''; executable=Contents/MacOS/Beacon ;;
      iphonesimulator) destination="platform=iOS Simulator,id=$device"; suffix=-iphonesimulator; executable=Beacon ;;
      iphoneos) destination='generic/platform=iOS'; suffix=-iphoneos; executable=Beacon ;;
    esac
    xcodebuild -quiet -project "$root/consumer/Beacon.xcodeproj" -scheme Beacon \
      -configuration Release -derivedDataPath "$root/Derived" -destination "$destination" \
      -sdk "$sdk" CODE_SIGNING_ALLOWED=NO 'SWIFT_ACTIVE_COMPILATION_CONDITIONS=$(inherited) GUA_VERIFY' build
    app="$root/Derived/Build/Products/Release$suffix/Beacon.app"
    test -x "$app/$executable"
    otool -L "$app/$executable" > "$root/$sdk-linked.txt"
    if grep -Ei '/(lib)?gua[^/]*\.(dylib|framework)' "$root/$sdk-linked.txt"; then exit 1; fi
    echo "Swift build passed $sdk $mode $commit"
    log="$root/$sdk.log"
    case "$sdk" in
      iphoneos) echo 'Unsigned device build only. No physical-device run.'; continue ;;
      iphonesimulator)
        xcrun simctl install "$device" "$app"
        xcrun simctl launch --console "$device" org.gua-project.swift-beacon --verify "$mode" "$commit" | tee "$log"
        ;;
      macosx) "$app/$executable" --verify "$mode" "$commit" | tee "$log" ;;
    esac
    grep -F "Native Swift passed: click 1, frame 2, ship 40" "$log"
    grep -F "Swift contracts passed $mode $commit" "$log"
    grep -F "SwiftUI passed $mode $commit" "$log"
  done
done
