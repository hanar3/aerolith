#!/bin/sh
# Usage: tools/reference/vectors.sh aeron-all.jar sbe-all.jar
set -eu

repo=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM
java_cmd=java
if [ -n "${JAVA_HOME:-}" ]; then
    java_cmd="$JAVA_HOME/bin/java"
fi
fixtures="$repo/crates/codec/tests/fixtures"
schemas="$repo/crates/codec/schema"

"$java_cmd" --add-exports=java.base/jdk.internal.misc=ALL-UNNAMED -cp "$1" "$repo/tools/reference/CodecVectors.java" \
    "$schemas/aeron-archive-codecs.xml" "$schemas/aeron-archive-mark-codecs.xml" > "$work/java.tsv"
"$java_cmd" -Dsbe.target.language=C -Dsbe.output.dir="$work" -jar "$2" \
    "$schemas/aeron-archive-codecs.xml"
"${CC:-cc}" -std=c11 -O2 -I "$work/io_aeron_archive_codecs" \
    "$repo/tools/reference/codec_vectors.c" -o "$work/vectors"
"$work/vectors" > "$work/c.tsv"

if [ "${UPDATE_VECTORS:-0}" = 1 ]; then
    cp "$work/java.tsv" "$work/c.tsv" "$fixtures/"
else
    cmp "$work/java.tsv" "$fixtures/java.tsv"
    cmp "$work/c.tsv" "$fixtures/c.tsv"
fi
