#!/usr/bin/env bash
# マージ前の検査:
#   1. GitHub Copilot のレビューが投稿済みであること（レビュー前に自動マージされるのを防ぐ）
#   2. すべてのレビュースレッドに、最初のコメント以外の返信（対応 or 見送りの理由）があること
# スレッドが解決済みかどうかは、ルールセットの「会話の解決を必須にする」で GitHub が検査する。
set -euo pipefail
: "${REPO:?}" "${PR_NUMBER:?}"
owner=${REPO%/*}; name=${REPO#*/}

copilot_reviews=$(gh api "repos/$REPO/pulls/$PR_NUMBER/reviews" --paginate \
  --jq '[.[] | select((.user.login | test("copilot"; "i")) and ((.body // "") | test("unable to review"; "i") | not))] | length' \
  | awk '{s+=$1} END {print s+0}')
# 「Copilot was unable to review this pull request ...」（利用枠不足など）はレビューとして数えない
if [ "$copilot_reviews" -eq 0 ]; then
  echo "::error::GitHub Copilot のレビューがまだありません（レビュー投稿時にこのチェックは再実行されます）"
  echo "### GitHub Copilot のレビュー待ち" >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
  exit 1
fi
echo "GitHub Copilot のレビュー: ${copilot_reviews} 件"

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
