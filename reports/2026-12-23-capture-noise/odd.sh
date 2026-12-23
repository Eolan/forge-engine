#!/usr/bin/env bash
# odd.sh TAG: each run of wp-TAG-* that differs from the batch's most common outcome: where it first parts.
S="$(cd "$(dirname "$0")" && pwd)"; tag=$1
maj=$(md5sum "$S"/wp-$tag-*.txt | awk '{print $1}' | sort | uniq -c | sort -rn | head -1 | awk '{print $2}')
ref=$(md5sum "$S"/wp-$tag-*.txt | grep "$maj" | head -1 | sed 's#.*\*##; s#^[0-9a-f]* *##')
for f in "$S"/wp-$tag-*.txt; do
  [ "$(md5sum "$f" | awk '{print $1}')" = "$maj" ] && continue
  echo "$(basename "$f" .txt): $(python "$S/firstdiff.py" "$ref" "$f" | head -2 | sed -E 's/line [0-9]+: //' | tr '\n' ';')"
done
