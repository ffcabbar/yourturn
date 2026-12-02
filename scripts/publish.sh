#!/bin/bash
# Publishes the version in Cargo.toml to npm and crates.io, from this machine.
#
# The binaries are not built here: they are downloaded from the Release
# workflow run of the matching tag on GitHub, so what gets published is what
# CI built from the tagged commit. You approve each upload with two-factor
# authentication in the browser.
#
# It skips whatever is already published, so it is safe to run again.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)
tag="v$version"
echo "Publishing yourturn $version"

# The tree must be exactly the tagged commit.
if [ -n "$(git status --porcelain)" ]; then
  echo "error: uncommitted changes; publish from a clean checkout of $tag" >&2
  exit 1
fi
if [ "$(git rev-parse HEAD)" != "$(git rev-parse "$tag^{commit}" 2>/dev/null)" ]; then
  echo "error: HEAD is not $tag. Run: git fetch --tags && git checkout $tag" >&2
  exit 1
fi

# Find the successful Release run for this tag and download what it built.
run=$(gh run list --workflow release.yml --branch "$tag" --status success \
  --limit 1 --json databaseId --jq '.[0].databaseId')
if [ -z "$run" ] || [ "$run" = "null" ]; then
  echo "error: no successful Release run for $tag yet. Check the Actions tab." >&2
  exit 1
fi
echo "Using binaries from Release run $run"
rm -rf dist
gh run download "$run" --dir dist-download
mkdir -p dist
cp -R dist-download/*/* dist/
rm -rf dist-download

# Downloads can lose the executable bit, and npm would then install a binary
# nobody can run.
chmod 755 dist/npm/*/bin/yourturn
for package in dist/npm/*/; do
  packaged=$(node -p "require('./${package}package.json').version")
  if [ "$packaged" != "$version" ]; then
    echo "error: ${package} is version $packaged, expected $version" >&2
    exit 1
  fi
done

npm whoami >/dev/null 2>&1 || npm login

publish_npm() {
  local dir=$1 name
  name=$(node -p "require('./$dir/package.json').name")
  if npm view "$name@$version" version >/dev/null 2>&1; then
    echo "== $name@$version is already on npm, skipping"
  else
    echo "== publishing $name@$version"
    npm publish "./$dir" --access public
  fi
}

# Platform packages first, so the main package never points at binaries that
# are not there yet.
for package in dist/npm/*/; do publish_npm "${package%/}"; done
node npm/scripts/set-version.mjs >/dev/null
git checkout -- npm/yourturn/package.json 2>/dev/null || true
publish_npm npm/yourturn

if curl -fsS -A "yourturn-release" "https://crates.io/api/v1/crates/yourturn/$version" >/dev/null 2>&1; then
  echo "== yourturn $version is already on crates.io, skipping"
else
  echo "== publishing yourturn $version to crates.io"
  cargo publish --locked
fi

echo
echo "Done:"
echo "  https://www.npmjs.com/package/yourturn"
echo "  https://crates.io/crates/yourturn"
