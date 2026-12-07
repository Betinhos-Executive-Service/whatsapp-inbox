# Estilos de interface: spec

## Objetivo
Em Configurações › Aparência, escolher entre três estilos que mudam visual e layout do app inteiro: **Clássico** (o atual, padrão), **Minimalista** e **Vidro**. A troca é imediata, vale para a próxima abertura e não muda nenhuma função.

Protótipos aprovados: `prototipos/minimalista.png` e `prototipos/vidro.png`. Antes: `prints/antes-app-claro.png` e `prints/antes-app-escuro.png`.

## Como funciona
- Pref nova `uiStyle`: `classic` | `minimal` | `glass` (padrão `classic`), em `server/prefs.ts`, junto das demais de aparência.
- `applyAppearance` (`ui/theme.ts`) grava `data-style` no `<html>`; o espelho em `localStorage` (`inbox:appearance`) e o script do `ui/index.html` aplicam antes do React, sem piscar o estilo antigo.
- Cada estilo é só CSS, escopado em `:root[data-style='…']`, sobre a estrutura que já existe (`.app`, `.list-pane`, `.chat-pane`, `.chat-item`, `.bubble`, `.composer`). JSX só muda se um layout não sair por CSS, e nesse caso sem alterar o Clássico.
- Tema: **Vidro** tem claro e escuro. **Minimalista** é só claro: com ele ativo, o app fica claro e o seletor de tema aparece desabilitado com o aviso "O estilo Minimalista é sempre claro"; a pref de tema não é apagada.
- Seletor: cartões com miniatura de cada estilo, no topo da aba Aparência (radiogroup, teclado e leitor de tela).

## Estilos
- **Minimalista**: fundo branco, linhas finas no lugar de cartões, lista sem avatar com a etiqueta na linha, não lida como ponto, conversa em linhas com autor e horário (sem balão), campo de resposta só com um traço. A cor de destaque aparece só no ponto de não lida, no autor "Você" e no foco.
- **Vidro**: fundo em gradiente suave, lista e conversa como painéis translúcidos flutuantes com desfoque, filtro de status segmentado, cabeçalho e campo de resposta em pílulas, balões bem arredondados. Conversa selecionada e balão enviado usam a cor de destaque.

## Cenários de aceite
1. Aparência → cartão "Vidro" → o app atrás do modal muda na hora; fechar e reabrir o app mantém o Vidro, sem piscar o Clássico.
2. Vidro + tema escuro → painéis e textos legíveis no escuro (contraste AA em texto).
3. Aparência → "Minimalista" com tema escuro ativo → app claro, seletor de tema desabilitado com o aviso; voltar ao Clássico devolve o tema escuro.
4. Em cada estilo: abrir conversa, trocar status, filtrar etiqueta, buscar, selecionar mensagens, abrir painel do contato, Configurações e um modal → tudo visível, clicável e sem sobreposição.
5. Em cada estilo, cor de destaque, tamanho do texto, densidade compacta, cantos retos e animações reduzidas continuam funcionando.
6. Janela com 640px de largura ou menos, em cada estilo: lista e conversa alternam como hoje.
7. Clássico: idêntico aos prints de antes (claro e escuro).
8. "Reduzir animações" ou desfoque indisponível: o Vidro cai para painéis opacos, sem perder legibilidade.

## Dependentes
- `tests/prefs.test.ts`, `ui/api.ts` (tipo das prefs), `ui/settings.tsx`, `ui/index.html`: cobertos pelos cenários 1 a 3.
- Popup de atualização, tela de conexão (QR), notificações: herdam os tokens; conferidos no cenário 4 onde aparecem sem WhatsApp. Fora disso, ficam no Clássico visual e isso é aceito.
- Skill `verificar-interface`: ganha o passo dos estilos.

## Fora de escopo
- Estilos "Escuro premium" e "Nativo de mensagens" (não escolhidos) e "Denso operacional".
- Minimalista escuro. Trilho de ícones ou navegação nova. Mudança de função, texto ou atalho.
- Janela do Electron (moldura, transparência real do sistema): o vidro é dentro da página.

## Irreversível
Nada. Pref nova com padrão `classic`; remover o estilo devolve o app ao atual.
