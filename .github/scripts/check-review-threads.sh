#!/usr/bin/env bash
# マージ前の検査:
#   1. Claude Review のレビューが投稿済みであること（レビュー前に自動マージされるのを防ぐ）
#   2. すべてのレビュースレッドに、最初のコメント以外の返信（対応 or 見送りの理由）があること
# スレッドが解決済みかどうかは、ルールセットの「会話の解決を必須にする」で GitHub が検査する。
set -euo pipefail
: "${REPO:?}" "${PR_NUMBER:?}"
owner=${REPO%/*}; name=${REPO#*/}

# Claude Review が投稿するレビューは、本文に目印 <!-- claude-review verdict=... --> を含む
claude_reviews=$(gh api "repos/$REPO/pulls/$PR_NUMBER/reviews" --paginate \
  --jq '[.[] | select(.user.type == "Bot" and (.user.login | test("claude"; "i")) and ((.body // "") | contains("<!-- claude-review verdict=")))] | length' \
  | awk '{s+=$1} END {print s+0}')
if [ "$claude_reviews" -eq 0 ]; then
  echo "::error::Claude のレビューがまだありません（レビュー投稿時にこのチェックは再実行されます）"
  echo "### Claude のレビュー待ち" >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
  exit 1
fi
echo "Claude のレビュー: ${claude_reviews} 件"

result=$(gh api graphql -f owner="$owner" -f name="$name" -F number="$PR_NUMBER" -f query='
query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      reviewThreads(first: 100) {
        nodes {
          isResolved
          path
          line
          comments(first: 1) { totalCount nodes { url author { login } } }
        }
      }
    }
  }
}')

missing=$(echo "$result" | jq -r '
  .data.repository.pullRequest.reviewThreads.nodes[]
  | select(.comments.totalCount < 2)
  | "- \(.path):\(.line // "-") \(.comments.nodes[0].url)"')

total=$(echo "$result" | jq '.data.repository.pullRequest.reviewThreads.nodes | length')
if [ -n "$missing" ]; then
  echo "::error::返信（対応内容または見送りの理由）がないレビュースレッドがあります"
  echo "$missing"
  {
    echo "### 未返信のレビュースレッド"
    echo "$missing"
  } >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
  exit 1
fi
echo "レビュースレッド ${total} 件すべてに返信があります"
