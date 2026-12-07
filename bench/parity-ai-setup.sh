#!/bin/sh
# Prepara as pastas de dados da paridade de escrita: cópia nova do banco para Node (dataN) e Rust (dataR),
# sem as chaves de IA (deepseek/groq). Uso: bench/parity-ai-setup.sh <banco.db> <pasta-de-trabalho>
set -e
db="$1"; work="$2"
for d in dataN dataR; do
  rm -rf "$work/$d"; mkdir -p "$work/$d"
  cp "$db" "$work/$d/inbox.db"
  node -e 'const {DatabaseSync}=require("node:sqlite");const d=new DatabaseSync(process.argv[1]);d.exec(`delete from settings where key in (${["deepseek_api_key","groq_api_key"].map(k=>"\x27"+k+"\x27")})`);d.close()' "$work/$d/inbox.db"
done
