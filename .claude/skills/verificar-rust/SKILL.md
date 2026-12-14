---
name: verificar-rust
description: "Verifica a reescrita em Rust (rust/**: inbox-core, inbox-server, inbox-wa, inbox-ai, inbox-audio, inbox-desktop) e os scripts de paridade e desempenho em bench/**: testes do workspace, paridade de leitura e escrita contra o servidor Node e benchmark. Use após mudar rust/** ou bench/**."
---
# Verificar Rust

## Cobre
- Código: `rust/**` (workspace Cargo) e `bench/**` (paridade e benchmark).

## Preparar ambiente
- Rust estável com `cargo`; Node 24+ para o servidor de referência (`node server/main.ts`) e os scripts de `bench/`.
- `pnpm install --frozen-lockfile` (o servidor Node de referência precisa do `node_modules`).
- Linux: o build precisa de `cmake` (libopus do `voip`) e `libasound2-dev` (cpal do `inbox-audio`); o CI já instala. Sem sudo: `pip install --user cmake` e um `alsa.pc` em `PKG_CONFIG_PATH` bastam para compilar e testar (não para tocar som).
- Disco: `rust/target` passa de 10 GB com debug; prefira `--release` e apague `rust/target/debug` se faltar espaço.
- Banco para paridade e benchmark: uma CÓPIA de `inbox.db` (o real só na máquina do Renan, nunca no repositório nem na nuvem). `bench/parity-ai-setup.sh <db> <pasta>` cria `dataN` e `dataR` e apaga as chaves de IA das cópias.

## Roteiro
1. `cd rust && cargo build --release -p inbox-server -p inbox-desktop` → sem `warning` nem `error`.
2. `cargo test --release --workspace` → todo `test result: ok` (inclui `store::cache_tests::incremental_igual_a_refazer_tudo` e a paridade de IA com `inbox-ai/tests/fixtures`).
3. Paridade de leitura e escrita, os dois servidores com `WA_DISABLED=1`, cada um na sua cópia, `CLAUDE_BIN=$PWD/bench/claude-falso.sh`, `HOME` e `FAKE_CLAUDE_STATE` separados:
   - Node: `PORT=38521 DATA_DIR=<pasta>/dataN node server/main.ts`
   - Rust: `PORT=38522 INBOX_ROOT=$PWD DATA_DIR=<pasta>/dataR rust/target/release/inbox-server`
   - `node bench/parity.mjs 38521 38522` → `N rotas comparadas, 0 diferenças`
   - `node bench/parity-write.mjs 38521 38522` → `... 0 diferenças` (rode em cópias novas: ele escreve).
   - Encerre os dois pelo PID guardado.
4. Desempenho: `node bench/bench.mjs` (ver cabeçalho do script) contra os dois; o Rust precisa ficar ≥ 80% melhor que o Node em abertura, RAM e latência das rotas principais. `INBOX_NO_CACHE=1` mede o caminho frio.

## Casos de borda
- Cache do Store: escrita sem `touch` vale `touch_all`; a geração só sobe em escrita com efeito em conversa (lembretes a cada 30 s e configurações não invalidam a busca). O teste `incremental_igual_a_refazer_tudo` compara o cache incremental com o refeito do zero.
- `bench/claude-falso.sh` lê o stdin inteiro antes de responder; sem isso o Node de referência cai com EPIPE (`server/claude.ts`).
- Prévia de link no envio (`link_preview::send_preview_async`): espera no máximo 3,5 s; IPv6 privado por bits (fc00::/7, fe80::/10). Só testável de ponta a ponta com WhatsApp real.
- Atualização do desktop recusa `latest.yml` sem `sha512`.

- Chamadas de voz (`inbox-core/src/calls.rs`, `inbox-wa/src/calls.rs`, `client/voice.rs`, `inbox-server/src/calls.rs`): testes cobrem estados, 2ª oferta recusada, rotas 409/503/400 e o registro no chat (`ingest::tests::chamada_feita_*`: chamada feita sai como mensagem minha; "não atendida" não soma não lida).
- `inbox-audio`: testes do conversor (48k/2ch, 44.1k/1ch → 960 amostras a 16 kHz) e do AEC em eco sintético. Som real só com `cargo run -p inbox-audio --example eco_local` na máquina do Renan (fala → ouve de volta sem microfonia).

## Evidência obrigatória
- Saída do `cargo test` e das duas paridades em `.verificacao/<data>-<branch>/`.

## Limites
- Não verificável aqui nem na nuvem: áudio real e chamadas com WhatsApp real (cenários da `docs/features/chamadas-voz-video/spec.md`), WhatsApp real (`inbox-wa`, QR, envio, mídia, `ServerAck`), app Tauri no Windows (bandeja, instalador, atualização), IA e vigilância reais, MCP registrado no Claude Code real.
- Trocar do Baileys para o whatsapp-rust exige parear de novo (sessão em `DATA_DIR/wa-rust/`).
