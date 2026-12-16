#!/bin/sh
# Installs the stdf-tools command line program on Linux or macOS, from the latest release.
#
#   curl -fsSL https://raw.githubusercontent.com/wafertools/stdf-tools/main/scripts/install.sh | sh
#
# It is put in ~/.local/bin. INSTALL_DIR chooses another folder, and STDF_TOOLS_VERSION (such as 0.2.0) another release.
# STDF_TOOLS_URL takes the files from another place, such as a copy on your own server.
set -eu

repo=https://github.com/wafertools/stdf-tools
die() { echo "install: $*" >&2; exit 1; }

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) platform=linux-x86_64 ;;
  Linux-aarch64 | Linux-arm64) platform=linux-arm64 ;;
  Darwin-arm64) platform=macos-apple-silicon ;;
  Darwin-x86_64) platform=macos-intel ;;
  *) die "there is no build for $(uname -s) on $(uname -m); build it with: cargo install --git $repo" ;;
esac

version=${STDF_TOOLS_VERSION:-}
if [ -z "$version" ]; then
  # The "latest" address redirects to the release's tag.
  latest=$(curl -fsSL -o /dev/null -w '%{url_effective}' "$repo/releases/latest") || die "cannot reach $repo"
  version=${latest##*/v}
fi
base=${STDF_TOOLS_URL:-$repo/releases/download/v$version}
file=stdf-tools-cli-$version-$platform.tar.gz

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL -o "$tmp/$file" "$base/$file" || die "cannot download $base/$file"
curl -fsSL -o "$tmp/SHA256SUMS" "$base/SHA256SUMS" || die "cannot download $base/SHA256SUMS"

want=$(awk -v f="$file" '$2 == f { print $1 }' "$tmp/SHA256SUMS")
if command -v sha256sum >/dev/null; then got=$(sha256sum "$tmp/$file"); else got=$(shasum -a 256 "$tmp/$file"); fi
[ -n "$want" ] && [ "${got%% *}" = "$want" ] || die "the download does not match its checksum; nothing was installed"

dir=${INSTALL_DIR:-$HOME/.local/bin}
mkdir -p "$dir"
tar -xzf "$tmp/$file" -C "$tmp"
install -m 755 "$tmp/stdf-tools" "$dir/stdf-tools"
echo "stdf-tools $version is in $dir"
case ":$PATH:" in
  *":$dir:"*) ;;
  *) echo "Add $dir to your PATH to run it as stdf-tools." ;;
esac
