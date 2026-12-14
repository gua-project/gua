# ツリーから保存データを選び、削除の確認をテストする

Godot 4.7 と Unity 6 で、同じロケーターからゲームの保存画面を操作できます。
[共通テスト](../bindings/dotnet/tests/CompositeUiScenario.cs)では、まず取り消して
2 件が残ることを確かめます。次に確定して、選んだ Save 7 だけが消えることを確かめます。
ゲームが発行するコールバックの回数と、Gua の操作完了は別々に検査します。

## 操作する

`context` は接続済みの `IGuaContext` です。各操作は対象を一意に解決し、
対応する `requestId` の完了を待ちます。ゲーム内の画面遷移は別に待ちます。

```csharp
var query = GuaAssertions.Query(context);
var tree = query.ByRole("tree", "Saves").WhereVisible().Resolve().Id;
var folder = query.Within(tree, true).ByRole("treeitem", "Folder");
folder.Expand();
var folderId = folder.WhereExpanded().Resolve().Id;
var save = query.Within(folderId, true).ByRole("treeitem", "Save 7");
save.Select();
save.WhereSelected().WaitForCount(1);

query.ByRole("button", "Actions").Click();
var more = query.ByRole("menuitem", "More").WhereVisible();
more.Click();
var sub = query.Within(more.Get().Id, true).ByRole("menu").WhereVisible().Resolve().Id;
query.Within(sub, true).ByRole("menuitem", "Delete").Click();

var dialog = query.ByRole("dialog", "Delete save?").WhereVisible().WhereModal();
var dialogId = dialog.Resolve().Id;
query.Within(dialogId, true).ByRole("button", "Cancel").Click();
dialog.WaitForCount(0);
save.WhereVisible().WaitForCount(1);
```

`Within(id, true)` は直下の子だけに絞ります。子ダイアログにも OK がある場合に有効です。
同名の兄弟は一意の ID で区別してください。折り畳みには `Collapse()` を使います。
展開済みの枝を再び `Expand()` しても、状態変化の通知は増えません。
`Select()` はその行を選択します。既存のドロップダウンには引き続き `Select(value)` を使います。

| 対象 | 公開する内容 | 操作 |
| --- | --- | --- |
| `tree` | モデルの親子関係、取得できるスクロール量 | 対応時に `Scroll` |
| `treeitem` | `selected`、枝だけ `expanded` | `Select`、展開可能な枝だけ `Expand` と `Collapse` |
| `menu` | 起点、または所有する項目の下の範囲 | 起点を `Click` |
| `menuitem` | コマンド、使用可否、チェック項目だけ `checked` | `Click` で実行またはサブメニューを開く |
| `dialog` | タイトルを label、既知の場合だけ `modal`、本文を `text` の子 | 直下の実ボタンを `Click` |

閉じた UI や折り畳まれた子は操作できません。残存する非表示ノードは Debug では
`visible=false` になり、位置が不明な行は空の bounds を返します。画面外の行はスクロールで
表示してください。Player では非公開または非表示の祖先が一つでもあれば子孫も取得できません。
仮想行の親だけが画面外に出た場合も同じです。最前面のモーダルの背後には操作を送りません。
確定後にダイアログを閉じるかどうかはゲーム側が決めます。

## ゲーム側で公開する

| 対象 | Godot 4.7 アドオン | Unity UI Toolkit | Unity uGUI |
| --- | --- | --- | --- |
| ツリー | `Tree` と `TreeItem` を自動収集。`hide_root` と列 0 に対応 | 標準 `TreeView` のデータ ID と親子関係を自動収集 | 独自ツリーに Provider を登録 |
| メニュー | 埋め込み `PopupMenu` と `MenuButton` を自動収集 | 実行時メニューの生成元を登録 | パネルとボタン群を登録 |
| ダイアログ | 埋め込み `AcceptDialog` と `ConfirmationDialog` を自動収集 | オーバーレイと実ボタンを登録 | Canvas と実ボタンを登録 |

既存の OptionButton、DropdownField、Dropdown、TMP Dropdown は従来の選択操作を使います。
対象はゲーム実行中の単一行選択です。OS のメニューやファイル選択、UnityEditor 専用 UI、
複数選択、セル編集は対象外です。ゲームが描画と業務処理を担当します。

### Godot

[サンプル](../examples/godot-gdscript/scripts/composite_ui.gd) では所有者に
`tree.set_meta(&"gua_id", "saves")`、行に `item.set_metadata(0, save_id)` を指定します。
キーはツリー全体で一意にします。辞書型のメタデータでは `gua_id` または `id` を使えます。
メニューには `set_item_metadata(index, {"gua_id": "delete"})` のように固定キーを指定できます。
インデックスと区別できないコマンドや安定キーのない行の ID は、そのモデルの存続中のみ有効です。
ゲーム側の処理には通常の `item_selected`、`item_collapsed`、`id_pressed`、
`confirmed`、`canceled` などを使います。

独自 UI は `Control` のパネルを所有者として、既存アダプター `ui` に登録します。
次の例では、ゲームの `delete_selected` を呼ぶ論理メニューを公開します。

```gdscript
const Ui := preload("res://addons/gua/gua_composite_ui.gd")

func describe_menu() -> Dictionary:
    var command := Ui.menu_item("delete", "Delete", delete_selected)
    command.enabled = can_delete
    command.lifetime = menu_generation
    return Ui.menu("Commands", [command])

func show_commands() -> void:
    if not ui.register_ui_provider($Commands, describe_menu):
        push_error("Commands の登録に失敗しました")

func remove_commands() -> void:
    ui.unregister_ui_provider($Commands)
```

`Ui.tree`、`Ui.tree_item`、`Ui.dialog`、`Ui.button` も使えます。
[独自ツリーのテスト](../examples/godot-gdscript/scripts/gua_composite_smoke.gd)に登録解除と
再登録の例があります。ゲーム側の説明関数は収集時や配送直前に複数回呼ばれるため、読み取り専用にします。

### Unity

[実行例](../examples/unity-smoke/Assets/GuaCompositeFixture.cs)のように、
`VisualElement` または `Transform` のコンテナを所有者にします。
以下の `ok` と `cancel` はゲームの実ボタンです。既存のイベントをそのまま使用できます。

```csharp
var registration = GuaUnityAdapterRegistry.RegisterProvider(panel, "confirm", () =>
{
    var node = GuaUiNode.Dialog("Delete save?", modal: true);
    node.Instance = dialogSession;
    node.Children.Add(GuaUiNode.Body("Remove Save 7?", body));
    node.Children.Add(GuaUiNode.Button("ok", "OK", ok));
    node.Children.Add(GuaUiNode.Button("cancel", "Cancel", cancel));
    return node;
});
// 所有者を破棄するときに解除する
registration.Dispose();
```

`GuaUiNode.Tree`、`TreeItem`、`Menu`、`MenuItem` も使えます。
行にはモデルのキー、選択状態、実コントロールとゲーム側の処理を渡します。
`GuaUnityAdapterRegistry.SetTreeItemPolicy(tree, modelId, policy)` で標準行にも
個別の公開ポリシーを指定できます。既存の `IGuaUnityControlAdapter` は変更不要です。

### 識別子、寿命、競合

- 所有者と項目キーから ID を作ります。キーの `~` は `~0`、`/` は `~1` に変換されます。
  テストは返された ID を保存し、ラベル、表示順、再利用される行ビューから ID を組み立てないでください。
- 同じキーでも実体が変わったら、新しいセッションの識別子を持たせます。
  同じフレームで再生成する場合は Unity の `Instance` に新しい参照を渡し、
  Godot の `lifetime` を更新します。子のコマンド自体を差し替える場合はその子の値も更新します。
- Provider は登録範囲を一つだけ所有します。標準コントロールの上書き、重複・入れ子登録、
  同じ物理ボタンへの二重登録は避けてください。無効な記述を検出した場合は配送を拒否します。
- 上級者は Unity の `GuaUiNode.On`、Godot の `actions` 辞書を使って
  [Role ごとの上限](../protocol/specs/composite-ui.md)の範囲内でハンドラーを指定できます。
  ゲームの権限、可視性、有効性、ヒット判定は引き続き適用されます。

## 互換性と検証範囲

`GetUiTreeJson()` と `get_ui_tree` は v2 を返します。ツリーと行は操作のない `panel`
に変換され、`expanded` と `modal` は含みません。明示的な `GetUiTreeV3Json()`、
`get_ui_tree_v3` で拡張表現を取得できます。Inspector とテスト側は接続先の機能を確認します。
旧ホストでは拡張操作が未対応になり、既存操作は継続利用できます。
MCP と WebMCP は `expand` と `collapse`、選択は既存の `select` を使います。
記録再生では各操作を改めて解決し、新しい要求の完了を待ちます。

Windows x64 で Godot 4.7 のヘッドレス実行、Godot .NET から同じアドオンを読み込む経路、
Unity 6000.5.3f1 のバッチ Play Mode とデスクトップ Mono Player を検証しました。
実験用の Godot C# 単独アダプターはボタン操作を対象とします。
Windows 上のヘッドレス Chrome では、Godot Web と Unity WebGL の UI Toolkit・uGUI で
この保存画面を実行しました。テスト用の `modelContext` に WebMCP ツールを登録し、
Player の表示と、展開・選択・取消・確定を含む 13 件の操作完了を確認しました。
ブラウザー標準のツール登録、Linux、macOS、モバイルは未検証です。
