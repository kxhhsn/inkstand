#!/usr/bin/env bash
# Start the image the way its users do and ask for its page:
# scripts/try_image.sh <image>
# It may run beside a program that has the usual port already.
set -euo pipefail
image=$1 name=inkstand-trial page='' cookies=$(mktemp)
clean() { docker rm -fv "$name" >/dev/null 2>&1 || true; docker volume rm "$name" >/dev/null 2>&1 || true; }
trap 'clean; rm -f "$cookies"' EXIT
clean
begin() { docker run -d --name "$name" -v "$name:/data" "$@" "$image" >/dev/null; }
logs() { docker logs "$name" 2>&1; }
# The address that the program tells.
find_page() {
  for _ in $(seq 50); do
    page=$(logs | grep -o 'http://[0-9.:]*' | tail -n 1 || true)
    [ -z "$page" ] || return 0
    sleep 0.2
  done
  logs; echo "it tells no address" >&2; return 1
}
# Whether somebody still has to choose the password.
new() {
  local said
  said=$(curl -fsS --noproxy '*' --retry 30 --retry-delay 1 --retry-all-errors "$page/api/login" | grep -o '"new":[a-z]*')
  test "$said" = "\"new\":$1" || { echo "expected new $1, got $said" >&2; return 1; }
}

docker run --rm "$image" --version
echo "The network of the computer, which stands somewhere else than the visitor:"
begin --network host -v /usr/share/zoneinfo/Asia/Shanghai:/etc/localtime:ro
find_page
new true
curl -fsS --noproxy '*' -c "$cookies" -H 'Content-Type: application/json' -d '{"password":"only for this trial","zone":"Europe/Paris"}' "$page/api/login"; echo
# Its own font, where the image keeps the settings, and the time of the computer.
about=$(curl -fsS --noproxy '*' -b "$cookies" "$page/api/app")
grep -o '"chinese_font":true' <<< "$about"
grep -o '"data":"/data"' <<< "$about"
grep -o "\"time\":\"$(TZ=Asia/Shanghai date '+%F %H')" <<< "$about"
docker restart "$name" >/dev/null
find_page
new false
docker exec "$name" inkstand reset-password
new true
if logs | grep network_mode; then echo "nothing is wrong with this network" >&2; exit 1; fi
docker stop "$name" >/dev/null
test "$(docker inspect -f '{{.State.ExitCode}}' "$name")" = 0
clean

echo "A network of its own, and not as administrator:"
begin -p 18765:8765 --user 1000:1000
page=http://127.0.0.1:18765
new true
# The program says what is wrong with it.
logs | grep network_mode
echo "works"
