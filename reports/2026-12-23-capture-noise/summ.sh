#!/usr/bin/env bash
# summ.sh TAG: over the runs wp-TAG-*.txt: how many distinct outcomes (by the hash lines), and the frames where the
# rays traced twice differ within a frame.
S="$(cd "$(dirname "$0")" && pwd)"; tag=$1
echo "$tag: outcomes (runs with the same hashes): $(md5sum "$S"/wp-$tag-*.txt | awk '{print $1}' | sort | uniq -c | awk '{print $1}' | sort -rn | tr '\n' ' ')"
python "$S/twice.py" "$S"/wp-$tag-*.txt | grep -v "differ at 0:" | sed 's/^/   /'
