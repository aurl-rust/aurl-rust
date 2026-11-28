#!/usr/bin/env bash
# PostToolUse: .rs ファイルが編集されたら cargo fmt を実行する
input=$(cat)
if printf '%s' "$input" | grep -qE '"file_path" *: *"[^"]*\.rs"'; then
  cd "${CLAUDE_PROJECT_DIR:-.}" && cargo fmt >/dev/null 2>&1
fi
exit 0
