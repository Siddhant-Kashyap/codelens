#!/usr/bin/env bash
# Tags a release, but only when master is really ready for it.
#
#   scripts/release.sh 0.3.0
#
# Run it after the release pull request (dev -> master) is merged. It checks
# that master on GitHub has this version in Cargo.toml and CHANGELOG.md, that
# CI passed on that commit, and that the tag doesn't exist yet; then it tags
# that exact commit and pushes the tag, which starts the release build.
set -euo pipefail

version=${1:?usage: scripts/release.sh VERSION (e.g. 0.3.0)}
version=${version#v}
tag="v$version"
fail() { echo "release: $*" >&2; exit 1; }

git fetch -q origin master --tags
commit=$(git rev-parse origin/master)

[ "$(git show "$commit:Cargo.toml" | sed -n 's/^version = "\(.*\)"/\1/p' | head -1)" = "$version" ] ||
  fail "master (${commit:0:7}) is not version $version in Cargo.toml. Is the release pull request merged?"
git show "$commit:CHANGELOG.md" | grep -q "^## \[$version\]" ||
  fail "CHANGELOG.md on master has no [$version] section"
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null || git ls-remote --exit-code --tags origin "$tag" >/dev/null; then
  fail "$tag already exists"
fi

# Every check on the commit must have passed (skipped ones are fine).
repo=$(gh repo view --json nameWithOwner -q .nameWithOwner)
bad=$(gh api "repos/$repo/commits/$commit/check-runs?per_page=100" \
  -q '.check_runs[] | select(.conclusion != "success" and .conclusion != "skipped" and .conclusion != "neutral") | "\(.name): \(.status) \(.conclusion // "")"')
[ -z "$bad" ] || fail "checks on master (${commit:0:7}) have not all passed:
$bad"

git tag -a "$tag" -m "codelens $version" "$commit"
git push -q origin "$tag"
echo "release: pushed $tag on ${commit:0:7}; the release build is starting:"
echo "  https://github.com/$repo/actions/workflows/release.yml"
