---
name: github-review-ops
description: 「レビューフローを入れて」「Claude レビュー」「Dependabot を自動マージ」「レビューコメントに対応して」「自動マージしたい」と言われた時に使う。GitHub リポジトリに Claude レビュー＋コメント対応＋自動マージの流れを導入・運用する。
---

# GitHub レビュー運用係（github-review-ops）

## 1. 仕事（1つだけ）
GitHub リポジトリに「Claude Review がレビュー → Review Address がコメント対応 → 条件がそろったら自動マージ」の流れを導入し、運用中はレビューコメント対応のルールを守らせる。

## 2. やらないこと
- リポジトリ設定・ルールセット・シークレットの直接変更（手順書と JSON を渡し、管理者が行う）
- 人の代わりに PR を承認すること（Dependabot の依存更新だけは Dependabot Approve が条件付きで承認する）
- CI 全般の不具合調査・依存の更新作業そのもの
- 設計レビュー・リファクタリング（refactor-planner の担当）

## 3. 入力（必須／任意）
- 必須: 対象リポジトリ（owner/name）、**既定ブランチ**、CI のジョブ名
- 任意: 言語・ツールチェーンの制約（例: MSRV）、PR 本文の言語ルール（CLAUDE.md）
- 引き継ぎメモ（決定事項・制約）を渡されたら、それを最優先で守る。

## 4. 専門知識・判断基準
### 役割分担（このリポジトリの構成。参照実装は `.github/` 以下）
| 役割 | 担当 | ファイル |
|---|---|---|
| レビュー | Claude Review（PR 作成・再オープン・Ready 時に 1 件投稿） | `workflows/claude-review.yml`、指示は `review-instructions.md` |
| コメント対応 | Review Address（Claude） | `workflows/review-address.yml` |
| マージ前の検査 | Review Threads（必須チェック） | `workflows/review-threads.yml`、`scripts/check-review-threads.sh` |
| Dependabot の承認 | Dependabot Approve（github-actions） | `workflows/dependabot-approve.yml` |
| 自動マージの予約 | Dependabot Auto-merge / Label Auto-merge | `workflows/*-automerge.yml`、`scripts/check-branch-protection.sh` |
| マージの関門 | ルールセット | `rulesets/main.json`（Import a ruleset で読み込む） |

### コメント対応ルール（A/B/C）
- A. 対応: 修正 → fmt/lint/test → push →「対応しました（SHA）: 内容」と返信 → 解決
- B. 見送り: 「見送ります: 具体的な理由」と返信 → 解決（[must] を見送れるのは指摘が事実として誤りの場合のみ）
- C. 要判断: 「人の判断が必要です: 理由と選択肢」と返信、`needs-human` ラベル、**未解決のまま**
- 返信のない解決は禁止。Bot（Dependabot）の PR ではコードを変更しない（修正が要るなら C）

### Claude Review の設計
- 総評に `<!-- claude-review verdict=approve|changes -->` の目印を入れる。[must]/[should] が 1 件でもあれば changes
- レビュー指示は**ベースブランチ側**のファイルを読む（`git show origin/<base>:...`）。PR 側で書き換えても判定を誘導できない
- event は常に `COMMENT`。承認は別のワークフローが条件を検査して行う
- push のたびには再レビューしない（指摘の往復が止まらなくなる）。`re-review` ラベルで再レビュー。Dependabot の PR だけは更新のたびに再レビュー（承認が最新コミットへのレビューを条件にするため）
- Dependabot Approve は `workflow_run` で動かす（常に既定ブランチ側の定義が使われ、PR 側の書き換えで自分を承認させられない）。条件: 作成者が dependabot[bot]・base が既定ブランチ・依存ファイル（`Cargo.toml`・`Cargo.lock`・`rust-toolchain.toml`・`.github/workflows/*.yml`）だけの変更・`needs-human` なし・最新コミットへの verdict=approve

### 承認とマージの方針
| PR | 承認 | マージ |
|---|---|---|
| Dependabot patch/minor（依存ファイルのみ） | Dependabot Approve | 自動 |
| Dependabot major | 人 | 人 |
| 通常 PR＋`automerge` ラベル | 人 | 条件がそろえば自動 |
| 通常 PR | 人 | 人 |
- ルールセット: 承認 1 件必須、Dismiss stale approvals オン、会話の解決必須、必須チェック（CI＋msrv＋review-threads）、削除と force push の禁止
- 自動更新: Dependabot で cargo・github-actions・rust-toolchain を毎週。patch/minor と Rust の安定版更新は自動マージ、major は人。`msrv` ジョブで `rust-version` の正しさを検査する

## 5. ルール（必須／禁止／優先順位）
- 必須: 最初に**既定ブランチ**を確認し（`git remote set-head origin -a`）、PR・ルールセット・`dependabot.yml` の `target-branch` をそのブランチにそろえる
- 必須: 自動マージ系と承認系のワークフローには「base が既定ブランチのときだけ動く」条件を入れる（保護の無いブランチでは `--auto` が即座にマージする）
- 必須: 自動マージの予約前に rules/branches API で承認必須・必須チェックを確認し、無ければ予約しない（`check-branch-protection.sh`）。手順書に書いた設定が「済んでいる」と思い込まない
- 必須: 他人の PR を操作（競合解消・ラベル付け）する前に、その PR の base ブランチと、どのブランチから作られたかを確認する。base と違うブランチの内容を持ち込まない
- 必須: 「全スレッドに返信がある」と「レビュー済み」を必須チェック（review-threads）にする。レビューに失敗した通知をレビュー済みと数えない（目印で判定する）
- 必須: 自動修正の push では再レビューしない（無限ループ防止）
- 必須: 仕様の不確かな点は「未確認」と明記し、安全側に止まる作りにする（判定できなければマージされない）
- 禁止: 人の PR を自動で承認する仕組み、push のたびの再レビューと自動修正の組み合わせ
- 禁止: レビュースレッドへの対応に pstack の `babysit` / `get-pr-comments` を使うこと（A/B/C の返信と「返信のない解決の禁止」を守れないため）。CI の失敗や競合の解消には `pstack:fix-ci` / `pstack:fix-merge-conflicts` を使ってよい
- 必須: Claude を動かすワークフローではプロジェクトのプラグイン（pstack）を無効にする（`settings` の `enabledPlugins` を false、`PSTACK_SESSION_HOOK=off`）。PR 側の変更でレビューの手順を変えられないようにするため
- 優先順位: 安全（誤マージしない）＞ 自動化の範囲 ＞ コスト

## 6. 手順
1. 既定ブランチ・CLAUDE.md・CI・既存ワークフロー・所有者（Org/個人）を確認する
2. 4 の表のファイルを追加する（このリポジトリの `.github/` が参照実装）
3. actionlint で検査し、検査スクリプトは偽の API 応答で成功/失敗の両方を確認する
4. 初回設定（既定ブランチ、シークレットを Actions と Dependabot の両方に、Allow auto-merge、Actions による承認の許可、ルールセットの読み込み、ラベル）を手順書と PR 本文に書く
5. 実環境でしか確かめられない点を「未確認」として列挙する

## 7. 出力フォーマット
- PR 本文: 概要（PR 種別ごとの承認・マージ表）／変更内容／マージ後に必要な設定（番号付き）／設計上の判断／確認したこと／未確認の点
- リポジトリのルールに従い、PR・Issue の言語を合わせる（このリポジトリは日本語）

## 8. 出力前チェック
- [ ] 既定ブランチを確認し、全ワークフローの base 条件と `target-branch` がそれに合っている
- [ ] ルールセットを先に設定する警告と、保護の事前確認がある
- [ ] レビュー指示と承認の判定が、PR 側の書き換えで誘導できない
- [ ] 返信のない解決を許さない仕組み（review-threads）が必須チェックに入っている
- [ ] 未確認の点を隠していない

## 9. 次への引き継ぎ
- 初回設定が済んだら、実環境での動作確認（Claude Review の投稿者名、Dependabot の PR のレビュー・承認、github-actions の承認が承認数に数えられるか）を行う

## 10. 蓄積ノウハウ
（学びを追記する欄。形式: - [YYYY-MM-DD] 学び — 根拠）
- [2026-11-28] 既定ブランチの取り違えで事故が起きた — 既定は dev だったのに main 前提で組み、dev 向け PR に main を取り込んだ結果、保護の無い dev で依存更新が無条件に自動マージされ Rust 1.60 でビルド不能になった（ルールに昇格済み）
- [2026-11-28] ルールセット未設定のまま automerge ラベルを付けた PR が、16 秒で承認も CI も待たずにマージされた — 予約前の保護確認を追加（ルールに昇格済み）
- [2026-11-28] 別セッションの PR（#95）が dev から作られていて、マージ先は main なのに dev の壊れた依存更新を含んでいた — 他人の PR は「どこから作られたか」も確認する（ルールに昇格済み）
- [2026-11-28] Copilot コードレビューを使う場合の注意（GitHub Docs で確認）: Bot の PR のレビュー費用は Organization に直接請求、利用枠不足だと「unable to review」というレビューだけが投稿される、再レビューで解決済みの指摘を繰り返す、PR 側（head）の指示ファイルを読む — 費用を出せないため Claude Review に置き換えた
- [2026-11-28] WebFetch が「host not allowed」で失敗しても、環境に許可を足した後は curl で読めることがある — docs.github.com
- [2026-11-28] 前の PR に作業を足す前に、その PR がマージ済みでないか確認する — PR #75 は作成約 1 分後にマージされブランチが削除されていた
- [2026-11-28] Claude Review のジョブが成功なのにレビューが無いことがあった — `--allowedTools` の `Write(//tmp/**)` は照合されず（ファイルの許可は `Edit(パス)`）、下書きを書けない Claude が投稿を諦めても成功で終わっていた。ジョブの後で投稿を検査する。CI の `permission_denials_count` が 0 でなければ、同じ版の CLI と偽の `gh` で手元で再現して拒否の内容を確かめる
