#!/usr/bin/env bash
# Run against a booted iOS simulator. Leave the LAN-05 development app untouched.
set -euo pipefail
device=${1:?pass the UDID of a booted simulator}
output=${2:?pass a build directory}
for flavor in shipping qa ai-player; do
  case "$flavor" in
    shipping) remote=off; ceiling=none ;;
    qa) remote=on; ceiling=debug ;;
    ai-player) remote=on; ceiling=player ;;
  esac
  for sdk in iphoneos iphonesimulator; do
    dir="$output/$flavor/$sdk"
    cmake -S . -B "$dir" -G Xcode -DCMAKE_SYSTEM_NAME=iOS -DCMAKE_OSX_SYSROOT="$sdk" \
      -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET=16.3 \
      -DGUA_DISTRIBUTION_FLAVOR="$flavor" -DGUA_ENABLE_REMOTE_AUTOMATION="$remote" \
      -DGUA_BUILD_IOS_POLICY_TEST=ON -DGUA_BUILD_EXAMPLES=OFF -DGUA_BUILD_GODOT=OFF -DBUILD_TESTING=OFF
    cmake --build "$dir" --config Release --target gua-ios-policy -- CODE_SIGNING_ALLOWED=NO
    app=$(find "$dir" -type d -name gua-ios-policy.app)
    test -x "$app/gua-ios-policy"
    test "$(plutil -extract CFBundleIdentifier raw "$app/Info.plist")" = org.gua-project.policy-test
    deps=$(otool -L "$app/gua-ios-policy")
    if grep -Ei '/(lib)?gua[^/]*\.(dylib|framework)' <<<"$deps"; then exit 1; fi
    if [[ $sdk == iphonesimulator ]]; then
      xcrun simctl install "$device" "$app"
      installed=$(xcrun simctl get_app_container "$device" org.gua-project.policy-test app)
      xcrun simctl spawn "$device" "$installed/gua-ios-policy" "$flavor" "$remote" "$ceiling" | tee "$dir/acceptance.log"
      grep -Fx 'variant acceptance passed' "$dir/acceptance.log"
    fi
  done
done
