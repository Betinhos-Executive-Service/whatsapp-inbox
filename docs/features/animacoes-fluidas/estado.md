# Animações fluidas e microinterações

- Nível: 2 (várias telas, pedido amplo)
- Etapa: 7 de 7 Entregar
- Próximo passo: Renan testa pelo instalador do PR #174 no Windows e dá o ok para o merge · com o Renan
- Branch e PR: t3/animacoes-fluidas-microinteracoes (da `main`) · https://github.com/Betinhos-Executive-Service/whatsapp-inbox/pull/174
- Protótipo: B Fluida com quique nos detalhes, escolhido em 08/12/2026 (`prototipos/b-fluida.html`; o quique vem do `c-expressiva.html`)
- Go: 08/12/2026 06:53 por Renan (clique no card)
- PROD: ainda não
- Atualizado: 08/12/2026 09:01

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 08/12/2026 | Sem biblioteca de animação: CSS (transform e opacity) + Web Animations API em ganchos pequenos | O app não tem dependência de UI além do React; Framer Motion pesa e não resolve nada que o WAAPI não resolva aqui | Claude |
| 08/12/2026 | Sem View Transitions API | O AppImage do Tauri roda em WebKitGTK, e a transição bloqueia cliques enquanto roda | Claude |
| 08/12/2026 | Intensidade B Fluida, com quique só nos detalhes (contador, reação, enviar) | Escolha no card, depois do protótipo | Renan |
| 08/12/2026 | Nenhum travamento específico hoje; o pedido é mais animação e fluidez | Resposta no card | Renan |
| 08/12/2026 | Fluidez medida no build de produção, não no `pnpm dev` | No modo de desenvolvimento o React leva 130 a 230 ms para desenhar uma mensagem nova numa conversa longa; no build de produção, 17 ms. O app instalado usa o de produção | Claude |
| 08/12/2026 | Abrir conversa longa tem um quadro de ~67 ms de montagem que já existia; fica só relatado | Não é animação e mexer nisso é outra feature | Claude |
| 08/12/2026 | Vale para os três estilos (Clássico, Minimalista, Vidro) e respeita "Reduzir animações" e `prefers-reduced-motion` | Já existem e não podem regredir | Claude (assumido) |

## Auditoria (08/12/2026, lido no código)
Já existe: tokens de duração e curva (`ui/design-tokens.css`), entrada de modal, gaveta, aviso, seletor de emoji, barra de resposta e botão "ir ao fim", pressão e hover em botões, "Reduzir animações".

Falta:
| Ação | Hoje |
|---|---|
| Enviar e receber mensagem | O balão aparece seco e a conversa pula para o fim (`scrollTop = scrollHeight`) |
| Mensagem em outra conversa | A linha salta para o topo da lista sem deslizar; o contador não reage |
| Abrir imagem, galeria, foto de perfil | Só o fundo esmaece (200 ms); a imagem não cresce da miniatura; fechar é seco |
| Fechar qualquer coisa | Modais, Configurações, Notas, Perfil, avisos, menus e seletores somem sem saída (só Contatos tem) |
| Trocar de conversa | Troca seca |
| Campo de resposta | Troca microfone ↔ enviar, bandeja de anexos e gravação entram e saem secas |
| Estado da mensagem | Relógio → tique → lido troca seco; mensagem apagada e editada idem |

## Tarefas e provas
| # | Tarefa | Depende de | Cenário (ação → resultado) | Prova | Nível | Resultado |
|---|---|---|---|---|---|---|
| 1 | Base de movimento: `ui/motion.ts` (ponto único do `element.animate`, saída com espera, funções puras de "quem anima"), tokens de mola e saída, `ui/styles/motion.css`, `tests/motion.test.ts` · sessão principal | - | 10 | `node --test tests/motion.test.ts` | 4 | provado 08/12/2026 06:56: 10 testes passam, tipos ok |
| 2 | Roteiro de prova `.claude/skills/verificar-interface/animacoes.mjs` (Chromium sem janela, eventos simulados, vídeo, tempo de quadro) e vídeo de antes · Sonnet | 1 | 11 | roteiro roda no código de antes e grava `.verificacao/2026-12-08-animacoes/antes/animacoes.webm` | 4 | provado 08/12/2026 07:01: no antes só falham as 4 conferências de "anima"; quadros em 17 ms |
| 3 | Conversa: balão de enviar e receber, subida das anteriores, rajada, entrada ao abrir, botão "ir ao fim" (`ui/main.tsx`, `ui/styles/motion.css`) · Opus | 1, 2 | 1, 2, 3, 4, 6 | roteiro: animações presentes, rolagem no fim, quadros | 4 | provado 08/12/2026 07:09: cenas 1, 2, 3, 4, 4b e 6 ok, quadros máx 33 ms e p95 17 ms; reduzido sem nenhuma animação |
| 4 | Lista: linha desliza ao reordenar, contador com quique, esqueleto ao carregar (`ui/main.tsx`, `ui/chat-list.ts`) · Sonnet | 1, 2 | 5 | roteiro + teste puro dos deslocamentos | 4 | provado 08/12/2026 07:15: cenas 5 e 5b ok (máx 17 ms, p95 17 ms), contador quica, troca de aba e busca não animam, reduzido sem animação; esqueleto só com esmaecer, não exercitado no roteiro |
| 5 | Visualizador: imagem cresce da miniatura e volta; galeria e foto de perfil (`ui/media.tsx`, `ui/zoomable-image.tsx`, `ui/gallery.tsx`) · Opus | 1, 2 | 7 | roteiro com mídia simulada + caso de borda do visualizador na `verificar-interface` | 4 | provado 08/12/2026 07:48: cena 7 ok em 12 rodadas seguidas (máx 17 ms, p95 17 ms); voo sai da miniatura e volta a ela, álbum sem distorcer, Esc no meio sem salto, foco volta, reduzido sem animação; vídeo só pelo plano B, sem vídeo real no teste |
| 6 | Saídas: modais, Configurações, Notas, Perfil, menus, seletor de emoji e avisos (`ui/dialogs.tsx`, `ui/settings.tsx`, `ui/notes.tsx`, `ui/profile.tsx`, `ui/message-menu.tsx`, `ui/organize.tsx`, `ui/emoji.tsx`, `Toasts`) · Sonnet | 1, 2 | 8 | roteiro: sai animado, sem clique durante a saída, foco volta; `envio-falhas.mjs` passa | 4 | provado 08/12/2026 08:12: cena 8 ok em 3 rodadas (Configurações, Notas, Perfil, modal de favoritas, menus da conversa e da mensagem, emoji, avisos); saída roda nos três estilos; reduzido fecha na hora; `envio-falhas.mjs` roda igual. Sem cena própria: demais modais (mesmo mecanismo), painel de contatos, mídias da conversa |
| 7 | Microinterações: enviar ↔ microfone, bandeja de anexos, reação, tique, estrela, seleção, abas de Configurações, estados vazios · Sonnet | 1, 2 | 9 | roteiro + prints | 4 | provado 08/12/2026 08:23: cena 9 ok em 3 rodadas (Enviar entra com quique na primeira letra e não pisca por tecla, microfone volta em até 160 ms; reação nova quica e a antiga fica parada; estrela e alfinete quicam só quando marcados agora; aba das Configurações em 200 ms; selo de conexão; anexo na bandeja), cena 10 cobre botão, reação e aba com animações reduzidas, `envio-falhas.mjs` até o fim, 333 testes. Tique já vinha da tarefa 3 e a barra de seleção já tinha entrada: sem mudança. Barra de gravação e telas vazias: só a regra de estilo conferida (gravar exige microfone) |
| 8 | Prova no CI: job no `pr.yml` que roda o roteiro e guarda vídeo e medidas; passo novo na `verificar-interface` · Sonnet | 2 a 7 | 10, 11, 12 | job verde no PR, artefato com vídeo | 4 | provado 08/12/2026 09:01: job `animacoes` verde no PR #174 (run 48053032965, artefato `animacoes` com vídeo e `resumo.md`). A 1ª execução falhou porque o Playwright 1.56.1 não instala o Chromium no ubuntu-latest (26.04); job fixado no ubuntu-24.04 |

Tarefas em sequência neste worktree (todas mexem em `ui/main.tsx` e no mesmo servidor de teste). Dependências instaladas aqui com Node 26 do nvm, sem baixar o Electron, porque animação só se acerta vendo rodar.

## Pendências e fora de escopo
- Prova no app instalado (Windows) e no AppImage (WebKitGTK): com o Renan, pelo instalador do PR.
- Indicador "digitando", sons e View Transitions: fora de escopo.
- Abrir o seletor de emoji custa ~60 ms de script num quadro (já era assim antes desta feature): não é animação; fica para um trabalho de desempenho.
- Abrir conversa longa custa um quadro de ~70 ms na montagem (já era assim): idem.
- Avisos que sobram não deslizam para o lugar do que saiu; saída da bandeja de anexos e da barra de gravação sem animação.
- Revisão (Opus, 08/12/2026 08:43): 1 achado médio corrigido (o foco só voltava ~190 ms depois de fechar janela e podia ser puxado de quem já tinha clicado em outro lugar; agora volta no início da saída e não rouba), 2 baixos corrigidos (tique de entrega podia quicar fora de hora; contador de não lidas piscava um quadro) e a marcação de seleção, que faltava no cenário 9, ganhou o quique. Conferência de foco entrou no roteiro (cena 8).
- Esc apertado nos ~190 ms da saída de uma janela é engolido e não chega à camada de baixo: dentro do que a spec pede ("Esc repetido não quebra"); fica como está.
- Auditoria de uso (ux-audit Fluxo, Sonnet, 08/12/2026 09:01): aprovado com ressalvas; nada travou, piscou ou ficou preso, console e rede limpos. Corrigido: foco não voltava ao fechar Notas e Perfil; Notas e Perfil abriam sem movimento e agora entram como saem. Não corrigido (não é desta feature): a 1ª abertura de Configurações espera ~330 ms o código carregar sob demanda antes de aparecer.
- Qualidade antes do PR: 2 passadas de simplificação (1ª: contador de não lidas passou a usar `usePulse`, import sem uso removido; 2ª: nada), `vercel-react-best-practices` sem apontamento, revisão Opus com os achados acima corrigidos.

## Retro
- Funcionou: roteiro de prova (tarefa 2) antes das animações; cada tarefa nasceu com cena e medida, e a revisão e a auditoria viraram conferências novas no roteiro (foco).
- Custou: medir quadros na mesma máquina em que rodam outros navegadores dá falso alarme (quadros de 67 a 200 ms com carga 4, limpos com a máquina livre); ficou registrado no passo 12 da `verificar-interface`.
- Custou: `ubuntu-latest` virou 26.04 e quebrou o Playwright fixado; runner fixado no job.
- Custou: o servidor de teste em segundo plano foi encerrado pelo limite de tempo no meio de uma medida; subir com limite maior em sessões longas.
- Print de animação: print comum não mostra movimento; o modo `PRINTS=1` congela no meio.
