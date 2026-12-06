# RemoteAwake

Chrome Remote Desktop の認証済み接続を Windows 11 上で監視する Rust コンソールアプリケーションです。開発版 0.1.0 の実装範囲は接続状態の表示と監視です。

## 準備と起動

Windows PowerShell でプロジェクトのディレクトリを開きます。公式 rustup で `stable-x86_64-pc-windows-msvc` と `rustfmt`、`clippy` を用意します。リンクには既存の MSVC x64 と Windows SDK が必要です。VS Code で使う場合は `rust-lang.rust-analyzer` を追加します。

```powershell
rustup show active-toolchain
cargo build --release --locked
.\target\release\remote-awake.exe
```

起動時に状態を一度表示し、状態が変わるたびに出力します。Ctrl+C で購読と Windows ハンドルを閉じて終了します。

| 状態 | 意味 |
| --- | --- |
| `Unavailable` | `chromoting` サービスが未登録、またはサービス情報の取得が利用不可 |
| `Stopped` | サービス管理 API が停止を報告 |
| `Idle` | 現ホストの起動まで履歴がさかのぼれ、認証済み接続は0と確認 |
| `Connected` | 現ホストが記録した認証済み接続を確認 |
| `Unknown` | ホスト起動中、PIDを照合できない、履歴欠落、購読エラーなどで判定不能 |

## 検知と起動時の扱い

- Windows の `Application` を、`chromoting` のイベント ID 1（認証成功）と 2（切断）で絞り、`EvtSubscribe` のプル方式で購読します。同じ購読から残存履歴と新着を受け取り、過去の状態遷移を再表示せず初期状態を出します。
- `QueryServiceStatusEx` のサービス PID と、対応する `remoting_network.exe` の起動時刻をホスト起動期間の目印にします。イベントの送信元 PID と時刻を照合し、現ホストのイベントを適用します。本文は展開せず、イベント番号・記録番号・時刻・送信元 PID だけを使います。
- 購読前後で Application の最古レコードが同一で、その時刻が現ホスト起動以前なら、履歴を接続数0から再生します。履歴が途中からしか確認できないときは `Unknown` を基準とし、認証イベントを追跡している間は `Connected` と表示できます。対応する認証が確認できない切断、古い順序のレコード、購読エラーは履歴の確実性を落とします。
- 接続通知はイベント駆動です。サービスと保持中のホスト・ネットワークプロセスは5秒ごと、ログ保持境界は15秒ごとに読み取り確認します。プロセス列挙はホスト識別の開始・再試行時に行います。TCP／UDP の件数と `remoting_desktop.exe` は診断用です。
- `Connected` は認証成功を意味します。映像表示・遠隔操作開始までに時間差があり得ます。異なる記録番号で二重に記録されたイベントや、ホスト自体が出力しなかったイベントはメタデータだけでは特定できません。

[Microsoft のイベント購読](https://learn.microsoft.com/en-us/windows/win32/wes/subscribing-to-events)・[Chromium のイベント生成処理](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/remoting/host/host_event_logger_win.cc)

## 自動テスト

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

## 実機での確認

1. 別端末から切断済みの状態でホストPC上の実行ファイルを起動し、初回状態を控えます。履歴を追える場合は `Idle`、根拠が不足する場合は `Unknown` です。
2. 監視を動かしたまま別端末から接続し、`Connected` が出ることを確認します。切断後は `Idle` へ戻るかを確認します。切断前の履歴が欠けているときは `Unknown` を表示します。短い間隔と長めの間隔で2～3回繰り返します。
3. 一度 Ctrl+C で終了します。別端末から接続したままホスト側で再起動し、履歴が残っていれば初回から `Connected` になることを確認します。その後、別端末から切断します。
4. 比較診断が必要なときは [tools/RemoteAwake-Diagnose.ps1](tools/RemoteAwake-Diagnose.ps1) を使います。実行ポリシーが `Restricted` のPCではファイルを開き、内容を PowerShell の対話プロンプトに貼り付けて関数を読み込みます。その後 `Invoke-RemoteAwakeDiagnostic -Seconds 180 -IncludeNetworkCounts` を実行します。診断は時刻、イベント番号、プロセスの関係とソケット件数をコンソールに出します。共有する結果は対象試験の情報に絞ります。

課題と調査結果は [TASKS.md](TASKS.md) を参照してください。
