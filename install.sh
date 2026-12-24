#!/bin/sh
# Lekha installer for Linux, macOS and Git Bash on Windows.
#
#   curl -fsSL https://raw.githubusercontent.com/siraxuth/Lekha/main/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/siraxuth/Lekha/main/install.sh | sh -s -- --remove
#
# Installs for the current user; notes and settings are never touched. Root is used only
# if the ALSA sound library is missing, and the command is shown first.
# Settings: LEKHA_VERSION=0.2.0 picks a version, LEKHA_BUILD=1 builds from source.
set -eu

REPO=siraxuth/Lekha
SITE=${LEKHA_SITE:-https://github.com/$REPO/releases}
RAW=${LEKHA_RAW:-https://raw.githubusercontent.com/$REPO}

say() { printf '\033[1;36m==>\033[0m %s\n' "$*"; }
die() { printf '\033[1;31mError:\033[0m %s\n' "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

get() { # url file
    if have curl; then curl -fsSL --retry 3 "$1" -o "$2"
    elif have wget; then wget -qO "$2" "$1"
    else die "curl or wget is needed"; fi
}

hash_of() {
    if have sha256sum; then sha256sum "$1" | cut -d' ' -f1
    elif have shasum; then shasum -a 256 "$1" | cut -d' ' -f1
    else openssl dgst -sha256 "$1" | sed 's/.*= *//'; fi
}

# Download a release file and compare it with the published list of hashes.
fetch() { # name
    get "$files/$1" "$tmp/$1" || return 1
    want=$(sed -n "s/^\([0-9a-f]\{64\}\)  $1\$/\1/p" "$tmp/SHA256SUMS")
    [ -n "$want" ] || return 1
    [ "$(hash_of "$tmp/$1")" = "$want" ] || die "$1 is damaged; please try again"
}

root() {
    if [ "$(id -u)" = 0 ]; then "$@"
    elif have sudo; then say "sudo $*"; sudo "$@"
    elif have doas; then say "doas $*"; doas "$@"
    else return 1; fi
}

add_alsa() {
    say "Adding the ALSA sound library"
    if have pacman; then root pacman -S --needed --noconfirm alsa-lib
    elif have apt-get; then root apt-get update -qq && { root apt-get install -y libasound2t64 || root apt-get install -y libasound2; }
    elif have dnf; then root dnf install -y alsa-lib
    elif have yum; then root yum install -y alsa-lib
    elif have zypper; then root zypper --non-interactive install libasound2
    elif have xbps-install; then root xbps-install -Sy alsa-lib
    elif have eopkg; then root eopkg install -y alsa-lib
    else return 1; fi
}

build() {
    have cargo || die "$1 Install Rust from https://rustup.rs and run this again to build Lekha here."
    say "$1 Building from source; this takes some minutes."
    set -- --locked --git "https://github.com/$REPO" --root "$tmp/built"
    [ -z "${LEKHA_VERSION:-}" ] || set -- "$@" --tag "v$LEKHA_VERSION"
    cargo install "$@" lekha || die "The build failed. It needs a C compiler, pkg-config, and the ALSA, Wayland and xkbcommon headers."
    program=$tmp/built/bin/lekha
}

linux() {
    bin=$HOME/.local/bin
    data=${XDG_DATA_HOME:-$HOME/.local/share}
    if [ "$remove" = 1 ]; then
        rm -f "$bin/lekha" "$data/applications/lekha.desktop" "$data/mime/packages/lekha.xml" \
            "$data/icons/hicolor/scalable/apps/lekha.svg" "$data/icons/hicolor/256x256/apps/lekha.png"
        refresh
        say "Lekha is removed. Your notes are still where they were."
        return
    fi
    program=$tmp/lekha-linux-$arch
    if [ -n "${LEKHA_BUILD:-}" ]; then
        build "As asked."
    elif [ -z "$version" ]; then
        build "No ready-made program has been published yet."
    elif ! fetch "lekha-linux-$arch"; then
        build "There is no ready-made program for $arch."
    else
        chmod +x "$program"
        if ! out=$("$program" --version 2>&1); then
            case $out in *libasound*) add_alsa || true ;; esac
            "$program" --version >/dev/null 2>&1 || build "The ready-made program does not run on this system."
        fi
    fi
    ref=main; [ -z "$version" ] || ref=v$version
    for f in packaging/lekha.desktop packaging/lekha.xml assets/icon.svg assets/icon-256.png; do
        get "$RAW/$ref/$f" "$tmp/${f##*/}" || die "could not download $f"
    done
    mkdir -p "$bin" "$data/applications" "$data/mime/packages" "$data/icons/hicolor/scalable/apps" "$data/icons/hicolor/256x256/apps"
    # Copy next to the old program, then swap, so a running copy is not disturbed.
    cp "$program" "$bin/.lekha.new" && chmod 755 "$bin/.lekha.new" && mv -f "$bin/.lekha.new" "$bin/lekha"
    sed "s|^Exec=lekha|Exec=$bin/lekha|" "$tmp/lekha.desktop" > "$data/applications/lekha.desktop"
    cp "$tmp/lekha.xml" "$data/mime/packages/lekha.xml"
    cp "$tmp/icon.svg" "$data/icons/hicolor/scalable/apps/lekha.svg"
    cp "$tmp/icon-256.png" "$data/icons/hicolor/256x256/apps/lekha.png"
    refresh
    say "$("$bin/lekha" --version) is installed. Open Lekha from your applications menu, or run: $bin/lekha"
}

refresh() {
    update-desktop-database -q "$data/applications" 2>/dev/null || true
    update-mime-database "$data/mime" 2>/dev/null || true
    gtk-update-icon-cache -qtf "$data/icons/hicolor" 2>/dev/null || true
}

macos() {
    app=$HOME/Applications/Lekha.app
    if [ "$remove" = 1 ]; then
        rm -rf "$app"
        say "Lekha is removed. Your notes are still where they were."
        return
    fi
    [ -n "$version" ] || die "No ready-made program has been published yet."
    fetch "Lekha-macos-$arch.zip" || die "There is no ready-made program for this Mac ($arch)."
    ditto -x -k "$tmp/Lekha-macos-$arch.zip" "$tmp/app"
    "$tmp/app/Lekha.app/Contents/MacOS/lekha" --version >/dev/null || die "the program does not start on this Mac"
    mkdir -p "$HOME/Applications"
    rm -rf "$app"
    mv "$tmp/app/Lekha.app" "$app"
    say "Lekha $version is installed in $app"
    open "$app" 2>/dev/null || true
}

main() {
    remove=0
    case ${1:-} in
        '') ;;
        --remove) remove=1 ;;
        *) die "unknown option $1 (only --remove is known)" ;;
    esac
    case $(uname -m) in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) arch=$(uname -m) ;;
    esac
    os=$(uname -s)
    case $os in
        MINGW* | MSYS* | CYGWIN*)
            [ "$remove" = 0 ] || export LEKHA_REMOVE=1
            exec powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "irm $RAW/main/install.ps1 | iex" ;;
    esac
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' HUP INT TERM
    version=
    if [ "$remove" = 0 ] && [ -z "${LEKHA_BUILD:-}" ]; then
        files=$SITE/latest/download
        [ -z "${LEKHA_VERSION:-}" ] || files=$SITE/download/v$LEKHA_VERSION
        say "Looking for Lekha for $os $arch"
        if get "$files/SHA256SUMS" "$tmp/SHA256SUMS" 2>/dev/null; then
            version=$(sed -n '1s/^# lekha //p' "$tmp/SHA256SUMS")
            [ -n "$version" ] || die "the release list could not be read"
        fi
    fi
    case $os in
        Linux) linux ;;
        Darwin) macos ;;
        *) die "$os is not supported" ;;
    esac
}

# Last line: a download that breaks off half way runs nothing.
main "$@"
