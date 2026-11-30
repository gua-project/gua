# iOS開発用LANサンプル

このアプリはGuaのC ABIを静的リンクする小さなUIKitゲームです。Playを押すとスコアが1増えます。テストPCは同じボタンを観測・操作し、要求IDに対応する完了と再接続後のスコアを確認できます。Cloudアカウントは不要です。

## Macでビルドする

XcodeとCMakeを用意し、リポジトリのルートで実行します。

```sh
cmake -S . -B build/ios-lan -G Xcode -DCMAKE_SYSTEM_NAME=iOS \
  -DCMAKE_OSX_SYSROOT=iphoneos -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET=15.0 \
  -DGUA_DISTRIBUTION_FLAVOR=development -DGUA_ENABLE_REMOTE_AUTOMATION=ON \
  -DGUA_BUILD_IOS_LAN_SAMPLE=ON -DGUA_BUILD_GODOT=OFF -DGUA_BUILD_EXAMPLES=OFF -DBUILD_TESTING=OFF
open build/ios-lan/gua.xcodeproj
```

Xcodeで `gua-ios-lan` ターゲットの署名チームと、自分のチームで使用可能なBundle Identifierを設定します。接続したiPhoneまたはiPadを選び、同名のスキームでRunします。CIは実機SDK向けの未署名ビルドと、iPhoneシミュレータ上のLoopback操作を検証します。

## 実機を別の開発PCから操作する

このサンプルのNetwork接続は平文WSです。キーとデータの盗聴・改ざんが可能なため、信頼済みの隔離開発ネットワークでのみ使用してください。

1. 端末とPCを同じ隔離LANに接続し、端末のWi-Fi設定でIPv4アドレスを確認します。PCで暗号学的乱数32バイトを小文字16進64桁で生成し、安全な経路で端末に渡します。
2. 起動時はLoopbackです。Stopを押し、Networkに切り替えます。端末自身のIPv4アドレスとキーを入力してStartを押します。iOSが求めた場合はローカルネットワークアクセスを許可します。停止またはバックグラウンド移行でブリッジが閉じます。
3. .NET 10の開発PCで `GUA_BRIDGE_URL` に端末の画面に表示されたURL、`GUA_BRIDGE_KEY` に同じキーを環境変数で設定します。キーをURL、コマンド履歴、ログに含めず、試験後は環境変数を解除してください。
4. アプリを前面に表示し、試験中は手でPlayを押さずに、次を実行します。

```sh
dotnet run --project examples/ios-lan/client -- network
```

クライアントは初期スコアを読み、誤キーで操作が拒否されることを確認します。正しいキーで再接続してPlayを操作し、要求IDが一致するクリック完了を受信します。接続を開き直してスコアがちょうど1増えたことを検証します。

実機検証では、機種・iOSバージョン、PCのOS・.NETバージョン、ビルドしたコミット、ローカルネットワーク権限、実行結果を記録してください。キーと端末アドレスは記録不要です。
