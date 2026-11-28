# レビューと自動マージのフロー

すべての PR は「CI」「GitHub Copilot のレビュー」「レビューコメントへの対応」を通ってからマージされます。
Dependabot の patch / minor 更新は、これらがすべて通れば人の操作なしでマージされます。

## 流れ

```
PR 作成
 ├─ Test (test.yml)              … fmt --check / clippy / test（Rust 1.60.0）
 ├─ GitHub Copilot レビュー       … ルールセットで自動依頼。指示は .github/copilot-instructions.md
 │    └─ Review Address (Claude) … レビュー投稿をきっかけに、未解決スレッドを 1 件ずつ処理
 │         A. 対応   … 修正を push →「対応しました（SHA）: …」と返信 → 解決
 │         B. 見送り … 「見送ります: 理由」と返信 → 解決
 │         C. 要判断 … 「人の判断が必要です: …」と返信、needs-human ラベル（未解決のまま）
 ├─ Review Threads               … Copilot のレビュー済み ＋ 全スレッドに返信があるかを検査
 └─ Dependabot Auto-merge        … Dependabot の patch/minor に自動マージを予約（major は needs-human）
       ↓
 ルールセットの条件（必須チェック成功・全会話の解決）を満たした時点で GitHub がマージ
```

- 人がレビューを投稿した場合も Review Address が動き、同じ A / B / C のルールで処理します。
- C（要判断）のスレッドは未解決のまま残るため、人が判断して解決するまでマージされません。
- Copilot のレビューは「コメント」のみでマージを止めません。止める役割は Review Threads と「会話の解決」が担います。
- Dependabot の PR では Claude はコードを変更しません。修正が要る指摘は C になります。
- フォークからの PR では Review Address は動きません。

## 初回だけ必要な設定（リポジトリ管理者）

1. **シークレット**: `CLAUDE_CODE_OAUTH_TOKEN`（`claude setup-token` で発行）を Settings → Secrets and variables → **Actions** に登録する
   - API キーを使う場合は、ワークフローの `claude_code_oauth_token` を `anthropic_api_key: ${{ secrets.ANTHROPIC_API_KEY }}` に置き換える
2. **自動マージの許可**: Settings → General → Pull Requests → **Allow auto-merge** をオン
3. **ルールセット**: Settings → Rules → Rulesets で `main` 向けに作成
   - Require a pull request before merging（承認数は 0 でよい）
   - **Require conversation resolution before merging**
   - **Copilot による自動レビュー依頼**（"Automatically request Copilot code review"）をオン
     - 「新しい push もレビューする」はまずオフを推奨（Claude の修正 push → 再レビュー → 再修正…の往復を防ぐ）
   - Require status checks to pass（必須にするチェック）:
     - `build (x86_64-apple-darwin)` / `build (aarch64-apple-darwin)` / `build (x86_64-pc-windows-gnu)`
     - `review-threads`
4. **ラベル**: `needs-human` と `dependencies` を作成しておく
5. **GitHub Copilot**（コードレビューが使えるプラン）と **Claude GitHub App** が有効であること

ルールセットがないと、`gh pr merge --auto` はチェックを待たずにマージしたり、失敗したりします。必ず 3 を先に設定してください。

## 運用開始後に確認すること
- Dependabot の PR に Copilot のレビューが付くか。付かない場合は Review Threads が失敗したままになり、マージされません（安全側に止まります）。
- Copilot のレビューで Review Address が起動するか。起動しない場合は、ワークフローの `if:` と `allowed_bots` の Copilot のログイン名を実際の表記に合わせます。
