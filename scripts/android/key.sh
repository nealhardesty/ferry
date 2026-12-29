#!/usr/bin/env bash
# Makes Ferry's Android release key: once, by the owner (android/README.md,
# "The release key"). make android-key runs it. No agent and no other script
# does.
#
# It writes two files that only this user can read, outside the repository:
#   ~/.config/ferry/android-release.p12          the key, alias "ferry"
#   ~/.config/ferry/android-release.properties   where it is, and its password
#
# The password is random and is never shown. A key that is there already is
# never replaced: with another key, every phone would have to uninstall Ferry.
#
#   FERRY_KEY_DIR   another folder than ~/.config/ferry (for a trial)
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

dir="${FERRY_KEY_DIR:-$HOME/.config/ferry}"
key="$dir/android-release.p12"
properties="$dir/android-release.properties"

for file in "$key" "$properties"; do
    [ ! -e "$file" ] || die "$file exists already, and is never replaced. Nothing was changed."
done
android_java

umask 077
mkdir -p "$dir"
dir="$(cd "$dir" && pwd -P)"
case "$dir/" in "$(cd "$ROOT" && pwd -P)"/*) die "the key must not be inside the repository." ;; esac
key="$dir/android-release.p12"
properties="$dir/android-release.properties"

FERRY_KEY_PASSWORD="$(od -An -N24 -tx1 /dev/urandom | tr -d ' \n')"
[ "${#FERRY_KEY_PASSWORD}" -eq 48 ] || die "could not make a password."
export FERRY_KEY_PASSWORD

# Read from the environment: an argument could be seen in the process list.
"$JAVA_HOME/bin/keytool" -genkeypair -keystore "$key" -storetype PKCS12 -storepass:env FERRY_KEY_PASSWORD \
    -alias ferry -keyalg RSA -keysize 4096 -validity 10950 -dname "CN=Ferry" 2>/dev/null ||
    die "keytool could not make the key."
{
    printf 'storeFile=%s\n' "$key"
    printf 'keyAlias=ferry\n'
    printf 'storePassword=%s\n' "$FERRY_KEY_PASSWORD"
} >"$properties"

fingerprint="$("$JAVA_HOME/bin/keytool" -list -v -keystore "$key" -storepass:env FERRY_KEY_PASSWORD 2>/dev/null |
    sed -n 's/^.*SHA256: //p' | head -n 1)"
[ -n "$fingerprint" ] || die "the key was made but cannot be read back."

cat <<END
Made the release key:
  $key
  $properties   (holds the password)
SHA-256 fingerprint, which is public:
  $fingerprint

Back up BOTH files now, in two places that do not fail together. Without them
no installed copy of Ferry can ever be updated, only uninstalled.
END
