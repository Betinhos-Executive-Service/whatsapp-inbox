# Spec: animações fluidas e microinterações

## Objetivo
Toda ação principal do app (enviar, receber, abrir imagem, abrir e fechar painéis, trocar de conversa) ganha movimento fluido e coerente, sem travar nem atrasar quem responde rápido.

## Linguagem de movimento (protótipo B, com quique só nos detalhes)
- Entrada: 260 ms, `cubic-bezier(.23, 1, .32, 1)`. Saída: ~190 ms (75% da entrada), sem quique.
- Movimento na tela (lista, imagem): 300 a 340 ms, mesma curva.
- Quique (mola com ~9% de passagem, 450 ms) só em coisa pequena: contador de não lidas, reação, botão enviar, tique, marcação de seleção.
- Só `transform`, `opacity` e `clip-path`. Nada de animar altura, largura, margem ou rolagem.
- Toda animação pode ser interrompida: a nova cancela a anterior, sem fila.
- Sem biblioteca. CSS para o que entra e sai; Web Animations API (`element.animate`) para o que depende de medida (lista, subida da conversa, imagem).

## Fora de escopo
- Indicador "digitando", sons, View Transitions API, mudança de layout ou de cor.
- Animações do popup de atualização e do instalador (já existem).
- Prova no app instalado (Windows, WebView2) e no AppImage (WebKitGTK): não dá para rodar aqui; fica com o Renan pelo instalador do PR.

## Cenários de aceite
| # | Ação | Resultado |
|---|---|---|
| 1 | Enviar mensagem | O balão cresce a partir do canto do campo (escala .92 → 1 com opacidade) e as mensagens anteriores sobem deslizando; a conversa termina no fim |
| 2 | Receber com a conversa aberta no fim | Igual ao 1, pela esquerda |
| 3 | Receber estando rolado para cima | Nada se move na conversa; o botão "ir ao fim" entra e o contador de novas quica |
| 4 | Abrir conversa, carregar anteriores, ressincronizar | Nenhum balão anima sozinho; ao abrir, o conjunto entra junto (opacidade + 8 px) |
| 5 | Mensagem chega em outra conversa | A linha desliza até a nova posição na lista e o contador de não lidas quica |
| 6 | Rajada (10 mensagens em 1 s) | Sem fila nem salto: cada chegada cancela a subida anterior; a conversa termina no fim |
| 7 | Clicar numa imagem | Ela cresce da miniatura até o ajuste e o fundo escurece; fechar (Esc, X, fundo) devolve à miniatura. Sem miniatura visível (galeria, teclado): encolhe e esmaece. Zoom, arrasto, setas e copiar seguem iguais |
| 8 | Fechar modal, Configurações, Notas, Perfil, menu, seletor de emoji ou aviso | Sai animado; durante a saída não recebe clique nem tecla; Esc repetido não quebra; o foco volta para onde estava |
| 9 | Microinterações | Enviar ↔ microfone troca com escala; anexo entra na bandeja; reação, tique, estrela e marcação de seleção quicam; aba de Configurações troca com esmaecimento |
| 10 | "Reduzir animações" ligado, ou o sistema pedindo menos movimento | Nenhuma animação nova roda (nem as de `element.animate`); tudo funciona igual |
| 11 | Fluidez | No roteiro automático, durante as animações: nenhum quadro acima de 50 ms e p95 até 20 ms no Chromium local |
| 12 | Estilos Clássico, Minimalista e Vidro | Mesmas animações nos três; `tests/estilos-escopo.test.ts` continua passando |

## O que depende do que muda
- `ui/main.tsx` (`Messages`, `ChatView`, `ChatList`, `Toasts`): a ordem de rolagem (`stickToBottom`, `keepOffset`, `pendingFocus`, `pendingUnread`) não muda; a animação entra depois do ajuste de rolagem.
- `ui/media.tsx`, `ui/zoomable-image.tsx`, `ui/gallery.tsx`: o zoom usa `transform` no próprio `<img>`; a animação de abrir roda por cima e some ao terminar.
- Componentes com `onClose` (modais, gavetas, menus): o fechamento passa a esperar a saída (~190 ms). `.claude/skills/verificar-interface/envio-falhas.mjs` e os roteiros da skill precisam continuar passando (esperam o elemento sumir).
- `:root[data-motion='reduced']` e `prefers-reduced-motion` já zeram CSS; `element.animate` não é afetado por eles, então passa por um único ponto (`ui/motion.ts`) que devolve sem animar.
- `ui/styles/minimal.css` e `ui/styles/glass.css`: o CSS novo usa só tokens, sem cor fixa.

## Irreversível
Nada. Só interface; sem dado, schema ou servidor.
