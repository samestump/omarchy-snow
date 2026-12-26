#!/bin/sh
# Build and install the plugin; the shell reloads it by itself.
set -e
cd "$(dirname "$0")"
cargo build --release
dir=~/.config/omarchy/plugins/user.snow
mkdir -p "$dir"
install -m 755 target/release/omarchy-snow "$dir/omarchy-snow"
install -m 644 plugin/manifest.json plugin/Service.qml plugin/Tune.qml "$dir/"
