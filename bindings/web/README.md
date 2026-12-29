# JS／TS ゲームで Gua を使う

ゲームが描画に使っている状態から、操作できる UI と読み取り専用の World Object を別々に登録します。
[Beacon Run](../../examples/web-game/game.ts) は SVG を使いますが、描画には Canvas、WebGL なども使えます。
DOM や描画ツリーの自動走査はありません。選択、公開範囲の絞り込み、要求の検査と完了は
[WASM バインディング](game.cpp)から既存の C++ Core・Runtime を呼び出して処理します。

## サンプルを動かす

Git で取得したリポジトリのルートで実行します。Bun 1.4.5、CMake 3.20 以上、Ninja、Python 3、
Emscripten 4.0.20 の有効な環境を用意し、`emcmake` と `cmake` を PATH に通してください。
最初の対応範囲は [Bun のビルドスクリプト](../../scripts/build-web-game.ts)と静的 HTML です。
型定義とラッパーはこのリポジトリのソースに同梱します。追加の npm パッケージの公開や外部 MCP サーバーは不要です。

```sh
bun install --frozen-lockfile
bun scripts/build-web-game.ts --out build/games/off
bun scripts/build-web-game.ts --out build/games/player --mode player --minify
bun scripts/build-web-game.ts --out build/games/testing --mode testing
bun scripts/build-web-game.ts --out build/games/none --without-sdk
python -m http.server 8080 --bind 127.0.0.1 --directory build/games/testing
```

[localhost のゲーム](http://127.0.0.1:8080/)を開きます。ほかの構成を試すときは `--directory` を変更します。
配布するのは選んだ構成の出力ディレクトリだけです。`build/games` 全体や `build/web-game` のコンパイル用キャッシュは公開しないでください。

- 「次の地点へ」で探査艇が移動します。進捗は UI Tree、右下の `probe` は World 検索の結果です。
- Testing で「テストを許可」を押し、対応するブラウザーのツールから次の順に呼び出します。許可前はツールがありません。
- 「テストを終了」で登録と保持入力を解放します。WebMCP が使えない環境でもボタンで遊べます。

| 初期状態からの呼び出し | 確認点 |
|---|---|
| `get_ui_tree({})` | `advance`、`reset`、`progress` と初期表示 `0 / 5 点灯` |
| `click_node({ nodeId: "advance" })` | ゲーム適用後に `succeeded: true` と要求 ID が返る |
| `wait_for_world_object({ id: "probe", stateKey: "step", stateValue: 1 })` | 次のフレームで `position.x` が 130 になる |
| `get_ui_tree({})` | `progress.text` が `1 / 5 点灯` に変わる |
| `find_world_objects({ id: "route" })` | Testing は 1 件、Player は 0 件。Player では `reset` も非公開 |

### 構成の選び方

| ゲームの選択 | ネイティブの構成 | 同じページの WebMCP |
|---|---|---|
| `off`（既定） | shipping、ローカル API あり | 遠隔開始処理、ポート、登録 API を除外 |
| `off --without-sdk` | SDK 全体を省略 | 起動用の HTML・JS と、指定した場合だけゲームの WASM を生成 |
| `player` | ai-player、Player 上限 | ゲームが登録すると、公開された UI・World と許可された操作だけを利用可能 |
| `testing` | qa、Debug 上限 | ゲームが明示的に許可したセッションだけ、非公開の UI・World も検証可能 |

全構成でネイティブは Release です。`--minify` は JS の出力を圧縮します。権限は
[ゲームの構成表](variants.json)で決まり、最適化、URL、ブラウザーの設定、ツール引数では昇格できません。
`player` ではローカルの読み取りと操作にも Player 上限がかかります。
`off` と `testing` ではゲーム内のローカル API から開発用情報も読めます。外部スクリプトにハンドルを渡さないでください。

## 自分のゲームを組み込む

`--entry path/to/game.ts`（または `.js`）で既定のサンプルを差し替えられます。
同じディレクトリの `index.html` に `<!-- gua-game -->` を 1 か所だけ置きます。
この位置に完全性検査付きのモジュール読み込みを挿入します。ゲーム本体と SDK は各 1 モジュールにバンドルします。
ゲーム固有の画像などは別途配信してください。出力先には空の専用ディレクトリか、同じスクリプトが生成したディレクトリを使います。
他のファイルが残っている過去の出力は、起動コードを無効化してビルドを拒否します。ビルド失敗時の成果物は公開しないでください。

[Swift の例](../swift/README.md)のように、ゲーム本体に WASM を使う場合は
`--game-wasm path/to/Beacon.wasm` を追加します。`game.js` にその SHA-256 を埋め込み、
SDK の読み込み前に `game.wasm` を検証して、`StartGame` の第 2 引数に検証済みの `ArrayBuffer` を渡します。
ゲーム本体の検証に失敗すると SDK もゲームも起動しません。SDK だけが読み込めない場合は
第 1 引数が `undefined` になり、通常のゲーム操作を続けられます。
`--without-sdk` でもゲームの WASM には Web Crypto と WASM の実行許可が必要です。

次の例はリポジトリ直下の `my-game/game.ts` に置く想定です。HTML に `<button id="next"></button>` を用意します。
JavaScript では `import type` と `: StartGame` を省きます。
[公開型](index.ts)は型だけをインポートし、実行時のファクトリーはゲームの起動コードから受け取ります。

```ts
import type { StartGame } from "../bindings/web";

const start: StartGame = create => {
  const button = document.querySelector("button");
  if (!button) throw new Error("Missing button.");
  let step = 0;
  function advance() { ++step; return true; }
  button.onclick = advance;
  const game = create?.({
    onAction: r => r.action === "click" && r.nodeId === "next" && advance(),
  });

  const frame = () => {
    button.textContent = "進む " + step;
    game?.publishUi("flight", [{
      id: "next", lifetime: 1, role: "button", label: button.textContent,
      enabled: true, visible: true, actions: ["click"],
    }]);
    game?.publishWorld("orbit", [{
      id: "ship", kind: "ship", label: "探査艇", space: "world2d",
      position: { x: step, y: 0 }, active: true, visibleToPlayer: true, state: { step },
    }]);
    game?.pump();
    requestAnimationFrame(frame);
  };
  frame();
  if (game?.mode === "player") void game.registerWebMcp?.();
  addEventListener("pagehide", e => { if (!e.persisted) game?.dispose(); });
};
export default start;
```

SDK を省略した場合や検証に失敗した場合、`create` は `undefined` です。通常の操作と描画を先に用意し、Gua がなくても動くようにします。

- 同じ UI の `id` と正の整数 `lifetime` はフレーム間で維持します。同じ ID を別の操作対象に再利用するときは世代を変えます。
  `agentExposure: "private"` は Player から子孫も隠します。`playerActions: []` は閲覧だけを許可します。
- `sensitive: true` の値をホストへ渡すと、その ID と世代では以後の公開から `text` と `value` を除き、ラベルには ID を使います。
  画面を閉じたり WebMCP を再登録したりしても保護は続きます。秘密は ID、別の UI、World の状態、ログにも書かないでください。
- フレームごとに現在の状態を公開し、シミュレーションを止めている間も `pump()` を呼びます。1 回で最大 1 件の UI 操作を適用します。
  `onAction` は通常のゲーム処理を同期的に呼び、適用できた場合だけ `true` を返します。次の公開で状態変化を観測できます。
- `game.getUiTree()`、`game.getWorldObjectTree()`、`game.findWorldObjects({ kind: "ship" })` はローカルで同期的に読めます。
  World は `world2d` と `world3d`、タグ、状態、親子関係、距離検索に対応します。World 自体への操作はありません。
  `state: { key, value }` と `near: { relativeToObjectId, maxDistance }` はそれぞれ両方の項目が必要です。
  不正なフレームを拒否した場合は直前の正常な状態を保ちます。
- `game.click("next", { signal, timeoutMs: 1000 })` は適用後の完了を返す Promise です。ポンプを止めて完了を待つとタイムアウトします。
  既に適用した副作用は取り消せません。ゲームを終了するときは `dispose()` を呼びます。

## 開発時の許可と入力

Testing では、ゲームが信頼する許可処理の中でだけ次のコードを実行します。
[サンプル](../../examples/web-game/game.ts)ではゲーム内のボタンから手動で許可し、そのボタンを Gua に登録していません。
実際の利用者の認証や許可条件はゲームが決めます。許可やゲームのハンドルをグローバル変数に置かないでください。

```ts
const grant = new AbortController();
const registration = await game.registerWebMcp?.({ testing: grant.signal });
if (!registration?.supported) console.info("WebMCP は利用できません");
// テスト終了時にゲーム側から呼ぶ
grant.abort();
```

ゲームごとに同時登録は 1 件です。許可の失効、`registration.unregister()`、`pagehide`、`dispose()` で古い呼び出しを無効化します。
ページ復元後の Testing には改めて許可が必要です。`signal` はゲームが許可を維持する期間を表します。
ブラウザー側の `registerGuaWebMcp` を呼ぶだけでは、ネイティブの権限は変わりません。

UI Tree v2 の読み取り、待機、`click`、`focus`、`set_value`、`set_checked`、`select`、`scroll`、`press_key` と
World Object Tree v1 の読み取り・検索・待機が対象です。時間制御、Raw Input、スクリーンショット、Spatial、複合 UI は含みません。
ゲーム入力には別途 `create({ onAction, input })` の `input` に次の設定が必要です。

- `context` と `actions` で固定の Semantic Game Action マップを渡します。Player への入力許可は `allowPlayer: true` を指定した場合だけです。
  `requiresConfirmation: true` のアクションには呼び出しごとに `confirmed: true` が必要です。
- `apply` は `press`、`set`、`release` を同期的に適用し、成功時だけ `true` を返します。例外や拒否時はゲームに副作用を残さないでください。
  `set` の保持期限は既定 5 秒、最大 60 秒です。解除も次の `pump()` で処理するため、ゲームの入力を使う前にポンプを回してください。
- `releaseAll` はこの登録が注入した入力をすべて同期的に中立に戻します。何度呼ばれても例外を出さず、終了処理中にも動くようにします。
  取消、タイムアウト、許可失効、登録解除、破棄のとき、残った入力を次のフレームを待たずに解放します。

## 配信環境と信頼する範囲

同一オリジンの HTTPS またはループバック HTTP で配信します。`file://` は対象外です。
ES モジュール、動的 import、WebAssembly、Fetch、Web Crypto、Blob URL が必要です。
WebMCP は `document.modelContext.registerTool` と `AbortSignal.any` が使える環境で試してください。
対応状況は [Chrome の WebMCP ガイド](https://developer.chrome.com/docs/modern-web-guidance/guides/webmcp/webmcp)を参照してください。
WebMCP の有無はゲームの起動条件に含めません。

ゲームの HTML、起動用 `game.js`、ビルド環境、同一ページで動くコード、ブラウザーを信頼します。
HTML は `game.js` の SRI を持ち、ゲームの起動コードには選択した構成とネイティブの識別情報、
`gua.js` と `gua.wasm` 両方の SHA-256 が入ります。
[ローダー](loader.ts)は各ファイルを 1 回取得し、両方の検証が通った後に限り、同じ JS バイト列から生成した Blob と
検証済みの WASM バイト列を渡します。SDK 側の manifest は参照しません。
検証不能・不一致・読み込み拒否の場合は SDK を無効にします。ゲーム本体のスクリプト自体が拒否された場合はゲームも起動しません。
ページ全体やビルド入力の改変はこの検査の対象外です。

CSP を設定する場合はゲーム本体の読み込み、同一オリジンの取得、検証後の Blob モジュールと WASM の実行を許可できるか確認してください。
該当するディレクティブの例は `script-src 'self' blob: 'wasm-unsafe-eval'` と `connect-src 'self'` です。
サンプルにはインラインスタイルもあります。配信ポリシーに合わない場合は `--without-sdk` を選べます。

## 検証の再現

冒頭の 4 構成をビルドしてから実行します。Chrome の場所を自動検出できない場合は `CHROME_EXECUTABLE` で指定します。

```sh
bun run --cwd packages/webmcp tsc -p ../../bindings/web
bun run --cwd packages/webmcp tsc -p ../../tests/web-game
bun run --filter gua-webmcp test
bun tests/web-game/runtime.ts build/games
bun tests/web-game/browser.ts build/games
```

[runtime.ts](../../tests/web-game/runtime.ts) は生成した JS と実 WASM を使い、ツール登録先だけを模擬します。
[browser.ts](../../tests/web-game/browser.ts) はローカル HTTP と隔離した Chrome で、ブラウザーの WebMCP と
テスト用 `getTools`／`executeTool` を使います。WebMCP・WebMCPTesting を有効にした起動と無効にした起動を分け、
結果を `build/games/browser-results.json` に保存します。ブラウザーにテスト API がなければ対応環境の試験は失敗します。
[Godot Web の検証](../../docs/game-owned-remote-integrity-ja.md)は専用の書き出し経路で別に行います。
