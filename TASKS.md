# RemoteAwake の開発タスク

| ID | 状態 | 内容 |
| --- | --- | --- |
| RA-01 | 実機調査結果を記録済み | サブPCで `chromoting` の接続・切断、プロセス、通信と電源要求を比較 |
| RA-02 | 環境構築済み | rustup、MSVC 向け stable、rust-analyzer、ビルド・実行の確認 |
| RA-03 | 監視版を実装・別端末の確認待ち | 起動時の履歴再生、状態変化、Ctrl+C、判定の回帰試験 |
| RA-04 | 未着手 | 電源要求の取得と解除。RA-03 の実機検証と電源挙動の確認後に判断 |

## RA-01 サブPCでの実機結果（2026-12-06）

監視開始時は接続済みと推定された。最初のイベントは切断で、その後に接続2件・切断2件を確認した。

| 時刻（JST） | イベント |
| --- | --- |
| 08:50:31 | ID 2 ClientDisconnected |
| 08:50:47 | ID 1 ClientAuthenticated |
| 08:51:28 | ID 2 ClientDisconnected |
| 08:51:47 | ID 1 ClientAuthenticated |
| 08:52:43 | ID 2 ClientDisconnected |

接続時は ID 4（RouteChanged）が複数回発生した。ID 1 と ID 2 の比較で接続を追い、ID 4 は通信経路の診断に使う。

| 項目 | 接続待機中 | 接続中 |
| --- | --- | --- |
| `chromoting` | Running | Running |
| `remoting_host.exe` と `remoting_network.exe` | 起動 | 起動 |
| `remoting_desktop.exe` | なし | 起動。切断後に終了を確認 |
| `remoting_network.exe` の接続件数 | TCP 0、確立済みTCP 0、UDP 1 | TCP 6、確立済みTCP 3、UDP 8～10 |

プロセスと通信件数は、この測定で見られた相関として扱う。接続中・切断後の `powercfg /requests` は `DISPLAY`、`SYSTEM`、`AWAYMODE`、`EXECUTION`、`PERFBOOST`、`ACTIVELOCKSCREEN` がすべて「なし」。測定時点では CRD の明示的な要求を観測できなかった。実際の自動スリープは未検証。

## RA-02 開発環境

- 公式 rustup 1.29.3。安定版 `stable-x86_64-pc-windows-msvc` の rustc/cargo 1.100.1、rustfmt 1.11.0、Clippy 0.1.100。
- VS Code の rust-analyzer 0.3.3138 を導入。既存の Visual Studio Community 2022 17.9、MSVC 14.39、Windows SDK 10.0.22621.0 で最小の Rust プログラムをビルドして実行した。管理者権限は使っていない。

## RA-03 監視版

- ログ再生と新着を単一の `EvtSubscribe` で処理する。サービス PID と現ネットワーク子プロセスの起動時刻を照合し、履歴のカバー範囲をよく確認できる場合にだけ初期 `Idle` を認める。
- このPCの標準ユーザーでは CRD プロセスに対する待機用の `SYNCHRONIZE` は拒否された。限定照会権限で終了を照会する方式を採用し、接続ログはイベント駆動で受け取る。
- 別端末での再接続・切断、新しいホスト版での送信元 PID とログ発生、映像・操作開始との時間差の測定が残る。[実機確認手順](README.md#実機での確認)

### 検証結果

- 最終版で `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`、`cargo build --release --locked` が通過。状態遷移14件、Windows の終了通知1件の計15件が成功した。
- サブPCの標準ユーザーで release 実行ファイルを起動し、現ホストの記録を再生して初期 `Connected` を確認した。直近の該当イベントは 09:08:15 JST の ID 1。専用コンソールから Ctrl+C を送ると終了ログを出し、終了コード 0 で終了した。
- 状態が `Connected` のままイベントを待っていた30.09秒の測定で CPU 時間の増分は観測上 0 ms。ワーキングセット 5.86 MiB（測定中の最大 5.90 MiB）、プライベートメモリ 0.98 MiB。接続待機状態や長時間の負荷は別途確認する。

### Git

`dev` でローカル履歴を管理する。正式版ブランチの `main` と GitHub リポジトリは公開準備時に扱う。元の診断スクリプトのコピーを `tools/` に保管し、調査ログとビルドの成果物は Git 管理から除外する。
