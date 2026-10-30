#!/usr/bin/env bash
# PostToolUse hook (.claude/settings.json): formats a Rust file after Claude Code edits it, so
# `cargo fmt --all --check` (the first gate of `cargo xtask ci`) never fails on an agent's edit.
# Reads the hook's JSON on stdin; needs no jq. Never blocks: a file that does not parse yet is
# left alone, and the gate reports it later.
set -u
input=$(cat)
file=$(printf '%s' "$input" | grep -o '"file_path" *: *"[^"]*"' | head -n 1 | sed 's/.*"\([^"]*\)"$/\1/')
case "$file" in
  *.rs) ;;
  *) exit 0 ;;
esac
cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
[ -f "$file" ] && rustfmt --quiet "$file" >/dev/null 2>&1
exit 0
