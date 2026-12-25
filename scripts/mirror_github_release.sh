#!/bin/sh
# Copy a release's files from GitHub, where they are built, signed and
# notarized (.github/workflows/release.yml), so that GitLab offers the same
# files instead of building its own.
#
# usage: mirror_github_release.sh TAG COMMIT DIRECTORY
#
# Waits for the GitHub release; WAIT_ATTEMPTS (default 20) and WAIT_SECONDS
# (default 30) set for how long. Fails, leaving DIRECTORY empty, if the
# release does not appear, lacks a file, or was made from another commit.
set -eu

tag=$1
commit=$2
dir=$3
repo=https://github.com/jkulesza/bibtui
files="linux-x86_64.tar.gz linux-x86_64.rpm macos-universal.tar.gz windows-x86_64.zip"

# An annotated tag is listed twice; the line ending in ^{} names its commit.
github_commit=$(git ls-remote "$repo" "refs/tags/$tag" "refs/tags/$tag^{}" | tail -n 1 | cut -f 1)
if [ "$github_commit" != "$commit" ]; then
    echo "$tag is ${github_commit:-missing} on GitHub but $commit here" >&2
    exit 1
fi

# GitHub publishes a release only once all its files are uploaded.
first=${files%% *}
attempt=1
until curl -fsSIL -o /dev/null "$repo/releases/download/$tag/bibtui-$tag-$first"; do
    if [ "$attempt" -ge "${WAIT_ATTEMPTS:-20}" ]; then
        echo "No $tag release on GitHub. Once it is there, retry this job." >&2
        exit 1
    fi
    attempt=$((attempt + 1))
    sleep "${WAIT_SECONDS:-30}"
done

mkdir -p "$dir"
trap 'rm -f "$dir"/bibtui-"$tag"-*' EXIT
for file in $files; do
    curl -fsSL --retry 3 -o "$dir/bibtui-$tag-$file" "$repo/releases/download/$tag/bibtui-$tag-$file"
done
trap - EXIT
