# Tradução automática de mensagens

- Nível: 2 (servidor, IA, Configurações, conversa e campo de mensagem)
- Etapa: 7 de 7 Entregar e retro
- Próximo passo: merge do PR #167 (publica o release) e QA no app · com você
- Branch e PR: t3/traducao-automatica-mensagens · https://github.com/Betinhos-Executive-Service/whatsapp-inbox/pull/167
- Protótipo: sem protótipo (segue o visual da transcrição de áudio)
- Go: 07/12/2026 15:15 por Renan (clique no card)
- PROD: ainda não
- Atualizado: 07/12/2026 15:14

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 07/12/2026 | Tradução usa a mesma IA do rascunho (DeepSeek ou Claude, Configurações › IA) | Uma escolha só de IA no app | Renan |
| 07/12/2026 | Recebida traduzida: original fica, tradução embaixo com o idioma de origem (como a transcrição) | Não perder o texto original | Renan |
| 07/12/2026 | No campo: dica "Tab · traduzir para <idioma>"; Tab troca o texto pela tradução, envio continua no Enter, Ctrl+Z desfaz | Revisar antes de enviar | Renan |
| 07/12/2026 | Idioma de envio detectado nas últimas mensagens do contato, com opção de fixar outro na conversa | Funciona sozinho e permite corrigir | Renan |
| 07/12/2026 | Assumido: opção geral nas Configurações + exceção por conversa (padrão/sempre/nunca), como a transcrição; traduções em cache | Mesmo modelo que o usuário já conhece; não pagar duas vezes | Renan Code |
| 07/12/2026 | Assumido: detecção de idioma local sem dependência nova (palavras comuns + escrita Unicode), IA só para mensagem com 12+ letras que não for claramente do idioma padrão | Não chamar a IA a cada mensagem em português; sem mexer no lockfile | Renan Code |
| 07/12/2026 | Opção geral vem ligada | Mostrado no plano antes do Go | Renan (Go) |

## Tarefas e provas
| # | Tarefa | Depende de | Cenário (ação → resultado) | Prova | Nível | Resultado |
|---|---|---|---|---|---|---|
| 1 | Servidor: idioma padrão e opção geral nas prefs; colunas `auto_translate` e `translate_lang` em `chats`; `server/translate.ts` (detecção + prompt + cache em `data/translations`); tradução automática de recebidas com evento `translation`; `POST /api/translate` para o campo; testes | — | Recebida em inglês com opção ligada → evento `translation` com texto em pt-BR; recebida em pt → nada chamado | `pnpm test` no CI (381/381) e na VM cloud | 4 | passou (local) |
| 2 | Configurações: idioma padrão (lista) e "Traduzir mensagens recebidas"; menu da conversa: traduzir padrão/sempre/nunca e idioma da conversa (automático ou fixo) | 1 | Trocar idioma e salvar → reabrir mostra o salvo; menu da conversa grava a exceção | dev server `WA_DISABLED=1` + print | 4 | passou (local) |
| 3 | Conversa: tradução abaixo do balão com "Traduzido do <idioma>", ao vivo pelo evento e do cache ao abrir | 1 | Mensagem do seed em inglês → tradução aparece embaixo, original intacto | dev server + print | 4 | passou (local) |
| 4 | Campo: dica "Tab · traduzir para <idioma>" quando o idioma da conversa ≠ padrão e há texto; Tab troca pelo texto traduzido; não briga com menção, emoji e resposta rápida | 1 | Conversa em inglês, digitar "bom dia, o motorista chega às 8h" + Tab → campo em inglês; Ctrl+Z volta | dev server + print | 4 | passou (local) |

## Pendências e fora de escopo
- Traduzir áudio transcrito, legendas de mídia e mensagens antigas em lote: fora de escopo.
- Não verificável fora do Windows: app desktop com WhatsApp real e IA real; QA no app depois do release.

## Retro
- A tabela `ai_usage` tinha CHECK no `kind` e rejeitava `traduzir`; nem os testes nem a revisão pegaram, só a prova na VM (Tab). Teste novo cobre o caso.
- Sem `node_modules` local, typecheck só no CI: a revisão por leitura não substitui a prova executada.
- A dica do Tab aparece mesmo com o texto já no idioma do contato (a tradução volta igual e é descartada): pendência menor.
