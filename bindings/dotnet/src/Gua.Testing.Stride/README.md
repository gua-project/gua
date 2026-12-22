# Gua.Testing.Stride

Windows x64 向けにビルド済みの Stride ゲームを、外部の .NET 10 テストから操作します。
テストプロジェクトに追加する Gua パッケージは `Gua.Testing.Stride` だけです。
`Gua.Testing` のロケーターと待機 API を使えます。Stride 本体やゲームのアセンブリを参照する必要はありません。

ゲーム側は [Gua.Stride の組み込み例](https://github.com/gua-project/gua/tree/main/examples/dotnet-stride)
を参照してください。サンプルは Stride 4.3.0.2507 と Direct3D 11 を使います。
テスト用の起動には遠隔操作を有効にした Development または QA ビルドを使用します。
エディター操作、ゲームのビルド、通常出荷版の遠隔操作は対象外です。

## NUnit から起動する

`net10.0` の NUnit プロジェクトで、ゲームに合わせた版を指定します。
ローカルで pack した場合は、そのフォルダーを NuGet のソースに追加し、
`Gua.Core`、`Gua.Testing`、`Gua.Testing.Stride` を同じ版で揃えてください。

```powershell
dotnet add package Gua.Testing.Stride --version $version
```

```csharp
using Gua.Testing;
using Gua.Testing.Stride;
using NUnit.Framework;

public class CounterTests
{
    [Test]
    public async Task IncrementsOnce()
    {
        await using var game = await StrideGameTestHost.LaunchAsync(
            @"C:\games\counter\GuaStrideSample.exe", new()
            {
                WorkingDirectory = @"C:\games\counter",
                Arguments = ["960", "540"],
                ConnectTimeout = TimeSpan.FromSeconds(30),
                ExpectedScreen = "counter",
            });

        var ui = GuaAssertions.Query(game.Context);
        var count = ui.ByRole("text", "Count 0").Get();
        var click = await ui.ByRole("button", "Increment").ClickAsync(timeout: TimeSpan.FromSeconds(5));
        Assert.That(click.RequestId, Is.Positive);
        Assert.That(click.Succeeded, Is.True);
        var updated = await count.WaitForTextAsync("Count 1", TimeSpan.FromSeconds(5));
        updated.ToBeVisible().ToHaveText("Count 1");
    }
}
```

`LaunchAsync` は実行ファイルのディレクトリを既定の作業ディレクトリとし、
各引数を個別に渡します。`EnvironmentVariables` は子プロセスだけに適用します。
`BridgePort` を省略すると空きポートを選びます。固定ポートを使う場合も、
起動ごとに新しいキーを生成します。ゲームは `GUA_BRIDGE_PORT` と
`GUA_STRIDE_LAUNCH_KEY` を読み、次のようにブリッジを開始してください。

```csharp
var port = int.Parse(Environment.GetEnvironmentVariable("GUA_BRIDGE_PORT") ?? "8765");
var key = Environment.GetEnvironmentVariable("GUA_STRIDE_LAUNCH_KEY");
Environment.SetEnvironmentVariable("GUA_STRIDE_LAUNCH_KEY", null);
var started = key == null
    ? adapter.Runtime.StartInspectorBridge(port)
    : adapter.Runtime.StartNetworkInspectorBridge(System.Net.IPAddress.Loopback, key, port);
if (!started) throw new InvalidOperationException("Gua bridge startup failed.");
```

起動時の接続先は `127.0.0.1` です。別の Gua が同じポートを使っていても、そのゲームの
キーでは認証が成立しません。信頼できる開発 PC 上で実行してください。
キーは URL、コマンドライン、ログに渡さないでください。ホストは子の標準出力と標準エラーを破棄します。

## 起動中のゲームに接続する

手動で起動したサンプルにはポート番号で接続できます。開発用の認証付きブリッジには、
URL とキーを分けた `GuaNetworkBridgeEndpoint` を指定します。

```csharp
await using var game = await StrideGameTestHost.ConnectAsync(
    port: 8765, options: new() { ExpectedScreen = "counter" });
GuaAssertions.GetByRole(game.Context, "button", "Increment").ToBeVisible();
```

```csharp
var endpoint = new GuaNetworkBridgeEndpoint("wss://game-dev.example:8765",
    Environment.GetEnvironmentVariable("GUA_BRIDGE_KEY")!, trustedCaFile: "development-ca.pem");
await using var game = await StrideGameTestHost.ConnectAsync(endpoint);
```

`ConnectAsync` では接続先の選択は呼び出し側が担当します。`ProcessId` は `null` で、
破棄時は接続だけを閉じます。`LaunchAsync` は起動したゲームも終了させます。
どちらも `await using` で囲むと、テスト失敗やテスト中のキャンセルでも後始末できます。
起動・接続中は `cancellationToken` を渡せます。取得後の各操作には個別にトークンを渡します。

## 待機と失敗の判別

どちらの API も同じ接続で `get_version` の `adapterVersions.stride` と
`get_ui_tree` の公開済みフレーム（`frameSequence > 0`）を確認し、
初回観測の UI ツリーを同梱のスキーマで検証します。
`ExpectedScreen` を指定すると画面名が一致するまで待ちます。描画後に UI がまだ空でも
フレームは成立するため、個々の操作にはロケーターの待機を使ってください。
切断後は自動で再接続しません。明示的に新しいホストを作成してください。

| 状況 | 結果 |
| --- | --- |
| 実行ファイルが見つからない | `FileNotFoundException` |
| 作業ディレクトリが見つからない | `DirectoryNotFoundException` |
| 初回観測までにゲームが終了 | `StrideGameExitedException.ExitCode` で終了コードを確認 |
| 起動・接続の期限（`ConnectTimeout`、既定 30 秒）または通信の期限（`RequestTimeout`、既定 5 秒）を超過 | `TimeoutException` |
| 呼び出し側が起動・接続を中止 | `OperationCanceledException` |
| 認証応答、アダプター、観測内容を確認できない | `InvalidDataException` |

起動・接続時の `RequestTimeout` は、個々の要求を送ってから対応する応答を受け取るまでの
期限です。途中で別の通知を受信しても延長されません。

描画環境がない CI では、別プロセスのテスト用ランタイムでパッケージを検証します。
実ゲームでの手動確認には [サンプルの手順](https://github.com/gua-project/gua/blob/main/examples/dotnet-stride/README.md)
と [外部 NUnit テスト](https://github.com/gua-project/gua/blob/main/bindings/dotnet/tests/Gua.Testing.Stride.Tests/CounterTests.cs) を使ってください。
