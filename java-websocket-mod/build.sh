#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

mkdir -p target
classes=$(mktemp -d target/indev-websocket.XXXXXXXX)
trap 'rm -rf "$classes"' EXIT
javac --release 8 -encoding UTF-8 -cp originals/server-modloader-1.0.0.jar \
    -d "$classes" java-websocket-mod/src/indev/websocket/*.java
jar cf target/indev-websocket.jar -C java-websocket-mod mod.json -C "$classes" .
