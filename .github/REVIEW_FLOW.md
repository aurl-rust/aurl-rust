# レビューと自動マージのフロー

すべての PR は「CI」「Claude のレビュー」「レビューコメントへの対応」「承認 1 件」を通ってからマージされます。
レビューは Claude（`CLAUDE_CODE_OAUTH_TOKEN` のプラン内）で行い、GitHub Copilot の従量課金は使いません。

| PR の種類 | 承認するのは | マージ |
|---|---|---|
| Dependabot の patch / minor（依存ファイルだけの変更。Rust の新しい安定版への更新を含む） | github-actions（Claude の判定が approve の場合） | 条件がそろえば自動 |
| Dependabot の major | 人 | 人が判断 |
| それ以外のコード変更（`automerge` ラベルあり） | 人 | 承認すれば、条件がそろった時点で自動 |
| それ以外のコード変更（ラベルなし） | 人 | 人が承認後にマージ |

## 流れ

```
PR 作成
 ├─ Test (test.yml)              … fmt --check / clippy / test（rust-toolchain.toml の Rust）
 ├─ Claude Review                … PR 作成・再オープン・Ready 時にレビューを 1 件投稿。指示は .github/review-instructions.md
 │    │                            総評に <!-- claude-review verdict=approve|changes --> の判定を入れる
 │    ├─ Review Address (Claude) … レビュー投稿をきっかけに、未解決スレッドを 1 件ずつ処理
 │    │    A. 対応   … 修正を push →「対応しました（SHA）: …」と返信 → 解決
 │    │    B. 見送り … 「見送ります: 理由」と返信 → 解決
 │    │    C. 要判断 … 「人の判断が必要です: …」と返信、needs-human ラベル（未解決のまま）
 │    └─ Dependabot Approve      … Dependabot の依存ファイルだけの PR で判定が approve なら github-actions が承認
 ├─ Review Threads               … Claude のレビュー済み ＋ 全スレッドに返信があるかを検査
 ├─ 承認                          … Dependabot の依存更新は Dependabot Approve、それ以外は人の承認が必要
 ├─ Dependabot Auto-merge        … Dependabot の patch/minor に自動マージを予約（major は needs-human）
 └─ Label Auto-merge             … `automerge` ラベルを付けた PR に自動マージを予約（外すと取り消し）
       ↓
 ルールセットの条件（必須チェック成功・全会話の解決・承認 1 件）を満たした時点で GitHub がマージ
```

- Claude Review のジョブは、実行中に HEAD のコミットへのレビューが投稿されなければ失敗します（`.github/scripts/check-review-posted.sh`）。
  Claude Code は投稿に失敗しても成功で終わるためです。失敗したらジョブを再実行するか、`re-review` ラベルを付けます。
- `claude-review.yml` を変更する PR では、`claude-code-action` が「ワークフローが既定ブランチと一致しない」としてレビューを省略するため、
  このジョブと `review-threads` は失敗します。`review-threads` を必須チェックにしている場合、マージには管理者の対応（ルールセットの一時的な調整など）が必要です。
- 人がレビューを投稿した場合も Review Address が動き、同じ A / B / C のルールで処理します。
- C（要判断）のスレッドは未解決のまま残るため、人が判断して解決するまでマージされません。
- Claude Review は push のたびには再レビューしません（修正 push のたびに指摘が繰り返され、対応の往復が止まらなくなるため）。
  再レビューさせたいときは PR に `re-review` ラベルを付けます（実行後に自動で外れます）。
  例外として、Dependabot の PR は更新（rebase など）のたびに再レビューします（Dependabot Approve が最新コミットへのレビューを条件にしているため）。
- Claude Review はベースブランチ側の `review-instructions.md` を読みます。PR 側で指示ファイルを書き換えても判定は誘導できません。
- Dependabot Approve は `workflow_run` で動くため、常にデフォルトブランチ側の定義が使われます。
  承認するのは次をすべて満たす場合だけです。PR 側でワークフローを書き換えて自分の PR を承認させることはできません。
  - 作成者が `dependabot[bot]`
  - 変更ファイルがすべて `Cargo.toml` / `Cargo.lock` / `rust-toolchain.toml` / `.github/workflows/*.yml`
  - `needs-human` ラベルがない
  - 最新コミットに対する Claude のレビューの判定が `approve`（[must] / [should] の指摘なし）
- Dependabot の PR では Claude はコードを変更しません。修正が要る指摘は C になります。
- 自動マージ系（Dependabot Auto-merge・Label Auto-merge）と Dependabot Approve は、`main` 向けの PR でしか動きません。
  保護されていないブランチでは `gh pr merge --auto` がチェックや承認を待たずに即座にマージするためです。
- 自動マージを予約する前に、`.github/scripts/check-branch-protection.sh` でマージ先のルールセット（承認 1 件以上と必須チェック）を
  API で確認します。無ければ予約せず、PR にコメントします（ルールセットだけを見ます。旧来の Branch protection rules は保護なしと判定されます）。
- フォークからの PR では Claude Review・Review Address・Label Auto-merge は動きません。
- Claude Review・Review Address では、プロジェクトで有効にしている pstack プラグインを無効にしています（`settings` で `enabledPlugins` を false、`PSTACK_SESSION_HOOK=off`）。手順はワークフローのプロンプトとベースブランチの `review-instructions.md` だけで決まります。
- 通常の PR を自動でマージさせたいときは、作成時か途中で `automerge` ラベルを付けます。人の承認は引き続き必要です。

## 依存と Rust の自動更新

Dependabot（`.github/dependabot.yml`）が毎週、次の更新 PR を `main` 向けに作ります。

| 対象 | まとめ方 | マージ |
|---|---|---|
| Cargo の依存（`Cargo.toml` / `Cargo.lock`） | patch / minor は 1 つの PR にまとめる | patch / minor は自動、major は `needs-human` |
| GitHub Actions | patch / minor は 1 つの PR にまとめる | 同上 |
| Rust（`rust-toolchain.toml`） | 新しい安定版ごとに 1 つの PR | 自動（CI と Claude Review が通れば） |

- 新しい Rust で lint の指摘が増えると、CI（clippy `-D warnings`）が失敗してマージされません。その PR で指摘を直します。
- 依存の更新で、より新しい Rust が必要になると `msrv` が失敗します。`Cargo.toml` の `rust-version` を上げてください。
- エディションの変更（2024 → 次）は自動では行いません。

## 初回だけ必要な設定（リポジトリ管理者）

0. **既定ブランチを `main` にする**: Settings → General → Default branch
1. **シークレット**: `CLAUDE_CODE_OAUTH_TOKEN`（`claude setup-token` で発行）を Settings → Secrets and variables に登録する
   - **Actions** と **Dependabot** の両方に同じ値を登録する（Dependabot の PR で動くワークフローには Dependabot 側のシークレットしか渡らないため）
   - API キーを使う場合は、ワークフローの `claude_code_oauth_token` を `anthropic_api_key: ${{ secrets.ANTHROPIC_API_KEY }}` に置き換える
2. **自動マージの許可**: Settings → General → Pull Requests → **Allow auto-merge** をオン
3. **Actions による承認の許可**: Settings → Actions → General → Workflow permissions →
   **Allow GitHub Actions to create and approve pull requests** をオン（Dependabot Approve に必要）
4. **ルールセット**: Settings → Rules → Rulesets → New ruleset → **Import a ruleset** で
   `.github/rulesets/main.json` を読み込む（以下の内容がまとめて設定される。手で作る場合も同じ内容にする）
   - 対象: 既定ブランチ（`main`）。削除と force push も禁止
   - Require a pull request before merging
     - **Required approvals: 1**
     - **Dismiss stale pull request approvals when new commits are pushed** をオン（Claude の修正 push 後の最終状態を人が承認するため）
   - **Require conversation resolution before merging**
   - Require status checks to pass（必須にするチェック）:
     - `build (x86_64-apple-darwin)` / `build (aarch64-apple-darwin)` / `build (x86_64-pc-windows-gnu)`
     - `review-threads`
     - `msrv`（`Cargo.toml` の `rust-version` で `cargo check` が通るか）
5. **ラベル**: `needs-human`・`dependencies`・`automerge`・`re-review` を作成しておく
6. **Claude GitHub App** がこのリポジトリにインストールされていること

ルールセットがないと、`gh pr merge --auto` はチェックを待たずに即座にマージします。必ず 4 を先に設定してください
（ルールセットが無い間は、自動マージ系のワークフローは予約をせずに PR にコメントします）。

## Copilot レビューから移行するとき

以前の構成（GitHub Copilot のレビューと承認）から切り替える場合は、次の設定を外します。外さないと Copilot のレビューが課金され続けます。

- ルールセットの **Automatically request Copilot code review** をオフ（`.github/rulesets/main.json` からは外してあります。以前の JSON を読み込んでいた場合は、読み込み直すか手で外す）
- Settings → Copilot → Code review → Auto-approval の **Allow Copilot to approve pull requests** をオフ
- Organization の AI クレジットの従量課金（Copilot のレビュー用に有効にしていた場合）を見直す

## 運用開始後に確認すること
- Claude Review のレビューで Review Address が起動するか。起動しない場合は、レビュー投稿者のログイン名（`claude[bot]` を想定）を
  Actions のログで確認し、`review-address.yml` の `if:` と `allowed_bots`、`check-review-threads.sh`・`dependabot-approve.yml` の
  `claude` の判定を実際の表記に合わせます。
- Dependabot の PR に Claude Review が付かない場合は、1 の Dependabot シークレットを確認します。付かない間は Review Threads が失敗したままで、マージはされません。
- Dependabot の PR が承認待ちで止まる場合は、Dependabot Approve のログ（どの条件で止まったか）と、3 の設定を確認します。
- github-actions の承認がルールセットの承認 1 件として数えられているか、最初の Dependabot の PR で確認します。
