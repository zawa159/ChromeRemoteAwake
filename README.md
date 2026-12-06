# ChromeRemoteAwake 1.0.1

Chrome Remote Desktop の認証済み接続を監視し、接続中だけ PC 本体の自動スリープを抑止します。画面の自動消灯には Windows の電源設定が適用されます。

## 対応環境と起動

Windows 11（x64）向けです。監視する PC に Chrome Remote Desktop のホストを設定してください。Rust、Cargo、Visual Studio は不要です。実行には Windows のシステム DLL と Microsoft Visual C++ v14 の x64 ランタイム（`VCRUNTIME140.dll`）を使います。DLL が見つからない場合は、[Microsoft 公式の Visual C++ 再頒布可能パッケージ（x64）](https://learn.microsoft.com/ja-jp/cpp/windows/latest-supported-vc-redist)を導入してください。

[chrome-remote-awake.exe](chrome-remote-awake.exe) をダウンロードし、任意のフォルダーでダブルクリックします。インストーラーや、同じフォルダーに置く設定・画像ファイルは不要です。通知領域にアイコンが表示されます。隠れている場合はタスクバーの上向き矢印から確認できます。同じ Windows セッション内で監視を起動できるのは、トレイ版とコンソール版を合わせて1つです。

## タスクトレイとログ画面

アイコンをクリックするとログ画面が開きます。右クリックメニューの `Open log` でも開けます。`Show retained diagnostics` は、メモリに保持している直近1,000件の診断ログを表示します。ログ画面の閉じるボタンは画面を隠し、監視を続けます。

診断ログには生成時点の Windows ローカル日時が付きます。保持ログを再表示しても日時は変わりません。ログ画面で実行したコマンド、応答の各行、補完候補にも日時が付きます。

```text
[2026-12-06 17:00:00] [INFO] ChromeRemoteAwake started
[2026-12-06 17:00:05] cra> status
[2026-12-06 17:00:05] Connection: Connected
[2026-12-06 17:00:05] SYSTEM request: active
```

| 色 | 意味 |
| --- | --- |
| 緑 | 接続中で、自動スリープを抑止する SYSTEM 要求の登録に成功 |
| 灰 | 接続待機中 |
| 黄 | 起動直後、状態不明、監視の異常、または SYSTEM 要求の登録失敗 |

ログ画面の `cra>` に小文字のコマンドを入力し、Enter で実行します。上下キーで直近100件の履歴を表示し、Tab でコマンド名を補完できます。Ctrl+C は入力を取り消し、Ctrl+L は表示をクリアします。クリア後も保持中の診断ログはメニューから表示できます。

| コマンド | 動作 |
| --- | --- |
| `help` | コマンド一覧を表示 |
| `status` | 接続状態と SYSTEM 要求の状態を表示 |
| `version` | アプリのバージョンを表示 |
| `clear` | ログ画面の表示をクリア |
| `hide` | ログ画面を隠し、監視を継続 |
| `exit`、`quit` | SYSTEM 要求を解除し、アプリを終了 |

## 起動オプション

PowerShell で exe を保存したフォルダーを開き、例のように実行します。

```powershell
.\chrome-remote-awake.exe --version
```

| 引数 | 動作 |
| --- | --- |
| 引数なし | タスクトレイに常駐 |
| `-h`、`--help` | ヘルプを表示して終了 |
| `-V`、`--version` | バージョンを表示して終了 |
| `--console` | コンソールで接続状態と電源要求の変化を表示 |

コンソールの診断ログと、`--help`・`--version` の出力にも Windows のローカル日時が付きます。ヘルプとバージョン表示では監視を開始しません。

## サインイン時に自動起動する

1. exe を今後も使うフォルダーに保存します。
2. Win+R を押し、`shell:startup` を入力して Enter を押します。
3. 開いたフォルダーに exe へのショートカットを作ります。次回の Windows サインイン時からタスクトレイに常駐します。

## 終了とアンインストール

タスクトレイの右クリックメニューで `Exit` を選ぶか、ログ画面で `exit` または `quit` を実行します。コンソールモードは Ctrl+C で終了します。アンインストールするには、終了してから exe と一緒に保管していた配布ファイルを削除し、自動起動を登録した場合は `shell:startup` 内のショートカットを削除します。

## 既知の制約

- 接続は Windows のイベントログに記録される Chrome Remote Desktop の認証・切断イベントから判定します。ホストを照合できない、ログが欠けているなどで状態が不明な場合は、スリープ抑止を解除します。
- 認証と、映像の表示や遠隔操作の開始には時間差があり得ます。
- 自動スリープだけが抑止の対象です。手動のスリープ、シャットダウン、再起動は Windows の通常の操作です。Modern Standby のバッテリー駆動時など、Windows が電源要求を取り消す場合があります。

## ライセンスと開発

Lucide Icons（ISC、一部 Feather 由来の MIT）、Rust のライブラリなどの著作権表示とライセンス本文は、[THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt) を参照してください。Lucide の表示は exe にも収録しています。配布時はライセンスファイルも一緒に保管してください。

ソース、ビルド手順、テスト、開発課題は [dev ブランチ](https://github.com/zawa159/ChromeRemoteAwake/tree/dev) にあります。
