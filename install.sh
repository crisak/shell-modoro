#!/bin/sh
# Shell Modoro installer.
#
#   curl -fsSL https://raw.githubusercontent.com/crisak/shell-modoro/main/install.sh | sh
#
# Installs the latest release into ~/.local/bin after verifying its SHA-256
# checksum. Run it again to upgrade.
#
# Environment:
#   SHELL_MODORO_VERSION      Release to install, for example v0.1.0 (default: latest)
#   SHELL_MODORO_INSTALL_DIR  Directory for the executable (default: ~/.local/bin)
set -eu

REPO="crisak/shell-modoro"
BIN="shell-modoro"
INSTALL_DIR="${SHELL_MODORO_INSTALL_DIR:-$HOME/.local/bin}"

if [ -t 1 ]; then
    BOLD="$(printf '\033[1m')"
    GREEN="$(printf '\033[32m')"
    YELLOW="$(printf '\033[33m')"
    RED="$(printf '\033[31m')"
    RESET="$(printf '\033[0m')"
else
    BOLD="" GREEN="" YELLOW="" RED="" RESET=""
fi

log() { printf '%s==>%s %s\n' "$GREEN" "$RESET" "$1"; }
warn() { printf '%swarning:%s %s\n' "$YELLOW" "$RESET" "$1" >&2; }
err() {
    printf '%serror:%s %s\n' "$RED" "$RESET" "$1" >&2
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 ||
        err "'$1' is required but was not found. Install it, or download a release manually: https://github.com/$REPO/releases"
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{ print $1 }'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{ print $1 }'
    elif command -v openssl >/dev/null 2>&1; then
        openssl dgst -sha256 "$1" | awk '{ print $NF }'
    else
        err "SHA-256 verification needs sha256sum, shasum or openssl"
    fi
}

latest_tag() {
    # /releases/latest redirects to /releases/tag/<tag>; this avoids the API rate limit.
    url="$(curl -fsSL --retry 3 --connect-timeout 10 --max-time 20 \
        -o /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest")" ||
        err "could not reach github.com to find the latest release. Check your connection and try again."
    tag="${url##*/}"
    case "$tag" in
        v[0-9]*) printf '%s' "$tag" ;;
        *) err "could not determine the latest release (got '$url'). Set SHELL_MODORO_VERSION, for example v0.1.0." ;;
    esac
}

main() {
    printf '\n%sShell Modoro installer%s\n\n' "$BOLD" "$RESET"

    [ "$(uname -s)" = "Linux" ] ||
        err "unsupported system: $(uname -s). Shell Modoro releases are for Linux."
    case "$(uname -m)" in
        x86_64 | amd64) target="x86_64-unknown-linux-musl" ;;
        *) err "unsupported architecture: $(uname -m). Releases are built for x86-64 only." ;;
    esac

    need curl
    need tar
    need awk

    if [ -n "${SHELL_MODORO_VERSION:-}" ]; then
        tag="v${SHELL_MODORO_VERSION#v}"
    else
        log "looking up the latest release"
        tag="$(latest_tag)"
    fi

    case "$tag" in
        *[!v0-9.]*) err "invalid release version: $tag (expected vX.Y.Z)" ;;
    esac
    printf '%s\n' "$tag" | LC_ALL=C grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$' ||
        err "invalid release version: $tag (expected vX.Y.Z)"
    archive="$BIN-$tag-$target"
    base="https://github.com/$REPO/releases/download/$tag"
    work="$(mktemp -d)"
    staged=""
    trap 'rm -rf -- "$work"; if [ -n "$staged" ]; then rm -f -- "$staged"; fi' EXIT
    trap 'exit 1' HUP INT TERM

    log "downloading $tag for $target"
    curl -fsSL --retry 3 --connect-timeout 10 -o "$work/$archive.tar.gz" "$base/$archive.tar.gz" ||
        err "download failed: $base/$archive.tar.gz. Check that release $tag exists: https://github.com/$REPO/releases"
    curl -fsSL --retry 3 --connect-timeout 10 -o "$work/SHA256SUMS" "$base/SHA256SUMS" ||
        err "download failed: $base/SHA256SUMS"

    log "verifying checksum"
    expected="$(awk -v f="$archive.tar.gz" '$2 == f || $2 == "*" f { print $1; exit }' "$work/SHA256SUMS")"
    [ -n "$expected" ] || err "SHA256SUMS has no entry for $archive.tar.gz"
    [ "$(sha256_of "$work/$archive.tar.gz")" = "$expected" ] ||
        err "checksum mismatch for $archive.tar.gz. Nothing was installed."

    tar -xzf "$work/$archive.tar.gz" -C "$work" "$archive/$BIN" ||
        err "could not extract $archive/$BIN from the archive"

    [ -f "$work/$archive/$BIN" ] && [ ! -L "$work/$archive/$BIN" ] ||
        err "the archive does not contain a regular executable"
    chmod 755 "$work/$archive/$BIN"
    installed="$("$work/$archive/$BIN" --version)" ||
        err "the downloaded executable could not run"
    [ "$installed" = "shell-modoro ${tag#v}" ] ||
        err "expected shell-modoro ${tag#v}, got $installed"

    replacing=false
    if [ -f "$INSTALL_DIR/$BIN" ]; then
        replacing=true
    fi
    mkdir -p "$INSTALL_DIR" || err "could not create $INSTALL_DIR"
    staged="$(mktemp "$INSTALL_DIR/.$BIN.XXXXXXXX")"
    install -m 755 "$work/$archive/$BIN" "$staged" ||
        err "could not write to $INSTALL_DIR. Set SHELL_MODORO_INSTALL_DIR to a writable directory."
    mv -fT -- "$staged" "$INSTALL_DIR/$BIN"
    staged=""
    log "installed: $installed"
    log "location: $INSTALL_DIR/$BIN"

    case ":$PATH:" in
        *":$INSTALL_DIR:"*) ;;
        *)
            printf '\n'
            warn "$INSTALL_DIR is not in your PATH. Add it to your shell config:"
            printf '\n    export PATH="%s:$PATH"\n' "$INSTALL_DIR"
            ;;
    esac

    if [ "$replacing" = true ]; then
        printf '\nIf the background worker was running, restart it to use the new version:\n'
        printf '    %s daemon stop && %s daemon start\n' "$BIN" "$BIN"
    fi

    printf '\nRun %s%s%s to open the terminal interface.\n\n' "$BOLD" "$BIN" "$RESET"
}

main "$@"
