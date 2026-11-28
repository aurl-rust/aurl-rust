#!/usr/bin/env bash
# 自動マージを予約してよいかを検査する。
# マージ先ブランチにルールセットで「承認 1 件以上」と「必須ステータスチェック」が
# 設定されていなければ失敗する（保護が無いと gh pr merge --auto は即座にマージするため）。
set -euo pipefail
: "${REPO:?}" "${BASE:?}"

rules=$(gh api "repos/$REPO/rules/branches/$BASE")
approvals=$(echo "$rules" | jq '[.[] | select(.type == "pull_request") | .parameters.required_approving_review_count] | max // 0')
checks=$(echo "$rules" | jq '[.[] | select(.type == "required_status_checks")] | length')

if [ "$approvals" -ge 1 ] && [ "$checks" -ge 1 ]; then
  echo "保護を確認: 必要な承認 ${approvals} 件、必須チェックのルール ${checks} 件"
  exit 0
fi
echo "::error::$BASE に承認必須（${approvals} 件）または必須チェック（${checks} 件）のルールがないため、自動マージを予約しません"
exit 1
