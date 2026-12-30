#!/usr/bin/env bash
# Lay out the files for the image of the version for servers:
# scripts/package_docker.sh <output folder> <inkstand-server-….tar.gz>…
# Then: docker build -f <output folder>/Dockerfile <output folder>
set -euo pipefail
cd "$(dirname "$0")/.."
out=$1; shift
mkdir -p "$out"
cp packaging/docker/Dockerfile "$out/"
for package in "$@"; do
  # Docker has names of its own for the processors.
  case $package in
    *-x86_64.tar.gz) root=$out/amd64 ;;
    *-aarch64.tar.gz) root=$out/arm64 ;;
    *) echo "unknown processor: $package" >&2; exit 1 ;;
  esac
  files=$(mktemp -d)
  tar -xzf "$package" -C "$files" --strip-components=1
  install -Dm755 "$files/inkstand" "$root/usr/local/bin/inkstand"
  install -Dm644 "$files"/*.otf "$files"/*.txt "$files/LICENSE" -t "$root/usr/local/share/inkstand"
  rm -r "$files"
  # Online services are recognised by these.
  install -Dm644 /etc/ssl/certs/ca-certificates.crt -t "$root/etc/ssl/certs"
  printf 'root:x:0:0:root:/data:/sbin/nologin\n' > "$root/etc/passwd"
  printf 'root:x:0:\n' > "$root/etc/group"
  # Whoever the container runs as may write into a new volume.
  mkdir -p "$root/music"
  mkdir -pm777 "$root/data"
  mkdir -pm1777 "$root/tmp"
done
