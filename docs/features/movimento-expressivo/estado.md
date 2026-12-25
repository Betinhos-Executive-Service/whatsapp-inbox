# Movimento expressivo (sistema único de animações)

- Objetivo: todas as animações do Inbox num sistema único de movimento, moderno e calibrado pela frequência de uso
- Pronto quando: roteiro de animações verde no PR, com vídeo de antes e depois nos 3 estilos, e o Renan sentiu no app pelo instalador do PR
- Fora do escopo: layout, cor, texto, sons, componentes do Design System (`ui/ds/`), popup de atualização e instalador
- Nível: 2 (várias telas, questão de gosto)
- Etapa: 7 de 7 Entregar
- Próximo passo: CI verde no PR; medir a fluidez do Vidro numa máquina com placa de vídeo; Renan usa o instalador do job `windows` (C18) e decide o merge · com você
- Branch e PR: claude/determined-allen-9iqzvx (da `main`) · [#208](https://github.com/Betinhos-Executive-Service/whatsapp-inbox/pull/208), rascunho até a fluidez do Vidro ser medida com placa de vídeo
- Protótipo: C · Expressiva, escolhida em 24/12/2026 (`prototipos/tres-direcoes.html`, que guarda as três para comparação)
- Go: 24/12/2026 19:58 por Renan (clique no card)
- PROD: ainda não
- Atualizado: 25/12/2026 04:15

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 24/12/2026 | Contrato confirmado; nada específico incomoda hoje, o pedido é "o melhor que der" | Respostas no card | Renan |
| 24/12/2026 | Direção C · Expressiva (quique e cascata em quase tudo, percursos maiores) | Escolha no card, depois de ver o protótipo no celular. A recomendação era a B; o risco dito foi cansar em quem responde o dia inteiro | Renan |
| 24/12/2026 | Refazer o sistema e reaplicar em todas as telas, em vez de reescrever cada animação do zero | A base do #174 já usa só `transform`/`opacity`, saída mais curta e "Reduzir animações"; o que faltava era vocabulário único (hoje ~50 keyframes, 5 esmaeceres iguais, dois conjuntos de duração) | Claude |
| 24/12/2026 | Molas geradas por função (`spring(ms, quique)` → `linear()`), com curva substituta para motor sem `linear()` | Uma tabela de fichas vira a única fonte; trocar a intensidade depois é trocar a tabela | Claude |
| 24/12/2026 | Desfoque só em coisa pequena; painel, modal e imagem não desfocam | `filter: blur()` em área grande pesa sem placa de vídeo (CI) e no WebKitGTK | Claude (assumido) |
| 24/12/2026 | Trocar de conversa em sequência rápida (menos de 600 ms) não anima | É a ação mais repetida do dia; cascata a cada seta do teclado vira espera | Claude (assumido) |
| 24/12/2026 | Um PR só, mesmo acima de ~600 linhas | Fatiar deixaria o app publicado com duas linguagens de movimento misturadas; a sessão só pode subir uma branch | Claude |
| 24/12/2026 | Sem biblioteca e sem View Transitions (mantido do #174) | Mesmos motivos: peso, WebKitGTK e bloqueio de clique | Claude |

## Antes (24/12/2026, código da `main` em 82c1edb)
Roteiro `.claude/skills/verificar-interface/animacoes.mjs --so-medir` no build de produção: 21 cenas ok, quadro mais longo 83 ms (enviar, gravando vídeo), p95 17 ms. Vídeo em `.verificacao/2026-12-24-movimento/antes/` (fora do git); prints do meio de cada movimento em `prints/antes-*.png`.
Hoje: entrada 260 ms e saída 190 ms com curva fixa; mola (~9% de passagem) só em contador, reação, enviar e tique; abrir conversa esmaece 260 ms; menus sobem 2 a 4 px sem origem; avisos não se reacomodam; abas trocam secas; bandeja de anexos e gravação saem secas.

## Tarefas e provas
| # | Tarefa | Depende de | Cenários (IDs da spec) | Modelo | Feita |
|---|---|---|---|---|---|
| 1 | Base: `spring()` e tabela de fichas em `ui/motion.ts`; fichas e vocabulário único de keyframes em `ui/styles/motion.css`; números soltos de `ui/*.tsx` e `ui/app.css` passam a usar fichas; `tests/motion.test.ts`; seção "Movimento" no `DESIGN.md` · prova: `node --test tests/motion.test.ts tests/estilos-escopo.test.ts` e typecheck (tela: emil-design-eng) | - | C13, C16, C17 | Sonnet | 24/12/2026 · 16 testes de movimento e 354 da suíte ok; roteiro: 15 cenas ok, 6 conferências presas a tempos antigos (tarefa 2) |
| 2 | Roteiro de prova: `animacoes.mjs` aceita a linguagem nova e ganha cenas (cascata ao abrir, origem do menu, pilha de avisos, indicador de aba, bandeja e gravação) e passada nos 3 estilos; job `animacoes` do `pr.yml` · prova: roteiro roda no código da tarefa 1 e só falham as cenas ainda não construídas | 1 | C14, C15 | Sonnet | 24/12/2026 · roteiro verde nos 3 estilos na VM (Clássico 21 cenas, Minimalista e Vidro 11 cenas principais cada); job do CI só prova depois do push |
| 3 | Conversa: balão de enviar e receber, subida das anteriores, rajada, tique que se desenha, "digitando…", cascata ao abrir com trava de sequência rápida, botão "ir ao fim" (`ui/main.tsx`) · prova: cenas 1, 2, 3, 4, 6 do roteiro (tela: emil-design-eng) | 1, 2 | C1, C2, C3, C4, C6 | Opus | 24/12/2026 · roteiro verde nos 3 estilos; rajada 20 de 20 rodadas sem falha (antes 2 falhas em 15); 356 testes ok |
| 4 | Lista e abas: deslize com mola, contador que rola, alfinete; indicador deslizante nas abas da lista e das Configurações (`ui/main.tsx`, `ui/settings.tsx`) · prova: cenas 5, 5b e a nova de abas (tela: emil-design-eng) | 1, 2 | C5, C11 | Sonnet | 24/12/2026 · roteiro verde nos 3 estilos com a cena 11 (abas); 358 testes ok; abas paradas iguais às de antes (diferença máxima 1/255 no Clássico) |
| 5 | Menus e seletores: origem no clique ou no botão, cascata dos itens, seletor de reação e de emoji, respostas rápidas (`ui/message-menu.tsx`, `ui/organize.tsx`, `ui/emoji.tsx`, `ui/quick.tsx`) · prova: cena 8 (menus) e a nova de origem (tela: emil-design-eng) | 1, 2 | C8 | Sonnet | 24/12/2026 · roteiro verde nos 3 estilos com a cena 12 (origem e cascata); 359 testes ok |
| 6 | Modais, painéis e avisos: entrada com mola e cascata, interrupção, saídas; pilha de avisos (`ui/dialogs.tsx`, `ui/settings.tsx`, `ui/contacts.tsx`, `ui/notes.tsx`, `ui/profile.tsx`, `ui/exit.tsx`, `Toasts`) · prova: cena 8 (painéis), a nova de avisos e `envio-falhas.mjs` (tela: emil-design-eng) | 1, 2 | C9, C10 | Sonnet | 25/12/2026 · roteiro verde nos 3 estilos com as cenas 13 (modais e painéis) e 14 (pilha de avisos), Vidro 3 de 3; `envio-falhas.mjs` ok; 360 testes ok |
| 7 | Visualizador: voo com mola, volta sem quique, interrupção no meio (`ui/media.tsx`, `ui/gallery.tsx`) · prova: cena 7 em 10 rodadas (tela: emil-design-eng) | 1, 2 | C7 | Opus | 25/12/2026 · feita na sessão principal, sem subagente (o código já veio da tarefa 1; faltava prova): cena 7 ampliada, 10 de 10 rodadas isolada no Clássico e verde nos 3 estilos |
| 8 | Microinterações e o que sobrou: enviar ↔ microfone, reação, estrela, marcação, bandeja de anexos, gravação, barra de resposta e de seleção, faixa de chamada nas fichas (`DESIGN.md` junto) · prova: cena 9 e a nova de bandeja e gravação (tela: emil-design-eng) | 1, 2 | C12 | Sonnet | 25/12/2026 · roteiro verde: Clássico 2 de 2, Minimalista 1 de 1, Vidro 2 de 2; `envio-falhas.mjs` código 0; 23 testes de movimento, 361 da suíte, typecheck ok |
| 9 | Revisar e entregar: `code-review`, `qualidade-antes-do-pr`, `verificacao-manter`, `ux-audit` Fluxo, vídeo de depois, PR | 3 a 8 | C14, C15, C18 | Sonnet (revisão) | 25/12/2026 · roteiro verde nos 3 estilos (5 de 5 rodadas, duas com `LENTO=3`), 3 passadas de simplificação, revisão de código com 1 achado corrigido, vídeos em `videos/`; C14 não provado no Vidro (sem placa de vídeo) |

Tarefas 3 a 8 em sequência (todas mexem em `ui/main.tsx`, `ui/app.css` e no mesmo servidor de teste).

Achados da tarefa 1 para as seguintes:
- Tarefa 2: o roteiro ainda cobra tempos antigos (microfone em 160 ms, aba em 220 ms, reação parada antes dos 836 ms da mola `detail`) e mede "sai do DOM" a partir do clique no X, que o Playwright só dá quando o modal para de se mexer (448 ms da mola `panel`).
- Tarefa 6: painel "Nova conversa" entra de `translateX(-100%)` com quique e passa ~9 px do lugar, abrindo fresta à esquerda; estender o fundo do painel para fora da borda (ou tirar o quique de quem encosta na borda).
- Tarefa 7: a volta da imagem para a miniatura caiu de 240 para 170 ms (ficha `exit`); conferir se o percurso longo não fica seco.
- Tarefa 8: `ui/call.tsx` ainda liga a saída 200 ms antes do fim por número próprio.

Achados da tarefa 2:
- Tarefa 3: cena 6 (rajada) falha cerca de 1 em 10 no Clássico: depois de 10 mensagens em 1 s a conversa para 58 px antes do fim, sem o botão "ir ao fim" (`scrollHeight 6393, scrollTop 5720, clientHeight 615`); a cena 3 costuma falhar junto. O roteiro antigo reproduz igual; não verificado se já existia na `main`.
- Tarefa 5: clicar fora do menu da mensagem em cima de outra conversa troca de conversa e o menu some sem animação de saída.
- Roteiro: `ESTILO=classico|minimal|glass`; ajudantes `usa`, `esperaFicha`, `esperaAnims`, `cascata`, `vigiaQuique` e `scene(..., { principal: true })` para a cena rodar também nos outros dois estilos.

Achados da tarefa 3:
- Causa do defeito da rajada: linha deslocada por `transform` aumenta o `scrollHeight`; com a subida anterior em andamento a distância até o fim passava de 120 px e a conversa deixava de acompanhar. Agora a altura é medida pelo layout (`contentHeight`, `belowView` em `ui/main.tsx`). O cálculo antigo é o mesmo da `main` (lá as animações mais curtas tornam o caso mais raro: inferência, não reproduzido).
- Tarefa 4: contador da lista usa `<RollingCount value={...} className="count" />` de `ui/rolling-count.tsx`; sem `key` com o valor (remontar perde a rolagem); não aceita `ref`, então o quique do selo (`usePulse` em `countEl`) vai num elemento em volta.
- Decisões: cascata do mais novo para o mais antigo (o protótipo ia de cima para baixo); desfoque do balão dura até ele chegar ao lugar (~180 ms; no protótipo sumia atrás do campo); no Minimalista os meus balões crescem da esquerda; abrir pela busca não faz cascata; o primeiro "online" depois de abrir aparece parado.

Achados da tarefa 4:
- Destaque das abas: `<TabIndicator active={aba} />` (`ui/tab-indicator.tsx`) como último filho do `tablist`; desliza por FLIP com `fast`. Nas abas da lista, no Clássico, uma camada com os rótulos em branco é recortada (`clip-path`) junto com a pílula, para a cor do texto trocar exatamente na borda dela (a primeira versão trocava a cor por transição e deixava letras apagadas no meio do deslize).
- `ui/settings.tsx`: a aba pedida ao abrir (`initialTab`) só valia depois do primeiro desenho; corrigido (senão o destaque deslizaria da aba antiga).
- Tarefa 9 (C14): no Vidro a cena 11 deu quadro de 117 ms na VM sem placa de vídeo (as outras do Vidro, 50 a 83 ms); no Clássico e no Minimalista, 17 a 33 ms. Causa não investigada (palpite: abrir as Configurações com desfoque de fundo).
- No Minimalista o contador da lista é um ponto de 8 px (já era): o ponto quica, o número rolando não aparece.

Achados da tarefa 5:
- Origem: `growFrom`/`growFromButton` (`ui/motion.ts`) gravam `transform-origin` em px no painel, a partir do clique ou do centro do botão (`originIn` prende o ponto ao painel). Cascata dos itens de menu só até o 4º (38 ms cada; a primeira versão ia até o 6º e o menu só ficava legível depois de ~340 ms); emojis do seletor de reação até o 6º; seletor de emoji grande parte de escala .9, sem cascata.
- Tarefa 6: Esc durante a entrada faz o painel saltar para o tamanho cheio antes de encolher (a saída por keyframe não parte de onde a entrada estava). Vale para menus e modais: a saída precisa partir do valor atual.
- Tarefa 6: reabrir o seletor de emoji durante a saída reaproveita a instância (`Exit` não remonta quando o valor volta a ser o mesmo): a busca não recebe foco e o Esc não fecha.
- Vidro na VM sem placa de vídeo: quadros de 117 a 150 ms também com "Reduzir animações" ligado, então o custo é do desfoque de fundo do estilo, não da animação.

Achados da tarefa 6 (modais e painéis):
- Saída de onde está: transição CSS não serve (o Chromium não cria transição ao tirar a animação; o painel ia direto à pose final). Ficou só CSS: em `[data-closing]` a entrada continua na lista, `paused`, e a saída (keyframe sem `from`) parte do valor pausado. Cada seletor de saída repete a entrada do elemento (comentário em `ui/styles/motion.css`). Medido a 83 ms da entrada: último quadro da entrada = primeiro da saída (modal escala .9289; menu .9537).
- "Nova conversa": manteve o quique; o painel fica numa moldura (`.contacts-slot`) que recorta na largura da lista e o fundo se estende 10% à esquerda. Sem fresta nos 3 estilos.
- `Exit` remonta o conteúdo quando o mesmo valor volta no meio da saída (foco e Esc do seletor de emoji reaberto).
- Roteiro: a conferência "abre na hora" com animações reduzidas falhava no Vidro em 2 de 3 rodadas (a animação de .01 ms ainda não tinha andado depois de dois quadros); agora espera ela acabar, no máximo 300 ms. Vidro 2 de 2 depois disso.
- Os diálogos desenhados pelo `Dialog` do Design System ("Descartar alterações?" e confirmações) não recebem esta linguagem: `ui/ds/` está fora do escopo.

Achados da tarefa 6 (pilha de avisos):
- Pose por nível em `toastPoses` (`ui/motion.ts`): atrás, 9 px por nível, escala `1 - nível × .06`, opacidade `1 - nível × .18`; aberta (mouse em cima ou foco de teclado dentro), vira lista e o tempo dos avisos de sucesso para. O script grava `--toast-y|scale|alpha|z`; o CSS anima por transição (entrada por `@starting-style`, só provada no Chromium; onde não existir, o aviso aparece sem a descida).
- A altura do aviso que vai para trás ou volta à frente muda de uma vez (só aparece com avisos de alturas diferentes); animar altura fugiria da regra de só `transform` e `opacity`.
- No Clássico escuro e no Minimalista a borda dos avisos de trás fica bem discreta (é cor; não mudei).
- Roteiro: duas corridas no Vidro corrigidas (ler `[data-new]` antes de o terceiro aviso existir; esperar 60 ms fixos pela transição de .01 ms): agora espera o aviso existir e as animações curtas acabarem (`esperaCurtas`).
- "Copiar" no Chromium sem janela precisa de permissão de área de transferência; a cena 14 concede.

Achados da tarefa 7:
- O voo com a ficha `move` (mola) e a volta de onde a imagem está já estavam em `useViewerMotion` (`ui/media.tsx`) desde a tarefa 1; nenhum código de tela mudou aqui. A cena 7 ganhou o quique do pouso e o Esc a ~90 ms do voo (a volta parte de onde a imagem está, a até 2 px).
- A volta ficou em 170 ms (ficha `exit`; antes da feature eram 240 ms). Na VM não dá para sentir se ficou seca para uma imagem grande: conferir no app instalado (C18); se ficar, a volta do visualizador ganha tempo próprio.
- Roteiro, modo `PRINTS=1`: travava esperando `decode()` de miniatura fora da tela e depois clicava numa miniatura que ainda não tinha carregado; agora rola até ela e espera carregar. O CI não usa esse modo.

Achados da tarefa 8:
- Enviar com resposta ou com anexo fecha a barra e a bandeja na hora, sem saída animada: segurar a altura por 170 ms faria a conversa descer ~50 px depois de a mensagem já ter aparecido (dedução do layout; a versão animada não foi montada para comparar). Saem animados: X e Esc na resposta, remover anexo, cancelar e enviar áudio, sair da seleção.
- A barra de gravação e a de seleção saem por cima do campo que volta (`useLeaveInPlace`): por 170 ms os dois se sobrepõem, o que sai já quase transparente. Conferir no app instalado (C18); se incomodar, essas duas saídas saem.
- Pressionar: nada novo. Os botões do campo já respondem com `scale(.97)` pelo `.bt-button` do DS e os chips de reação com `.94`.
- O giro é só do ícone (o Enviar é retangular no Clássico e no Minimalista). O cronômetro da chamada ganhou uma subida `fast` ao aparecer.
- Gravação provada na tela com o microfone fingido do Chromium; chamada com `/api/calls` e eventos fingidos. Microfone e chamada reais: não provados.
- Revisão de tela (Sonnet, diff + spec): 0 alta, 1 média, 3 baixas. Corrigidas: anexo que vira figurinha ou é editado mantém o id (antes aparecia duplicado por 170 ms); o campo já nasce com o rascunho (antes o Enviar animava ao abrir conversa com rascunho; o quique já vinha da `main`, o giro era novo). Ficam, por custo desprezível: `TabIndicator` e a pilha de avisos refazem a medição a cada render do pai (impacto não medido).
- Roteiro: o quique do aviso passou a ser lido na curva da transição e a reação nova espera a animação surgir; eram as duas conferências que falhavam de vez em quando.

### Achados da tarefa 9 (25/12/2026)
- Vídeos de antes e depois nos 3 estilos (`videos/antes-depois-*.mp4`): o mesmo passeio de 23 passos, nos mesmos instantes, no código da `main` e no da branch, com dados iguais.
- Simplificação, 3 passadas, sem mudar duração, curva nem keyframe. 1ª (reuso, simplificação, eficiência e altitude, 34 achados): pilha de avisos passa a usar `useLingerList`; `useHeld` e `useMenuMotion` no lugar de cópias; `useLinger` só consulta `motionOff()` com saída em curso (rodava 3 vezes por balão a cada render); `contentHeight` sem copiar a lista a cada rolagem; destaque das abas mede antes de escrever e ignora o `style` do `<html>`; parâmetros sem uso removidos. 2ª (lente karpathy, 5 achados baixos): comentários, `targetOf`, `className` obrigatória. 3ª (depois da revisão de código): `useLatch` para a trava repetida em três lugares.
- Deixados de propósito: variáveis CSS da ficha `bubble` (vocabulário espelhado pelo teste); ramo sem quique de `spring()` (serve ao nível "Suave"); saídas em CSS que repetem a entrada pausada (refatorar mexeria em ~15 seletores sem ganho visível); `useLeaveInPlace` e `growFrom` sem dependências (custo baixo, evita origem velha); cascata de abertura mede todas as linhas (um layout só).
- Revisão de código (`/code-review high`): 1 achado importante, corrigido. A cascata dos modais valia para todo filho direto do painel; no Encaminhar, a lista e o aviso de vazio são elementos diferentes e entravam de novo a cada tecla da busca, com até ~150 ms de área em branco. Depois de filtrar, o painel ganha `data-settled` e os dois trocam no lugar.
- Roteiro endurecido (revisão apontou ~25 leituras depois de espera fixa e ~14 conferências que passavam sem provar): leitura armada antes da ação, movimento lido pela curva da animação e não por contagem de quadros, relógio próprio na pilha de avisos, `LENTO=<n>`, desfazer em `finally`, duas conferências novas (rascunho não anima o campo; figurinha não duplica o anexo). Esperas fixas: 105 na `main`, 83 antes, 49 agora.
- Faixa de chamada: saiu a classe `call-bar--leaving`; "saindo" é só o `data-closing`.
- Fluidez (C14), passeio sem instrumentar (`fluidez.mjs`), antes × depois na mesma VM sem placa de vídeo: Clássico e Minimalista iguais a antes e dentro do limite (0 quadros acima de 50 ms, p95 17 ms). Vidro já estourava antes (p95 50 ms, quadro médio 23 ms) e ficou mais pesado (p95 67 ms, médio 30 ms): as animações duram mais e o desfoque de fundo é redesenhado por software a cada quadro. Com placa de vídeo o desfoque é da placa (inferência, não medido). Os quadros longos que o `animacoes.mjs` relata vêm em boa parte da própria conferência.
- Segurança: sem superfície tocada (só interface; sem dependência nova, sem `innerHTML`, sem rede nem armazenamento novos).
- `fluidez.mjs` em modo estrito, com dados limpos (só `seed.ts`): Clássico (mais longo 50 ms, p95 17 ms) e Minimalista (34 ms, p95 17 ms) dentro do limite; Vidro fora (117 ms, p95 67 ms, 62 quadros acima de 50 ms), com o renderizador SwiftShader.
- Auditoria de UX, modo Fluxo (subagente Sonnet, navegador, 1280×800, Clássico e trecho no Vidro): nenhuma animação nova atrapalhou o fio. 0 achados críticos, altos ou médios nas animações; 1 baixo (nos primeiros ~100 ms do menu da mensagem o item ainda não está no lugar final: um clique por script 30 ms depois de abrir caiu no item vizinho; uma pessoa não clica tão cedo, ficou como está). Encaminhar: lista e aviso de vazio trocam no lugar, amostrado quadro a quadro, sem quadro em branco. Clique logo depois de fechar com Esc pega; reabrir durante a saída funciona; três trocas de conversa em ~250 ms terminam na certa; por teclado o foco volta a quem abriu. Pela régua estrita da skill o veredito é Fail, por erro de console e de rede que já existia (ver pendências). axe-core: não exercitado (não instalado na VM).

## Pendências e fora de escopo
- Vistos na auditoria de UX, já existiam (fora do escopo): `GET /api/calls` devolve 404 no servidor Node e suja o console a cada abertura; Esc não fecha o painel Notas; o aviso "Texto copiado." cobre o nome do contato no cabeçalho; ao filtrar no Encaminhar a janela muda de altura e o campo de busca desce enquanto se digita; botão direito no balão e Esc deixam o foco fora do campo de mensagem.
- Menu da mensagem: nos primeiros ~100 ms o item ainda não está no lugar final. Se alguém clicar errado no uso real, ignorar clique no painel até a escala assentar.
- Vidro em máquina sem aceleração de vídeo (área de trabalho remota, driver antigo) fica mais travado do que antes. Se aparecer no uso real: fichas mais curtas só no Vidro, ou tirar o desfoque de fundo do painel durante a entrada. Medir primeiro numa máquina com placa de vídeo (`fluidez.mjs`).
- Nível "Suave" (direção B) como preferência ao lado de "Reduzir animações": só se a Expressiva cansar no uso real. As fichas ficam numa tabela, então é trocar a tabela; exigiria preferência nova nos dois servidores (Node e Rust).
- Prova no app instalado (Windows, WebView2) e no AppImage (WebKitGTK): com o Renan, pelo instalador do PR.
- Sem o MCP de referências na VM: as direções do protótipo saíram das regras da skill `emil-design-eng`.
- Vidro, painel "Nova conversa" ilegível (já existia): o fundo dele é `--bt-color-surface-neutral`, que no Vidro é branco a 50%, e não há regra do Vidro para `.contacts-panel`; a lista aparece através do painel, com textos sobrepostos. É cor (fora do escopo); vale um ajuste próprio.
- Modal de favoritas abre sem alvo de foco além do X (o foco fica no botão da barra); Configurações reabertas no meio da saída recomeçam da pose inicial.
- Já existiam e ficaram: seletor de reação passa da borda direita em mensagem recebida longa a 1280 px (o "+" fica fora); clicar fora do menu da mensagem em cima de outra conversa troca de conversa e o menu some sem saída (ele mora na conversa que desmonta); Esc no seletor de reação não devolve o foco ao botão "Reagir".
- Abas de mídia (`chat-media.tsx`, `profile-sections.tsx`) não ganharam o destaque deslizante (a spec cobre as da lista e as das Configurações).
- Conversa, sem animação por regra antiga do `freshTail` (não mexida): mensagem recebida enquanto uma minha ainda está "enviando", e a primeira mensagem de uma conversa vazia. Tique de álbum não se revela ao mudar (visto no código, não testado). Selo de 9 para 10 alarga ~5 px de uma vez.

## Retro
- Conferir animação depois de espera fixa ou contando quadros deu falso verde e falha instável; virou regra da skill (leitura armada antes da ação, movimento lido pela curva) e o roteiro caiu de 105 para 49 esperas fixas.
- A própria conferência custa quadros: fluidez se mede à parte, sem instrumentar (`fluidez.mjs`), comparando antes e depois na mesma máquina.
- VM sem placa de vídeo não prova o Vidro. A medida com placa devia ter entrado no plano como tarefa com a máquina do Renan, não aparecido na revisão.
- Entrada em cascata por seletor genérico (`> *`) pega bloco que troca depois; cascata é só da abertura (`data-settled`), e está no DESIGN.md.
- O protótipo que abre no celular fechou a direção em uma rodada.
