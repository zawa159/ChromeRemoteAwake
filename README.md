# ChromeRemoteAwake

Chrome Remote Desktop の認証済み接続を Windows 11 上で監視する Rust アプリケーションです。開発版 1.0.1-dev.2 は `Connected` の間だけ、PC 本体の自動スリープを抑止します。

## 準備と起動

Windows PowerShell でプロジェクトのディレクトリを開きます。公式 rustup で `stable-x86_64-pc-windows-msvc` と `rustfmt`、`clippy` を用意します。リンクには既存の MSVC x64 と Windows SDK が必要です。VS Code で使う場合は `rust-lang.rust-analyzer` を追加します。

```powershell
rustup show active-toolchain
cargo build --release --locked
Start-Process .\target\release\chrome-remote-awake.exe
```

引数なしで起動すると Windows の通知領域に常駐します。アイコンを選ぶとログ画面を開き、右クリックメニューでも開く、保持している診断ログを表示する、終了する操作ができます。ログ画面の閉じるボタンや `hide` で非表示にしても、監視を続けます。終了するときは `exit`、`quit` または通知領域アイコンの `Exit` を選びます。

### 起動オプション

| 引数 | 動作 |
| --- | --- |
| 引数なし | タスクトレイ常駐モードで起動 |
| `-h`、`--help` | ヘルプを表示して終了 |
| `-V`、`--version` | バージョンを表示して終了 |
| `--console` | コンソールで監視。Ctrl+C で電源要求を解除して正常終了 |

ヘルプとバージョン表示では接続監視も電源要求も開始しません。コンソールで確認する場合は PowerShell で `.\target\release\chrome-remote-awake.exe --console` を実行します。どちらの監視モードも起動時と接続状態が変わったときに状態を表示します。同じ Windows セッションでは両モードを合わせて1つだけ監視を起動できます。

診断ログには、生成時点の Windows ローカル日時を秒単位で表示します。ログ画面とコンソールは共通の書式です。コンソールの `--help` と `--version` にも、出力の各行に日時が付きます。

```text
[2026-12-06 17:00:00] [INFO] ChromeRemoteAwake started
```

### 通知領域アイコン

| 状態 | アイコン | 色 |
| --- | --- | --- |
| 接続中で SYSTEM 要求の登録に成功 | `monitor-check` | 緑 `#16A34A` |
| 接続待機中 | `monitor` | 灰 `#9CA3AF` |
| 起動直後・状態不明・異常・SYSTEM 要求の登録失敗 | `monitor-x` | 黄 `#EAB308` |

アイコンは透過付きの16・20・24・32・48・64・256pxを EXE に埋め込んでいます。通知領域ではタスクバーの DPI に合わせたサイズを使い、EXE 自体には緑の `monitor-check` が使われます。アイコンなどの追加ファイルは不要です。実行には Windows のシステム DLL と Visual C++ v14 の x64 ランタイムを使用します。

素材は [Lucide 公式 SVG（取得時のコミット）](https://github.com/lucide-icons/lucide/tree/2f44fd7ca3943a86f73de4416ab316c8261eb232/icons) を使用し、形状を維持して色と縁取りを加えています。著作権表示と ISC・Feather MIT のライセンス本文は [assets/icons/LICENSE.txt](assets/icons/LICENSE.txt) と EXE リソースに収録しています。

### ログ画面の対話コマンド

プロンプトの `cra>` は ChromeRemoteAwake の略称です。コマンドはハイフンを付けず、小文字で入力します。実行したコマンドと応答の各行には、実行時のローカル日時が付きます。複数の Tab 補完候補を表示する行にも日時が付きます。

| コマンド | 動作 |
| --- | --- |
| `help` | コマンド一覧を表示 |
| `status` | 現在の接続状態と、このアプリの SYSTEM 要求の状態を表示 |
| `version` | バージョンを表示 |
| `clear` | 画面表示をクリア |
| `hide` | 画面を非表示にして監視を継続 |
| `exit` | 電源要求を解除し、アプリを正常終了 |
| `quit` | `exit` の別名 |

上下キーで直近100件のコマンド履歴をたどり、Tab でコマンド名を補完できます。入力の前後の空白は除去され、空入力は何もしません。不明なコマンドには `help` が案内されます。ログ画面の Ctrl+C は入力をキャンセルし、監視を続けます。

`clear` と Ctrl+L は表示だけをクリアします。直近1,000件の診断ログは実行中メモリに保持され、通知領域メニューの `Show retained diagnostics` から再表示できます。再表示でもログ生成時の日時が表示されます。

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

## 自動スリープの抑止

- `Connected` に入ったとき（起動時を含む）に `PowerCreateRequest` と `PowerSetRequest(PowerRequestSystemRequired)` で SYSTEM 要求を1件取得し、ほかの状態に移ると `PowerClearRequest` と `CloseHandle` で解除します。接続やイベント待ちの間に定期的な再登録は行いません。
- Windows の電源プランとタイムアウトはそのまま利用します。画面の要求や Away Mode は使わず、明示的なスリープ・シャットダウン・再起動は通常どおり Windows が処理します。
- 登録失敗はエラーを表示して監視を続け、次に `Connected` に移るときに再試行します。解除失敗時はハンドルを閉じてエラー終了します。失敗時は `Sleep prevention disabled` を表示しません。要求ハンドルはこのプロセスが単独で所有し、強制終了時には Windows が閉じます。
- Modern Standby のバッテリー駆動時は、Windows がタイムアウト経過後に電源要求を終了する場合があります。手動スリープなどで Windows が取り消した要求は、同じ接続状態のまま再設定しません。

[Microsoft の電源要求 API](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-powersetrequest)

配布ファイルと利用者向けの起動・操作手順は [main ブランチ](https://github.com/zawa159/ChromeRemoteAwake/tree/main) にあります。Rust 依存を含む著作権表示とライセンスは [THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt) を参照してください。

## 開発チェックアウト

サブPCを主開発環境、メインPCを補助開発環境とします。メインPCの初回セットアップでは `devPrograms` を開き、開発ブランチを取得します。

```powershell
git clone --branch dev https://github.com/zawa159/ChromeRemoteAwake.git
Set-Location .\ChromeRemoteAwake
```

既存のチェックアウトがある場合は、作業前に `git fetch origin` を実行し、ローカル変更と `origin/dev` との差分を確認してください。安全に早送りできる場合は `git merge --ff-only origin/dev` で同期します。開発結果は `TASKS.md` に記録して `dev` にコミットし、`origin/dev` に push します。正式版の `main` への反映にはユーザー承認が必要です。

## 自動テスト

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

## 実機での確認

手順1〜4でコンソールのログを確認する場合は、実行ファイルに `--console` を付けて起動します。

1. 別端末から切断済みの状態でホストPC上の実行ファイルを起動し、初回状態を控えます。履歴を追える場合は `Idle`、根拠が不足する場合は `Unknown` です。
2. 監視を動かしたまま別端末から接続し、`Connected` が出ることを確認します。切断後は `Idle` へ戻るかを確認します。切断前の履歴が欠けているときは `Unknown` を表示します。短い間隔と長めの間隔で2～3回繰り返します。
3. 一度 Ctrl+C で終了します。別端末から接続したままホスト側で再起動し、履歴が残っていれば初回から `Connected` になることを確認します。その後、別端末から切断します。
4. 比較診断が必要なときは [tools/ChromeRemoteAwake-Diagnose.ps1](tools/ChromeRemoteAwake-Diagnose.ps1) を使います。実行ポリシーが `Restricted` のPCではファイルを開き、内容を PowerShell の対話プロンプトに貼り付けて関数を読み込みます。その後 `Invoke-ChromeRemoteAwakeDiagnostic -Seconds 180 -IncludeNetworkCounts` を実行します。診断は時刻、イベント番号、プロセスの関係とソケット件数をコンソールに出します。共有する結果は対象試験の情報に絞ります。

### 電源要求の確認

ホストPCをリモート操作できる場合は、そのセッション内で以下を行えます。ChromeRemoteAwake 自体は標準ユーザーの PowerShell で1つだけ実行します。`powercfg /requests` に必要な管理者 PowerShell は確認用に使います。

1. 接続した状態で `.\target\release\chrome-remote-awake.exe --console` を起動します。`State: Connected` と `Sleep prevention enabled` の後、管理者 PowerShell で `& .\tools\ChromeRemoteAwake-PowerRequests.ps1 -Expected Present` を実行します。対象 EXE の `SYSTEM=1 Other=0` が期待値です。
2. 切断し、30秒ほど待ってから再接続します。監視コンソールに `Connected -> Idle` と `Sleep prevention disabled`、再接続時に `Idle -> Connected` と `Sleep prevention enabled` が順に出ることを確認します。切断中の要求一覧を確認する場合は、切断前に管理者 PowerShell で以下を開始し、別端末から切断します。

   ```powershell
   Start-Sleep -Seconds 15
   & .\tools\ChromeRemoteAwake-PowerRequests.ps1 -Expected Absent
   ```

3. 再接続後、監視コンソールで Ctrl+C を押します。解除ログと終了を確認し、管理者 PowerShell で `-Expected Absent` を実行します。
4. 強制終了を確認する際は、新しく起動した検証用 ChromeRemoteAwake の PID を確認します。要求が表示されたら `Stop-Process -Id $testPid -Force`（`$testPid` に確認済みの検証用 PID を設定） でそのプロセスだけを終了し、同じ `-Expected Absent` で一覧に残っていないことを確認します。

スクリプトは他プロセスの電源要求を表示せず、ChromeRemoteAwake の `SYSTEM` とその他の要求だけを検査します。スクリプトファイルの実行が制限される場合は、管理者 PowerShell で `powercfg /requests` を実行して `chrome-remote-awake.exe` の行を直接確認できます。

課題と調査結果は [TASKS.md](TASKS.md) を参照してください。
