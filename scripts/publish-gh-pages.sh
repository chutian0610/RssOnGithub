#!/usr/bin/env bash

set -euo pipefail

usage() {
  printf 'Usage: %s --source-dir DIR --remote-url URL --branch NAME --commit-message MESSAGE --cname-file FILE [--credential-helper HELPER]\n' "$0" >&2
}

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

source_dir=""
remote_url=""
branch=""
commit_message=""
cname_file=""
credential_helper=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --source-dir|--remote-url|--branch|--commit-message|--cname-file|--credential-helper)
      option="$1"
      [[ $# -ge 2 ]] || usage
      value="$2"
      shift 2
      case "$option" in
        --source-dir) source_dir="$value" ;;
        --remote-url) remote_url="$value" ;;
        --branch) branch="$value" ;;
        --commit-message) commit_message="$value" ;;
        --cname-file) cname_file="$value" ;;
        --credential-helper) credential_helper="$value" ;;
      esac
      ;;
    --help)
      usage
      exit 0
      ;;
    *)
      usage
      exit 2
      ;;
  esac
done

command -v git >/dev/null 2>&1 || fail "git is required"

# Keep local Git telemetry from writing into this disposable repository after push.
export GIT_CONFIG_COUNT=1
export GIT_CONFIG_KEY_0='trace2.eventTarget'
export GIT_CONFIG_VALUE_0='off'

[[ -n "$source_dir" ]] || usage
[[ -n "$remote_url" ]] || usage
[[ -n "$branch" ]] || usage
[[ -n "$commit_message" ]] || usage
[[ -n "$cname_file" ]] || usage
[[ -d "$source_dir" ]] || fail "source directory does not exist: $source_dir"
[[ -s "$source_dir/index.html" ]] || fail "source directory has no index.html"
[[ -s "$cname_file" ]] || fail "CNAME file is empty or missing: $cname_file"

temp_root="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"
publish_dir=$(mktemp -d "$temp_root/rssongithub-gh-pages.XXXXXX")
trap 'rm -rf "$publish_dir"' EXIT

cp -a "$source_dir"/. "$publish_dir"/
cp "$cname_file" "$publish_dir/CNAME"
touch "$publish_dir/.nojekyll"

git -C "$publish_dir" init --template= --initial-branch="$branch"
git -C "$publish_dir" config user.name 'github-actions[bot]'
git -C "$publish_dir" config user.email '41898282+github-actions[bot]@users.noreply.github.com'
git -C "$publish_dir" config commit.gpgsign false
git -C "$publish_dir" remote add origin "$remote_url"
git -C "$publish_dir" add --all
git -C "$publish_dir" commit -m "$commit_message"

if [[ -n "$credential_helper" ]]; then
  git -C "$publish_dir" -c "credential.helper=$credential_helper" \
    push --force origin "$branch:refs/heads/$branch"
else
  git -C "$publish_dir" push --force origin "$branch:refs/heads/$branch"
fi
