# レビュー指示（Claude Review 用）

`.github/workflows/claude-review.yml` が、PR のベースブランチにあるこのファイルを読んでレビューします。

このリポジトリは Rust 製の OAuth2 対応 HTTP クライアント CLI（aurl-rust）です。
レビューコメントは **必ず日本語** で書いてください。

## コメントの書き方
- 各コメントの先頭に重要度を付ける
  - `[must]`: マージ前に必ず直すべき問題（バグ、セキュリティ、ビルド不能）
  - `[should]`: 直すのが望ましい問題（保守性、テスト不足、エラー処理の甘さ）
  - `[nit]`: 好みの範囲（命名、書き方）
- 根拠と、可能なら具体的な修正案を書く
- 問題がない箇所へのコメントや、褒めるだけのコメントはしない
- 指摘には Review Address が「対応」か「見送り（理由付き）」で返信する。1 コメントにつき 1 つの論点にする
- `[must]` か `[should]` が 1 件でもあれば判定は changes、なければ approve（Dependabot の PR の自動承認に使われる）

## 観点
- 正しさ: ロジックの誤り、エラー処理、`unwrap()` / `expect()` による panic の新規追加
- セキュリティ: アクセストークン・client_secret の漏えい（ログ出力を含む）、TLS 検証の無効化、
  リダイレクト先の扱い（`src/request/redirect.rs` の判定と、トークン取得・ディスカバリ用クライアントの同一オリジン固定）、OAuth の state と PKCE
- 互換性: `rust-toolchain.toml` で固定した Rust でビルドできること。依存の MSRV が `Cargo.toml` の `rust-version` を超える場合は、`rust-version` も上げているか
- テスト: 振る舞いを変える変更にテストが伴っているか。テストが本物の設定・状態ディレクトリ（`~/.config/aurl/`、`~/.local/state/aurl/`）に書き込んでいないか
- コメント: 処理の説明、名前や型の言い換え、設計判断の説明、コメントアウトしたコード、TODO、変更の経緯を述べるコメントを足していないか（足していれば [should]。名前・型・テスト・文書で表す）。残してよいのは、依存・プラットフォーム・プロトコルの制約のうち、コードでは変えられず確かめられないものを、制約の名前と確認先（RFC の節や Issue）つきで書いたコメント。例外は `settings.rs` 先頭のオプション対応表と、Kani の前提の理由（CLAUDE.md の「Comments」）
- 検証: Kani の検証（`#[cfg(kani)] mod verification`）が対象にしているコードを変えたら、検証も合わせて直しているか。`kani::assume` / `any_where` で前提を足すときは、起こりえない理由がコメントにあるか。信頼できない入力（サーバーの応答、リダイレクト先、CLI の文字列）を扱う関数を足したら、proptest の性質テストがあるか
- Claude Code の設定（`.claude/`）: `extraKnownMarketplaces` の `ref` がコミット SHA で固定され `autoUpdate` が false か（そうでなければ [must]）。ワークフローで Claude を動かすステップが pstack を無効にしているか。pstack の固定を更新する PR は、上流の差分（skills・hooks・agents）を確認した旨が本文にあるか

## Dependabot の PR
依存更新の PR では、次を重点的に確認する。
- Rust（`rust-toolchain.toml`）の更新では、リリースノートにある互換性の変更（lint の既定値、非推奨の削除など）が影響しないか
- 更新されるクレート / Action の変更履歴に破壊的変更がないか
- 新しいバージョンの MSRV が、`rust-toolchain.toml` で固定した Rust 以下か（超える場合は changes）
- `Cargo.lock` の差分に、意図しない依存の追加がないか
