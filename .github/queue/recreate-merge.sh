#!/usr/bin/env bash
# The merged tree of a merge queue batch, re-created in a gate job (queue.yml; D80, D96).
#
# The `merge` job merged the batch's heads onto the batch's base and recorded the heads, their
# order and the resulting tree. Every gate job runs on its own runner, so each one merges the
# same heads again, in the same order, with `git merge --no-ff`, and stops unless its tree is the
# recorded one: all gate jobs test one tree, the tree the report job lands.
#
# In the checkout of the batch's base, with:
#   MERGE          the merge job's outcome: {"merged": [n..], "heads": [sha..], "tree": sha, ..}
#   TOKEN          a read-only token, used for the fetches only
#   GITHUB_OUTPUT  gets `tree=<the tree re-created>`, before it is compared
#
# This step is the last one before pull request code is on disk. The workflow runs a copy of
# this file taken from the base before the merge, never the checkout's file, which the merge may
# rewrite; and all of it is one function, read completely before it runs.
set -euo pipefail

main() {
  local auth want n sha got count
  want=$(jq -r '.tree // empty' <<<"$MERGE")
  count=$(jq -r '(.merged | length) as $m | (.heads | length) as $h
    | if $m == $h and $m > 0 then $m else empty end' <<<"$MERGE")
  if [[ ! "$want" =~ ^[0-9a-f]{40}$ ]] || [ -z "$count" ]; then
    echo "::error::the merge outcome names no tree, or not one head per merged pull request"
    exit 1
  fi
  git config user.name "pathcraft merge queue"
  git config user.email "41898099+github-actions[bot]@users.noreply.github.com"
  auth="AUTHORIZATION: basic $(printf 'x-access-token:%s' "$TOKEN" | base64 -w0)"
  echo "::add-mask::$(printf 'x-access-token:%s' "$TOKEN" | base64 -w0)"
  while read -r n sha; do
    if [[ ! "$n" =~ ^[0-9]{1,10}$ ]] || [[ ! "$sha" =~ ^[0-9a-f]{40}$ ]]; then
      echo "::error::the merge outcome holds a pull request or head that is none"
      exit 1
    fi
    if ! git -c http.extraheader="$auth" fetch --no-tags --quiet origin "$sha"; then
      echo "::error::#$n: head $sha could not be fetched"
      exit 1
    fi
    if ! git merge --quiet --no-ff --no-edit -m "merge queue: #$n ($sha)" "$sha"; then
      echo "::error::#$n ($sha) did not merge here, though it merged in the merge job"
      exit 1
    fi
  done < <(jq -r '[.merged, .heads] | transpose[] | "\(.[0]) \(.[1])"' <<<"$MERGE")
  got=$(git rev-parse 'HEAD^{tree}')
  echo "tree=$got" >> "$GITHUB_OUTPUT"
  if [ "$got" != "$want" ]; then
    echo "::error::re-created tree $got, but the merge job recorded $want"
    exit 1
  fi
  echo "merged tree $got, as the merge job recorded"
}

main "$@"
exit 0
