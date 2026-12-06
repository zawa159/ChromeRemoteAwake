# ChromeRemoteAwake の開発タスク

| ID | 状態 | 内容 |
| --- | --- | --- |
| RA-01 | 実機調査結果を記録済み | サブPCで `chromoting` の接続・切断、プロセス、通信と電源要求を比較 |
| RA-02 | 環境構築済み | rustup、MSVC 向け stable、rust-analyzer、ビルド・実行の確認 |
| RA-03 | 接続中の起動と実機遷移を確認済み | 起動時の履歴再生、状態変化、Ctrl+C、判定の回帰試験 |
| RA-04 | 0.2.0 に実装 | SYSTEM 要求の取得・解除と異常時の処理。電源要求一覧を使う再確認が残る |
| RA-05 | 自動テスト通過・実機確認継続 | 状態遷移、電源制御、Windows の終了と負荷比較 |
| RA-06 | 名称変更済み・通知確認待ち | ChromeRemoteAwake への名称変更、GitHub の dev 連携、Discord 完了通知の確認 |
| RA-07 | タスクトレイと CLI を確認済み・長時間試験継続 | タスクトレイ常駐と Linux ライクな CLI |
| RA-08 | ユーザー正常系・異常模擬を確認済み | Lucide の状態別アイコンと EXE リソース |
| RA-09 | 1.0.0 正式版公開済み・残項目の実機確認継続 | 初回正式版、二重起動防止、配布文書と第三者通知 |
| RA-10 | ユーザー確認済み・正式版 1.0.1 公開済み | 診断ログに生成時点の Windows ローカル日時を表示 |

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
- 新しいホスト版での送信元 PID とログ発生、映像・操作開始との時間差の測定は今後の確認対象。[実機確認手順](README.md#実機での確認)

### 検証結果

- 最終版で `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`、`cargo build --release --locked` が通過。状態遷移14件、Windows の終了通知1件の計15件が成功した。
- サブPCの標準ユーザーで release 実行ファイルを起動し、現ホストの記録を再生して初期 `Connected` を確認した。直近の該当イベントは 09:08:15 JST の ID 1。専用コンソールから Ctrl+C を送ると終了ログを出し、終了コード 0 で終了した。
- 状態が `Connected` のままイベントを待っていた30.09秒の測定で CPU 時間の増分は観測上 0 ms。ワーキングセット 5.86 MiB（測定中の最大 5.90 MiB）、プライベートメモリ 0.98 MiB。接続待機状態や長時間の負荷は別途確認する。

### ユーザーによる 0.1.0 の実機確認

```text
[INFO] RemoteAwake started
[INFO] State: Connected
[INFO] State changed: Connected -> Idle
[INFO] State changed: Idle -> Connected
[INFO] State changed: Connected -> Idle
```

接続済みでの起動と状態復元、切断・再接続・再切断、切断中の監視継続は OK。未接続からの起動と長時間稼働は継続確認とする。

## RA-04 電源要求

- Windows の `PowerRequestSystemRequired` のみを取得する。接続状態を出力した後に登録・解除の成功を記録する。重複状態は出力と登録を行わない。
- Win32 API を模擬できるバックエンドに分離。監視の異常やホスト再起動で状態が `Unknown` になった場合と Ctrl+C の終了時は要求を解除する。解除失敗時はハンドルを閉じ、解除成功ログを出さずエラー終了する。
- 監視アプリは標準権限で実行できる。電源要求一覧の `powercfg /requests` は、このPCでは管理者権限が必要。[電源要求の確認](README.md#電源要求の確認)

## RA-05 自動テスト

`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`、`cargo build --release --locked` が通過。状態遷移14件、Windows の終了通知1件、電源 API を模擬した10件の計25件が成功した。

### 0.2.0 の実機と負荷比較

- 接続済みのホストで、標準権限の専用プロセスが `Connected` を表示し、SYSTEM 登録の成功を記録した。Ctrl+C では解除 API とハンドルのクローズが成功し、解除ログを出して終了コード 0 で終了した。
- 別の専用プロセスを登録成功後に強制終了し、指定した終了コードで Windows から終了通知を得た。正常終了処理は通らず、非継承の要求ハンドルはプロセス終了時に OS が閉じる。管理者権限が必要なため、登録中・切断後・正常終了後・強制終了後の `powercfg /requests` による照合は未実施。収集スクリプトの出力解析はサンプル4件で確認した。
- 0.1.0 と 0.2.0 を同じPCで、接続済み・状態変化なしの約30秒ずつ比較した。CPU時間の増分はいずれも観測上 0 ms、終了直前のワーキングセットは 6.38 → 5.86 MiB、プライベートメモリは 1.04 → 0.97 MiB。短時間の観測であり、未接続からの起動と長時間稼働は継続確認とする。

### Git

`dev` でローカル履歴を管理する。正式版ブランチの `main` はユーザーの実機確認と承認後に扱う。元の診断スクリプトのコピーを `tools/` に保管し、調査ログとビルドの成果物は Git 管理から除外する。

## RA-06 名称変更と GitHub 連携（2026-12-06）

- `ChromeRemoteAwake` に改名し、Cargo パッケージと実行ファイルを `chrome-remote-awake`、`chrome-remote-awake.exe` に変更。版は 0.2.0。既存履歴を含む開発ブランチの連携先は [origin/dev](https://github.com/zawa159/ChromeRemoteAwake/tree/dev)。
- 改名前後で `cargo fmt --check`、`cargo clippy`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`、`cargo build --release --locked` が通過。各25件が成功し、新名称の release 実行ファイルを生成。診断スクリプトの構文と新旧実行ファイル名を含む模擬電源要求3件を確認した。
- 接続済みの実機で新旧の実行ファイルの初期 `Connected`、SYSTEM 登録・解除ログ、Ctrl+C 終了コード 0 を照合した。`powercfg /requests` の実機照合は権限不足のため未実施。接続・切断と長時間稼働の追加確認は RA-04・RA-05 に記載。
- 新規 Codex CLI セッションが改名後のディレクトリで完了したことを確認。Discord の自動送信記録は確認できず、VS Code で新規セッションを開始して完了通知を受信できるかは確認待ち。Hook と Webhook の設定は現行のまま。

## RA-07 タスクトレイ常駐と CLI

- 引数なしで常駐し、`--console` で従来のコンソール監視を起動する。ヘルプとバージョン表示では監視を開始しない。ログ画面の `cra>` に7コマンド、履歴100件、Tab 補完、Ctrl+L、入力キャンセルを実装した。診断ログは表示を消去した後もメモリに保持する。0.2.0 の開発版で新規クレートの追加はない。
- 自動テストは `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`、`cargo build --release --locked` が通過。従来の25件と起動・対話操作の追加10件、計35件が成功した。
- Windows 実機で専用のトレイ試験プロセスを起動し、`Connected` と SYSTEM 要求の表示、補完、履歴、画面クリア、非表示と再表示、`quit` の終了コード 0 を確認した。別の専用コンソールでも Ctrl+C で SYSTEM 要求の解除ログと終了コード 0 を確認した。
- ユーザーによる実機確認は、通知領域のアイコンと右クリックメニュー、接続・切断中の `status` の変化、常駐中の長時間動作。[CLI の操作手順](README.md#ログ画面の対話コマンド)

## RA-08 Lucide の通知領域アイコン

- 公式の `monitor-check`、`monitor`、`monitor-x` を指定色で透過 ICO 化し、3種類×7サイズを EXE に埋め込んだ。緑は接続中かつ SYSTEM 要求登録成功時だけ表示する。状態に対応するアイコンか DPI の有効サイズが変わったときに更新し、差し替えたハンドルは解放する。
- `cargo fmt --check`、警告禁止の Clippy、`cargo test --locked`（37件）、`cargo build --release --locked` が通過。状態とアイコンの対応、PE リソースの21枚と ISC・Feather MIT ライセンスを確認した。
- Windows で release EXE から21枚を展開し、16〜32pxを明暗背景にネイティブ描画して視認性を確認した。100%・125%・150%・200%のサイズ計算は16・20・24・32px。Explorer の既定アイコンは緑の `monitor-check`。EXE 単体で起動し、接続済み状態、SYSTEM 要求、ログ画面と正常終了を確認した。

### ユーザー実機確認（2026-12-06）

- 接続中の緑、接続待機中の灰、接続・切断に伴う切り替えは OK。
- 異常時の黄はユーザー実機では未確認。Windows の実タスクバーでテーマや表示倍率を変更した場合の表示も確認待ち。[配色と表示条件](README.md#通知領域アイコン)

### Windows 上の異常模擬（2026-12-06）

- 実サービス、ネットワーク、イベントログ、電源設定に触れず、既存の状態追跡と模擬電源バックエンドを利用した。接続確認の履歴を失った場合は `Unknown` と黄色、登録失敗の場合は `Connected` と黄色。ログ画面の `status` はどちらも `SYSTEM request: inactive` を表示した。
- 各状態で Explorer が検証用アイコンを登録済みと返し、渡した Windows アイコンハンドルを画面外で描画して色を検証した。両異常時のツールチップ登録文字列は `ChromeRemoteAwake`。マウスホバーによるポップアップ表示は未確認。
- `Unknown` への遷移で有効な要求を1回解除してハンドルを閉じ、登録失敗時は未登録のハンドルを閉じた。再接続と要求登録成功で緑に戻り、両異常状態から `quit` で正常終了した。模擬処理はテスト時のみコンパイルされる。
- 通常の自動テスト38件と、操作可能な Windows デスクトップで追加実行したトレイ描画テスト1件が通過。整形、厳格な Clippy、別フォルダでのリリースビルドも通過。
- 再現コマンドは `cargo test --locked --bin chrome-remote-awake simulated_abnormal_states_render_and_exit_cleanly -- --ignored --nocapture`。

## RA-09 初回正式版 1.0.0（2026-12-06）

### ユーザー実機確認と正式版承認

Windows の画面の自動消灯と自動スリープを、どちらも1分に設定して確認した。

- ChromeRemoteAwake 未起動時は、PC が通常どおり自動スリープした。
- ChromeRemoteAwake を起動して Chrome Remote Desktop でリモート接続中は、画面だけが消灯し、PC 本体は自動スリープしなかった。
- タスクトレイアイコンにも問題がないことをユーザーが確認し、1.0.0 の正式版反映を承認した。

### 正式版の自動テスト

- `Cargo.toml` と `Cargo.lock` のアプリの版を 0.2.0 から 1.0.0 に更新した。初回正式版として、Cargo のリリースバージョンに指定の 1.0.0 を使用した。
- 同じ Windows セッション内でトレイ版とコンソール版に共通の二重起動防止を追加した。ヘルプとバージョンの照会は監視中も使用できる。
- 変更前の 0.2.0 は通常38件と Windows の異常模擬トレイ描画1件が通過。1.0.0 で `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`（39件）、Windows の異常模擬トレイ描画の個別実行（1件）、`cargo build --release --locked` がすべて通過した。

### 正式版 exe の Windows 実行確認

- x64 の release exe を他のファイルのないフォルダーにコピーし、Windows のシステムディレクトリだけを検索パスにして実行した。`--version` と `-V` は `ChromeRemoteAwake 1.0.0`、`--help` と `-h` は使用方法を表示し、いずれも終了コード 0。配布 exe のアイコンリソースは3グループを確認し、テスト実行ファイルでは3グループ計21枚と Lucide ライセンス本文を照合した。
- Explorer への通知領域アイコン登録とログ画面の表示を確認した。`help`、`status`、`version`、`hide`、再表示、`clear`、`quit` が動作し、`quit` は終了コード 0。トレイ常駐中に両モードの二重起動を、コンソール監視中にトレイ版の二重起動を拒否した。先行プロセス終了後に監視を再起動できた。
- 接続済みのホストで `Connected` と SYSTEM 要求の登録成功を確認した。コンソール版では専用コンソールから Ctrl+C を送り、API の解除成功ログと終了コード 0 を確認した。PC の電源操作や電源設定変更は行わなかった。
- PE インポートは Windows 標準 DLL、UCRT、`VCRUNTIME140.dll` だった。実行時に `VCRUNTIME140.dll` が Windows のシステムディレクトリから読み込まれ、アプリの設定・画像・開発用ファイルや Rust 開発環境に依存せずに起動した。

### 配布と継続確認

- [main の正式版コミット c10fb4f](https://github.com/zawa159/ChromeRemoteAwake/commit/c10fb4f08a851ee66a2a72ef96ade0a716dab813) の配布ファイルは exe、利用者向け README、第三者ライセンスの3点。exe は330,240バイト。SHA-256 は `2997d8de21fa6cd6e4e26219d5f221136394cf163658aadf67f92ebe7ad8d66c`。
- 1.0.0 を開発側に記録した `dev` コミットは `0786382`。`dev` と `main` を GitHub に通常 push し、リモートの既定ブランチが `main` を指すことを確認した。
- [第三者ライセンス](THIRD_PARTY_LICENSES.txt) に Lucide ISC・Feather MIT、`windows-sys` と `windows-link` の MIT・Apache-2.0、Rust 標準ライブラリとその依存の著作権表示を収録した。`embed-resource` とそのビルド用依存は exe にリンクされない。本体のライセンスは選定待ち。
- 切断後の実際の自動スリープ、未接続からの起動、長時間常駐、`powercfg /requests` による登録中・切断後・正常終了後・強制終了後の一覧照合は継続確認。この環境で `powercfg /requests` の照合には管理者権限が必要だった。実タスクバーでのテーマ・倍率変更など RA-08 の残項目も継続する。

## RA-10 診断ログへの日時追加

- トレイのログ画面、コンソール、メモリに保持する診断ログに `[yyyy-MM-dd HH:mm:ss] [LEVEL] メッセージ` を記録する。`INFO`・`WARN`・`ERROR` のレベル、既存のメッセージ、コンソールの標準出力・標準エラーの振り分けを維持する。
- Windows の `GetLocalTime` はログ生成時にだけ呼び、生成済みの文字列をトレイの表示と保持領域に渡す。クリアや保持ログの再表示で日時は変わらない。ファイル出力や新規クレートの追加は行っていない。
- 採番は Rust/Cargo の SemVer に従い、正式版 1.0.0 より新しい開発版 `1.0.1-dev.1` とした。開発版 exe は `.local/ra10/1.0.1-dev.1/chrome-remote-awake.exe`。正式版への反映はユーザー実機確認後とする。

### 自動テスト

- 変更前の 1.0.0 は通常39件、Windows の異常系トレイ描画1件が通過した。
- 開発版で `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`（40件）、Windows の異常系トレイ描画の個別実行（1件）、`cargo build --release --locked` が通過した。
- 年越し（2026-12-31 23:59:59 → 2027-01-01 00:00:00）の日時書式、クリア後に保持された各レベルの日時が変わらないこと、トレイの警告・エラー描画、起動エラーの書式を検証した。

### Windows での実行確認（2026-12-06）

- Windows のローカル時刻（Tokyo Standard Time）と、トレイ・コンソール・不正な起動オプションのエラーの日時が一致した。トレイの `status` と `clear` を実行し、`Show retained diagnostics` メニューから、クリア前と同一の日時・レベル・本文を再表示した。
- コンソールで `State: Connected`、SYSTEM 要求の登録・解除、Ctrl+C による終了コード 0 を確認した。`--version` は `ChromeRemoteAwake 1.0.1-dev.1`、`--help` の本文は 1.0.0 と一致した。

### 常駐時の負荷

同じ Windows ホストで、接続中・ログ画面を閉じた状態・状態変化なしのトレイ版を比較した。各版2回、各約30秒。メモリは5秒間隔の7サンプルから、各回の中央値を取った。CPU 時間の増分は全4回とも観測上 0 ms だった。

| バージョン | ワーキングセットの中央値（2回） | プライベートメモリの中央値（2回） |
| --- | --- | --- |
| 1.0.0 | 13,536 / 12,856 KiB | 2,192 / 2,164 KiB |
| 1.0.1-dev.1 | 12,896 / 12,884 KiB | 2,164 / 2,160 KiB |

短時間の常駐試験で CPU・メモリの増加傾向は観測されなかった。接続状態の変化がない条件で測定した。

### 1.0.1-dev.2 コマンド表示への日時追加

- トレイのログ画面では、実行した `cra>` コマンドと応答の全行、未定義コマンドの案内、Tab 補完候補にも日時を表示する。コマンドとその応答には同じ時刻を使う。入力欄、履歴、`clear`、診断ログの保持と再表示の扱いは従来どおり。
- コンソールの `--help` と `--version` も、内容のある各行を日時付きで出力する。監視ログと起動エラーの書式は引き継いだ。
- 整形、厳格な Clippy、通常テスト40件、Windows の異常系トレイ試験1件、release ビルドが通過した。Windows のトレイ試験で `status`・`help`・`version`・未定義コマンド・Tab 補完・クリアと再表示を確認した。release exe のヘルプとバージョンの日時を Windows ローカル時刻と照合した。
- 開発版 exe は `.local/ra10/1.0.1-dev.2/chrome-remote-awake.exe`。ユーザーが実機で問題ないことを確認し、main への反映を承認した。

### 正式版 1.0.1（2026-12-06）

- ユーザー確認・承認済みの開発版 `1.0.1-dev.2`（`6807df9`）から、診断ログ、コマンド入力と応答、コンソールのヘルプ・バージョン表示の日時追加を正式版に反映した。
- 正式版番号で `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`（40件）、Windows の異常系トレイ試験（1件）、`cargo build --release --locked` が通過した。
- 配布 exe 単体で、日時付きの `--version`・`--help` と3つのアイコンリソースグループを確認した。Windows DLL の依存関係は 1.0.0 と同一で、第三者ライセンスの版表記を 1.0.1 に更新した。トレイのコマンド表示は Windows のトレイ試験で確認した。
- 正式版は [main のコミット 1ec4b83](https://github.com/zawa159/ChromeRemoteAwake/commit/1ec4b8356f4990d56c37740df92848ffe86a2533) で公開。配布 exe は331,776バイト、SHA-256 は `2fa82569d43a4e8834c2b6823e698ec77ddbc5c3fa66ab9352bd137e1eec0482`。
