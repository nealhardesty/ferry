#!/bin/bash
# Makes the fixture vaults in this folder with the official Cryptomator
# command-line tool (github.com/cryptomator/cli), which carries the same
# libraries as the desktop app. Run through `make vault-fixtures`.
#
# The tool is never committed. Point CRYPTOMATOR_CLI at its executable:
#   CRYPTOMATOR_CLI=/path/to/cryptomator-cli.app/Contents/MacOS/cryptomator-cli
#
# How it works: `create` makes an empty vault; `unlock` with the fallback
# WebDAV mounter serves the unlocked vault on the loopback address without
# mounting anything, and curl puts the sample files through that server.
# Every byte under d/ is therefore written by Cryptomator's own code.
#
# The tool has no option for the older cipher choice, AES-CTR with HMAC.
# For that fixture this script replaces vault.cryptomator with a token that
# says SIV_CTRMAC, signed with the vault's own keys. It gets the keys with
# OpenSSL (scrypt, RFC 3394 unwrap) and signs with OpenSSL (HMAC-SHA256),
# so nothing of Ferry's is involved in making a fixture. The official tool
# then opens the vault and writes every file with that cipher.
#
# Written for bash 3.2 (SPEC §27). Needs curl, openssl 3 and shasum.

set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
PASSWORD='ferry-test-password'   # public on purpose: core/fixtures/README.md
PORT="${FERRY_FIXTURE_PORT:-42427}"
CLI="${CRYPTOMATOR_CLI:-}"

die() { echo "make-official.sh: $*" >&2; exit 1; }

[ -n "$CLI" ] || die "set CRYPTOMATOR_CLI to the official cryptomator-cli executable (it is not in the repository)"
[ -x "$CLI" ] || die "CRYPTOMATOR_CLI is not an executable: $CLI"
for tool in curl openssl shasum od uuidgen; do
    command -v "$tool" >/dev/null || die "missing tool: $tool"
done
openssl kdf -keylen 4 -kdfopt pass:x -kdfopt salt:y -kdfopt n:2 -kdfopt r:1 -kdfopt p:1 SCRYPT >/dev/null 2>&1 \
    || die "this openssl has no scrypt (OpenSSL 3 is needed)"

CLI_VERSION="$("$CLI" --version 2>/dev/null | tail -1)"
TODAY="$(date -u +%Y-%m-%d)"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/ferry-fixtures.XXXXXX")"
SERVER_PID=""

cleanup() {
    if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true; fi
    rm -rf "${WORK:?}"
}
trap cleanup EXIT

# Percent-encodes a path for a URL, byte by byte, keeping the slashes.
urlencode() {
    printf '%s' "$1" | od -An -tx1 | tr -d ' \n' | sed -e 's/\(..\)/%\1/g' -e 's/%2[fF]/\//g'
}

# Deterministic sample bytes: N bytes of an AES-CTR keystream with a fixed
# key, so the content is reproducible and does not compress.
sample() {
    head -c "$1" /dev/zero | openssl enc -aes-256-ctr -nosalt \
        -K 4665727279206669787475726520636f6e74656e743a206e6f20736563726574 \
        -iv "$(printf '%032x' "$2")"
}

b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }

# One field of masterkey.cryptomator, which the official tool writes one
# field to a line.
field() { sed -n "s/.*\"$1\": *\"\{0,1\}\([^\",]*\)\"\{0,1\},\{0,1\}.*/\1/p" "$2"; }

# unwrap <base64 wrapped key> <hex key-encryption key>: RFC 3394, printed as
# hex. OpenSSL's key wrap cannot read from a pipe, so it goes through files.
unwrap() {
    printf '%s' "$1" | openssl base64 -d -A > "$WORK/wrapped"
    openssl enc -d -id-aes256-wrap -K "$2" -iv A6A6A6A6A6A6A6A6 -in "$WORK/wrapped" -out "$WORK/unwrapped"
    od -An -tx1 "$WORK/unwrapped" | tr -d ' \n'
    : > "$WORK/unwrapped"
}

# Replaces vault.cryptomator with one that names SIV_CTRMAC, signed with the
# vault's keys. OpenSSL only.
resign_as_ctrmac() {
    local vault="$1" mk="$1/masterkey.cryptomator" salt_hex kek enc mac header payload sig
    [ "$(field scryptCostParam "$mk")" = 32768 ] && [ "$(field scryptBlockSize "$mk")" = 8 ] \
        || die "unexpected scrypt parameters in $mk"
    salt_hex="$(field scryptSalt "$mk" | openssl base64 -d -A | od -An -tx1 | tr -d ' \n')"
    kek="$(openssl kdf -keylen 32 -kdfopt "pass:$PASSWORD" -kdfopt "hexsalt:$salt_hex" \
        -kdfopt n:32768 -kdfopt r:8 -kdfopt p:1 SCRYPT | tr -d ':\n' )"
    enc="$(unwrap "$(field primaryMasterKey "$mk")" "$kek")"
    mac="$(unwrap "$(field hmacMasterKey "$mk")" "$kek")"
    [ "${#enc}" = 64 ] && [ "${#mac}" = 64 ] || die "the master keys did not unwrap"
    header="$(printf '%s' '{"kid":"masterkeyfile:masterkey.cryptomator","alg":"HS256","typ":"JWT"}' | b64url)"
    payload="$(printf '%s' "{\"jti\":\"$(uuidgen | tr 'A-Z' 'a-z')\",\"format\":8,\"cipherCombo\":\"SIV_CTRMAC\",\"shorteningThreshold\":220}" | b64url)"
    sig="$(printf '%s' "$header.$payload" | openssl dgst -sha256 -mac HMAC -macopt "hexkey:$enc$mac" -binary | b64url)"
    printf '%s' "$header.$payload.$sig" > "$vault/vault.cryptomator"
    # The root's dirid.c9r was written with AES-GCM at creation. It is an
    # optional backup; remove it rather than leave one file in the wrong
    # cipher.
    find "$vault/d" -name dirid.c9r -delete
}

BASE=""
MANIFEST=""
dav() { curl --silent --show-error --fail "$@"; }

mkcol() {
    dav -X MKCOL "$BASE/$(urlencode "$1")/" >/dev/null
    printf 'dir\t-\t-\t%s\n' "$1" >> "$MANIFEST"
}

# put <path> <local file>: uploads, reads back through the official tool,
# compares, and records the size and SHA-256 in the manifest.
put() {
    local path="$1" file="$2" sum size
    dav -T "$file" "$BASE/$(urlencode "$path")" >/dev/null
    dav -o "$WORK/readback" "$BASE/$(urlencode "$path")"
    cmp -s "$file" "$WORK/readback" || die "read-back through the official tool differs: $path"
    sum="$(shasum -a 256 "$file" | cut -d' ' -f1)"
    size="$(wc -c < "$file" | tr -d ' ')"
    printf 'file\t%s\t%s\t%s\n' "$size" "$sum" "$path" >> "$MANIFEST"
}

put_sample() { sample "$2" "$3" > "$WORK/sample"; put "$1" "$WORK/sample"; }
put_text() { printf '%s' "$2" > "$WORK/sample"; put "$1" "$WORK/sample"; }

fill() {
    # Empty, tiny, and around the 32 KiB chunk boundary.
    : > "$WORK/sample"; put "empty.txt" "$WORK/sample"
    put_text "hello.txt" "Hello, Ferry!
"
    put_sample "one-byte.bin" 1 1
    put_sample "chunk-minus-one.bin" 32767 2
    put_sample "exactly-one-chunk.bin" 32768 3
    put_sample "chunk-plus-one.bin" 32769 4
    put_sample "exactly-two-chunks.bin" 65536 5
    put_sample "several-chunks.bin" 100000 6

    # Names: spaces, dots, a leading dot, and Unicode (all in Form C).
    put_text "name with spaces.txt" "spaces"
    put_text ".hidden" "hidden"
    put_text "many.dots.in.a.name.tar.gz" "dots"
    mkcol "unicode"
    put_text "unicode/café.txt" "accent"
    put_text "unicode/日本語のファイル.txt" "japanese"
    put_text "unicode/Ελληνικά.txt" "greek"
    put_text "unicode/🚢 ferry ⛴.txt" "emoji"
    mkcol "unicode/Übergröße"
    put_text "unicode/Übergröße/straße.txt" "german"

    # A deep tree.
    local deep="deep" level
    mkcol "$deep"
    for level in a b c d e f g h i j; do
        deep="$deep/$level"
        mkcol "$deep"
    done
    put_text "$deep/leaf.txt" "at the bottom"
    put_text "deep/a/b/halfway.txt" "halfway down"

    # An empty folder.
    mkcol "empty-folder"

    # Long names: the encrypted name passes 220 characters and is stored
    # shortened, as a file, as a folder, and as a file inside that folder.
    local long="long-xxxxxxxxxx"
    long="$long$long$long$long$long$long$long$long$long$long$long$long"   # 180 characters
    mkcol "long-names"
    put_text "long-names/$long.txt" "a long file name"
    put_sample "long-names/$long.bin" 40000 7
    mkcol "long-names/$long-folder"
    put_text "long-names/$long-folder/inside.txt" "inside a long folder name"
    put_text "long-names/$long-folder/$long.txt" "long inside long"
    put_text "long-names/short.txt" "a short neighbour"
}

make_vault() {
    local name="$1" cipher="$2" vault="$HERE/$1" mount tries=0
    echo "== $name ($cipher)"
    [ ! -e "$vault" ] || die "$vault exists; remove it by hand to make it again"
    FERRY_FIXTURE_PW="$PASSWORD" "$CLI" create --password:env=FERRY_FIXTURE_PW "$vault" >"$WORK/create.log" 2>&1 \
        || { cat "$WORK/create.log" >&2; die "create failed"; }
    if [ "$cipher" = SIV_CTRMAC ]; then resign_as_ctrmac "$vault"; fi

    FERRY_FIXTURE_PW="$PASSWORD" "$CLI" unlock --password:env=FERRY_FIXTURE_PW \
        --mounter=org.cryptomator.frontend.webdav.mount.FallbackMounter \
        --loopbackPort="$PORT" "$vault" >"$WORK/unlock.log" 2>&1 &
    SERVER_PID=$!
    until grep -q 'Unlocked and mounted vault successfully' "$WORK/unlock.log" 2>/dev/null; do
        kill -0 "$SERVER_PID" 2>/dev/null || { cat "$WORK/unlock.log" >&2; die "the official tool refused the vault"; }
        tries=$((tries + 1)); [ "$tries" -lt 120 ] || die "the official tool did not start"
        sleep 0.5
    done
    mount="$(sed -n 's/.*mounted vault successfully to \(http[^ ]*\).*/\1/p' "$WORK/unlock.log")"
    BASE="${mount%/}"
    MANIFEST="$WORK/manifest"
    : > "$MANIFEST"
    fill
    kill "$SERVER_PID"; wait "$SERVER_PID" 2>/dev/null || true; SERVER_PID=""

    LC_ALL=C sort -t "$(printf '\t')" -k4 "$MANIFEST" > "$vault/MANIFEST.tsv"
    # Not part of a vault: the backup copies the tool leaves in the root.
    find "$vault" -maxdepth 1 -name '*.bkup' -delete
    {
        echo "# $name"
        echo
        echo "| | |"
        echo "|---|---|"
        echo "| Made by | The official Cryptomator command-line tool, \`cryptomator-cli\` $CLI_VERSION (github.com/cryptomator/cli), macOS arm64 |"
        echo "| Date | $TODAY |"
        echo "| Cipher choice | \`$cipher\` |"
        echo "| Password | \`$PASSWORD\` (public on purpose; it guards sample data) |"
        echo "| Recipe | \`make vault-fixtures\`, which runs \`core/fixtures/vaults/make-official.sh\` |"
        echo
        if [ "$cipher" = SIV_CTRMAC ]; then
            echo "**One thing here was not written by the official tool.** \`cryptomator-cli create\`"
            echo "always makes an AES-GCM vault and has no option for AES-CTR with HMAC. The"
            echo "script therefore replaced \`vault.cryptomator\` with a token naming \`SIV_CTRMAC\`,"
            echo "signed with this vault's own keys by OpenSSL (not by Ferry), and removed the"
            echo "root's \`dirid.c9r\` backup that \`create\` had written with AES-GCM. The official"
            echo "tool then opened the vault and wrote **every file, folder and name under \`d/\`**"
            echo "with the older cipher. \`masterkey.cryptomator\` is as the official tool made it."
            echo
        fi
        echo "\`MANIFEST.tsv\` lists what the vault holds: kind, size in bytes, SHA-256 of the"
        echo "cleartext, and path, separated by tabs. Each file was uploaded through the"
        echo "official tool's own WebDAV server and read back through it before this was"
        echo "written. File content is sample data from the script; nothing here is from"
        echo "anyone's real files (SPEC §25)."
    } > "$vault/README.md"
    echo "   $(wc -l < "$vault/MANIFEST.tsv" | tr -d ' ') entries, $(find "$vault" -type f | wc -l | tr -d ' ') files on disk"
}

make_vault "official-cli-siv-gcm" SIV_GCM
make_vault "official-cli-siv-ctrmac" SIV_CTRMAC
echo "Done. Review with git status, then commit core/fixtures/vaults/."
