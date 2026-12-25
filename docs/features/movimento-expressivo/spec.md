# Spec · Movimento expressivo (sistema único de animações)

- Projeto: feature avulsa
- Objetivo: todas as animações do Inbox seguem um sistema único de movimento, na direção C · Expressiva do protótipo (`prototipos/tres-direcoes.html`).
- Fora do escopo: layout, cor e texto; sons; View Transitions API; componentes do Design System (`ui/ds/`, cópia do repo do DS: o app sobrepõe por especificidade, como já faz); popup de atualização, splash e instalador; desempenho que não é animação (montar conversa longa, abrir o seletor de emoji).

## Linguagem de movimento (direção C)
- Molas descritas por duração percebida e quique, geradas por uma função (`spring(ms, quique)` em `ui/motion.ts`) que devolve uma curva `linear()` e a duração total. Motor sem `linear()` cai numa curva substituta.
- Fichas: menus e seletores `spring(220, .18)`; painéis e modais `spring(360, .24)`; o que se move na tela (lista, balão, imagem) `spring(420, .22)`; balão novo `spring(440, .38)`; detalhes (reação, contador, enviar, tique) `spring(460, .45)`; saída 170 ms sem quique; esmaecer 170 ms; cascata 38 ms entre itens (45 ms entre balões).
- Só `transform`, `opacity`, `clip-path` e `filter: blur()`. Desfoque só em coisa pequena (balão, ícone, texto de status, itens de menu); painel grande, modal e imagem não desfocam.
- Entrada pode ser interrompida: a nova parte de onde a anterior estava. Saída mais curta que a entrada e sem quique.
- O que se repete muito não vira espera: trocar de conversa em sequência rápida (menos de 600 ms entre trocas) não anima; o menu já dá para ler em ~170 ms.
- Sem biblioteca. CSS para o que entra e sai; Web Animations API para o que depende de medida.

## Cenários de aceite
Uma linha por cenário. O ID nunca muda nem é reaproveitado; cenário que sai vira `retirado`.

| ID | Cenário (ação → resultado) | Estado | Prova |
|---|---|---|---|
| C1 | Enviar mensagem → o balão sai do canto do campo com mola e quique (escala .7, 22 px, desfoque que some), as anteriores sobem com mola, o tique se desenha e a conversa termina no fim | passou | 24/12/2026: cena 1 do roteiro nos 3 estilos (balão de escala .7 e 22 px com desfoque só nele, ficha `bubble`, anteriores com `move`, tique revelado, termina no fim); print `t3-prints/tira.png` |
| C2 | Receber com a conversa no fim → igual ao C1 pela esquerda; "digitando…" troca com subida e desfoque | passou | 24/12/2026: cena 2 do roteiro nos 3 estilos (balão pela esquerda; status do cabeçalho troca com subida e desfoque, ficha `fast`) |
| C3 | Receber rolado para cima → nada se move na conversa; o botão "ir ao fim" entra com mola e o contador troca o número rolando | passou | 24/12/2026: cena 3 do roteiro (nenhuma linha anima; botão entra com `fast`; contador rola de 1 para 2) |
| C4 | Abrir conversa → os balões visíveis entram em cascata (45 ms entre eles, no máximo 8); trocas em sequência rápida, carregar anteriores e ressincronizar não animam | passou | 24/12/2026: cenas 4 e 4b nos 3 estilos (cascata dos 8 mais próximos do fim, passo de 45 ms; troca em menos de 600 ms e carregar anteriores sem animação); testes `openingGate` e `openingCascade` |
| C5 | Mensagem em outra conversa → a linha desliza com mola até a nova posição; o contador troca o número rolando e quica | passou | 24/12/2026: cena 5 do roteiro nos 3 estilos (linha com a ficha `move`; contador rola e o selo quica com `detail`; segunda mensagem no meio do deslize salta no máximo 1,5 px) e 5b (aba, filtro e busca não animam a lista) |
| C6 | Rajada (10 mensagens em 1 s) → sem fila nem salto; cada chegada continua de onde a anterior estava; termina no fim | passou | 24/12/2026: cena 6 do roteiro e 20 de 20 rodadas da rajada sem falha (roteiro auxiliar; antes 2 falhas em 15) |
| C7 | Abrir imagem → voa da miniatura com mola; fechar volta para a miniatura mais rápido e sem quique; fechar no meio do voo volta de onde está. Zoom, arrasto, setas e copiar seguem iguais | passou | 25/12/2026: cena 7 do roteiro nos 3 estilos e 10 de 10 rodadas isolada (voo da miniatura com `move`, passa do tamanho final e volta; volta com `exit` até a miniatura; Esc no meio do voo parte de onde a imagem está, 2 px; foco volta à miniatura; proporção constante); print `prints/depois-imagem-abrindo.png`. Zoom, arrasto, setas e copiar sem mudança de código |
| C8 | Menu da mensagem, menu da conversa, seletor de reação, seletor de emoji e respostas rápidas → crescem do ponto de origem (clique ou botão) com mola, itens em cascata; saída em 170 ms sem quique | passou | 24/12/2026: cenas 8 (menus) e 12 do roteiro nos 3 estilos (`transform-origin` a até 2 px do clique ou do botão, inclusive com o menu virado para cima; painel com `fast` de escala .8, emoji .9; itens em cascata de 38 ms até o 4º; saída com `exit` sem quique; foco na hora); teste `originIn` |
| C9 | Modal, Configurações, Contatos, Notas e Perfil → entram com mola e quique, conteúdo em cascata; fechar no meio volta de onde está; durante a saída não recebem clique; o foco volta para onde estava | passou | 24/12/2026: cenas 8 (painéis) e 13 do roteiro nos 3 estilos (modal de .86 e 18 px com quique; Configurações .94 e 12 px; laterais 32 px; Contatos sem fresta; cascata de 38 ms até o 6º bloco; fechar a ~80 ms parte de onde está, a até 2% de escala e 2 px; reabrir durante a saída com foco e Esc; `inert` na saída e foco de volta); `envio-falhas.mjs` ok; só Chromium |
| C10 | Avisos → pilha: o novo entra por cima, os antigos encolhem atrás e se reacomodam quando um sai | passou | 25/12/2026: cena 14 do roteiro nos 3 estilos (novo entra por cima com `panel` e quique; os de trás a 9 px, escala e opacidade do nível; saída com `exit` e os outros avançam junto com `move`, sem salto; mouse ou foco abre em lista e para o tempo; rodapé em chamada espelhado; reduzir animações sem animação); teste `toastPoses`; `envio-falhas.mjs` ok |
| C11 | Abas da lista e abas das Configurações → o indicador desliza com mola até a aba escolhida | passou | 24/12/2026: cena 11 do roteiro nos 3 estilos (destaque só com `transform`, ficha `fast`, parte da aba anterior, termina na escolhida ±1 px, troca no meio sem salto, redimensionar não anima); print `prints/depois-abas-quadros.png` |
| C12 | Microinterações → enviar ↔ microfone gira e quica; reação, estrela, alfinete e marcação quicam; bandeja de anexos, barra de gravação, de resposta e de seleção entram e saem animadas; faixa de chamada usa as mesmas fichas | passou | 25/12/2026: cenas 9, 15, 15b e 15 reduzida do roteiro nos 3 estilos (Vidro e Clássico 2 de 2); print `prints/depois-campo.png`. Enviar com resposta ou anexo fecha na hora, sem saída (ver achados da tarefa 8). Microfone e chamada reais não provados |
| C13 | "Reduzir animações" ligado, ou o sistema pedindo menos movimento → nenhuma animação roda (nem as de script); tudo funciona igual | passou | 24/12/2026: cenas 10 (sistema e app) do roteiro ok no build de produção; teste `animate: não chama element.animate com animações reduzidas` |
| C14 | Fluidez → no roteiro, durante as animações: nenhum quadro acima de 50 ms e p95 até 20 ms no Chromium local (no CI, sem placa de vídeo, só relatado) | não provado | 25/12/2026, na VM sem placa de vídeo (SwiftShader), mesmo passeio de 23 passos sem instrumentar (`fluidez.mjs`), antes × depois, 2 rodadas: Clássico e Minimalista dentro do limite e iguais a antes (0 quadros acima de 50 ms, p95 17 ms; com a conversa de 250 mensagens, 1 a 4 quadros de 67 a 117 ms nos dois lados, custo de montar a conversa). Vidro: sem placa de vídeo já estourava antes (p95 50 ms) e ficou mais pesado (p95 67 ms, quadro médio de 23 para 30 ms), porque as animações duram mais e o desfoque de fundo é redesenhado por software a cada quadro. Falta medir o Vidro numa máquina com placa de vídeo |
| C15 | Estilos Clássico, Minimalista e Vidro → mesmas animações nos três; `tests/estilos-escopo.test.ts` passa e o roteiro roda as cenas principais nos três | passou | 25/12/2026: roteiro verde nos 3 estilos (Clássico 37 cenas, Minimalista e Vidro 27), e de novo com a CPU 3 vezes mais lenta (`LENTO=3`, Clássico e Vidro); `tests/estilos-escopo.test.ts` passa; vídeos de antes e depois nos 3 estilos em `videos/` |
| C16 | Sistema único → durações e curvas vêm só das fichas (`ui/motion.ts` e `ui/styles/motion.css`, conferidas por teste); sem keyframe repetido nem número solto de duração em `ui/*.tsx` e `ui/app.css` | passou | 24/12/2026: `tests/motion.test.ts` (fichas do script iguais às do CSS, nenhum corpo de keyframe repetido, tempo só por variável, nenhuma duração à mão nos scripts) |
| C17 | Motor sem `linear()` (WebKitGTK antigo) → usa a curva substituta e não quebra | passou | 24/12/2026: teste `animate: motor sem linear() usa a curva substituta` e fichas substitutas no `:root`; motor antigo de verdade não verificado na nuvem |
| C18 | App instalado pelo instalador do PR (Windows) → Renan usa e confirma que o movimento ficou como no protótipo | pendente | — |

Estados: `pendente` · `em andamento` · `passou` · `passou (local)` · `falhou` · `não provado` · `retirado`.
`passou` só com prova na superfície que ele usa (link do print, vídeo, PR ou saída). Código pronto sem essa prova é `em andamento`.

## Dados e schema
Nenhum. Só interface: sem tabela, preferência nova, servidor ou Rust.

## Quem depende do que muda
- `ui/main.tsx` (`Messages`, `ChatView`, `ChatList`, `Toasts`): a ordem de rolagem (`stickToBottom`, `keepOffset`, `pendingFocus`, `pendingUnread`) não muda; a animação entra depois do ajuste de rolagem (C1, C2, C3, C6).
- `ui/media.tsx`, `ui/zoomable-image.tsx`, `ui/gallery.tsx`: o zoom usa `transform` no próprio `<img>`; o voo roda por cima e some ao terminar (C7).
- Quem fecha com `useExit`/`useLinger` espera `DUR.exit`: os roteiros `.claude/skills/verificar-interface/animacoes.mjs` e `envio-falhas.mjs` esperam o elemento sumir e precisam continuar passando (C9, C13).
- `tests/motion.test.ts` confere os valores entre `ui/motion.ts` e `ui/styles/motion.css` e a lista de propriedades animadas: muda junto (C16, C17).
- `:root[data-motion='reduced']` e `prefers-reduced-motion` zeram o CSS; `element.animate` só passa por `animate()` de `ui/motion.ts` (C13).
- `ui/styles/minimal.css` e `ui/styles/glass.css`: o CSS novo usa só fichas, sem cor fixa (C15).
- `DESIGN.md`, seção da faixa de chamada: descreve durações e curvas; é reescrita no mesmo commit que mudar a faixa (C12).
- Job `animacoes` do `.github/workflows/pr.yml`: roda o roteiro; cenas novas entram nele (C14, C15).

## Irreversível
Nada. Só interface; desfaz revertendo o PR.
