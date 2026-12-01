# Velocidade e garantia de recebimento e envio, e o "Atualizando"

- Nível: 2 (desempenho em servidor, banco e interface; usuário com muitas mensagens)
- Etapa: 7 de 7 Entregar
- Próximo passo: decidir merge sem print do selo e a regra da IA em Aguardando · com você
- Branch e PR: t3/velocidade-recebimento · https://github.com/Betinhos-Executive-Service/whatsapp-inbox/pull/147
- Protótipo: A, selo com contagem ("Recebendo N mensagens" → "Tudo em dia · N recebidas" por 3 s)
- Go: 01/12/2026 11:14 por Renan (card)
- PROD: ainda não
- Atualizado: 01/12/2026 11:03

## Fatos medidos (notebook Betinhos-Renan, 01/12/2026)
- Texto enviado: média de 0,6 s em 3.055 envios; 22 passaram de 3 s (envios.log).
- A fila offline terminou pelo limite de 90 s em 51 de 71 conexões, com 0 a 86 mensagens; a tela fica em "Atualizando" esse tempo todo (conexao.log).
- Os 13 envios que falharam no outro notebook caíram no segundo de uma queda 428 (Wi-Fi/DNS); tratado no PR #146.

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 01/12/2026 | Dores a atacar: demora para abrir, mensagem que chega tarde ou some, envio que falha ou demora | relato do power user | Renan |
| 01/12/2026 | Volume de referência: 1 a 3 mil conversas | conta do power user | Renan |
| 01/12/2026 | "Atualizando" com progresso real ("Recebendo N mensagens"), que some quando param de chegar, com o app livre para uso | hoje espera 90 s à toa | Renan |
| 01/12/2026 | Escopo: abrir rápido e Atualizando real; receber em lote; envio rápido para grupo e índice do reenvio; lista leve | mapeamento de gargalos (itens 1 a 5) | Renan |
| 01/12/2026 | IA (classificação e transcrição) das mensagens que chegaram com o app fechado: só nas conversas abertas | economiza tokens e tempo na abertura | Renan |
| 01/12/2026 | IA da fila só em conversas que estavam Abertas (Aguardando fica de fora); conversa nova conta como Aberta | economizar; corrige a leitura da tarefa 2, que incluía Aguardando | Renan |
| 01/12/2026 | Garantia de envio continua como hoje (relógio, tique, aviso com Reenviar); sem fila persistente | escolha do Renan | Renan |

## Tarefas e provas
| # | Tarefa | Depende de | Cenário (ação → resultado) | Prova | Nível | Resultado |
|---|---|---|---|---|---|---|
| 1 | Fila sem retenção e fim por inatividade (5 s), com `received` no estado. Arquivos: `server/whatsapp.ts`. Modelo: Opus (risco de perder mensagem) | - | cenários 1, 2, 3 | teste com socket e buffer falsos: lotes saem durante a fila; fim 5 s após a última; fila vazia termina sozinha; nenhum evento perdido | 4 | feito: `tests/offline-sync.test.ts` (7 testes, emissor real `makeEventBuffer` do Baileys) passa: lotes saem durante a fila, cada evento uma vez; fim por inatividade, aviso e teto; fila vazia; `received` no estado; queda no meio. Sem o flush do tique o teste dos lotes falha. `pnpm typecheck` e `pnpm test` (328) verdes. Extra: `desktop/main.ts` só avisa número duplicado ao conectar (o estado agora volta a cada segundo durante a fila) |
| 2 | Ingestão em lote: uma transação por lote, `getChat` uma vez por conversa, cede o loop a cada 200; IA e transcrição do atraso só em conversas abertas. Arquivos: `server/whatsapp.ts`, `server/db.ts`, `server/app.ts`. Modelo: Opus | 1 | cenários 4, 6 | teste com 2.000 mensagens: tempo, nº de transações e de broadcasts, outro pedido respondido em < 300 ms; mesmas linhas no banco que hoje | 4 | feito: `tests/upsert-batch.test.ts` (8 testes). 2.000 mensagens `append` em 50 conversas: 2.000 linhas, uma vez cada (duplicada no lote ignorada), 2.000 eventos `message`; 11 a ~25 transações (fatia de até 200 ou 50 ms) contra 2.001 antes; 160–600 ms isolado contra 550–5.500 ms do código anterior (`055adaa`), que travava o loop o tempo todo. Durante a rajada, `setTimeout(0)` em 17–55 ms e pedido HTTP em 49–170 ms (limite 300); maior trava do loop 30–110 ms. Banco igual ao caminho mensagem a mensagem (no teste) e ao código anterior (mensagens, conversas, contatos e eventos; só muda o horário de `deleted_at`). IA da fila: só depois do fim e só em conversa que não estava resolvida nem arquivada antes da fila (aguardando e nova entram); áudios baixados um por vez. `notify` igual a hoje. `pnpm typecheck` e `pnpm test` (336) verdes; servidor sobe com `WA_DISABLED=1` (`/api/chats` 200). Não verificado: rajada real do WhatsApp |
| 3 | Envio para grupo com `cachedGroupMetadata` e índice `messages_id`. Arquivos: `server/whatsapp.ts`, `server/db.ts`. Modelo: Sonnet | - | cenários 7, 8 | teste: `makeWASocket` recebe o cache e o envio não chama `groupMetadata`; `EXPLAIN QUERY PLAN` do `rawMessage` usa o índice | 4 | feito: `tests/group-cache.test.ts` (6 testes) passa: com o grupo guardado `cachedGroupMetadata` devolve sem chamar `groupMetadata`; sem dado busca uma vez e guarda; falha (saiu do grupo) vira `undefined`; `group-participants.update` descarta a lista e o envio seguinte pega a nova; entrada com mais de 30 min é buscada de novo; `EXPLAIN QUERY PLAN` do `rawMessage` usa `messages_id` em banco novo e em banco que já existia (índice apagado e recriado ao reabrir). `pnpm typecheck` e `pnpm test` (342) verdes. Não verificado: envio real a grupo |
| 4 | Lista leve: fim da fila sem `reload` inteiro; `reload` preserva objetos de conversas iguais. Arquivos: `ui/main.tsx`. Modelo: Sonnet | 1 | cenário 9 | teste de unidade da junção (objetos iguais mantêm identidade) | 4 | feito: `tests/chat-list.test.ts` (5 testes): `mergeChats` mantém a referência das conversas iguais (comparação campo a campo, aninhados por JSON), troca só as que mudaram, remove as que sumiram, segue a ordem da lista nova e devolve o mesmo mapa sem mudança; 3.000 conversas iguais em ~50 ms. O fim da fila deixou de chamar `reload`: a lista já recebe cada mudança por `chat`/`message` e o `reload` do histórico durante a fila; ficou só o `inbox:resync` da conversa aberta. `reload` agora usa `mergeChats`. `pnpm typecheck` e `pnpm test` (353) verdes. Não verificado: redesenho real no navegador |
| 5 | Selo variação A. Arquivos: `ui/main.tsx`, `ui/api.ts`, `ui/app.css`. Modelo: Sonnet | 1 | cenário 5 | print no navegador sem WhatsApp com estado simulado (precisa de RAM livre ≥ 4 GB) | 3 | feito: `tests/sync-badge.test.ts` (6 testes): Atualizando com 0 ou sem `received` (servidor antigo), "Recebendo 128 mensagens" (aviso, spinner), "Recebendo 1 mensagem", "Tudo em dia · 128 recebidas" (sucesso, check), "1 recebida", terminou com 0 volta a Conectado, desconectado/reconectando inalterados; após 3 s volta a Conectado, timer limpo ao desmontar, nova fila ou queda durante o aviso o encerram. `Connection.received?` em `ui/api.ts`; sem CSS novo (usa `pill--warning|success`). print: não provado (RAM) |
| 6 | Correções da revisão (achados 1–6). Arquivos: `server/whatsapp.ts`, `ui/sync-badge.ts`, `ui/main.tsx`. Modelo: Opus | 1–5 | revisão | um teste por achado, que falha antes e passa depois | 4 | feito: (1) banco fechado no meio do lote: fatia que não avança encerra o lote (antes: laço infinito com log a cada giro; `tests/upsert-batch.test.ts`); (2) `groups.update` com participantes (lista completa do `groupFetchAllParticipating`/aviso dirty) guarda no cache, parcial descarta (antes: esvaziava o cache; `tests/group-cache.test.ts`); (3) a fila conta na saída do socket, antes da fila `ordered`; lote gravando conta como atividade; aviso e inatividade só encerram com a fila `ordered` vazia, o teto não espera (antes: terminava com 20 de 6.020 por gravar; `tests/offline-sync.test.ts`, 2 testes); (4) fim da fila volta a reler a lista com `mergeChats` via `createSyncEnd` (`tests/sync-badge.test.ts`); (5) "Tudo em dia" usa o `received` do estado final (antes: 0 ou N velho; `tests/sync-badge.test.ts`); (6) eco de envio deste aparelho (`fromMe` com status PENDING) não conta nem adia o fim; `fromMe` do celular (SERVER_ACK) conta; na dúvida conta (`tests/offline-sync.test.ts`). Tratadores do socket saíram de `open()` para `listen()` (sem mudar comportamento) para os testes usarem socket falso. Os 7 testes falharam antes da correção e passam depois. `pnpm typecheck` e `pnpm test` (360) verdes. Não verificado: WhatsApp real; recarga da lista no navegador; eco de envio com recibo de entrega fundido no mesmo lote retido ainda conta (a mais, nunca a menos) |

## Pendências e fora de escopo
- Fila de envio que sobrevive a fechar o app: fora de escopo (decisão de 01/12/2026).
- fsync por chave de sessão (H3): fora de escopo, é a proteção do PR #142; risco alto.
- Busca FTS e virtualização da conversa aberta: fora de escopo, não são dores do power user.
- Revisão, achado 7 (aceito): notificação de mensagem ao vivo espera o lote da fila em andamento na fila `ordered` (atraso de até alguns segundos numa rajada grande).
- Revisão, achado 7 (aceito): fatia cujo commit falha desfaz até 200 mensagens (`UPSERT_SLICE`), que ficam só no log; antes era uma por mensagem.

## Retro
-
