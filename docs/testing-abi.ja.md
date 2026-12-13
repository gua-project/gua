# 共通 Testing の導入と互換性（#162）

## 移行の基準

2026-12-13 の main `68ef242a302427a825b47b8995be7e649c3d2758` を基準にした。
#109（#169）、#122（#160）、#129・#130（#161、#163、#167、#168、#170〜173）、
#153（#165）は統合済み。#116 は利用者が解決済みとした。
#239 の Siv3D と #240 の Rust の実装はここに含めない。

| 既存契約 | 移行前の C# と C++ | 共通の判定と C++ / C# の入口 | 検証対象 |
| --- | --- | --- | --- |
| [Selector と操作](../protocol/specs/protocol.md) | C# の遅延 Locator は再解決、C++ の Query は即時取得。従来の Click はキュー投入のみ | 新しい C++ Client と C# GuaLocatorQuery。公開済みフレームの整合性、厳密な件数、操作可否を判定 | 非表示、複数一致、送信直前の変更、時間切れ |
| host completion | C# GuaActionCompletion と C++ の個別 poll | 受理と完了を別に扱い、ID、操作、対象、既知の epoch、成功と error の整合性を確認 | 別 ID、遅延、欠落、切断、再送なし、状態の再観測 |
| Snapshots | GuaSemanticSnapshots の UI と任意の World | 同じ規則で実測と保存済みの両方を正規化。ID に基づく追加・削除・変更と相対順序を分離 | 10 進数を丸めず、JSON Pointer の mask / ignore を保存前にも適用 |
| Visual | GuaVisualAssertions の PNG baseline | RGBA の全チャンネル、しきい値、マスク除外後の分母、diff を共有 | 欠落、寸法不一致、アルファ差、比率の境界 |
| [Trace](../protocol/specs/trace-v1.md) | C# の Recent / Streaming、Core の lifecycle journal | メモリ保持前の秘匿。C++ でも manifest.json と events.jsonl を保存し既存 Reader で読む | 秘匿、件数、終了状態、保存失敗、元の操作結果 |
| [Recording](../protocol/schema/recording.schema.json) | C# GuaRecordingFile / GuaReplayer の v1 UI | ファイル検証、秘密参照、逐次再生と各操作の完了 | 平文の拒否、未対応版、再生途中の中断 |
| [Timed Segment](../protocol/specs/timed-segment-v1.md) と入力 | v1 の逐次 Replay と別の起点・能力・owner | 通常の Replay から暗黙に変換しない。適用時刻を返信時刻から推定しない | owner 単位の解放と遅い結果 |
| [Spatial](spatial-transport-r1.md) と Observe | 既存 Core / Runtime と各言語のクライアント | 公開済み API と認可を維持。物理照会は Recording の操作にしない | 既存の transport、Trace と配布テスト |
| [配布](distribution-contract.md) | Gua.Core / Gua.Runtime と managed Testing | 独立したテスト用共有ライブラリ、CMake、Gua.Testing の RID 別資産 | ソースツリー外の consumer から導入 |

共通の期待値は [testing-v1.json](../protocol/fixtures/testing-v1.json) に置く。
[TestingContractTests](../bindings/dotnet/tests/Gua.Visual.Tests/TestingContractTests.cs) は移行前後の
公開 API を同じデータで実行する。実 WebSocket、ローカルの Core、ファイル単体、
配布物からの実行は別々に確認する。
