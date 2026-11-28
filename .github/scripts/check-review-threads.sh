#!/usr/bin/env bash
# PR のレビュースレッドのすべてに、最初のコメント以外の返信（対応 or 見送りの理由）があるかを検査する。
# スレッドが解決済みかどうかは、ルールセットの「会話の解決を必須にする」で GitHub が検査する。
set -euo pipefail
: "${REPO:?}" "${PR_NUMBER:?}"
owner=${REPO%/*}; name=${REPO#*/}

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
