---
name: verificar-rust
description: "Verifica a reescrita em Rust (rust/**: inbox-core, inbox-server, inbox-wa, inbox-ai, inbox-audio, inbox-video, inbox-camera, inbox-desktop) e os scripts de paridade e desempenho em bench/**: testes do workspace, paridade de leitura e escrita contra o servidor Node e benchmark. Use após mudar rust/** ou bench/**."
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
2. `cargo test --release --workspace` → todo `test result: ok` (inclui `store::cache_tests::incremental_igual_a_refazer_tudo`, a paridade de IA com `inbox-ai/tests/fixtures`, a tradução em `inbox-ai/tests/servico.rs` e `tests::contrato_de_paridade` do inbox-server).
   - Trava de paridade: `tests/api-contract.json` lista as rotas e as chaves de topo do `/api/state`. `pnpm test` (`tests/api-contract.test.ts`) confere que o Node bate com ele, lendo as rotas do `server/http.ts`; `contrato_de_paridade` confere o Rust. Rota ou chave nova no Node entra no contrato e no Rust no mesmo PR (o `rust.yml` roda quando o contrato muda).
3. Paridade de leitura e escrita, os dois servidores com `WA_DISABLED=1`, cada um na sua cópia, `CLAUDE_BIN=$PWD/bench/claude-falso.sh`, `HOME` e `FAKE_CLAUDE_STATE` separados:
   - Node: `PORT=38521 DATA_DIR=<pasta>/dataN node server/main.ts`
   - Rust: `PORT=38522 INBOX_ROOT=$PWD DATA_DIR=<pasta>/dataR rust/target/release/inbox-server`
   - `node bench/parity.mjs 38521 38522` → `N rotas comparadas, 0 diferenças`
   - `node bench/parity-write.mjs 38521 38522` → `... 0 diferenças` (rode em cópias novas: ele escreve).
   - Encerre os dois pelo PID guardado.
4. Desempenho: `node bench/bench.mjs` (ver cabeçalho do script) contra os dois; o Rust precisa ficar ≥ 80% melhor que o Node em abertura, RAM e latência das rotas principais. `INBOX_NO_CACHE=1` mede o caminho frio.

## Casos de borda
- Arquivo que veio de fora (anexo de mensagem e de rascunho pendente): cabeçalhos sempre por `file_headers` em `routes.rs`, e o tipo devolvido sempre por `media::served_type`, que nunca repete o texto declarado por quem enviou (só `tipo/subtipo` validado, sem parâmetros; o Chromium lê `image/png, text/html` como HTML). Só mídia, PDF e texto puro abrem no navegador (`media::opens_inline`); HTML, SVG e XML saem como download; `content-security-policy: sandbox` em tudo menos no PDF. Teste `anexo_que_roda_script_so_baixa` (servidor de verdade, anexo em cache). Prova no navegador: um site de fora que leva o Chromium até a URL do anexo recebe um download, e o script do anexo não roda; ao mexer na regra, repetir com tipos tortos (vírgula, espaço, parâmetro, `+xml`).
- Cache do Store: escrita sem `touch` vale `touch_all`; a geração só sobe em escrita com efeito em conversa (lembretes a cada 30 s e configurações não invalidam a busca). O teste `incremental_igual_a_refazer_tudo` compara o cache incremental com o refeito do zero.
- `bench/claude-falso.sh` lê o stdin inteiro antes de responder; sem isso o Node de referência cai com EPIPE (`server/claude.ts`).
- Prévia de link no envio (`link_preview::send_preview_async`): espera no máximo 3,5 s; IPv6 privado por bits (fc00::/7, fe80::/10). Só testável de ponta a ponta com WhatsApp real.
- Atualização do desktop recusa `latest.yml` sem `sha512`.
- Porta estável da página por conta (`accounts::saved_port`/`save_port`, arquivo `ui-port` na pasta de dados): o localStorage do WebView (rascunhos `inbox:draft:<jid>`, tema, larguras) é por origem `http://127.0.0.1:<porta>`. Qualquer falha na porta guardada (ocupada ou reservada pelo Hyper-V/WinNAT) cai para `accounts::free_port`, que nunca devolve a porta guardada de outra conta (rascunhos são por contato e vazariam entre contas); se só estava ocupada, a guardada fica para a próxima abertura. Testes de CI: `accounts::tests::port_roundtrip_and_invalid_values` e `free_port_skips_avoided`; o desvio em `start_instance` não tem teste. Reinício real no Windows (rascunho continua lá) só na máquina do Renan.
- MCP com várias contas (`mcp.json` traz todas em `accounts`; a primeira é a principal): testes em `mcp_server::tests` (conta por id, nome e padrão; inválida, caída ou removida não usa outra; envio pela conta escolhida, com o resumo dizendo conta e número) e `mcp::tests::arquivo_com_todas_as_contas`. `write_mcp` do `inbox-desktop` (conta que sobe, troca, renomeia ou sai) não tem teste: com o app aberto e duas contas, confira as ids e portas em `mcp.json` (sem mostrar o token) e chame `listar_contas`.
- "Salvar como" (`save_as` em `inbox-desktop/src/main.rs`): o diálogo mostra o tipo do arquivo (ex.: `Arquivo PDF (*.pdf)`, nunca "All Files") e o arquivo gravado sempre tem extensão (`files::with_extension`; nome vindo de `download_name`, em que ponto no meio do nome não vale como extensão). Testes: `files::tests::save_keeps_extension` e `media::tests::nomes_e_tipos`. No Windows, com "Extensões de nomes de arquivos" ocultas no Explorer: baixe um PDF chamado `Booking #38.155 receipt`, salve e abra com dois cliques.
- Link `whatsapp://send` (wa.me no navegador) com o app ainda subindo: a 2ª instância guarda o link em `early_link` até `links_ready` e ele abre na conta ativa com o `text` no rascunho. Testar no Windows: feche o app, clique o link e clique de novo logo em seguida.

- Chamadas de voz (`inbox-core/src/calls.rs`, `inbox-wa/src/calls.rs`, `client/voice.rs`, `inbox-server/src/calls.rs`): testes cobrem estados, 2ª oferta recusada, rotas 409/503/400 e o registro no chat (`ingest::tests::chamada_feita_*`: chamada feita sai como mensagem minha; "não atendida" não soma não lida).
- Conectar por número (`inbox-server/src/pair.rs`, `inbox-wa/src/client.rs`): `cargo test -p inbox-server pair` (WaClient falso). Os métodos obrigatórios novos do trait precisam entrar no `Fake` de `pair/tests.rs`. `DELETE` sem `content-type: application/json` leva 415: a tela manda `{}`. Com código vivo a biblioteca não derruba a conexão quando os QRs acabam (`disconnected: false`); quem reconecta é o app.
- `CARGO_TARGET_DIR` dividido entre worktrees pode reaproveitar crate de outra árvore: em dúvida, `touch rust/*/src/*.rs` antes.
- Histórico de ligações e `prefs.pushToTalk`: `cargo test -p inbox-core -p inbox-server` (`historico_de_ligacoes_*`, `apertar_para_falar_*`; cursor `before` inválido dá 400). Mudo pedido enquanto se atende (`voice_mute` sem handle em `Connecting`) só se prova com ligação real. A rota lê só o banco e não entra em `tests/api-contract.json` (o Node não a tem).
- `inbox-audio`: testes do conversor (48k/2ch, 44.1k/1ch → 960 amostras a 16 kHz) e do AEC em eco sintético. Som real só com `cargo run -p inbox-audio --example eco_local` na máquina do Renan (fala → ouve de volta sem microfonia).

- Link de convite e permissões de grupo: `group_tests` sobe o servidor com um `WaClient` falso (`start_with`); método novo na trait entra também no falso. Aplicação real no grupo só com WhatsApp real.
- `CARGO_TARGET_DIR` dividido entre clones do repositório: os crates do workspace têm o mesmo hash e a checagem é por data, então um clone pode ligar o `inbox-core` do outro (erro "no `X` in `wa`"). Use um alvo por clone.
- Bloqueio do app (mudou `password.rs`, `lock.rs` ou um toast): `cargo test -p inbox-server lock` e `password`, `cargo test -p inbox-desktop bloqueado`. O relógio é injetado: nada de `sleep`. Todo toast novo com dado de conversa passa por `show_toast` (`main.rs`), nunca direto por `toast::show`; canal novo da ponte já nasce descartado no bloqueio (`policy::allowed_while_locked`).
- Câmera (`inbox-camera`, `inbox-server/src/camera.rs`): `cargo test -p inbox-camera` (escolha do modo e conversões) e `cargo test -p inbox-server camera` (rota, travas, prazo, câmera solta, com `FakeCamera`). `windows.rs` só compila no Windows: o CI (job `windows`) é quem prova. Não provam: câmera física.
- Vídeo recebido na chamada (`inbox-video`, `inbox-wa/src/video.rs`, `inbox-server/src/video.rs`): `cargo test -p inbox-video` (ida e volta e perda, com o RTP/SRTP da biblioteca), `cargo test -p inbox-wa voice` (oferta com a opção ligada e desligada) e `cargo test -p inbox-server video` (WebSocket). O `openh264` compila C++ do fonte embutido. Não provam: celular real, imagem no WebView2.
- Própria câmera na chamada (`inbox-video/src/encoder.rs`, `inbox-wa/src/camera.rs`, `video.rs`, `calls.rs`, `client/voice.rs`, `inbox-core/src/call_camera.rs`): `cargo test -p inbox-video encoder`, `cargo test -p inbox-wa camera` e `voice` (câmera falsa e a biblioteca de mentira `FakeLink`: enviar, desligar, trocar, pedir e aceitar vídeo, falhas, todo fim solta) e `cargo test -p inbox-server video` e `camera` (rotas, `own-video`, bloqueio, prévia que cede). A vez da câmera é uma só (`SharedCamera`), da prévia e das chamadas de todas as contas. `video_settle` concilia o estado da câmera com o da biblioteca: caminho novo que liga ou desliga muda o `Slot` e o chama, sem falar com a biblioteca direto. Tudo que solta uma chamada confere `opened == released`. O `Call` só vai à tela por `Calls::tell` (`emit_call`), que manda o estado de agora. Quem liga a câmera depois de um `await` lê `calls.releases()` antes dele. A porta `gate` do `FakeLink` prende `start` e `accept` para testar o que acontece no meio. Não provam: o que `voice_dial` e `voice_accept` entregam à biblioteca numa ligação real, o celular mostrar a imagem, câmera física.

- Conversas trancadas (mudou `chat_lock.rs`, rota, evento ou consulta que lê conversas ou mensagens): `cargo test -p inbox-core cache_tests`, `cargo test -p inbox-server chat_lock`, `cargo test -p inbox-ai trancada`. A marca fica em `locked_chats`, por JID, fora de `chats`: apagar a conversa ou zerar tudo não a tira. Consulta nova que atravessa conversas usa `NOT_LOCKED` (view `locked_jids`, com os LIDs) e entra no teste do `store.rs`; rota nova com o jid no caminho entra em `routes_of`, com o jid no corpo chama `Ctx::missing` e entra em `token_do_mcp_nao_distingue_trancada_de_inexistente`; ferramenta nova do MCP entra sozinha no teste que compara a trancada com um número sem conversa; evento novo sai por `AppState::broadcast`, com o jid em `jid`, `chatJid`, `chat` ou `message`.
- Vídeo de conversa trancada: a imagem mostra quem é, então com a pasta fechada a chamada em curso vai para a tela sem `video` (`call_view`), `/api/calls/video` responde 409 e a conexão aberta fecha no quadro seguinte (`call_video_hidden`). Teste `chamada_de_trancada_so_mostra_o_video_com_a_pasta_aberta` (`cargo test -p inbox-server video`). Rota nova que mostre imagem ou som de chamada confere o mesmo.

## Evidência obrigatória
- Saída do `cargo test` e das duas paridades em `.verificacao/<data>-<branch>/`.

## Limites
- Não verificável aqui nem na nuvem: áudio e vídeo reais e chamadas com WhatsApp real (cenários da `docs/features/chamadas-voz-video/spec.md`), WhatsApp real (`inbox-wa`, QR, envio, mídia, `ServerAck`), app Tauri no Windows (bandeja, instalador, atualização), IA real, MCP registrado no Claude Code real.
- Trocar do Baileys para o whatsapp-rust exige parear de novo (sessão em `DATA_DIR/wa-rust/`).
