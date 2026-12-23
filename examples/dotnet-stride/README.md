# Stride の標準 UI を Gua Inspector と外部 NUnit テストで操作する

このサンプルは Windows x64、Stride 4.3.0.2507、.NET 10
（`net10.0-windows`）向けです。[ゲーム側のコード](Program.cs)は通常の
`UIComponent` を構築します。[Gua.Stride](../../bindings/dotnet/src/Gua.Stride/)
が各フレームでコントロールを検出するため、個々のボタンやラベルを登録する必要はありません。

## サンプルを起動する

Direct3D 11 を利用できる Windows デスクトップ、Segoe UI、.NET 10 SDK、
Visual Studio 2026 の C++ デスクトップ開発ツール、VS 18 対応の CMake を使用します。
リポジトリのルートで PowerShell を開いてください。初回は NuGet の復元と
Stride のフォントアセットのビルドが走ります。

```powershell
cmake --preset windows-msvc-debug -DGUA_BUILD_GODOT=OFF -DGUA_BUILD_IMGUI_EXAMPLE=OFF
cmake --build --preset windows-msvc-debug --target gua gua-runtime --parallel 1
$env:GUA_NATIVE_DIR = "$PWD\build\windows-msvc-debug\native\gua-core\Debug"
$env:GUA_RUNTIME_NATIVE_DIR = "$PWD\build\windows-msvc-debug\native\gua-runtime\Debug"
dotnet build examples/dotnet-stride/GuaStrideSample.csproj
dotnet run --no-build --project examples/dotnet-stride/GuaStrideSample.csproj -- 960 540
```

ブリッジは既定で `ws://127.0.0.1:8765` を待ち受けます。ポートを変える場合は
起動前に `$env:GUA_BRIDGE_PORT` を設定してください。このプリセットは
[遠隔操作を有効にした開発用ビルド](../../docs/remote-build-variants.ja.md)です。
通常出荷用のゲームに含めないでください。

## Inspector で確認する

Bun を用意し、別の PowerShell でリポジトリのルートから起動します。

```powershell
bun install --frozen-lockfile
bun run --filter gua-value-tools build
bun run --filter @gua/inspector dev
```

1. [Inspector](http://127.0.0.1:1420/) を開き、接続先に `ws://127.0.0.1:8765` を指定して **Connect** を押します。
2. `counter` 画面には 7 ノードあります。`button` の **Increment** を選んで **Click** を 1 回押し、ツリーの `Count 0` が `Count 1` に変わることを確認します。同名の子ノードはキャプションの `text` です。
3. `textbox` の **Player** を選び、**Action value** に `Orijika` を入力して **Set value** を押します。ゲームの入力欄とノードの `value` が `Guest` から変わります。
4. ゲームのウィンドウを閉じ、同じコマンドで再起動して再接続します。カウンターは 0 に戻り、1 回のクリックで 1 増えます。

ツリーはフレームごとに更新されます。画像は `capture_screenshot` 要求時のバックバッファです。
Inspector の画像欄には最後に取得した画像が残ります。後述の描画テストでも画像を要求できます。

## 外部 NUnit テストから起動する

Windows x64 のテストプロジェクトからは [Gua.Testing.Stride](../../bindings/dotnet/src/Gua.Testing.Stride/README.md)
を使います。`LaunchAsync` はビルド済みの `.exe` を直接起動し、子プロセスに
`GUA_BRIDGE_PORT` と起動ごとの `GUA_STRIDE_LAUNCH_KEY` を渡します。
[サンプル](Program.cs)はこのときだけ認証付きのブリッジを `127.0.0.1` に開きます。
`ConnectAsync(port: 8765)` は上の手順で手動起動したゲームに接続し、テスト終了時もゲームを残します。

### ローカルの Release パッケージで確認する

`.github/workflows/syntax-check.yml` の `gua-native-nuget` 成果物を
`artifacts/packages` に展開するか、[配布手順](../../docs/distribution-contract.md#shared-testing-sdk)
に沿って同じ版の `Gua.Core`、`Gua.Runtime`、`Gua.Testing`、`Gua.Testing.Stride` を
Release で pack してください。CI 版は `0.0.0-ci` です。ローカルの既定版では
`-Version` に [GuaPackageVersion](../../Directory.Build.props) を指定します。

CI の描画環境がない場合も、PowerShell 7 から次のコマンドでプロセスと通信を確認できます。

```powershell
./scripts/test-stride-package.ps1 -PackageDirectory artifacts/packages -Version 0.0.0-ci
```

[検証スクリプト](../../scripts/test-stride-package.ps1)は、リポジトリ外に
[NUnit プロジェクト](../../bindings/dotnet/tests/Gua.Testing.Stride.Tests/)と
[描画を行わないテスト用プロセス](../../bindings/dotnet/tests/Gua.Stride.TestGame/)を用意します。
NUnit などの依存を取得した後、空のキャッシュにローカルのパッケージだけを復元します。
テスト用プロセスは本物の Gua.Runtime を使い、Stride のフレーム公開を模擬します。

**実ゲームの手動確認**には Direct3D 11 が使えるデスクトップで次を実行します。
あらかじめゲームをビルドし、`-SamplePath` に実行ファイルを渡します。

```powershell
dotnet build examples/dotnet-stride/GuaStrideSample.csproj -c Release
$sample = "$PWD\examples\dotnet-stride\bin\Release\net10.0-windows\win-x64\GuaStrideSample.exe"
./scripts/test-stride-package.ps1 -PackageDirectory artifacts/packages -Version 0.0.0-ci -SamplePath $sample
```

[CounterTests](../../bindings/dotnet/tests/Gua.Testing.Stride.Tests/CounterTests.cs) は
2 つのウィンドウを開き、一方の **Increment** だけをクリックします。
クリック要求が完了した後のフレームで `Count 1` になり、もう一方は `Count 0` を保ちます。
ゲームが終了し、`artifacts/stride-tests` にある `HostTests.trx`（プロセス管理）、
`BridgeTests.trx`（異常な応答や期限）、`CounterTests.trx`（実ゲーム）の成功を確認してください。
`-SamplePath` を省略すると実ゲームのテストは実行されません。

## 既存のゲームに組み込む

ゲームのプロジェクトから [Gua.Stride.csproj](../../bindings/dotnet/src/Gua.Stride/Gua.Stride.csproj)
をプロジェクト参照し、上と同じビルドの `gua.dll` と `gua_runtime.dll` を指定してください。
現段階ではソースから利用します。ゲーム側の依存先は Stride.UI と Gua.Runtime です。
テスト用の Gua.Testing は不要です。

標準の `UIRenderFeature` が画面全体に描くシーンを用意します。
`Game` 派生クラスに次の処理を組み込みます。初期化、描画後の呼び出し、破棄は
すべて同じゲームスレッドで行います。

```csharp
private Gua.Stride.StrideUiAdapter? gua;

protected override async Task LoadContent()
{
    await base.LoadContent();
    gua = new Gua.Stride.StrideUiAdapter();
    var port = int.Parse(Environment.GetEnvironmentVariable("GUA_BRIDGE_PORT") ?? "8765");
    var key = Environment.GetEnvironmentVariable("GUA_STRIDE_LAUNCH_KEY");
    Environment.SetEnvironmentVariable("GUA_STRIDE_LAUNCH_KEY", null);
    var started = key == null
        ? gua.Runtime.StartInspectorBridge(port)
        : gua.Runtime.StartNetworkInspectorBridge(System.Net.IPAddress.Loopback, key, port);
    if (!started)
        throw new InvalidOperationException("Gua bridge failed to start.");
}

protected override void Draw(Stride.Games.GameTime time)
{
    base.Draw(time);
    gua?.AfterDraw(this);
}

protected override void Destroy()
{
    gua?.Dispose();
    base.Destroy();
}
```

`AfterDraw(this, "menu")` のように画面名を指定できます。省略時はルートシーン名、
名前が空なら `stride` を使います。アダプターがランタイムを所有し、
`Dispose` でイベント購読とブリッジを終了します。

## 検出する UI と操作

有効な `UIComponent` のうち、`IsFullScreen` が真のものを対象に、
`Page.RootElement` から `VisualChildren` をたどります。
セレクターの `name` は [Gua の契約](../../protocol/specs/protocol.md)の `label` に対応します。

| Stride | role | name | 観測する値と操作 |
| --- | --- | --- | --- |
| `Panel` 派生型、子を持つその他のコンテナー | `panel` | `Name` | 階層と配置 |
| `Button` | `button` | 直接の子である表示中の `TextBlock` の文字列、表示文字がなければ `Name` | 表示中のキャプション、`pressed`、`click` |
| `TextBlock` | `text` | 表示文字列 | `text` |
| `EditText` | `textbox` | `Name` | `text`、`value`、フォーカス、キャレットと選択範囲、`set_value` |

- 各ノードに `id`、親があれば `parentId`、`bounds`、`visible`、`enabled` を付けます。
  同じインスタンスがツリーに残る間は ID を維持します。一度消えた要素や、同じ名前と GUID を持つ別インスタンスには新しい ID を割り当てます。ID の寿命はアダプター内に限られます。
- 親の非表示、透明、無効状態を子に反映します。ツリー内の非表示要素は `visible=false` で残り、操作は拒否されます。
  `CanBeHitByUser=false` の操作対象と読み取り専用の入力欄は無効として扱います。未対応の末端要素や観測できない状態は省略します。
- 画面の公開に成功した後、要求を先頭から再検証します。無効な要求はそれぞれ失敗を通知して読み飛ばし、有効な操作を 1 フレームに最大 1 件実行します。
  `click` は `ButtonBase.ClickEvent` を送出し、手動クリックも Gua に通知します。
  `set_value` は `EditText.Text` を設定し、通常の `TextChanged` 経路を通ります。
  変更結果は次の描画後に観測できます。操作中に画面が変わっても、後続の要求は新しいツリーと照合されます。
- `set_value` の上限は UTF-8 で 255 バイトです。超過時は `invalid_value` で失敗します。
  Stride 側の `MaxLength`（サンプルは 18）や文字フィルターも適用されます。最終値は次の観測で確認してください。
- パスワード欄と `sensitive=true` で設定した入力欄は、文字列と選択位置をツリーから省きます。
  機密入力には必ず `sensitive=true` を指定してください。画面画像はマスクされないため、実際の秘密情報は使わないでください。

### 位置と対応範囲

`bounds` は左上を原点とするバックバッファの物理ピクセルです。
[Stride 4.3 の描画処理](https://github.com/stride3d/stride/blob/e023d874ba2985dbb132e9608f00d28d021b6f78/sources/engine/Stride.UI/Rendering/UI/UIRenderFeature.cs#L141-L155)
に合わせ、仮想解像度と `ResolutionStretch` による拡縮を反映し、
レイアウト後の矩形の四隅を投影した外接矩形を公開します。
部分ビューポート、独自レンダーターゲット、描画グループの選別、重なりやクリッピングによる実際の可視領域の判定は対象外です。

自動化の対象は上表の UI です。3D 空間の UI、シーン全体の自動公開、独立したゲーム入力、
仮想時計、エディター操作は含みません。World Object の公開には別途明示登録が必要です。

## テスト

上と同じネイティブ DLL の環境変数を設定したシェルで実行します。
通常のテストでは Stride のコントロールを生成し、ツリー、イベント、画面切り替え、
再起動、ループバック通信、3 種類の `ResolutionStretch` を確認します。

```powershell
dotnet test bindings/dotnet/tests/Gua.Stride.Tests/Gua.Stride.Tests.csproj
```

実描画のテストは明示実行です。上の 960 × 540 のゲームをポート 8765 で起動したまま、
別のシェルにも同じ DLL の環境変数を設定し、2 つ目を起動します。

```powershell
$env:GUA_BRIDGE_PORT = "8766"
dotnet run --no-build --project examples/dotnet-stride/GuaStrideSample.csproj -- 1024 768
```

両画面が表示されたら、テスト用シェルで先頭のポートを指定します。

```powershell
$env:GUA_BRIDGE_PORT = "8765"
dotnet test bindings/dotnet/tests/Gua.Stride.Tests/Gua.Stride.Tests.csproj --filter "FullyQualifiedName~RenderedBoundsTests" --logger trx
```

[RenderedBoundsTests](../../bindings/dotnet/tests/Gua.Stride.Tests/RenderedBoundsTests.cs)
が仮想解像度 800 × 450 のパネル、ボタン、入力欄について PNG の塗り色から各辺を測り、
公開された矩形との誤差が各辺 1 ピクセル以内であることを確認します。PNG はテスト結果に添付されます。
