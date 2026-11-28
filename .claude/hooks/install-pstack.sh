#!/usr/bin/env bash
# SessionStart: pstack プラグインが未インストールなら入れる (失敗してもセッションは止めない)
[ "${CLAUDE_CODE_REMOTE:-}" = "true" ] || exit 0
command -v claude >/dev/null 2>&1 || exit 0
cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
if ! claude plugin list 2>/dev/null | grep -q 'pstack@pstack-claude'; then
  claude plugin marketplace add michael-denyer/pstack-claude >&2 || true
  claude plugin install pstack@pstack-claude --scope project >&2 || true
fi
exit 0
