# Spec: velocidade e garantia de recebimento e envio

## Objetivo
Para quem tem de 1 a 3 mil conversas: o app abre e mostra as mensagens que chegaram com ele fechado em segundos, sem travar; o "Atualizando" mostra o progresso real e some quando param de chegar; enviar para grupo não espera consulta desnecessária.

## Fora de escopo
Fila de envio persistente; fsync das chaves de sessão (proteção do PR #142); busca FTS; virtualização da conversa aberta; mais de 5.000 conversas.

## Cenários de aceite
1. Reabrir o app com 2.000 mensagens na fila → elas aparecem na lista em lotes conforme chegam (não tudo de uma vez depois de 30–90 s).
2. Fila sem aviso de fim do WhatsApp → o "Recebendo" termina 5 s depois da última mensagem da fila (hoje: 90 s fixos).
3. Fila vazia → nenhum "Recebendo"; o selo vai direto para "Conectado" em até 5 s.
4. Durante a rajada de 2.000 → o servidor responde a outro pedido (lista, envio) em menos de 300 ms; nenhuma mensagem é perdida ou duplicada no banco.
5. Selo (variação A): "Recebendo N mensagens" com N crescendo; ao terminar, "Tudo em dia · N recebidas" por 3 s, depois "Conectado".
6. Mensagens da fila em conversas resolvidas ou arquivadas → não são classificadas nem transcritas pela IA; nas abertas, sim (uma por vez, depois da fila).
7. Envio para grupo com a lista de participantes já guardada → o Baileys não busca os metadados do grupo na rede.
8. Pedido de reenvio do contato (`rawMessage`) → consulta pelo índice de `messages.id`, sem varrer a tabela.
9. Fim da fila → a lista não é recarregada inteira; recarga (`reload`) mantém as linhas que não mudaram sem redesenhar.

## Dados e schema
- SQLite local (`server/db.ts`): índice novo `messages_id on messages(id)`, criado no boot com `create index if not exists` (uma vez; cerca de 1 s em 300 mil linhas). Sem coluna nova.
- `ConnectionState` (`server/whatsapp.ts`, `ui/api.ts`): campo novo `received` (mensagens da fila até agora).

## O que depende do que muda
- `endSync`, `syncing` e o selo: `ui/main.tsx` (`ConnectionPill`, botão Recarregar, `refreshing`), evento `inbox:resync` → cenários 2, 3, 5, 9.
- `messages.upsert` e `ingestAll`: notificações, não lidas, classificação e transcrição em `server/app.ts` → cenários 4, 6.
- Buffer de eventos do Baileys (`sock.ev.buffer/flush`): histórico (`messaging-history.set`) e recibos → cenário 1, sem perder evento.
- `makeWASocket`: `cachedGroupMetadata` usa o cache de `groupInfo` → cenário 7.

## Irreversível
Nada. O índice é aditivo e o resto é código.
