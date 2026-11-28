# レビューと自動マージのフロー

すべての PR は「CI」「GitHub Copilot のレビュー」「レビューコメントへの対応」「承認 1 件」を通ってからマージされます。

| PR の種類 | 承認するのは | マージ |
|---|---|---|
| Dependabot の patch / minor（依存ファイルだけの変更） | Copilot（問題なしと判断した場合） | 条件がそろえば自動 |
| Dependabot の major | 人 | 人が判断 |
| それ以外のコード変更（`automerge` ラベルあり） | 人 | 承認すれば、条件がそろった時点で自動 |
| それ以外のコード変更（ラベルなし） | 人 | 人が承認後にマージ |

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
 ├─ 承認                          … 依存ファイルだけの PR は Copilot の承認が有効、それ以外は人の承認が必要
 ├─ Dependabot Auto-merge        … Dependabot の patch/minor に自動マージを予約（major は needs-human）
 └─ Label Auto-merge             … `automerge` ラベルを付けた PR に自動マージを予約（外すと取り消し）
       ↓
 ルールセットの条件（必須チェック成功・全会話の解決・承認 1 件）を満たした時点で GitHub がマージ
```

- 人がレビューを投稿した場合も Review Address が動き、同じ A / B / C のルールで処理します。
- C（要判断）のスレッドは未解決のまま残るため、人が判断して解決するまでマージされません。
- Copilot はレビューの総評で「承認してよいか」を判断します。承認しなかった場合は、Dependabot の PR でも自動マージされず人の判断待ちになります。
- Copilot の承認が数えられるのは、変更ファイルがすべて依存ファイル（`Cargo.toml` / `Cargo.lock` / `.github/workflows/*.yml`）の PR だけです。
  Copilot は PR 側のブランチの指示ファイル（`copilot-instructions.md`）を読むため、指示ファイルを書き換える PR で承認を誘導されないよう、この制限をかけています。
- Dependabot の PR では Claude はコードを変更しません。修正が要る指摘は C になります。
- フォークからの PR では Review Address と Label Auto-merge は動きません。
- 通常の PR を自動でマージさせたいときは、作成時か途中で `automerge` ラベルを付けます。人の承認は引き続き必要です。

## 初回だけ必要な設定（リポジトリ管理者）

0. **既定ブランチを `main` にする**: Settings → General → Default branch。
   PR・Dependabot・ルールセットはすべて `main` を前提にしています。
   自動マージ系のワークフローは `main` 向けの PR でしか動きません（保護されていないブランチで即座にマージされるのを防ぐため）。

1. **シークレット**: `CLAUDE_CODE_OAUTH_TOKEN`（`claude setup-token` で発行）を Settings → Secrets and variables → **Actions** に登録する
   - API キーを使う場合は、ワークフローの `claude_code_oauth_token` を `anthropic_api_key: ${{ secrets.ANTHROPIC_API_KEY }}` に置き換える
2. **自動マージの許可**: Settings → General → Pull Requests → **Allow auto-merge** をオン
3. **ルールセット**: Settings → Rules → Rulesets → New ruleset → **Import a ruleset** で
   `.github/rulesets/main.json` を読み込む（以下の内容がまとめて設定される。手で作る場合も同じ内容にする）
   - 対象: 既定ブランチ（`main`）。削除と force push も禁止
   - Require a pull request before merging
     - **Required approvals: 1**
     - **Dismiss stale pull request approvals when new commits are pushed** をオン（Claude の修正 push 後の最終状態を人が承認するため）
   - **Require conversation resolution before merging**
   - **Copilot による自動レビュー依頼**（"Automatically request Copilot code review"）をオン
     - **Review new pushes はオフ**にする。オンにすると Claude の修正 push のたびに再レビューされ、
       Copilot は解決済みの指摘を繰り返すことがある（公式ドキュメントに記載）ため、対応の往復が止まらなくなる
     - Review draft pull requests は任意
   - Require status checks to pass（必須にするチェック）:
     - `build (x86_64-apple-darwin)` / `build (aarch64-apple-darwin)` / `build (x86_64-pc-windows-gnu)`
     - `review-threads`
4. **ラベル**: `needs-human`・`dependencies`・`automerge` を作成しておく
5. **GitHub Copilot コードレビュー**を Organization（aurl-rust）で使えるようにする
   - Organization の Copilot ポリシーでコードレビューを有効にする
   - **Dependabot など Bot が作った PR のレビュー費用は Organization に直接請求される**ため、
     Organization で AI クレジットの従量課金（AI credits paid usage）を有効にしておく。無効だと Dependabot の PR がレビューされない
   - 費用の目安（1 レビューあたり、公式の平均値）: Lite 約 $0.25 / Balanced 約 $1.50（既定）/ Max 約 $10。
     Settings → Copilot → Code review の "Review effort level" で選べる。この規模のリポジトリなら Lite か Balanced で十分
6. **Copilot の承認（Auto-approval）**: Settings → Copilot → Code review → "Auto-approval"
   - 先に Organization の Settings → Copilot → Code review → "Approvals" で、このリポジトリでの承認を許可する
     （"Let repositories decide" か "Enable for selected repositories"）。Enterprise に属している場合は Enterprise 側の許可も必要（既定は無効）
   - **Allow Copilot to approve pull requests** をオン
   - **Allow Copilot approvals to count toward merge requirements** をオン
   - **File paths** に次の 3 行を入れる（すべての変更ファイルが一致する PR だけ、Copilot の承認が数えられる）
     ```
     Cargo.toml
     Cargo.lock
     .github/workflows/*.yml
     ```
7. **Claude GitHub App** がこのリポジトリにインストールされていること

ルールセットがないと、`gh pr merge --auto` はチェックを待たずに即座にマージします。必ず 3 を先に設定してください。
自動マージ系のワークフローは、予約の前に `.github/scripts/check-branch-protection.sh` でマージ先のルール（承認 1 件以上と必須チェック）を API で確認し、無ければ予約せず PR にコメントします。
この確認はルールセットだけを見ます（旧来の「Branch protection rules」で設定した場合は保護なしと判定され、自動マージされません）。

## 補足
- Copilot の承認は、承認後に新しいコミットが push されると取り消されます。Dependabot の PR では Claude はコードを変更しないため、取り消されません。
- Copilot は自分のコメントへの返信を読みません。Claude の返信は人が経緯を追うための記録です。
- Copilot に手動で再レビューさせたいときは `gh pr edit <番号> --add-reviewer @copilot`。

## 運用開始後に確認すること
- Copilot のレビューで Review Address が起動するか。Copilot のレビュー投稿者は `copilot-pull-request-reviewer[bot]`（#72 で確認）で、判定は「copilot」を含むかで行っています。
- Copilot の利用枠が足りないと、「Copilot was unable to review this pull request ...」というレビューだけが投稿されます。
  Review Threads はこれをレビュー済みと数えないため、その PR はマージされません。手動依頼の費用は依頼した人に、自動レビューの費用は PR 作成者（Bot の PR は Organization）に付きます。
- Dependabot の PR にレビューが付かない場合は、5 の従量課金の設定を確認します。付かない間は Review Threads が失敗したままで、マージはされません。
- Dependabot の PR が承認待ちで止まる場合は、Copilot のレビューの総評（承認判断）を確認します。6 の Organization 側の許可が漏れていることもあります。
