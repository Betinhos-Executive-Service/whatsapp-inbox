#!/usr/bin/env bash
# Falha se o AppImage exigir uma glibc mais nova que a do Ubuntu 24.04 (2.39).
# O AppImage leva as bibliotecas do runner (WebKitGTK, glib...): gerado no ubuntu-latest
# (26.04, glibc 2.43) ele não abria no Ubuntu 24.04 / Mint 22 ("GLIBC_2.43 not found").
# Uso: scripts/ci/appimage-glibc.sh release/WhatsApp-Inbox.AppImage [versão máxima]
set -euo pipefail
appimage=$(realpath "$1")
max=${2:-2.39}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
(cd "$tmp" && "$appimage" --appimage-extract >/dev/null)
# objdump falha em arquivo que não é ELF (scripts em usr/bin): o "|| true" ignora só isso.
maior=$({ find "$tmp/squashfs-root" -type f \( -name '*.so*' -o -path '*/usr/bin/*' \) -print0 \
  | xargs -0 objdump -T 2>/dev/null || true; } | grep -o 'GLIBC_2\.[0-9]*' | sed 's/GLIBC_//' | sort -uV | tail -1)
echo "Maior glibc exigida pelo AppImage: $maior (máximo aceito: $max)"
if [ "$(printf '%s\n%s\n' "$maior" "$max" | sort -V | tail -1)" != "$max" ]; then
  echo "::error::O AppImage exige glibc $maior; não abre no Ubuntu 24.04 (glibc $max). Gere no ubuntu-24.04."
  exit 1
fi
