# レビューと自動マージのフロー

すべての PR は「CI」「Claude の自動レビュー」「レビューコメントへの対応」を通ってからマージされます。
Dependabot の patch / minor 更新は、これらがすべて通れば人の操作なしでマージされます。

## 流れ

```
PR 作成 / 更新
 ├─ Test (test.yml)            … fmt --check / clippy / test（Rust 1.60.0）
 ├─ Claude Review / review     … Claude が差分をレビューし、指摘をインラインコメントで残す
 │    └─ address               … 未解決スレッドを 1 件ずつ処理
 │         A. 対応   … 修正を push →「対応しました（SHA）: …」と返信 → 解決
 │         B. 見送り … 「見送ります: 理由」と返信 → 解決
 │         C. 要判断 … 「人の判断が必要です: …」と返信、needs-human ラベル（未解決のまま）
 ├─ Review Threads             … 全スレッドに返信があるかを検査
 └─ Dependabot Auto-merge      … Dependabot の patch/minor に自動マージを予約（major は needs-human）
       ↓
 ルールセットの条件（必須チェック成功・全会話の解決）を満たした時点で GitHub がマージ
```

- 人がレビューを投稿した場合も `address` が動き、同じ A / B / C のルールで処理します。
- C（要判断）のスレッドは未解決のまま残るため、人が判断して解決するまでマージされません。
- Claude 自身の修正 push では再レビューしません（無限ループ防止）。CI は毎回走ります。
- Dependabot の PR では Claude はコードを変更しません。修正が要る指摘は C になります。
- フォークからの PR は Claude のレビュー対象外です。

## 初回だけ必要な設定（リポジトリ管理者）

1. **シークレット**: `CLAUDE_CODE_OAUTH_TOKEN`（`claude setup-token` で発行）を次の 2 か所に登録する
   - Settings → Secrets and variables → **Actions**
   - Settings → Secrets and variables → **Dependabot**（Dependabot の PR ではこちらしか読めない）
   - API キーを使う場合は、ワークフローの `claude_code_oauth_token` を `anthropic_api_key: ${{ secrets.ANTHROPIC_API_KEY }}` に置き換える
2. **自動マージの許可**: Settings → General → Pull Requests → **Allow auto-merge** をオン
3. **ルールセット**: Settings → Rules → Rulesets で `main` 向けに作成
   - Require a pull request before merging（承認数は 0 でよい）
   - **Require conversation resolution before merging**
   - Require status checks to pass（必須にするチェック）:
     - `build (x86_64-apple-darwin)` / `build (aarch64-apple-darwin)` / `build (x86_64-pc-windows-gnu)`
     - `review`
     - `review-threads`
4. **ラベル**: `needs-human` と `dependencies` を作成しておく
5. **Claude GitHub App** がこのリポジトリにインストールされていること

ルールセットがないと、`gh pr merge --auto` はチェックを待たずにマージしたり、失敗したりします。必ず 3 を先に設定してください。
