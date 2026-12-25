#!/usr/bin/env python3
"""Small questions for the App Store Connect API, answered with the API key.

    asc.py team-id <bundle id>   Prints the team ID that owns the App ID: its
                                 prefix. Lets CI sign with the key alone.
    asc.py capabilities <bundle id>
                                 Prints the capabilities registered on the
                                 App ID, one per line.
    asc.py check                 Succeeds if the key is accepted.

From the environment: APP_STORE_CONNECT_KEY_ID, APP_STORE_CONNECT_ISSUER_ID,
and APP_STORE_CONNECT_API_KEY_PATH (the .p8 file). Prints no credential.

Standard library and the system's openssl only: the token is an ES256 JWT,
which openssl signs and this converts from DER to the form JWT wants.
"""

import base64
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

API = "https://api.appstoreconnect.apple.com/v1/"


def fail(message):
    print("ferry: " + message, file=sys.stderr)
    sys.exit(1)


def b64(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=")


def token():
    key_id = os.environ.get("APP_STORE_CONNECT_KEY_ID")
    issuer = os.environ.get("APP_STORE_CONNECT_ISSUER_ID")
    key = os.environ.get("APP_STORE_CONNECT_API_KEY_PATH")
    if not (key_id and issuer and key):
        fail("asc.py needs APP_STORE_CONNECT_KEY_ID, APP_STORE_CONNECT_ISSUER_ID and APP_STORE_CONNECT_API_KEY_PATH.")
    now = int(time.time())
    header = {"alg": "ES256", "kid": key_id, "typ": "JWT"}
    claims = {"iss": issuer, "iat": now - 30, "exp": now + 600, "aud": "appstoreconnect-v1"}
    message = b64(json.dumps(header).encode()) + b"." + b64(json.dumps(claims).encode())
    signed = subprocess.run(["openssl", "dgst", "-sha256", "-sign", key],
                            input=message, capture_output=True, check=False)
    if signed.returncode != 0:
        fail("openssl could not sign with the API key file.")
    der = signed.stdout
    # DER: SEQUENCE { INTEGER r, INTEGER s }  ->  r || s, 32 bytes each.
    at = 2 if der[1] < 0x80 else 3
    r_len = der[at + 1]
    r = der[at + 2:at + 2 + r_len]
    at = at + 2 + r_len
    s_len = der[at + 1]
    s = der[at + 2:at + 2 + s_len]
    raw = r.lstrip(b"\0").rjust(32, b"\0") + s.lstrip(b"\0").rjust(32, b"\0")
    return (message + b"." + b64(raw)).decode()


def get(path, **query):
    url = API + path + "?" + urllib.parse.urlencode(query)
    request = urllib.request.Request(url, headers={"Authorization": "Bearer " + token()})
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        try:
            detail = json.load(error)["errors"][0]["detail"]
        except (ValueError, KeyError, IndexError):
            detail = str(error)
        fail("App Store Connect refused the request (%d): %s" % (error.code, detail))
    except urllib.error.URLError as error:
        fail("App Store Connect could not be reached: %s" % error.reason)


def bundle(identifier):
    found = get("bundleIds", **{"filter[identifier]": identifier, "include": "bundleIdCapabilities",
                                "fields[bundleIds]": "identifier,seedId,bundleIdCapabilities"})
    exact = [item for item in found.get("data", []) if item["attributes"]["identifier"] == identifier]
    if not exact:
        fail("no App ID '%s' is registered for this key's team." % identifier)
    wanted = {link["id"] for link in exact[0].get("relationships", {})
              .get("bundleIdCapabilities", {}).get("data", [])}
    capabilities = sorted(item["attributes"]["capabilityType"] for item in found.get("included", [])
                          if item["id"] in wanted)
    return exact[0]["attributes"], capabilities


def builds(identifier):
    apps = get("apps", **{"filter[bundleId]": identifier, "fields[apps]": "bundleId"})
    exact = [item for item in apps.get("data", []) if item["attributes"]["bundleId"] == identifier]
    if not exact:
        fail("no app with the bundle ID '%s' is on this key's team." % identifier)
    found = get("builds", **{"filter[app]": exact[0]["id"], "sort": "-uploadedDate", "limit": 10,
                             "include": "preReleaseVersion",
                             "fields[builds]": "version,uploadedDate,processingState,expired,preReleaseVersion",
                             "fields[preReleaseVersions]": "version"})
    names = {item["id"]: item["attributes"]["version"] for item in found.get("included", [])}
    rows = []
    for item in found.get("data", []):
        about = item["attributes"]
        link = (item.get("relationships", {}).get("preReleaseVersion", {}).get("data") or {})
        rows.append("%s (%s)  %s  %s%s" % (names.get(link.get("id"), "?"), about["version"],
                                           about["uploadedDate"], about["processingState"],
                                           "  expired" if about.get("expired") else ""))
    return rows


def main():
    command = sys.argv[1] if len(sys.argv) > 1 else ""
    if command == "check":
        get("apps", limit=1)
        print("The App Store Connect API key is accepted.")
    elif command == "team-id" and len(sys.argv) == 3:
        print(bundle(sys.argv[2])[0]["seedId"])
    elif command == "capabilities" and len(sys.argv) == 3:
        print("\n".join(bundle(sys.argv[2])[1]))
    elif command == "builds" and len(sys.argv) == 3:
        print("\n".join(builds(sys.argv[2])) or "No build has been uploaded.")
    else:
        fail("usage: asc.py check | team-id <bundle id> | capabilities <bundle id> | builds <bundle id>")


if __name__ == "__main__":
    main()
