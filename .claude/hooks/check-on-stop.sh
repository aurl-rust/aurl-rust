#!/usr/bin/env bash
# Stop: Rust コードに変更があれば fmt --check と clippy を実行し、失敗したら Claude に修正させる
input=$(cat)
# 直前の Stop フックで既に差し戻している場合は無限ループを避ける
if printf '%s' "$input" | grep -qE '"stop_hook_active" *: *true'; then
  exit 0
fi
cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
# Rust ソース・Cargo 設定に未コミットの変更がなければ何もしない
if [ -z "$(git status --porcelain -- '*.rs' Cargo.toml Cargo.lock rust-toolchain.toml 2>/dev/null)" ]; then
  exit 0
fi
if ! out=$(cargo fmt --check 2>&1); then
  echo "cargo fmt --check が失敗しました。cargo fmt を実行してください:" >&2
  echo "$out" | head -40 >&2
  exit 2
fi
if ! out=$(cargo clippy -- -D warnings 2>&1); then
  echo "cargo clippy -- -D warnings が失敗しました。警告を修正してください:" >&2
  echo "$out" | grep -E -A6 '^(error|warning)' | head -80 >&2
  exit 2
fi
exit 0
