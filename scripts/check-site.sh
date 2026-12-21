#!/bin/bash
# Guards the download buttons of the website: a click must start a download, never open another page.
set -euo pipefail
cd "$(dirname "$0")/.."
f=site/index.html
BASE=https://github.com/acierto/olifant/releases/latest/download/
fail=0
# Every download button links to a stable file name on the latest release.
while read -r href; do
  case "$href" in "$BASE"*) ;; *) echo "download button with a wrong link: $href"; fail=1 ;; esac
done < <(grep -o '<a [^>]*data-\(dl\|auto\)[^>]*>' $f | sed -E 's/.* href="([^"]*)".*/\1/')
n=$(grep -o '<a [^>]*data-\(dl\|auto\)[^>]*>' $f | wc -l | tr -d ' ')
[ "$n" -ge 7 ] || { echo "expected at least 7 download buttons, found $n"; fail=1; }
# The script may not look anything up or navigate.
if grep -q "api.github.com" $f; then echo "the page must not call the GitHub API for downloads"; fail=1; fi
if grep -q '<a href="#install" class="btn' $f; then echo "a Download button scrolls to #install instead of downloading"; fail=1; fi
exit $fail
