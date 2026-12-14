# Spec: tradução automática de mensagens

**Objetivo.** Conversar com contatos de outro idioma sem sair do Inbox: recebidas são traduzidas para o idioma padrão na hora; ao escrever, o Tab troca o texto pela tradução no idioma do contato.

**Fora de escopo.** Áudio transcrito, legenda de mídia, tradução em lote do histórico, tradução do que já foi enviado.

## Cenários de aceite
1. Configurações › IA: escolher "Idioma padrão" (Português (Brasil) por padrão; Inglês, Espanhol, Francês, Italiano, Alemão, Chinês, Japonês, Árabe, Russo) e ligar "Traduzir mensagens recebidas" → salvo e mostrado ao reabrir.
2. Recebida de texto em idioma ≠ padrão, opção ligada (geral ou da conversa) → tradução aparece abaixo do balão com "Traduzido do inglês"; o original continua igual.
3. Recebida no idioma padrão, curta (< 12 letras), só emoji ou link → nenhuma chamada à IA.
4. Mesma mensagem de novo (reabrir a conversa, reiniciar o app) → tradução vem do cache, sem nova chamada.
5. IA sem chave ou com erro → mensagem fica sem tradução, aviso só no log; nada trava o recebimento.
6. Menu da conversa: "Traduzir recebidas" padrão/sempre/nunca e "Idioma da conversa" automático ou fixo → vale mais que a opção geral.
7. Campo de mensagem com texto, conversa cujo idioma (fixo, ou detectado nas últimas recebidas) ≠ padrão → dica "Tab · traduzir para inglês"; Tab troca o texto pela tradução; Enter envia; Ctrl+Z volta ao original.
8. Com menção, emoji ou resposta rápida aberta, o Tab continua fazendo o que fazia.

## Dados
- SQLite local (`server/db.ts`): `chats.auto_translate` (text "on"/"off"/null), `chats.translate_lang` (text código ISO 639-1 ou null = automático). Settings: `translate_lang` (padrão "pt"), `auto_translate` ("1"/"0").
- Cache: `data/translations/<jid>/<id>.json` com `{ from, to, text }`.
- Nenhum Dataverse, nenhum schema externo.

## Quem depende do que muda
- `Chat` ganha dois campos: `ui/api.ts`, `tests/fake-api.ts`, `server/mcp.ts` (lê chats; só campos novos opcionais).
- Tab no campo (`ui/main.tsx` ~3080–3145): menção, emoji e resposta rápida mantêm prioridade (cenário 8).
- Texto da mensagem vai para a IA escolhida (DeepSeek ou Claude), como já acontece no rascunho.

## Irreversível
Nada. Colunas novas e nullable; desligar a opção volta ao comportamento atual.
