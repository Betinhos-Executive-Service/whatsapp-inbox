#!/usr/bin/env bash
# Compara o banco do app antes e depois de uma mudança, com o cache de disco do Linux vazio a cada abertura.
# Uso: mede-banco.sh <binário antes> <binário depois> <pasta de trabalho> [rodadas]
set -euo pipefail
before=$1 after=$2 dir=$3 rounds=${4:-15}
declare -A bin=([antes]=$before [depois]=$after)
mkdir -p "$dir"
"$before" gera "$dir/antes.db"
cp "$dir/antes.db" "$dir/depois.db"
# Primeira abertura de cada versão cria índice ou coluna nova: fica fora da conta.
"$before" mede "$dir/antes.db" > /dev/null
"$after" mede "$dir/depois.db" | sed 's/^/1ª abertura após atualizar\t/' | head -1 >&2
for ((i = 0; i < rounds; i++)); do
  for v in antes depois; do
    sync
    echo 3 | sudo tee /proc/sys/vm/drop_caches > /dev/null
    "${bin[$v]}" mede "$dir/$v.db" | sed "s/^/$v\t/"
  done
done > "$dir/tempos.tsv"
python3 - "$dir/tempos.tsv" <<'PY'
import collections, statistics, sys
data = collections.defaultdict(lambda: collections.defaultdict(list))
for line in open(sys.argv[1], encoding="utf-8"):
    version, step, ms, kb = line.rstrip("\n").split("\t")
    data[step][version].append((float(ms), int(kb)))
print("| Etapa (disco frio) | Antes: mediana | Antes: pior | Depois: mediana | Depois: pior | Lido do disco |")
print("|---|---|---|---|---|---|")
for step, v in data.items():
    cells = []
    for version in ("antes", "depois"):
        ms = [m for m, _ in v[version]]
        cells += [f"{statistics.median(ms):.1f} ms", f"{max(ms):.1f} ms"]
    kb = [statistics.median(k for _, k in v[x]) for x in ("antes", "depois")]
    print(f"| {step} | " + " | ".join(cells) + f" | {kb[0]:.0f} → {kb[1]:.0f} KB |")
PY
