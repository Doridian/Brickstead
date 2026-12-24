#!/usr/bin/env bash
# The website's page of what's new, from CHANGELOG.md: web/changelog.sh
# What isn't out yet ("Next") is left out. With a VERSION it's only what's
# under that one, as it's written, for the release's notes; it fails if
# there's nothing.
#
# It reads no more of Markdown than CHANGELOG.md has: headings, paragraphs and
# lists with an item a line, and **bold** and `code` in them.
set -euo pipefail
cd "$(dirname "$0")"
if [ $# -gt 0 ]; then
  awk -v version="$1" '
    /^## / { on = $2 == version; next }
    on && (NF || said) { print; said = 1 }
    END { exit !said }
  ' ../CHANGELOG.md
  exit
fi
awk '
  function inline(s) {
    gsub(/&/, "\\&amp;", s); gsub(/</, "\\&lt;", s); gsub(/>/, "\\&gt;", s)
    while (match(s, /\*\*[^*]+\*\*/))
      s = substr(s, 1, RSTART - 1) "<strong>" substr(s, RSTART + 2, RLENGTH - 4) "</strong>" substr(s, RSTART + RLENGTH)
    while (match(s, /`[^`]+`/))
      s = substr(s, 1, RSTART - 1) "<code>" substr(s, RSTART + 1, RLENGTH - 2) "</code>" substr(s, RSTART + RLENGTH)
    return s
  }
  function unlist() { if (list) print "      </ul>"; list = 0 }
  function close_version() { unlist(); if (open) print "    </section>"; open = 0 }
  /^## / {
    close_version()
    skip = $2 == "Next"
    if (skip) next
    date = $3; gsub(/[()]/, "", date)
    print "    <section id=\"v" $2 "\">"
    print "      <h2>" $2 " <span><time>" date "</time></span></h2>"
    open = 1
    next
  }
  /^# / || skip { next }
  /^- / { if (!list) print "      <ul>"; list = 1; print "        <li>" inline(substr($0, 3)) "</li>"; next }
  NF { unlist(); print "      <p>" inline($0) "</p>" }
  END { close_version() }
' ../CHANGELOG.md > "${TMPDIR:-/tmp}/changelog.$$"
trap 'rm -f "${TMPDIR:-/tmp}/changelog.$$"' EXIT
sed -e "/@CHANGES@/{r ${TMPDIR:-/tmp}/changelog.$$" -e 'd}' changelog.html
