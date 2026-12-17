#!/bin/sh
# Puts the tag-role model's weights and their settings file where the app's
# build picks them up, and checks the weights against the checksum in MODEL.
#
#   app/weights/fetch.sh <source>
#
# <source> is the folder the weights are published in: a local path or an
# scp address (host:/path). It holds one folder a model, named as in MODEL,
# with tag-roles.safetensors and tag-roles.json (the settings: the classes
# and the cut the app shows from) inside. The settings are cut down to what
# the app reads (trim.py, which needs python3) before they are put in place. RUNG_ROLES_SOURCE is read when no
# argument is given; RUNG_ROLES_SCP holds options for scp, such as a port.
# The weights are not in the repository, and no address is written here.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
read -r name want < "$here/MODEL"
source=${1:-${RUNG_ROLES_SOURCE:-}}
if [ -z "$source" ]; then
  echo "usage: fetch.sh <source>   (or set RUNG_ROLES_SOURCE)" >&2
  exit 2
fi
out="$here/../resources/roles/tag-roles.safetensors"
settings="$here/../resources/roles/tag-roles.json"
part="$out.part"
settings_part="$settings.part"
made="$settings.made"
# A copy that was cut short must not stay where the build would bundle it.
trap 'rm -f "$part" "$settings_part" "$made"' EXIT
case "$source" in
  *:*) scp -q ${RUNG_ROLES_SCP:-} "$source/$name/tag-roles.safetensors" "$part"
       scp -q ${RUNG_ROLES_SCP:-} "$source/$name/tag-roles.json" "$made" ;;
  *) cp "$source/$name/tag-roles.safetensors" "$part"
     cp "$source/$name/tag-roles.json" "$made" ;;
esac
if command -v sha256sum >/dev/null 2>&1; then got=$(sha256sum "$part" | cut -d' ' -f1); else got=$(shasum -a 256 "$part" | cut -d' ' -f1); fi
if [ "$got" != "$want" ]; then
  rm -f "$part"
  echo "fetch.sh: the checksum of $name does not match MODEL; nothing was written" >&2
  exit 1
fi
# The settings name the weights they were made for, before and after they
# are cut down.
if ! python3 "$here/trim.py" "$made" "$name" "$want" > "$settings_part" || ! grep -q "\"sha256\": \"$want\"" "$settings_part"; then
  rm -f "$part" "$settings_part" "$made"
  echo "fetch.sh: the settings file of $name was not accepted; nothing was written" >&2
  exit 1
fi
rm -f "$made"
mv "$part" "$out"
mv "$settings_part" "$settings"
echo "$name: $(wc -c < "$out" | tr -d ' ') bytes, checksum matches"
