#!/bin/sh
# Install Corrode 3D.
#
#   curl -fsSL https://raw.githubusercontent.com/djynnius/corrode-3d/main/install.sh | sh
#
# Settings, all optional:
#   CORRODE_VERSION      release tag to install, for example v0.1.0 (default: latest)
#   CORRODE_INSTALL_DIR  where to put the programs (default: ~/.local/bin)
#   CORRODE_REPO         GitHub repository to download from
#   CORRODE_BASE_URL     download releases from this address instead of GitHub
set -eu

main() {
    repo=${CORRODE_REPO:-djynnius/corrode-3d}
    version=${CORRODE_VERSION:-latest}
    install_dir=${CORRODE_INSTALL_DIR:-$HOME/.local/bin}

    need uname
    need tar
    need mktemp

    target=$(detect_target)
    archive="corrode-$target.tar.gz"

    if [ -n "${CORRODE_BASE_URL:-}" ]; then
        base=$CORRODE_BASE_URL
    elif [ "$version" = latest ]; then
        base="https://github.com/$repo/releases/latest/download"
    else
        base="https://github.com/$repo/releases/download/$version"
    fi

    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT

    echo "Downloading $archive ($version)"
    fetch "$base/$archive" "$work/$archive"
    fetch "$base/SHA256SUMS" "$work/SHA256SUMS"

    verify "$work" "$archive"

    tar -xzf "$work/$archive" -C "$work"
    mkdir -p "$install_dir"
    for program in corrode corrode-view; do
        # Moved into place, as a program that is running cannot be written to.
        cp "$work/corrode-$target/$program" "$install_dir/.$program.new"
        chmod 755 "$install_dir/.$program.new"
        mv -f "$install_dir/.$program.new" "$install_dir/$program"
    done

    echo "Installed corrode and corrode-view to $install_dir"
    case ":$PATH:" in
        *":$install_dir:"*) ;;
        *)
            echo "Add it to your PATH to run them from anywhere:"
            echo "  export PATH=\"$install_dir:\$PATH\""
            ;;
    esac
    echo "Run 'corrode doctor' to check that this machine can render."
}

fail() {
    echo "install.sh: $1" >&2
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 || fail "'$1' is required but was not found"
}

detect_target() {
    os=$(uname -s)
    arch=$(uname -m)

    # Termux and other Android shells report Linux as the kernel.
    if [ "$(uname -o 2>/dev/null || true)" = Android ]; then
        fail "there is no command-line build for Android yet; install the APK from the releases page instead"
    fi

    case "$arch" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) fail "unsupported processor: $arch" ;;
    esac

    case "$os" in
        Linux) echo "$arch-unknown-linux-gnu" ;;
        Darwin) echo "$arch-apple-darwin" ;;
        *) fail "unsupported system: $os (on Windows, use install.ps1)" ;;
    esac
}

fetch() {
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$1" -o "$2" || fail "could not download $1"
    elif command -v wget >/dev/null 2>&1; then
        wget -q "$1" -O "$2" || fail "could not download $1"
    else
        fail "curl or wget is required"
    fi
}

verify() {
    expected=$(awk -v file="$2" '$2 == file || $2 == "*" file { print $1; exit }' "$1/SHA256SUMS")
    [ -n "$expected" ] || fail "$2 is not listed in SHA256SUMS"

    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$1/$2" | awk '{ print $1 }')
    elif command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 "$1/$2" | awk '{ print $1 }')
    else
        fail "sha256sum or shasum is required to check the download"
    fi

    [ "$expected" = "$actual" ] || fail "checksum mismatch for $2; the download may be corrupt"
}

# Run only once the whole script has arrived, so a cut-off download does nothing.
main "$@"
