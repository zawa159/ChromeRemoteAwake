# ChromeRemoteAwake の開発ルール

- 回答と作業報告は日本語で行う。親ディレクトリの [共通ルール](../AGENTS.md) があれば併せて確認する。
- ChromeRemoteAwake は Windows 11 向けの Rust アプリケーション。通知領域とコンソールの起動方式を提供する。接続の判定ロジックと Windows API を分け、通常の監視ではイベントのシステムフィールドだけを読む。
- ホストの状態を確認できない場合は `Unknown` を使う。ログ本文、Cookie、認証情報、接続用PIN、トークン、通信内容は取得・記録しない。
- 接続中の自動スリープ抑止には SYSTEM 要求だけを使い、監視結果が不明になったら解除する。実機検証では電源プランと Chrome Remote Desktop の設定変更を避け、CRD サービスや PC を停止・再起動する操作はユーザーの承認を受けてから行う。
- 変更後に `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`、`cargo build --release --locked` を実行し、実機の結果と分けて [TASKS.md](TASKS.md) に記録する。
- サブPCを主開発環境、メインPCを補助環境とする。開発は `dev`、正式版は `main`。ユーザーが公開を承認した範囲を正式版へ反映する。着手前に `git fetch origin` で `origin/dev` とローカルの差分を確認し、安全に早送りできるときは同期する。作業完了後は `TASKS.md` を更新して `dev` にコミット・通常 push し、再度 fetch して同期を確認する。
- `Cargo.lock`、本体、テスト、診断スクリプト、開発文書を追跡する。`target/`、診断ログ、一時ファイル、環境変数の実値と認証情報は除外する。
