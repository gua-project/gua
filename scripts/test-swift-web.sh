#!/usr/bin/env bash
set -euo pipefail
out=${1:?pass a new output directory}
sdk=${SWIFT_SDK_ID:-swift-6.2.3-RELEASE_wasm}
cmake -S bindings/swift -B "$out/package"
cp -R examples/swift-game "$out/package/consumer"
swift --version
swift sdk list
build=(swift build --package-path "$out/package/consumer" --swift-sdk "$sdk" -c release)
"${build[@]}" --product Beacon
game=$("${build[@]}" --show-bin-path)/Beacon.wasm
test -s "$game"
for mode in off player testing; do
  args=(--entry examples/swift-game/web/game.ts --game-wasm "$game" --out "$out/$mode")
  if [[ $mode != off ]]; then args+=(--mode "$mode"); fi
  if [[ $mode == player ]]; then args+=(--minify); fi
  bun scripts/build-web-game.ts "${args[@]}"
done
bun tests/web-game/swift.ts "$out"
