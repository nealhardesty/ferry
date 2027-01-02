#!/bin/sh
# Checks one package of the `ferry` command on the system it is for: what is
# in it, and that the program, as it is shipped, can do everything.
#
#   check-package.sh PACKAGE VERSION [HOST]
#
# HOST is where the servers of `make stores-up` answer. With it, a folder is
# synced to each of them. Runs in a bare container too: sh and no more.
set -eu

package="$1" version="$2" host="${3:-}"
work="$(mktemp -d)"
trap '"$work/ferry/ferry" daemon stop >/dev/null 2>&1 || true; rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
bad() {
    echo "FAILED: $*" >&2
    exit 1
}

tar -xzf "$package" -C "$work"
in_it="$(cd "$work" && find . -type f | LC_ALL=C sort | tr '\n' ' ')"
[ "$in_it" = "./ferry/LICENSE ./ferry/README.md ./ferry/THIRD-PARTY-NOTICES.txt ./ferry/ferry " ] ||
    bad "the package holds: $in_it"
for needed in tokio libgit2 russh; do
    grep -q "^$needed" "$work/ferry/THIRD-PARTY-NOTICES.txt" || bad "no licence notice for $needed"
done
if grep -aqE '/Users/|/home/[a-z]|/Volumes/' "$work/ferry/ferry"; then
    bad "the program holds a folder of the computer it was built on"
fi

# Nothing of this computer's: an account of its own.
ferry="$work/ferry/ferry"
for name in $(env | sed -n 's/^\(FERRY_[A-Z_]*\)=.*/\1/p'); do unset "$name"; done
mkdir "$work/home" "$work/one" "$work/two"
export HOME="$work/home" FERRY_DATA_DIR="$work/data" FERRY_CONFIG="$work/home/ferry.toml" FERRY_SECRETS=file

says="$("$ferry" --version)"
case "$says" in
"ferry $version (dev)"* | *unknown) bad "no build number or commit in: $says" ;;
"ferry $version ("*) ;;
*) bad "version $version was expected: $says" ;;
esac

# By name, so that one that is missing from the list is missed too.
report="$("$ferry" doctor --json | tr -d ' \n')"
for kind in smb s3 google_drive web_dav ssh; do
    case "$report" in
    *"{\"kind\":\"$kind\",\"built\":true}"*) ;;
    *) bad "$kind is not in this program" ;;
    esac
done
case "$report" in *'"built":false'*) bad "a kind of storage is not in this program: $report" ;; esac
case "$report" in *'"sound":true'*) ;; *) bad "ferry doctor: $report" ;; esac

# Each goes as far as it can with nobody there: to the network, or to
# Google's page. What is not built ends before that.
tries() { # tries STATUS ARGUMENTS...
    status="$1" ended=0
    shift
    answer="$(FERRY_CONNECTION_SECRET=x "$ferry" "$@" --json 2>&1 </dev/null)" || ended=$?
    case "$answer" in *not-built*) bad "ferry $*: $answer" ;; esac
    [ "$ended" = "$status" ] || bad "ferry $*: status $ended, not $status: $answer"
}
tries 4 connection add a --kind ssh --host 127.0.0.1 --port 1 --user u
tries 4 connection add a --kind smb --host 127.0.0.1 --port 1 --user u
tries 4 connection add a --kind webdav --url http://127.0.0.1:1/ --user u
tries 4 connection add a --kind s3 --endpoint http://127.0.0.1:1 --bucket b --region r --access-key k
# The sign-in waits for a person; Google is not asked anything before one answers.
FERRY_GOOGLE_CLIENT_ID=x.apps.googleusercontent.com "$ferry" drive login --no-browser </dev/null >"$work/google" 2>&1 &
waits=$!
left=30
until grep -q "^https://accounts.google.com/" "$work/google"; do
    left=$((left - 1))
    if [ "$left" -le 0 ] || ! kill -0 "$waits" 2>/dev/null; then bad "ferry drive login: $(cat "$work/google")"; fi
    sleep 1
done
kill "$waits"
wait "$waits" 2>/dev/null || true

# The first sync, by the daemon.
echo hello >"$work/one/a file"
"$ferry" sync add First --hub "$work/one" --to "$work/two" --on change >/dev/null
"$ferry" daemon start >/dev/null
left=30
until [ -f "$work/two/a file" ]; do
    left=$((left - 1))
    [ "$left" -gt 0 ] || bad "the daemon synced nothing: $("$ferry" status 2>&1)"
    sleep 1
done

if [ -n "$host" ]; then
    export FERRY_CONNECTION_SECRET=ferry-test-secret
    key="$("$ferry" connection add ssh --kind ssh --host "$host" --port 11022 --user ferry --json 2>&1 |
        sed -n 's/.*\(SHA256:[A-Za-z0-9+/]*\).*/\1/p' | head -n 1)"
    "$ferry" connection add ssh --kind ssh --host "$host" --port 11022 --user ferry --host-key "$key" >/dev/null
    "$ferry" connection add smb --kind smb --host "$host" --port 11445 --share ferry --user ferry >/dev/null
    "$ferry" connection add webdav --kind webdav --url "http://$host:18080/" --user ferry >/dev/null
    "$ferry" connection add s3 --kind s3 --endpoint "http://$host:19000" --bucket ferry-test --region us-east-1 \
        --access-key ferry >/dev/null
    for kind in ssh smb webdav s3; do
        place="ferry-package-$$-$(date +%s)"
        "$ferry" location add "at-$kind" --connection "$kind" >/dev/null
        "$ferry" mkdir "at-$kind:$place" >/dev/null
        "$ferry" sync add "to-$kind" --hub "$work/one" --to "at-$kind:$place" --on manual >/dev/null
        "$ferry" sync run "to-$kind" >/dev/null || bad "the sync to $kind"
        [ "$("$ferry" cat "at-$kind:$place/a file")" = hello ] || bad "nothing arrived at $kind"
        "$ferry" rm -r "at-$kind:$place" >/dev/null
        echo "  synced a folder to $kind"
    done
fi
"$ferry" daemon stop >/dev/null
echo "  $says: every kind of storage is in it, and it syncs"
