# Gua

[English](README.md) | 日本語

**Gua** を使うと、実行中の **Godot 4.7**・**Unity 6** のゲームを Playwright 風の API でテストできます。
メニューのボタンを押したり、キャラクターを操作したりして、ゲームの状態や画面の変化を検証できます。
MCP 経由で AI エージェントからも操作できます。

テストはローカルで実行でき、Gua Cloud への登録は不要です。必要に応じて Gua Cloud で結果をチームに共有できます。

- [導入手順](https://core.gua-project.dev/ja/start/)で最初のローカルテストを実行する
- [ログイン不要の公開デモ](https://cloud.gua-project.dev/demo)でテスト結果の例を見る
- [結果共有の手順](https://core.gua-project.dev/ja/cloud/)で Gua Cloud の使い方を確認する
- [サポート用 Discord サーバー](https://discord.gg/B495mwsTKK)で質問・相談する
- [お問い合わせ](https://gua-project.dev/ja/contact/) — 法人・営業・個別相談や不具合報告の窓口を選ぶ

[![License](https://img.shields.io/github/license/gua-project/gua)](https://github.com/gua-project/gua/blob/main/LICENSE)

> 日本語版と英語版の内容が異なる場合は、
> [英語版 README](README.md)を優先してください。

## Gua の仕組み

Gua は、実行中のゲームを自動で操作・検証するためのプロトコルです。
Web ページの DOM に相当するのが、ゲームの UI をツリー構造で表す **Semantic UI Tree** です。
テストや AI エージェントは、画面上の位置や画像認識に頼らず、ID、役割（role）、テキスト、状態から操作対象を探せます。

たとえば、タイトル画面で「開始」ボタンを押し、ロード画面が表示されるまで待ってから、
ゲームの状態を検証できます。ログやスクリーンショットも取得できます。

Gua は Godot 4.7 と Unity 6 に対応しています。どちらのエンジンでも、同じプロトコルで次の機能を利用できます。

- **ゲーム内の観測と操作**　World Object Tree で敵や目的地の位置を確認し、Semantic Game Action で移動やジャンプを指示できます。必要に応じて Raw Input も有効にできます。
- **AI エージェントとの接続**　ネイティブ版では MCP、ブラウザー版では WebMCP を使います。公開ポリシーで、AI に見せる情報と許可する UI 操作を制限できます。
- **テストの再現と比較**　仮想時計で時間の進み方を制御し、操作を記録・再生したり、スクリーンショットを基準画像と比較したりできます。

### 遠隔操作を有効にするビルド

ソースから既定の設定でビルドすると、遠隔操作機能を含まない通常出荷版（Shipping）になります。
遠隔操作を使う場合は、用途に合わせて開発用（Development/Editor）、QA 用（QA Release）、
AI Player 出荷用のいずれかを選び、ビルド時に遠隔操作を明示的に有効にしてください。
AI Player 出荷版の権限上限は Player に固定されています。

`windows-msvc-*` のサンプルプリセットは、検証用に Development を明示的に選択しています。
通常の出荷には使用しないでください。詳しくは[ビルド・配布ガイド](docs/remote-build-variants.ja.md)と[規範仕様](protocol/specs/remote-build-variants.md)を参照してください。

## Guaでできること

### Godot UIテスト

- Godot の標準 `Control` を Semantic UI Tree として公開できます。
- ID、役割、テキスト、値、状態からコントロールを検索できます。
- クリック、フォーカスの移動、値の入力、項目の選択、スクロール、キー入力を実行できます。
- 通常の .NET テストで UI の状態が変わるまで待ち、結果を検証できます。
- スクリーンショットを基準画像と比較し、失敗時に診断情報を保存できます。
- [Gua Cloud](https://cloud.gua-project.dev/) で E2Eテストができます。

### Unity 6 UIテスト

- UI Toolkit、uGUI、TextMeshPro のランタイム UI を自動的に公開できます。
- Editor Play Mode または対応する 4 環境のデスクトップ版 Mono Player でシーンを操作できます。
- Godot と同じ API でコントロールを検索・操作できます。
- ゲーム側のアダプターと外部の NUnit テストホストを分けて実行できます。
- テストに失敗したときにログ、スクリーンショット、診断情報を保存できます。
- [Gua Cloud](https://cloud.gua-project.dev/) で E2Eテストができます。

### Stride の Windows デスクトップ UI

Stride 4.3.0.2507 と .NET 10 で、画面上のパネル、ボタン、テキスト、入力欄を毎フレーム自動で検出します。
Inspector からボタンをクリックしたり、入力欄を書き換えたりできます。
ゲーム側には [Gua.Stride](bindings/dotnet/src/Gua.Stride/README.md) を追加します。組み込み方は [Stride サンプル](examples/dotnet-stride/README.md)を参照してください。
外部 NUnit テストからは [Gua.Testing.Stride](bindings/dotnet/src/Gua.Testing.Stride/README.md)
でビルド済みゲームを起動したり、起動中のゲームに接続したりできます。

### AIによるゲーム開発とプレイテスト

`gui-mcp` を使うと、MCP 対応の AI コーディングエージェントを Inspector と同じブリッジに接続できます。
エージェントはゲームのコードを編集した後、Gua を通じて実行中のゲームで変更を検証できます。
たとえば、UI ツリーからボタンを探して操作し、状態が変わるまで待ってからログやスクリーンショットを確認できます。
記録した操作の再生、画像の比較、短いテストの実行にも対応しています。

### リリース版を遊ぶAIエージェントプレイヤー

AI Player 出荷版では、ゲーム側が Player プロファイルで公開する UI と World Object、許可する UI 操作を指定します。
移動やジャンプ、キーボードやマウスによるゲーム入力には、別途明示的な許可が必要です。
AI はソースコードを編集したり、Debug ビュー全体にアクセスしたりせずに、公開された情報と許可された操作でゲームを進めます。

ネイティブ版では `gui-mcp`、Godot Web Export や Unity WebGL では `gua-webmcp` を使います。
AI は World Object Tree で目的地、敵、扉、チェックポイントなどを確認し、UI 操作でメニューを選び、ゲーム入力でキャラクターを動かせます。
公開ポリシーで非公開のオブジェクトや内部値を隠せます。デバッグログは公開されず、スクリーンショットも既定では取得できません。

### ブラウザネイティブWebMCP（実験的）

JavaScript／TypeScript のゲームでは、[Web 版の導入手順](bindings/web/README.md)と[サンプル Beacon Run](examples/web-game/game.ts)を参照してください。
WASM 版 Core・Runtime にゲームが UI と World Object を明示登録します。既定ではローカル機能だけが使えます。
Player の公開範囲で連携する場合は `player`、ゲーム側で許可したセッションで開発用の検証をする場合は `testing` を選びます。

JS／TS のゲーム、Godot Web Export、Unity WebGL では、ブラウザーの実験的な API `document.modelContext` を通じて Semantic UI Tree を公開できます。
各タブがゲームとツールの登録を個別に管理するため、独自のセッションルーター、`gui-mcp`、WebSocket 接続は不要です。
WebMCP に対応していないブラウザーでもゲーム自体は動作します。

`gua-webmcp` は、同じページ内でエンジンが管理するブリッジに、`get_ui_tree`、UI 操作、待機、World Object Tree の読み取り専用ツールを登録します。
エンジンが対応する Semantic Game Action と Raw Input のツールや、任意のスクリーンショットツールも登録できます。
World の共通型とセレクターの定義は `gua-world-tools` で提供しています。
呼び出しに成功すると、JSON 文字列を MCP のテキストとして包む処理を省き、Gua の構造化された結果を直接返します。

ゲーム入力は現在のページが管理し、各要求に対応するホストの完了通知を待ちます。
タイムアウト、キャンセル、ツールの登録解除、エンジンの終了時には、すべての入力を解放します。
ホストが入力処理と解放処理を明示的に初期化するまで、Raw Input のツールは公開されません。

Player／Public Agent のゲーム入力は既定で拒否されます。Debug 用の Inspector で入力を有効にしても、WebMCP には公開されません。
許可する場合は、Godot では `allow_player_agents` 引数を、Unity では `AllowPlayerAgentSemanticInput` または `AllowPlayerAgentRawInput` を明示的に指定してください。

Godot Web アドオンには Debug 用と Release 用の GDExtension が含まれています。
エクスポートプリセットで `Extension Support` を有効にすると、Godot が `web.wasm32.single.debug` または `web.wasm32.single.release` を選択します。
組み込み方法は[ブラウザー WebMCP 編](https://core.gua-project.dev/ja/webmcp/)、API の詳細は [`gua-webmcp` パッケージリファレンス](packages/webmcp/README.md)を参照してください。

## Godot 4.7対応

Godot では、GDExtension を利用する GDScript アドオンを推奨しています。
標準の `Control` を自動で収集し、GDScript と .NET 対応のどちらのプロジェクトでも利用できます。
別途用意している C# ランタイムのサンプルは実験的なもので、対応する機能は一部に限られます。

UI 操作の自動化、外部からの E2E テスト、画像比較による回帰テスト、CI でのテスト実行に対応しています。
Inspector での調査や MCP を使った AI プレイテストにも利用できます。
設定手順は[Godot 4.7 GDScriptアドオン](#godot-47-gdscriptアドオン)を参照してください。

## Unity 6対応

Unity パッケージはランタイムアダプターを自動で起動し、UI Toolkit、uGUI、TextMeshPro のコントロールを手動登録なしで収集します。
`Gua.Testing.Unity` を使うと、通常の .NET テストから Editor Play Mode またはビルド済みの Mono Player を起動できます。

デスクトップでは Unity 6000.5 以降の Mono 環境に対応しています。対象は Windows x64、Linux x64、Intel Mac、Apple Silicon Mac です。
IL2CPP、Unity IMGUI、EditorWindow の自動化には対応していません。導入と検証の手順は
[Unity 6 desktop Mono](#unity-6-desktop-mono)を参照してください。

## ツリー、メニュー、ダイアログ

[保存データの削除をテストする例](docs/composite-ui.ja.md)では、Godot と Unity で
[同じ C# テスト](bindings/dotnet/tests/CompositeUiScenario.cs)を実行します。
標準の Godot `Tree`、`PopupMenu`、`AcceptDialog` と UI Toolkit `TreeView` は
自動収集します。Unity の独自メニューや uGUI ツリーには Provider を登録できます。
従来の `get_ui_tree` は v2 のままです。展開状態やモーダル性は `get_ui_tree_v3`
で取得します。[操作一覧と互換性](protocol/specs/composite-ui.md)も参照してください。

## GitHub Actions

[`gua-project/gua-tester`](https://github.com/gua-project/gua-tester) は Godot と Unity のテストを GitHub Actions で実行するためのツールです。
次の例では、Godot 本体と公開済みのアドオンを用意し、外部の .NET テストを実行します。

```yaml
- uses: gua-project/gua-tester/godot@v3.1
  with:
    project-path: game
    test-project: tests/GuaTester.Tests.csproj
    godot-version: "4.7"
    godot-status: stable
```

Unity では、指定したデスクトップ版 Mono Player をビルドして対応するランナーに渡し、
`Gua.Testing.Unity` を使った NUnit テストを実行します。

```yaml
jobs:
  unity:
    if: github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository
    uses: gua-project/gua-tester/.github/workflows/unity.yml@v3.1
    with:
      project-path: game
      scene-path: Assets/Scenes/Title.unity
      test-project: tests/GuaTester.Unity.Tests.csproj
      artifact-key: game
      platform: LinuxX64
      unity-version: auto
      gua-tag: gua-v1.0.4
    secrets:
      UNITY_EMAIL: ${{ secrets.UNITY_EMAIL }}
      UNITY_PASSWORD: ${{ secrets.UNITY_PASSWORD }}
      UNITY_LICENSE: ${{ secrets.UNITY_LICENSE }}
      UNITY_SERIAL: ${{ secrets.UNITY_SERIAL }}
```

`gua-tag` で選ぶ UPM パッケージと `Gua.Testing.Unity` の NuGet パッケージのバージョンをそろえてください。
フォークからのプルリクエストには Unity の認証情報が渡らないため、信頼できないフォークでは Unity ジョブをスキップしてください。
再利用可能なワークフローは、Player の起動前に Windows テストランナーの画面解像度を 1920×1080 に固定します。
Gua v1.0.4 以降の UPM パッケージには、Linux と macOS に必要なネイティブライブラリが含まれています。

## NuGetパッケージ

- **Gua.Core:** [![NuGet Version](https://img.shields.io/nuget/v/Gua.Core)](https://www.nuget.org/packages/Gua.Core) ![NuGet Downloads](https://img.shields.io/nuget/dt/Gua.Core)<br>
  .NET から Gua の C ABI ランタイムを利用するための P/Invoke バインディングです。
  Windows x64、Linux x64、Intel Mac、Apple Silicon Mac 用ネイティブランタイムも含まれます。
- **Gua.Testing:** [![NuGet Version](https://img.shields.io/nuget/v/Gua.Testing)](https://www.nuget.org/packages/Gua.Testing) ![NuGet Downloads](https://img.shields.io/nuget/dt/Gua.Testing)<br>
  通常の .NET テストに、Gua 用のロケーター、待機、アサーション、アダプターの
  テストループを追加します。
- **Gua.Testing.Godot:** [![NuGet Version](https://img.shields.io/nuget/v/Gua.Testing.Godot)](https://www.nuget.org/packages/Gua.Testing.Godot) ![NuGet Downloads](https://img.shields.io/nuget/dt/Gua.Testing.Godot)<br>
  Godot プロセスを起動し、Gua ブリッジ経由で実行中のシーンを操作・検証する
  テストヘルパーです。
- **Gua.Testing.Unity:** [![NuGet Version](https://img.shields.io/nuget/v/Gua.Testing.Unity)](https://www.nuget.org/packages/Gua.Testing.Unity) ![NuGet Downloads](https://img.shields.io/nuget/dt/Gua.Testing.Unity)<br>
  Unity プロセスを起動し、Gua ブリッジ経由で実行中のシーンを操作・検証する
  テストヘルパーです。
- **[Gua.Stride](bindings/dotnet/src/Gua.Stride/README.md)**<br>
  Windows デスクトップゲームの全画面 UI を Gua から操作できるようにします。
- **[Gua.Testing.Stride](bindings/dotnet/src/Gua.Testing.Stride/README.md)**<br>
  Windows x64 の Stride ゲームを外部の .NET 10 テストから起動・操作します。テスト側に Stride の参照は不要です。
- **Gua.Runtime:** [![NuGet Version](https://img.shields.io/nuget/v/Gua.Runtime)](https://www.nuget.org/packages/Gua.Runtime) ![NuGet Downloads](https://img.shields.io/nuget/dt/Gua.Runtime)<br>
  エンジンアダプターの開発者向けに、共通のマネージドラッパーと 4 環境向けのネイティブランタイムを提供します。
  P/Invoke を再実装せずに、フレームの公開、操作の処理、スクリーンショット要求への応答、Inspector ブリッジの起動ができます。通常のゲームテストでは各エンジン向けのパッケージを使用します。
- **Gua.Testing.Visual:** [![NuGet Version](https://img.shields.io/nuget/v/Gua.Testing.Visual)](https://www.nuget.org/packages/Gua.Testing.Visual) ![NuGet Downloads](https://img.shields.io/nuget/dt/Gua.Testing.Visual)<br>
  スクリーンショットを PNG の基準画像と比較して、UI の状態だけでは検出できない表示の欠け、位置ずれ、素材の取り違え、意図しない重なりを検出します。
  失敗時には基準画像、実際の画像、差分画像、機械可読な比較結果を保存します。
- **Gua.Testing.Snapshots:** [![NuGet Version](https://img.shields.io/nuget/v/Gua.Testing.Snapshots)](https://www.nuget.org/packages/Gua.Testing.Snapshots) ![NuGet Downloads](https://img.shields.io/nuget/dt/Gua.Testing.Snapshots)<br>
  UI と、必要に応じて World の状態を再現性のある JSON 形式で保存し、基準データと比較します。
  構造の差分確認、基準データの明示的な更新、マスクや除外条件の指定に対応しています。[パッケージリファレンス](bindings/dotnet/src/Gua.Testing.Snapshots/README.md)を参照してください。
- **Gua.Testing.Recording:** [![NuGet Version](https://img.shields.io/nuget/v/Gua.Testing.Recording)](https://www.nuget.org/packages/Gua.Testing.Recording) ![NuGet Downloads](https://img.shields.io/nuget/dt/Gua.Testing.Recording)<br>
  操作対象を ID などで記録し、再生時には各操作に対応するホストの完了通知を確認します。
  画面座標や平文の秘密情報を保存せずに、回帰テスト、不具合の再現、シナリオの共有ができます。

パッケージの選び方は[.NETパッケージガイド](https://core.gua-project.dev/docs/dotnet-packages/)、
具体的な実装・運用は[Gua.Runtime実装ガイド](https://core.gua-project.dev/docs/gua-runtime/)、
[Visualテスト実践](https://core.gua-project.dev/visual-testing/)、
[Recording実践](https://core.gua-project.dev/recording/)を参照してください。

## MCPとInspector

### World Object Tree

Gua は、ゲーム側で明示的に登録したオブジェクトだけを、Semantic UI Tree とは別の World Object Tree で公開します。
各オブジェクトには、固定 ID、種類、2D または 3D の位置、ホストが決めるプレイヤーへの可視性、タグ、入れ子のない状態データがあります。
Godot では `gua_world_object` グループと `gua_world_*` メタデータを、Unity では `GuaWorldObject` コンポーネントを使って登録します。

World v1 は読み取り専用です。Inspector では専用パネルでツリーを確認できます。
MCP では `get_world_object_tree`、`find_world_objects`、`wait_for_world_object` を使えます。

**範囲検索**では、セレクターに基準点の `relativeToObjectId` と半径の `maxDistance` を指定します。
必要に応じて正の `limit` で件数を制限できます。距離は公開範囲を適用した同一スナップショット上で、
`world2d` では XY、`world3d` では XYZ を使い、ホストのワールド単位で計算します。
検索結果にはスナップショットのメタデータと各対象までの距離が含まれます。待機中は新しいスナップショットごとに再評価します。
基準 ID が非公開の場合も、存在しない場合も、結果は空になります。

**公開範囲**はホスト側で設定します。ネイティブブリッジの既定は Debug ビューです。
ホストプロセスで `GUA_OBSERVATION_PROFILE=player` を設定すると、通信前に UI と World の両方に公開条件が適用されます。
UI では祖先を含めて表示されていること、World ではホストがプレイヤーに見えると判定し、祖先が有効であることが必要です。
`private` の対象は子孫も含めて除外されます。クライアントから Debug に権限を引き上げることはできません。

`GuaAgentPolicy` では、フィールドの省略、マスク、同じ型の値への置換、数値の量子化を指定し、許可する UI 操作を限定できます。
Debug ではツリー全体を保持します。Player ではスナップショット、検索、待機、診断、操作の認可に同じ公開条件を適用します。
デバッグログは公開されません。画面に描画された情報はフィールドのマスクでは隠せないため、スクリーンショットは既定で拒否されます。
必要な場合に限り、ホストがブリッジの起動前に明示的に許可できます。

**Godot のメタデータ**では `gua_world_id` が必須です。ほかに `gua_world_kind`、`gua_world_label`、
`gua_world_visible_to_player`、`gua_world_active`、`gua_world_agent_exposure`、`gua_world_tags`、`gua_world_state` を使えます。
状態の値には文字列、有限の数値、真偽値、`null` だけを使い、秘密情報は含めないでください。
整数は v1 C ABI の `double` に変換しても元の値に正確に戻せる必要があります。JavaScript のセレクタークライアントは安全な整数の範囲外の値を拒否します。

エンジンの設定、セレクターの使い方、Player 向けの公開方法は
[World Object Tree](https://core.gua-project.dev/ja/world-object-tree/)と
[エージェント公開ポリシー](https://core.gua-project.dev/ja/agent-policy/)を参照してください。

### 決定論的な仮想時間

`GuaClock` を使うと、ゲームロジックを一時停止したり、実時間を待たずに先へ進めたりできます。
まず、対象のロジックで Godot の `Timer` や Unity の `Time.deltaTime`、コルーチンなどを使っている箇所を、
`GuaClock` の `Schedule` または `Tick` に切り替えます。次の例では、ゲーム側で共有時計を有効にし、テスト側で 2 秒進めます。

```csharp
// ゲーム側の組み込み。production codeで一度行う。
var clock = runtime.Clock;
clock.Install();
clock.Schedule(TimeSpan.FromSeconds(2), ShowMessage);

// テスト側から同じClockを操作する。
clock.Pause();
clock.RunFor(TimeSpan.FromSeconds(2));
```

`Install` は共有の仮想時計を有効にします。個々のゲームオブジェクトには自動で組み込まれません。
`Pause` で停止するのは、`GuaClock` のスケジューラーや `Tick` に接続した処理だけです。
エンジン標準のタイマー、物理演算、アニメーション、音声、OS の時刻、ネットワークは停止しません。
ブリッジ、MCP、Inspector でも `get_clock`、`clock_install`、`clock_pause`、
`clock_run_for`、`clock_resume` を利用できます。

### 固定 tick でゲームを進める

AI の判断待ちにキャラクターを止めたい場合は、その更新処理を
[ゲーム時間制御 v1](protocol/specs/game-time-v1.md) に登録します。
Godot・Unity・Stride で UI の観測を続けたまま、入力を適用して 10 tick 進め、
座標を確認してから入力を解除したり、0.5 倍速で再開したりできます。
通常のブリッジでは、ホストが対応範囲と操作を明示した Debug セッションで利用できます。
[通常の MCP での操作例](packages/mcp/README.md#固定-tick-でゲームを進める)では、
Playtest を使わずに、同じ `gui-mcp` セッションから Godot サンプルを操作します。

別 PC から使う場合は、開発・QA 版で[認証付きの待受を 2 つ組にして起動](protocol/specs/game-time-v1.md#network_playtest_v1)できます。
どちらの観測も Player 範囲です。Runner は制御側の接続で時間と入力を一緒に管理します。
共有ネットワークでは WSS を使ってください。既定のローカル起動に変更はありません。

### Semantic Game ActionとRaw Input

ホストは UI ツリーとは別に Game Action Map を明示的に登録します。
ボタン、軸、ベクトル、テキストの入力には `press_game_input_action`、`set_game_input_action`、`release_game_input_action` を使います。
Raw Input を明示的に有効にすると、コマンドスキーマに列挙されたエンジン共通の W3C 物理キーコード、
ポインターの移動・ボタン・ホイール、Standard Gamepad、テキスト入力も扱えます。

**入力の保持**は接続ごとに管理します。保持期間は既定で 5 秒、最長で 60 秒です。
期限切れ、切断、リセット、再生の失敗、セッションの破棄時には入力を中立状態に戻します。

- Inspector では、ゲームアクションの実行、物理キーの単発入力、保持状態の確認、緊急時の一括解放（`Release all`）ができます。ポインター、ゲームパッド、テキスト入力は直接操作できません。
- `gui-mcp` は固定のツール一覧を公開し、未対応の操作は呼び出し時に拒否します。WebMCP は登録時にページから取得した対応機能に基づき、利用できるツールだけを登録します。
- ローカルの C++ や .NET セッションでは、返された要求 ID を使ってホストの処理が完了するまで問い合わせます。キューへの追加だけでは、アダプターが入力を適用したかどうかは分かりません。

**アクションの検索**には `find_game_input_actions` を使います。各アクションの定義に `category`、`tags`、人が読みやすい別名（`aliases`）を追加できます。
すべての条件と指定したすべてのタグに一致する結果を、アクション ID の昇順（序数比較）で返します。
ページ分割はなく、既定で 20 件、最大で 100 件です。`truncated` が真の場合は条件を絞ってください。

Player では、件数の集計や打ち切りの判定前に `agentExposure: "private"` のアクションを除外します。
公開アクション、公開メタデータ、コンテキストのいずれかが変わったときだけ Player のリビジョンを更新します。
検索結果に含まれていても、実行できるとは限りません。キューへの追加時とホストが処理する直前に、最新の定義で権限を再確認します。
ID、説明、カテゴリー、タグ、別名はデバッグツールや記録に残る場合があるため、秘密情報を含めないでください。

Unity 6000.5 では `com.unity.inputsystem@1.20.0` の仮想デバイスに入力を送り、Godot ではメインスレッドから `Input.parse_input_event` に `InputEvent` を渡します。
アダプターは、入力処理と解放処理を初期化した機能だけを公開します。
UI へのキー入力には従来どおり `press_key` を、物理キーの入力には `press_physical_key` を使います。

対応機能、入力の所有者、保持期間、完了確認、エンジンの設定については
[ゲーム入力編](https://core.gua-project.dev/ja/game-input/)を参照してください。

### npm パッケージと Inspector

- **gua-value-tools:** [![NPM Version](https://img.shields.io/npm/v/gua-value-tools)](https://www.npmjs.com/package/gua-value-tools) ![NPM Downloads](https://img.shields.io/npm/dw/gua-value-tools)<br>
  Value v1 の共通の型、検証、JSON 入出力、列挙値の一覧、等価比較を提供します。[パッケージリファレンス](packages/value/README.md)を参照してください。
- **gua-webmcp:** [![NPM Version](https://img.shields.io/npm/v/gua-webmcp)](https://www.npmjs.com/package/gua-webmcp) ![NPM Downloads](https://img.shields.io/npm/dw/gua-webmcp)<br>
  ページの WebMCP API を通じて、Gua の Semantic UI、World Object Tree、
  ゲーム入力ツールを登録するブラウザー向けのアダプターです。
- **gui-mcp:** [![NPM Version](https://img.shields.io/npm/v/gui-mcp)](https://www.npmjs.com/package/gui-mcp) ![NPM Downloads](https://img.shields.io/npm/dw/gui-mcp)<br>
  Inspector と同じ WebSocket ブリッジを通じて、Gua のランタイム操作を
  AI エージェントへ公開する薄い MCP サーバーです。
- **Gua Inspector:** [![Gua Release](https://img.shields.io/github/actions/workflow/status/gua-project/gua/nuget-publish.yml?label=Gua%20Release)](https://github.com/gua-project/gua/actions/workflows/nuget-publish.yml)<br>
  Semantic UI Tree、ノード状態、スクリーンショット、ログを確認し、ランタイムへ
  コマンドを送信できるブラウザー・Windows デスクトップ UI です。

## UI テストの書き方

「Start Game」ボタンを押し、ロード画面が表示されるまで待つテストを、まず Playwright 風の疑似コードで示します。

```ts
await game.getByRole("button", { name: "Start Game" }).click()
await expect(game.getById("loading")).toBeVisible()
```

Gua は共通の C ABI を通じて C++、C#、Rust 向けの API を提供しています。次の C++ と C# の例では、表示されたテキストでロード画面を確認します。

```cpp
gua::testing::get_by_role(ctx, "button", "Start Game").click();
gua::testing::wait_for_text(ctx, "Loading...").to_be_visible();
```

```csharp
GuaAssertions.GetByRole(ui, "button", "Start Game").Click();
GuaAssertions.WaitForText(ui, "Loading...").ToBeVisible();
```

`Click()` はゲームの状態を直接変更せず、クリック要求をキューへ追加します。
ImGui や Godot などのゲーム側アダプターが後続フレームで要求を消費し、通常の UI 入力として処理した結果をイベントとして返します。

Gua は、ゲームランタイムと自動化ツールをつなぐ UI レイヤーです。ゲームエンジン、
エディターツール、テストランナー、AI コーディングエージェントと役割分担して動作します。

## 対象範囲

このリポジトリには、次の仕様、実装、サンプルが含まれています。

- プロトコル仕様と JSON Schema
- C ABI ランタイムコア
- 薄い C++ ラッパー
- ImGui アダプター
- C++・C# テストヘルパー
- C ABI に対する .NET P/Invoke バインディング
- UI Tree、ノード詳細、スクリーンショット、ログ、操作用 Inspector
- ランタイムブリッジを AI エージェントへ公開する MCP サーバー
- 共有ネイティブランタイム上で基本的な UI Tree 収集とボタンクリックを示す、実験的な Godot 4.7 C# サンプル
- GDExtension 経由で標準 Control 向けの全機能を提供する、推奨 Godot 4.7 GDScript アドオン
- UI Toolkit、uGUI、TextMeshPro 向け Unity 6 ランタイムパッケージと、Editor Play Mode・デスクトップ版 Mono Player 用の外部テストホスト
- Stride の標準 UI 向けアダプターと、Windows x64 向けビルド済みゲーム用の外部テストホスト

エンジン固有の処理はプロトコル上のアダプターに実装します。対応する UI や実行環境はエンジンごとに異なります。

## ネイティブツールチェーン

Windows のネイティブ開発では MSVC を主要ツールチェーンとして使用します。

```powershell
cmake --preset windows-msvc-debug
cmake --build --preset windows-msvc-debug
```

ネイティブコア、WebSocket ブリッジ、ランタイム共有ライブラリ、ネイティブブリッジの
サンプルは、Linux では GCC または Clang、Intel・Apple Silicon macOS では Apple
Clang でもビルドできます。Godot・Unity のネイティブアダプター対応範囲は各統合
セクションの記載どおりで、この 2 つのアダプターでは iOS・Android は対象外です。

## デスクトップの共通 Testing SDK

開発用ビルドでテストプロセス向けの共有ライブラリ `gua_testing` を作ります。
C++20 では対象の `gua-testing-<rid>-v<version>.zip` を展開し、
`find_package(GuaTesting CONFIG REQUIRED)` で `gua::testing` をリンクします。
操作後は ホストからの完了通知 と実際の状態をそれぞれ確認します。ゲーム側での要求処理も必要です。
[導入と互換性](docs/testing-abi.ja.md)、[C ABI の契約](protocol/specs/testing-abi-v1.md)、
[独立した C++ サンプル](tests/testing-consumer/consumer.cpp)を参照してください。

## Swift・SwiftUI・WebAssembly

`cmake -S bindings/swift -B build/swift/off` でローカル Swift パッケージを作成します。
[Swift SDK の導入手順](bindings/swift/README.md)と[独立したサンプル Beacon](examples/swift-game)で、
macOS・iOS シミュレーターでの実行方法、SwiftUI コントロールの登録範囲を確認できます。
ブラウザー版は同じ Swift のゲームロジックを使い、[Web SDK](bindings/web/README.md) と HTML・SVG を組み合わせます。

## Rust でゲームとテストを作る

開発用の `gua-rust-<rid>-v<version>.zip` を展開し、Cargo のパス依存で
`gua-sdk` を導入します。[導入手順](bindings/rust/README.md)と
[C# との機能対応表・検証記録](docs/rust-sdk.ja.md)を参照してください。
[ゲーム](bindings/rust/examples/game.rs)と[テスト](bindings/rust/examples/test.rs)
を別プロセスで動かすと、操作の完了通知と UI・World の変化をそれぞれ確認できます。

## .NETテスト

通常は公開済みの `Gua.Testing` パッケージを参照します。このパッケージは対応するバージョンの `Gua.Core` に依存しています。

```xml
<PackageReference Include="Gua.Testing" Version="0.5.0-preview.3" />
```

`Gua.Core` には `win-x64`、`linux-x64`、`osx-x64`、`osx-arm64` 用のネイティブランタイムが含まれます。`Gua.Runtime` にも同じ 4 RID 用の Inspector ブリッジランタイムが含まれ、通常の復元・ビルドによって現在の環境に合うライブラリが出力先へコピーされます。ローカルビルドを使う場合は `GUA_NATIVE_DIR` と `GUA_RUNTIME_NATIVE_DIR` で上書きできます。

ローカルで `Gua.Core` または `Gua.Runtime` をパッケージ化する場合は、各パッケージの README に
記載した 4 RID のディレクトリを先にそろえ、その絶対パスを
`GuaNativeAssetsRoot` として渡します。`Gua.Testing` は同じビルドの SDK を
[配布手順](docs/distribution-contract.md#shared-testing-sdk)に従ってRIDごとに展開し、
`GuaTestingSdkRoot` にもその親ディレクトリの絶対パスを渡します。
次の例は、外部テスト用に遠隔操作を有効にした Development ビルドを使います。

```powershell
$nativeAssets = "C:\absolute\path\to\native-assets"
$testingSdk = "C:\absolute\path\to\testing-sdk"
bun run --filter @gua/inspector build:trace
dotnet pack bindings/dotnet/src/Gua.Core/Gua.Core.csproj --configuration Release -p:GuaNativeAssetsRoot=$nativeAssets -p:GuaDistributionFlavor=development -p:GuaEnableRemoteAutomation=true
dotnet pack bindings/dotnet/src/Gua.Testing/Gua.Testing.csproj --configuration Release -p:GuaNativeAssetsRoot=$nativeAssets -p:GuaTestingSdkRoot=$testingSdk
dotnet pack bindings/dotnet/src/Gua.Runtime/Gua.Runtime.csproj --configuration Release -p:GuaNativeAssetsRoot=$nativeAssets -p:GuaDistributionFlavor=development -p:GuaEnableRemoteAutomation=true
dotnet pack bindings/dotnet/src/Gua.Testing.Unity/Gua.Testing.Unity.csproj --configuration Release
dotnet pack bindings/dotnet/src/Gua.Stride/Gua.Stride.csproj --configuration Release
dotnet pack bindings/dotnet/src/Gua.Testing.Stride/Gua.Testing.Stride.csproj --configuration Release
dotnet pack bindings/dotnet/src/Gua.Testing.Godot/Gua.Testing.Godot.csproj --configuration Release
dotnet pack bindings/dotnet/src/Gua.Testing.Visual/Gua.Testing.Visual.csproj --configuration Release
dotnet pack bindings/dotnet/src/Gua.Testing.Snapshots/Gua.Testing.Snapshots.csproj --configuration Release
dotnet pack bindings/dotnet/src/Gua.Testing.Recording/Gua.Testing.Recording.csproj --configuration Release
```

NUnit サンプルは次のコマンドで実行できます。

```powershell
dotnet test examples/dotnet-nunit/GuaDotNetNUnitSample.csproj
```

### ネットワークモックとテスト開始状態の準備

Gua は独自のネットワークモックエンジンを提供せず、任意のゲーム通信を自動的に
捕捉・差し替えません。既存のモックライブラリ、モックサーバー、ゲーム側の
テスト実装は Gua と併用できます。ゲームの言語、実行環境、差し替え可能な依存の
境界に適した手段を選んでください。

C#/.NET では、インターフェースやオーバーライド可能なメンバーを通じて依存
オブジェクトを差し替える[Moq](https://github.com/devlooped/moq/wiki/Quickstart)が
選択肢の一つです。ゲーム自身が差し替えたオブジェクトを使う必要があり、テスト
ランナー内のモックだけでは別プロセスのゲームの依存は置き換わりません。
Moq はネイティブ通信や任意の外部プロセスを自動捕捉するツールではありません。
全エンジン・全ビルドで使えると想定せず、対象実行環境への対応を確認してください。

開始状態を準備するだけなら、必ずしも通信モックは必要ありません。テスト用
セーブ、ゲームの初期化処理、テストサーバーの準備 API などで、必要な所持品、
進行状況、テストアカウントを用意できます。これらはゲーム側で選ぶ方法であり、
Gua に組み込まれた準備 API ではありません。テストフィクスチャで状態を準備し、操作前に
観測可能なゲーム状態から前提条件の成立を確認し、終了後にフィクスチャが管理する状態と
リソースを片付けてください。[NUnitサンプル](examples/dotnet-nunit/README.md)は
セットアップと後処理と Gua コンテキストの分離を示しています。Gua コンテキストのリセットは、
セーブ、アカウント、バックエンドのデータを復元するものではありません。

モックした境界と、本物のサービスを使って試験した範囲を記録してください。
モック応答に対するクライアント UI の確認は、そのクライアントの振る舞いの検証であり、
実バックエンドや実認証の検証にはなりません。それらを試験対象にする場合は、
本物のサービスを使う統合テストを別途行ってください。

### Unity 6 desktop Mono

`Gua.Core`、`Gua.Testing`、`Gua.Testing.Visual`、`Gua.Testing.Recording` は、`net10.0` と `netstandard2.1` の両方に対応しています。
Unity 6 の API Compatibility Level が既定の **.NET Standard 2.1** であれば、ネイティブの C ABI を変更せずにマネージドアセンブリを読み込めます。
対応環境は Windows x64、Linux x64、Intel Mac、Apple Silicon Mac の Editor とスタンドアロンの Mono Player です。

Windows で手動インストールする場合は、マネージドアセンブリと NuGet の依存アセンブリを
`Assets/Plugins/Gua/Managed` に、`gua.dll` を `Assets/Plugins/x86_64` に配置してください。
Unity の Plugin Import Settings で Windows Editor と Windows Standalone x86_64 を有効にします。

Unity Package Manager 向けのビルド済み `.tgz` は各 GitHub Release へ添付されます。
Unity Package Managerの**Add package from tarball**から導入できます。パッケージは
自動起動し、UI Toolkit、uGUI、TextMeshPro のランタイム UI を収集します。
`Gua.Testing.Unity` は Editor Play Mode とデスクトップ版 Mono Player の外部テストホストを
提供します。検証済みフィクスチャは[`examples/unity-smoke`](examples/unity-smoke/README.md)を
参照してください。IL2CPP、IMGUI、EditorWindow UI には未対応です。

## Inspector

Inspector は Gua プロトコルのスナップショットを表示する React アプリケーションです。MCP には依存せず、`GuaInspectorClient` 抽象化を通じて WebSocket ブリッジやネイティブランタイムへ接続します。

ブラウザー版を起動します。

```powershell
bun run --filter @gua/inspector dev
```

別のターミナルでサンプル WebSocket ブリッジを起動します。

```powershell
bun run bridge:ws
```

Inspector の接続先は次のとおりです。

```text
ws://127.0.0.1:8765
```

Inspector の Automation パネルでは、UI から実行した操作を記録・再生できます。
`recording.schema.json` に準拠した記録の読み込みとダウンロードにも対応しています。
再生時の秘密情報はメモリ上の JSON マップからのみ取得します。座標を代替の操作対象に指定した記録もスキーマ v1 として読み込めますが、
Inspector は座標による操作を実行しません。既定では ID などで対象を特定できる操作だけを再生します。

Visual comparison では、現在のスクリーンショットまたは選択した画像を基準に、ブラウザー内で画像を比較できます。
比較結果は Actual・Expected・Diff の各画像とマニフェストとしてダウンロードできます。
ブラウザー版 Inspector が任意のローカルパスに自動で書き込むことはありません。

静的 Inspector のビルドと Tauri デスクトップシェルの開発起動には、次のコマンドを使用します。Tauri には Rust ツールチェーンも必要です。

```powershell
bun run --filter @gua/inspector build
bun run --filter @gua/inspector tauri:dev
```

## MCP

MCP サーバーは、Inspector と同じブリッジを利用する薄いプロトコルクライアントです。ランタイムブリッジを起動してから、stdio サーバーを実行します。

```powershell
bun run bridge:ws
bun run mcp
```

npm で公開されている `gui-mcp` は、MCP クライアントから次のように起動できます。

```powershell
bunx gui-mcp@latest mcp
```

既定では `ws://127.0.0.1:8765` へ接続します。別のランタイムアダプターへ接続する
場合は、`GUA_BRIDGE_URL` を指定します。

```powershell
$env:GUA_BRIDGE_URL = "ws://127.0.0.1:8765"
bunx gui-mcp@latest mcp
```

提供する MCP ツールは次のとおりです。

```text
get_ui_tree
get_world_object_tree
find_world_objects
wait_for_world_object
click_node
focus_node
set_value
set_checked
select
scroll
press_key
get_game_input_actions
find_game_input_actions
press_game_input_action
set_game_input_action
release_game_input_action
get_game_input_state
release_all_game_inputs
key_down
key_up
press_physical_key
pointer_move
pointer_button_down
pointer_button_up
pointer_wheel
gamepad_button_down
gamepad_button_up
set_gamepad_axis
reset_gamepad
text_input
wait_for_node
get_screenshot
get_logs
get_clock
clock_install
clock_pause
clock_run_for
clock_resume
get_game_time
game_time_acquire
game_time_pause
game_time_resume
game_time_step
game_time_slow
game_time_normal
game_time_release
start_recording
stop_recording
save_recording
replay_recording
compare_screenshot
get_visual_artifacts
run_test
```

操作の記録、基準画像、画像比較に失敗したときの診断ファイルは、既定で `.gua` に保存されます。
保存先は `GUA_ARTIFACT_DIR` で変更できます。MCP ツールに渡す名前で保存先の外に書き出すことはできません。
接続先のブリッジが対応している場合、UI 操作ツールは要求 ID に対応するホストの完了通知を待ちます。

World Object Tree のツールは読み取り専用です。Player 向けに公開する場合は、ホストプロセスで `GUA_OBSERVATION_PROFILE=player` を設定してください。
公開プロファイルはホスト側で固定されるため、ツールの引数で Debug に権限を引き上げることはできません。

## Godot 4.7 C#サンプル

> **この実験的なサンプルで利用できるのは基本機能のみです。** 共有ランタイムブリッジ、
> 基本的な Semantic UI Tree 収集、スクリーンショット、ボタンクリックを示すものです。
> GDScript アダプターと機能的に等価ではありません。新しい Godot 統合では、
> .NET 対応プロジェクトを含め、後述の GDScript アドオンを使用してください。
> Godot では、C# のゲームスクリプトと GDScript アドオンを併用できます。

`examples/dotnet-godot` には、`Godot.NET.Sdk/4.7.0` と `net10.0` を使用する
最小サンプルがあります。

```powershell
dotnet build examples/dotnet-godot/GuaGodotSample.csproj -v:minimal
```

サンプルは `GuaGodotRuntime` をルート `Control` へ取り付け、標準コントロールを Semantic UI Tree へ自動収集します。また、ゲームプロセス内で Inspector ブリッジを起動し、外部のクリック要求を Godot の通常のボタンシグナルとして処理します。

Godot シーンの外部テストには `Gua.Testing.Godot` を使用できます。

```csharp
using var host = GodotSceneTestHost.Load("game/scenes/title_screen.tscn");

GuaAssertions.GetByRole(host.Context, "button", "開始").ToBeVisible();
host.Click("CenterPanel/Content/ButtonBox/StartButton",
    nextScene: "game/scenes/village_list.tscn");
GuaAssertions.GetByRole(host.Context, "button", "Create").ToBeVisible();
```

## Godot 4.7 GDScriptアドオン

これは GDScript プロジェクトと .NET 対応プロジェクトの両方に推奨する Godot 統合です。
標準 Control 向けアダプターは、現在 Gua が文書化している Godot 機能一式を実装しています。

`native/gua-godot` は、`native/gua-runtime` 上に構築された薄い GDExtension
アダプターです。Windows ではランタイム実装を GDExtension へ静的に組み込み、
Debug・Release 両方のアドオンバイナリが、構成を区別できない共通の
`gua_runtime.dll` へ依存しないようにしています。GDScript 側でランタイムコアを
再実装しません。

Windows の Debug 版と Release 版 GDExtension は、別々の構成済みビルドツリーで
ビルドします。

```powershell
cmake --preset windows-msvc-debug
cmake --build --preset windows-msvc-debug --target gua-godot
cmake --preset windows-msvc-release
cmake --build --preset windows-msvc-release --target gua-godot
```

構成別の DLL は `examples/godot-gdscript/addons/gua/bin` へ出力されます。Godot は
エディターと Debug Export では Debug DLL、最適化した Windows Export では
Release DLL を読み込みます。

ゲームスクリプトでは、自動収集アダプターを明示的にプリロードします。

```gdscript
const GuaAutoAdapterScript := preload("res://addons/gua/gua_auto_adapter.gd")

var ui := GuaAutoAdapterScript.new()
```

アダプターはルート `Control` から標準コントロールを収集し、ボタンシグナルを監視して、Inspector からのクリック要求を通常の Godot 入力経路へ送ります。

## 実装を読み始める開発者へ

ゲーム側のアダプターが UI を公開すると、外部テストやツールが対象を探して操作を要求します。
アダプターが操作を適用して完了を通知したら、呼び出し側でゲームの状態を確認します。
要求の受理だけでは、ゲーム内で期待した結果が得られたかどうかは分かりません。
UI の意味情報、追加の状態、物理情報の読み取り、操作の記録、配布物の検証では、それぞれ確認できる範囲が異なります。

[開発者向けの読む順番とローカル確認](docs/developer-reading-guide.ja.md)から始め、
各 README の使用例と規範仕様へ進んでください。
古い画面や通信断を含む具体的な操作例は[Guarded dispatchガイド](docs/guarded-dispatch-guide.ja.md)、
通信形式や ABI の厳密な条件は[基本プロトコル](protocol/specs/protocol.md)を参照してください。
過去の実測結果は、記載されたコミットと環境での検証結果としてお読みください。

## リリース自動化

`nuget-publish.yml` が `gua-release.yml` を呼び出し、ビルドと利用側のテストを行います。
全ジョブの成功後に通常版の .NET パッケージ 10 件を公開し、同じ実行で作った SDK と
公開済みの Core・Runtime で GameBuild を検証・公開します。公開版の利用テストに
合格すると GitHub Release に検証済みファイルを添付します。npm は独立して実行します。
各配布先の公開は一括で取り消せません。途中で失敗した場合は元の実行の失敗ジョブを
再実行し、検証済み成果物を再利用してください。

手動で作成した `gua-vX.Y.Z` タグをプッシュすると、リリースワークフローが実行されます。
Inspector・Godot アドオン・Unity パッケージはまとめてビルドされ、対応する
GitHub Release へ添付されます。MCP と .NET パッケージも同じバージョンで npm・
NuGet へ公開されます。`main` への変更だけではパッケージは公開されません。ImGui
アダプターは引き続きリポジトリ内のソースとして利用できますが、正式な Release
ファイルとしては公開しません。

公開される GitHub Release のファイルは、`1.0.0` を例にすると次の構成です。

```text
gua-godot-addon-v1.0.0.zip
gua-godot-plugin-windows-v1.0.0.zip
gua-game-sdk-candidate-desktop-v1.0.0.zip
gua-game-sdk-candidate-linux-v1.0.0.zip
gua-game-sdk-candidate-v1.0.0.sha256
com.link1345.gua-1.0.0.tgz
gua-native-win-x64-v1.0.0.zip
gua-native-linux-x64-v1.0.0.zip
gua-native-osx-x64-v1.0.0.zip
gua-native-osx-arm64-v1.0.0.zip
Gua.Inspector_<inspector-version>_x64-setup.exe
Gua.Inspector_<inspector-version>_x64_en-US.msi
```

`gua-godot-addon-v1.0.0.zip` には、4 RID と Godot Web 向けの Debug・Release
GDExtension を含む単一の
`addons/gua` ツリーが入ります。
アドオン内の各ファイル、Unity WebGL 用静的ライブラリ、ImGui ZIP は GitHub
Release へ個別公開しません。静的ライブラリは Unity Package Manager アーカイブに
収録されます。
各 `gua-native-<rid>-v1.0.0.zip` には、その RID 向けの `Gua.Core`・`Gua.Runtime`
共有ライブラリと `LICENSE` が入ります。

## リポジトリ構成

```text
protocol/             プロトコル仕様とJSON Schema
native/gua-core/      C ABIランタイムコアとC++参照実装
native/gua-runtime/   Godot C#・GDScript用共有ネイティブランタイムブリッジ
native/gua-imgui/     ImGuiアダプター
native/gua-testing/   共通Testing C ABIとC++ヘルパー
native/gua-godot/     GDScript用Godot GDExtensionアダプター
bindings/dotnet/      .NET P/InvokeバインディングとC#テストヘルパー
packages/mcp/         公開MCPサーバーパッケージ
packages/inspector/   ブラウザー・TauriデスクトップInspector
examples/             Godotサンプルを含む最小デモとサンプル
docs/                 ネイティブツールチェーン・変更監査資料
```

## Contributor向け変更監査

変更に応じた検証を行い、[監査基準](AGENTS.md#review-and-automatic-audit-gate)に沿って
累積差分から独立監査の要否を判断します。
PR 全体を監査する場合は次を実行します。

```powershell
./scripts/run-local-pr-audit.ps1 -Base origin/main
```

このスクリプトは再現可能な問題を報告します。コミット、プッシュ、GitHub へのコメント投稿は行いません。
詳しくは[サブエージェントとローカルでの PR 監査](docs/bug-hunting-subagent.md)
または[変更監査Docs](https://core.gua-project.dev/ja/docs/change-audit/)を参照してください。

## ライセンス

MIT
