#!/usr/bin/env bash
# Builds the command line program for each target given and puts its packages in stage/:
# a .tar.gz (.zip on Windows), and on Linux a .deb and an .rpm too, which need cargo-deb and cargo-generate-rpm.
#
#   scripts/package-cli.sh x86_64-unknown-linux-musl
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
target_dir=$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
target_dir=${target_dir//\\\\/\/}
mkdir -p stage

for target in "$@"; do
  rustup target add "$target"
  cargo build --release --target "$target" --bin stdf-tools
  files=$(mktemp -d)
  cp LICENSE README.md "$files/"
  case "$target" in
    *-windows-*)
      cp "$target_dir/$target/release/stdf-tools.exe" "$files/"
      out="$PWD/stage/stdf-tools-cli-$version-windows-x64.zip"
      (cd "$files" && 7z a -bso0 "$(cygpath -w "$out")" stdf-tools.exe LICENSE README.md)
      ;;
    *)
      case "$target" in
        x86_64-unknown-linux-*) platform=linux-x86_64 ;;
        aarch64-unknown-linux-*) platform=linux-arm64 ;;
        aarch64-apple-darwin) platform=macos-apple-silicon ;;
        x86_64-apple-darwin) platform=macos-intel ;;
        *) echo "package-cli: no name for $target" >&2; exit 1 ;;
      esac
      name=stdf-tools-cli-$version-$platform
      cp "$target_dir/$target/release/stdf-tools" "$files/"
      tar -czf "stage/$name.tar.gz" -C "$files" stdf-tools LICENSE README.md
      if [[ $target == *-linux-* ]]; then
        cargo deb --no-build --no-strip --target "$target" --output "stage/$name.deb"
        cargo generate-rpm --target "$target" --target-dir "$target_dir" --output "stage/$name.rpm"
      fi
      ;;
  esac
  rm -rf "$files"
done
ls -l stage
