#!/bin/sh
# Warlock Toolchain one-command installer.
# Downloads the matching GitHub Release bundle, verifies its SHA-256 digest
# against SHA256SUMS.txt, and runs the bundled install.py.
set -eu

REPO="${WARLOCK_REPO:-Lokee86/warlock-toolchain}"
VERSION="${WARLOCK_VERSION:-latest}"
BASE_URL=""
BIN_DIR=""
ADAPTERS_DIR=""
MAN_DIR=""
COMPONENTS=""
SKIP_SKILLS=0
SKIP_MAN=0
DRY_RUN=0

usage() {
    cat <<'EOF'
Usage: install.sh [--version <VER>] [--repo <OWNER/REPO>] [--base-url <URL>]
                  [--bin-dir <DIR>] [--adapters-dir <DIR>] [--man-dir <DIR>]
                  [--component <NAME>]... [--skip-skills] [--skip-man] [--dry-run] [--help]
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --version) VERSION="${2:?missing value for --version}"; shift 2 ;;
        --repo) REPO="${2:?missing value for --repo}"; shift 2 ;;
        --base-url) BASE_URL="${2:?missing value for --base-url}"; shift 2 ;;
        --bin-dir) BIN_DIR="${2:?missing value for --bin-dir}"; shift 2 ;;
        --adapters-dir) ADAPTERS_DIR="${2:?missing value for --adapters-dir}"; shift 2 ;;
        --man-dir) MAN_DIR="${2:?missing value for --man-dir}"; shift 2 ;;
        --component) COMPONENTS="${COMPONENTS} ${2:?missing value for --component}"; shift 2 ;;
        --skip-skills) SKIP_SKILLS=1; shift ;;
        --skip-man) SKIP_MAN=1; shift ;;
        --dry-run) DRY_RUN=1; shift ;;
        --help|-h) usage; exit 0 ;;
        *) echo "install.sh: unknown option $1" >&2; usage >&2; exit 2 ;;
    esac
done

case "$BASE_URL" in
    ""|https://*|http://127.0.0.1|http://127.0.0.1:*|http://127.0.0.1/*|http://localhost|http://localhost:*|http://localhost/*|http://\[::1\]|http://\[::1\]:*|http://\[::1\]/*) ;;
    http://*)
        echo "install.sh: refusing insecure --base-url $BASE_URL (only https:// or loopback http://)" >&2
        exit 1 ;;
    *)
        echo "install.sh: --base-url must be an http(s) URL" >&2
        exit 1 ;;
esac

detect_target() {
    case "$(uname -s)" in
        Linux)
            case "$(uname -m)" in
                x86_64|amd64) echo "linux-x86_64" ;;
                *) return 1 ;;
            esac ;;
        Darwin)
            case "$(uname -m)" in
                arm64|aarch64) echo "darwin-aarch64" ;;
                x86_64|amd64) echo "darwin-x86_64" ;;
                *) return 1 ;;
            esac ;;
        *) return 1 ;;
    esac
}

TARGET="$(detect_target)" || {
    echo "install.sh: unsupported platform $(uname -s)/$(uname -m)" >&2
    exit 1
}

fetch() {
    url="$1"; dest="$2"
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$url" -o "$dest"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$dest" "$url"
    else
        echo "install.sh: curl or wget is required" >&2
        return 1
    fi
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d' ' -f1
    else
        python3 -c "import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],'rb').read()).hexdigest())" "$1"
    fi
}

if [ "$VERSION" = "latest" ]; then
    release="$(fetch "https://api.github.com/repos/${REPO}/releases/latest" /dev/stdout)" || {
        echo "install.sh: cannot resolve latest release for ${REPO}" >&2
        exit 1
    }
    VERSION="$(printf '%s' "$release" | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"v\{0,1\}\([^"]*\)".*/\1/p' | head -n1)"
    [ -n "$VERSION" ] || {
        echo "install.sh: cannot parse latest release tag" >&2
        exit 1
    }
fi

case "$VERSION" in
    0.[0-7].*) PREFIX=lexicon-arcana ;;
    *) PREFIX=warlock ;;
esac
ARCHIVE="${PREFIX}-bundle-${VERSION}-${TARGET}.zip"
if [ -n "$BASE_URL" ]; then
    BASE="${BASE_URL%/}"
else
    BASE="https://github.com/${REPO}/releases/download/v${VERSION}"
fi

if [ "$DRY_RUN" -eq 1 ]; then
    echo "target:    ${TARGET}"
    echo "version:   ${VERSION}"
    echo "archive:   ${BASE}/${ARCHIVE}"
    echo "checksums: ${BASE}/SHA256SUMS.txt"
    exit 0
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

echo "install.sh: downloading ${ARCHIVE}"
fetch "${BASE}/${ARCHIVE}" "${WORK}/${ARCHIVE}"
fetch "${BASE}/SHA256SUMS.txt" "${WORK}/SHA256SUMS.txt"

EXPECTED="$(awk -v name="$ARCHIVE" '{n=$2; sub(/^\*/, "", n); if (n == name) print tolower($1)}' "${WORK}/SHA256SUMS.txt")"
[ -n "$EXPECTED" ] || {
    echo "install.sh: no SHA256SUMS.txt entry for ${ARCHIVE}" >&2
    exit 1
}
ACTUAL="$(sha256_of "${WORK}/${ARCHIVE}" | tr '[:upper:]' '[:lower:]')"
[ "$ACTUAL" = "$EXPECTED" ] || {
    echo "install.sh: checksum mismatch for ${ARCHIVE}" >&2
    echo "  expected ${EXPECTED}" >&2
    echo "  actual   ${ACTUAL}" >&2
    exit 1
}

if command -v unzip >/dev/null 2>&1; then
    unzip -q "${WORK}/${ARCHIVE}" -d "${WORK}/unpacked"
else
    python3 -m zipfile -e "${WORK}/${ARCHIVE}" "${WORK}/unpacked"
fi

set -- "python3" "${WORK}/unpacked/install.py" "--source" "${WORK}/unpacked"
[ -n "$BIN_DIR" ] && set -- "$@" "--bin-dir" "$BIN_DIR"
[ -n "$ADAPTERS_DIR" ] && set -- "$@" "--adapters-dir" "$ADAPTERS_DIR"
[ -n "$MAN_DIR" ] && set -- "$@" "--man-dir" "$MAN_DIR"
[ "$SKIP_SKILLS" -eq 1 ] && set -- "$@" "--skip-skills"
[ "$SKIP_MAN" -eq 1 ] && set -- "$@" "--skip-man"
for component in $COMPONENTS; do
    set -- "$@" "--component" "$component"
done
"$@"

cat <<EOF

Next steps:
  warlock-mcp doctor
  warlock-mcp init --client <client> --repo <path>
EOF
