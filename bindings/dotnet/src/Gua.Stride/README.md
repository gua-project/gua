# Gua.Stride

Windows x64 の Stride ゲームで、全画面 UI のパネル、ボタン、ラベル、入力欄を Gua Inspector や外部テストから操作できるようにします。対象は Stride 4.3.0.2507 と .NET 10 です。

## ゲームへの導入

遠隔操作を許可する開発・QA 用のゲームプロジェクト（`net10.0-windows`）で、利用するリリースのバージョンを `$version` に指定してください。

```powershell
dotnet add package Gua.Stride --version $version
```

`Stride.UI` と `Gua.Runtime` は依存パッケージとして復元されます。
ゲームスレッドで `Gua.Stride.StrideUiAdapter` を生成し、`Runtime` のブリッジを起動します。
毎フレーム `base.Draw(gameTime)` の直後に `adapter.AfterDraw(this)` を呼び、終了時に同じスレッドで `adapter.Dispose()` を呼びます。

標準の `ModalElement` は自動でダイアログとして認識します。独自のツリー、メニュー、確認画面は [RegisterComposite の使用例](https://github.com/gua-project/gua/tree/main/examples/dotnet-stride#composite-ui)を参照してください。

[ゲームへの組み込み例](https://github.com/gua-project/gua/tree/main/examples/dotnet-stride)に起動キーの受け渡し、対応する UI と制限事項をまとめています。
外部の .NET 10 テストプロジェクトには同じ版の [Gua.Testing.Stride](https://github.com/gua-project/gua/tree/main/bindings/dotnet/src/Gua.Testing.Stride) を追加してください。
