#!/usr/bin/env bash
# Claude Code はレビューを投稿できないまま終了しても成功を返す: https://github.com/aurl-rust/aurl-rust/actions/runs/46152122898
set -euo pipefail
: "${REPO:?}" "${PR_NUMBER:?}" "${HEAD_SHA:?}"

count=$(gh api "repos/$REPO/pulls/$PR_NUMBER/reviews" --paginate \
  --jq '.[] | select(.user.type == "Bot" and (.user.login | test("claude"; "i")) and .commit_id == env.HEAD_SHA and ((.body // "") | contains("<!-- claude-review verdict="))) | .id' \
  | awk 'END {print NR}')

case "${1:-}" in
  count)
    echo "$count"
    ;;
  verify)
    before=${2:?}
    if [ "$count" -le "$before" ]; then
      echo "::error::Claude Review のレビューが $HEAD_SHA に投稿されませんでした（ワークフローを変更する PR では claude-code-action がレビューを省略します。それ以外はジョブを再実行するか re-review ラベルを付けてください）"
      echo "### Claude のレビューが投稿されていません" >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
      exit 1
    fi
    echo "Claude のレビューが投稿されました（$HEAD_SHA に $count 件）"
    ;;
  *)
    echo "usage: $0 count | verify <before>" >&2
    exit 2
    ;;
esac
