# Gua Swift SDK

[Beacon](../../examples/swift-game) は「進む」で探査艇を 1 区間ずつ動かします。Swift の
[ゲーム状態](../../examples/swift-game/Sources/Beacon/Game.swift)から操作用のボタン、進捗のテキスト、
読み取り専用の機体と経路を公開します。SwiftUI とブラウザーで同じゲームロジックを使えます。

## Swift パッケージを作る

Git チェックアウトのルートで CMake 3.20 以降を使います。構成ごとに空の出力先を選びます。

```sh
cmake -S bindings/swift -B build/swift/off
cmake -S bindings/swift -B build/swift/player -DGUA_SWIFT_MODE=player
cmake -S bindings/swift -B build/swift/testing -DGUA_SWIFT_MODE=testing
cp -R examples/swift-game build/swift/off/consumer
open build/swift/off/consumer/Beacon.xcodeproj
```

配布単位は選んだ構成の `Gua/` ディレクトリ 1 つです。Xcode ではローカルパッケージとして追加し、
アプリにライブラリ `Gua` をリンクします。SwiftPM の場合は[サンプルのマニフェスト](../../examples/swift-game/Package.swift)
のように `.package(path: "../Gua")` を依存に、`"Gua"` をターゲットの依存に加えます。
利用側はリポジトリ、CMake、別途インストールした Gua 共有ライブラリを必要としません。
[Package.swift のテンプレート](Package.swift.in)には Swift tools 6.0、macOS 13.3、iOS 16.3 を指定しています。
ネイティブ版は C++20 の Core・Runtime を同梱し、アプリの SDK でソースからビルドします。
この 3 構成は **Release 専用** です。サンプルのプロジェクトは Xcode 16 以降で開きます。
Xcode の構成を Release にし、CLI では `-c release` を指定します。

| 選択 | 配布構成 | ローカル API | Inspector を明示的に開始した場合 |
| --- | --- | --- | --- |
| `off`（既定） | shipping | 開発用の状態も読める | WebSocket の実装を除外。開始は `bridgeUnavailable` |
| `player` | ai-player | Player 上限 | Player 上限。非公開、非表示、非公開の親の配下を除外 |
| `testing` | qa | 開発用の状態も読める | Debug 上限。非公開の状態も検証できる |

`GuaRuntime.buildInfo()` で構成、権限の上限、トランスポート、生成元のコミットを読み取れます。
`startInspector(port:)` はループバックで待ち受け、`stopInspector()` で停止します。
アプリの起動だけでは待ち受けません。Testing を一般配布せず、ラベル、ID、World の状態に機密情報を含めないでください。

## ネイティブの 1 フレームと完了確認

[Native.swift](../../examples/swift-game/Sources/Beacon/Native.swift) は SDK だけに依存する実行例です。

```swift
import Gua

@MainActor
func advance() throws {
    let runtime = try GuaRuntime()
    defer { try? runtime.close() }
    var step = 0
    try runtime.publishUI("flight", nodes: [
        UINode("advance", role: .button, label: "進む")
    ])
    let ticket = try runtime.click("advance")
    try runtime.pump { request in
        guard request.nodeId == "advance" else { return false }
        step += 1
        return true
    }
    guard let done = try runtime.poll(ticket), done.succeeded else { throw GuaError.completion }
    try runtime.publishWorld("orbit", objects: [
        WorldObject("ship", kind: "ship", label: "探査艇",
                    position: .init(x: Double(step) * 40, y: 10), visibleToPlayer: true)
    ])
    let ships = try runtime.findWorldObjects(kind: "ship")
    print(done.requestId, ships.map(\.position))
}
```

- **所有権とスレッド**　`GuaRuntime` は `@MainActor` で生成・操作し、最後に `close()` します。
  二重の終了は安全です。最後の参照を解放した場合もネイティブハンドルを破棄します。
  ABI に渡す UTF-8、タグ、状態のバッファーは呼び出し中だけ保持します。読み取り結果は Swift の値です。
- **公開と検索**　毎フレーム `publishUI` と `publishWorld` にそれぞれ全件を渡します。削除は次の公開から省きます。
  片方の失敗時は、そのツリーの直前の確定状態が残ります。両ツリーの更新は独立です。
  `uiTree()`、`worldTree()`、`findNodes`、`findWorldObjects` で確認します。
  UI の ID は重複しない UTF-8 の 1〜127 バイトで、同じ ID を別の対象に割り当てるときは `lifetime` を更新します。
  C 文字列に NUL を含められません。World の state は文字列、真偽値、null、絶対値が 2⁵³−1 以下の有限数を扱います。
- **操作**　このバインディングでホストに渡す UI 操作はクリックです。`click` は受付票を返します。
  最新の状態を公開してから、停止中も毎フレーム `pump` を呼びます。1 回に最大 1 件を通常の操作と同じ処理に渡します。
  適用時だけ `true` を返します。拒否・例外では副作用を残さないようにします。例外は失敗通知後に呼び出し側に戻ります。
  手動操作の通知には `observeClick` を使います。操作の適用中に再度 `pump` や `close` を呼ぶと `reentrant` になります。
  Swift は手動操作の通知を最新 128 件まで保持します。要求に対する完了通知はこの上限に含めません。
  `unconsumedEventCount()` は現在読み取れる手動操作と完了通知の合計を返します。
  Player の操作先が非公開になった後も、その要求の完了通知は取得するまで件数に残ります。
- **完了とエラー**　`poll(ticket)` は未完了なら `nil`、完了時は要求 ID、ノード ID、成否、エラーコード、
  フレーム情報を返し、その通知を消費します。別の Runtime の受付票や消費済みの票は `invalidRequest` です。
  待機期限はホストで設け、同じ通知を別のクライアントで消費しないでください。通知が破棄された場合も `invalidRequest` になります。
  `cancel(ticket)` はキュー内なら `cancelled` を返し、以後は適用されません。処理中の `inFlight` と
  処理済みなどの `notFound` では引き続き `poll` で結果を確認します。成功後は次の公開で実際の UI・World の更新も確認します。
  受付拒否は `GuaError.actionRejected`、完了時の失敗は `Completion.errorCode` で
  [C ABI のエラー値](../../native/gua-core/include/gua/gua.h)を確認できます。終了後の操作は `closed` です。

## SwiftUI で登録する範囲

[Apple.swift](../../examples/swift-game/Sources/Beacon/Apple.swift) はウィンドウごとに Runtime と
`SwiftUIAdapter` を 1 組作り、表示中の画面を `GuaScreen` で囲みます。UI の公開と操作の適用は
`adapter.pump()` に任せます。World はアプリが別途公開します。

```swift
GuaScreen("flight", adapter: adapter) {
    VStack {
        GuaText(game.progress, id: "progress")
        GuaButton("進む", id: "advance") { _ = game.apply("advance") }
            .disabled(!game.canAdvance)
        GuaButton("リセット", id: "reset", exposure: .never) { _ = game.apply("reset") }
    }
}
```

- 開発者が対象を `GuaButton`、`GuaText` として配置し、安定した ID、文言、`visible`、公開設定を指定します。
  `.never` は Player の検索・操作から除外します。表示だけを許すボタンは `allowPlayerClick: false` にします。
- 登録したビューからは [SwiftUI の Preference](https://developer.apple.com/documentation/swiftui/preferences)、
  Environment、GeometryReader を使って、文言の変更、親を含む有効状態、グローバル座標の矩形（ピクセル）、
  取り付けと取り外しを反映します。操作には実際のボタンと同じクロージャーを使います。
  再描画を待って次の `pump` で新しい値を公開します。画面が変わると旧画面の登録を外します。
  同じ Runtime でアダプターを交換すると、同じ ID のボタンでも交換前の未処理の要求は失効します。
- 任意の `Button`、`Text` やシステム UI は列挙しません。祖先の透明度、クリッピング、重なり、
  スクロールで隠れた状態は自動判定しません。表示しない操作は条件分岐で外すか、`visible: false` を指定します。

## Swift WebAssembly

[Swift の WASM 導入手順](https://www.swift.org/documentation/articles/wasm-getting-started.html)に従って、
同じリリースの Swift コンパイラーと SDK を使います。検証構成は Swift 6.2.3、Bun 1.4.5、
Emscripten 4.0.20、CMake、Ninja、Chrome です。`swift sdk install` は初回のみ実行します。

```sh
swift sdk install https://download.swift.org/swift-6.2.3-release/wasm-sdk/swift-6.2.3-RELEASE/swift-6.2.3-RELEASE_wasm.artifactbundle.tar.gz \
  --checksum 394040ecd5260e68bb02f6c20aeede733b9b90702c2204e178f3e42413edad2a
bun install --frozen-lockfile
bash scripts/test-swift-web.sh build/swift-web
python3 -m http.server 8080 --bind 127.0.0.1 --directory build/swift-web/testing
```

ブラウザーで `http://127.0.0.1:8080/` を開きます。配信するのは選んだ 1 構成のディレクトリだけです。
[Web の配信条件と整合性検証](../web/README.md)も確認してください。

- SwiftPM の WASI ターゲットは [Swift のゲーム](../../examples/swift-game/Sources/Beacon/Web.swift)を
  リアクターとしてリンクします。Swift でゲーム状態と UI・World の宣言を作り、描画は
  [HTML・SVG と JavaScript](../../examples/swift-game/web/game.ts)で行います。ブラウザー版 SwiftUI と
  特定のクラウドプレビューへの外部 SDK 導入は未検証で、対応範囲に含めません。
- [JavaScript の接続部](web.ts)が [WASI shim](https://github.com/bjorn3/browser_wasi_shim) で
  Swift を初期化します。フレームは UTF-8 の JSON で同期的に渡し、クリックは `gua_click` に要求 ID を渡します。
  `GuaWeb.clickTarget()` はこの呼び出し中だけ有効です。成功時に 1 を返すと Web SDK が対応する要求を完了します。
  ネイティブの C++ と Swift の WASM は別モジュールで、ポインターを共有しません。
- [#259 の Web 基盤](https://github.com/gua-project/gua/issues/259)の Core、権限、WebMCP、配布検証を再利用します。
  [#260](https://github.com/gua-project/gua/issues/260) など他の言語でも使える部分は
  `--game-wasm` と検証済みバイト列の受け渡しです。Swift の WASI 初期化と関数名は Swift 側に閉じています。
- Web の権限は `build-web-game.ts --mode` で決まります。SwiftPM のネイティブ構成は WASI にリンクされません。
  `off` はローカル API のみ、`player` は公開範囲だけを登録します。`testing` はページ上で
  「テストを許可」を押すと Debug 用ツールを登録し、「テストを終了」で解除します。WebMCP 非対応時も手動操作は可能です。

## 検証の読み方

[Swift SDK の CI](../../.github/workflows/swift-sdk.yml) では出力ごとに生成元コミットを記録します。
最小バージョンはデプロイ先の下限です。その OS バージョンでの実行可否は実行ログに基づいて判断してください。

| 対象 | ビルドと実行の確認方法 |
| --- | --- |
| macOS | Xcode Release で通常のアプリをビルド。検証時は同じ SwiftUI ビューを `NSHostingController` でウィンドウに表示し、`macosx.log` でネイティブ・SwiftUI の両方を確認 |
| iOS シミュレーター | `iphonesimulator` 用のアプリをインストールして起動し、`iphonesimulator.log` で同じ条件を確認 |
| iOS 実機向け | `iphoneos` の署名なしビルドとリンク先だけを確認。実機への署名・インストール・起動は未検証 |
| Linux | SwiftPM の独立した CLI でネイティブ API を検証。SwiftUI は対象外 |
| Web | Chrome で実際の WebMCP 有効・無効時を実行し、`swift-browser-results.json` に記録 |

Mac では起動済みの検証専用 iPhone シミュレーターの UDID を指定し、
`bash scripts/test-swift-apple.sh "$UDID" build/swift-apple` を実行します。
Linux では冒頭の手順で `consumer` を配置した直後に次を実行します。ほかの構成はパスと `off` を合わせて変更します。

```sh
swift run --package-path build/swift/off/consumer -c release -Xswiftc -DGUA_VERIFY Beacon off "$(git rev-parse HEAD)"
```

[契約テスト](../../examples/swift-game/Sources/Beacon/Checks.swift)では公開範囲、部分的な公開の拒否、
古い操作の失効、手動操作の保持件数、要求ごとの完了と終了後のエラーを確認します。
SwiftUI では非表示、無効化、アダプター交換時の失効、再描画、往復遷移を確認します。
[ブラウザー試験](../../tests/web-game/swift.ts)は Chrome の WebMCP テスト機能を有効・無効にして操作し、
ゲームと SDK の各ファイルを差し替えた場合の結果も検証します。
