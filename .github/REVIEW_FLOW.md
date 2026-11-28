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
     - **Review new pushes はオフ**にする。オンにすると Claude の修正 push のたびに再レビューされ、
       Copilot は解決済みの指摘を繰り返すことがある（公式ドキュメントに記載）ため、対応の往復が止まらなくなる
     - Review draft pull requests は任意
   - Require status checks to pass（必須にするチェック）:
     - `build (x86_64-apple-darwin)` / `build (aarch64-apple-darwin)` / `build (x86_64-pc-windows-gnu)`
     - `review-threads`
4. **ラベル**: `needs-human` と `dependencies` を作成しておく
5. **GitHub Copilot コードレビュー**を Organization（aurl-rust）で使えるようにする
   - Organization の Copilot ポリシーでコードレビューを有効にする
   - **Dependabot など Bot が作った PR のレビュー費用は Organization に直接請求される**ため、
     Organization で AI クレジットの従量課金（AI credits paid usage）を有効にしておく。無効だと Dependabot の PR がレビューされない
   - 費用の目安（1 レビューあたり、公式の平均値）: Lite 約 $0.25 / Balanced 約 $1.50（既定）/ Max 約 $10。
     Settings → Copilot → Code review の "Review effort level" で選べる。この規模のリポジトリなら Lite か Balanced で十分
6. **Claude GitHub App** がこのリポジトリにインストールされていること

ルールセットがないと、`gh pr merge --auto` はチェックを待たずにマージしたり、失敗したりします。必ず 3 を先に設定してください。

## 補足
- Copilot のレビューは既定で「コメント」のみで、承認数には数えられません（設定で承認させることもできますが、このフローでは不要です）。
- Copilot は自分のコメントへの返信を読みません。Claude の返信は人が経緯を追うための記録です。
- Copilot に手動で再レビューさせたいときは `gh pr edit <番号> --add-reviewer @copilot`。

## 運用開始後に確認すること
- Copilot のレビューで Review Address が起動するか。起動しない場合は、ワークフローの `if:` と `allowed_bots` の Copilot のログイン名を実際の表記に合わせます（ログイン名は公式ドキュメントで確認できませんでした）。
- Dependabot の PR にレビューが付かない場合は、5 の従量課金の設定を確認します。付かない間は Review Threads が失敗したままで、マージはされません。
