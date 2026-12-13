#!/bin/sh
set -eu

REPO="claydugo/chyron"
INSTALL_DIR="${CHYRON_INSTALL_DIR:-$HOME/.local/bin}"

fail() {
    printf 'chyron install: %s\n' "$1" >&2
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 || fail "missing required command '$1'"
}

detect_target() {
    os=$(uname -s)
    arch=$(uname -m)
    case "$os" in
        Linux) os_triple="unknown-linux-musl" ;;
        Darwin) os_triple="apple-darwin" ;;
        *) fail "unsupported OS '$os' (expected Linux or Darwin)" ;;
    esac
    case "$arch" in
        x86_64 | amd64) arch_triple="x86_64" ;;
        aarch64 | arm64) arch_triple="aarch64" ;;
        *) fail "unsupported architecture '$arch' (expected x86_64 or arm64)" ;;
    esac
    printf '%s-%s' "$arch_triple" "$os_triple"
}

fetch() {
    url="$1"
    destination="$2"
    if [ -n "${CHYRON_DOWNLOAD_BASE:-}" ]; then
        curl -fsSL "$url" -o "$destination"
    else
        curl --proto '=https' --tlsv1.2 -fsSL "$url" -o "$destination"
    fi
}

resolve_version() {
    if [ -n "${CHYRON_VERSION:-}" ]; then
        case "$CHYRON_VERSION" in
            v*) printf '%s' "$CHYRON_VERSION" ;;
            *) printf 'v%s' "$CHYRON_VERSION" ;;
        esac
        return
    fi
    latest_url="https://github.com/$REPO/releases/latest"
    effective_url=$(curl --proto '=https' --tlsv1.2 -fsSLI -o /dev/null -w '%{url_effective}' "$latest_url")
    case "$effective_url" in
        */releases/tag/*) tag=${effective_url##*/tag/} ;;
        *) fail "could not determine latest release tag from $latest_url" ;;
    esac
    [ -n "$tag" ] || fail "could not determine latest release tag from $latest_url"
    printf '%s' "$tag"
}

verify_checksum() {
    archive_file="$1"
    checksum_file="$2"
    expected=$(awk '{print $1}' "$checksum_file")
    [ -n "$expected" ] || fail "empty checksum file"
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$archive_file" | awk '{print $1}')
    elif command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 "$archive_file" | awk '{print $1}')
    else
        fail "missing sha256sum or shasum to verify download"
    fi
    [ "$actual" = "$expected" ] || fail "checksum mismatch for $archive_file"
}

need curl
need tar

target=$(detect_target)
version=$(resolve_version)
archive="chyron-${target}-${version}.tar.gz"
base_url="${CHYRON_DOWNLOAD_BASE:-https://github.com/$REPO/releases/download/$version}"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

printf 'Downloading %s...\n' "$archive"
fetch "$base_url/$archive" "$tmp/$archive"
fetch "$base_url/$archive.sha256" "$tmp/$archive.sha256"
verify_checksum "$tmp/$archive" "$tmp/$archive.sha256"

tar -xzf "$tmp/$archive" -C "$tmp"
[ -f "$tmp/chyron" ] || fail "archive did not contain chyron binary"

mkdir -p "$INSTALL_DIR"
cp "$tmp/chyron" "$INSTALL_DIR/chyron.tmp.$$"
chmod 755 "$INSTALL_DIR/chyron.tmp.$$"
mv "$INSTALL_DIR/chyron.tmp.$$" "$INSTALL_DIR/chyron"

printf 'Installed chyron %s to %s/chyron\n' "$version" "$INSTALL_DIR"
case ":${PATH:-}:" in
    *":$INSTALL_DIR:"*) ;;
    *) printf 'Add %s to your PATH, then run: chyron install\n' "$INSTALL_DIR" ;;
esac
