#!/usr/bin/env bash
# Installation-token broker for the delivery controller (#80).
#
# Mints a fresh installation token for the delivery App, limited to OpenCoven/psyche,
# runs exactly one controller command with that token in GH_TOKEN, and revokes the
# token afterwards however the command ends. Only a SIGKILL of the broker itself skips
# the revoke; the token then expires within one hour.
#
#   scripts/delivery-broker.sh recover
#   scripts/delivery-broker.sh transfer --number 123 --head <40-hex sha>
#   scripts/delivery-broker.sh merge --number 123 --head <40-hex sha>
#
# Service environment, in addition to what the controller reads:
#   PSYCHE_DELIVERY_KEY              App private key (.pem), owned by the service user, mode 600 or 400
#   PSYCHE_DELIVERY_SOURCE           checkout of the reviewed, pinned psyche commit
#   PSYCHE_DELIVERY_APP_ID           delivery App ID (also read by the controller)
#   PSYCHE_DELIVERY_INSTALLATION_ID  installation ID of that App on OpenCoven/psyche
#
# Rollback follows CONTRIBUTING: while the controller is still provisioned, settle any
# pending merge with `recover` and `release`; then stop the service and this broker,
# revoke live installation tokens, and remove this script's access to the key so no new
# token can be minted. Tokens minted here last at most one hour and are revoked on exit,
# so normally none remain.
#
# Secrets never go on a command line: the JWT and token reach curl through owner-only
# header files, so they do not appear in process listings.
set -euo pipefail
umask 077

die() { echo "broker: $*" >&2; exit 70; }

APP_ID="${PSYCHE_DELIVERY_APP_ID:?set PSYCHE_DELIVERY_APP_ID}"
INSTALLATION_ID="${PSYCHE_DELIVERY_INSTALLATION_ID:?set PSYCHE_DELIVERY_INSTALLATION_ID}"
KEY="${PSYCHE_DELIVERY_KEY:?set PSYCHE_DELIVERY_KEY to the App private key path}"
SOURCE="${PSYCHE_DELIVERY_SOURCE:?set PSYCHE_DELIVERY_SOURCE to the pinned psyche checkout}"
API="${PSYCHE_BROKER_API:-https://api.github.com}"
CONTROLLER="$SOURCE/scripts/delivery_controller.py"

# The API override exists only for the local test stub; it never accepts a remote host.
# Match the whole value: a glob like 127.0.0.1:[0-9]* would also accept
# http://127.0.0.1:1@evil.example, which curl sends to evil.example.
[ "$API" = https://api.github.com ] || [[ "$API" =~ ^http://127\.0\.0\.1:[0-9]{1,5}$ ]] \
  || die "PSYCHE_BROKER_API must be https://api.github.com or a loopback test stub"
[[ "$APP_ID" =~ ^[1-9][0-9]*$ ]] && [ "$APP_ID" != 15368 ] || die "configure the dedicated delivery App ID"
[[ "$INSTALLATION_ID" =~ ^[1-9][0-9]*$ ]] || die "configure the delivery installation ID"
[ "$#" -ge 1 ] || die "usage: $0 <init|transfer|release|merge|recover> [--number N --head SHA]"
for tool in openssl curl jq python3; do command -v "$tool" >/dev/null || die "missing $tool"; done
[ -f "$CONTROLLER" ] || die "controller not found: $CONTROLLER"

# Refuse a key that anyone other than the owner can read or write.
{ [ -f "$KEY" ] && [ -O "$KEY" ]; } || die "key must exist and be owned by $(id -un)"
mode=$(stat -c '%a' "$KEY" 2>/dev/null || stat -f '%Lp' "$KEY")
case "$mode" in 600|400) ;; *) die "key mode is $mode; chmod 600 it" ;; esac

WORK=$(mktemp -d "${TMPDIR:-/tmp}/psyche-broker.XXXXXX")
TOKEN=""
revoke() {
  status=$?
  if [ -n "$TOKEN" ]; then
    printf 'Authorization: token %s\n' "$TOKEN" > "$WORK/tok.h"
    code=$(curl -sS -o /dev/null -w '%{http_code}' -X DELETE \
      -H @"$WORK/tok.h" -H 'Accept: application/vnd.github+json' \
      -H 'X-GitHub-Api-Version: 2022-11-28' "$API/installation/token" || echo 000)
    [ "$code" = 204 ] || echo "broker: WARNING token revoke returned HTTP $code; it expires within 1h" >&2
  fi
  rm -rf "$WORK"
  exit "$status"
}
trap revoke EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }

# 1. App JWT (RS256), backdated 60s for clock drift, valid 9 minutes (GitHub allows 10).
now=$(date +%s)
header=$(printf '{"alg":"RS256","typ":"JWT"}' | b64url)
payload=$(printf '{"iat":%d,"exp":%d,"iss":"%s"}' $((now - 60)) $((now + 540)) "$APP_ID" | b64url)
sig=$(printf '%s.%s' "$header" "$payload" | openssl dgst -sha256 -sign "$KEY" -binary | b64url)
printf 'Authorization: Bearer %s.%s.%s\n' "$header" "$payload" "$sig" > "$WORK/jwt.h"

# 2. Installation token, limited to psyche.
code=$(curl -sS -o "$WORK/resp.json" -w '%{http_code}' -X POST \
  -H @"$WORK/jwt.h" -H 'Accept: application/vnd.github+json' \
  -H 'X-GitHub-Api-Version: 2022-11-28' \
  -d '{"repositories":["psyche"]}' \
  "$API/app/installations/$INSTALLATION_ID/access_tokens") || die "token request failed"
rm -f "$WORK/jwt.h"
TOKEN=$(jq -r '.token // empty' "$WORK/resp.json" 2>/dev/null || true)
[ "$code" = 201 ] || die "token request returned HTTP $code"
case "$TOKEN" in ghs_*) ;; *) TOKEN=""; die "response did not contain an installation token" ;; esac

# 3. Refuse a token that covers more than psyche, or whose permissions differ from exactly
#    the set CONTRIBUTING gives the App plus the implicit metadata read.
repos=$(jq -c '[.repositories[]?.full_name] | sort' "$WORK/resp.json")
[ "$repos" = '["OpenCoven/psyche"]' ] || die "token repository scope is $repos, expected only OpenCoven/psyche"
perms=$(jq -c '.permissions // {} | to_entries | sort_by(.key) | from_entries' "$WORK/resp.json")
expected='{"actions":"read","administration":"read","contents":"write","metadata":"read","pull_requests":"read","statuses":"write"}'
[ "$perms" = "$expected" ] || die "token permissions are $perms, expected $expected"
expires=$(jq -r '.expires_at' "$WORK/resp.json")
rm -f "$WORK/resp.json"
echo "broker: installation token for psyche minted (expires $expires)" >&2

# 4. Run one controller command with only this token in scope.
#    The controller runs in its own process group, so the `gh api` calls it starts can be
#    found after it exits. On INT/TERM, send TERM to the controller only, then wait until
#    every process in the group has exited before revoking: a request already in flight
#    (a merge, say) finishes with a valid token instead of being cut off mid-write. This
#    script does not recover an interrupted merge; the operator runs `recover` afterwards.
unset GITHUB_TOKEN GH_ENTERPRISE_TOKEN GITHUB_ENTERPRISE_TOKEN
cd "$SOURCE"
set -m   # job control: the background job gets its own process group, led by $child
GH_TOKEN="$TOKEN" python3 "$CONTROLLER" "$@" &
child=$!
set +m
drain() { while kill -0 -- "-$child" 2>/dev/null; do sleep 0.1; done; }
forward() { kill -TERM "$child" 2>/dev/null; wait "$child" 2>/dev/null; drain; exit "$1"; }
trap 'forward 130' INT   # the controller's own group gets no terminal SIGINT, so send TERM
trap 'forward 143' TERM
set +e
wait "$child"
rc=$?
set -e
drain
exit "$rc"   # the EXIT trap revokes the token
