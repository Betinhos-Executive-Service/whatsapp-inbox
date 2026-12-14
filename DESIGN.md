# DESIGN.md

Decisões visuais registradas por tela. Tokens vêm de `ui/design-tokens.css` e `ui/ds/`; nada de cor solta.

## Chamadas de voz (faixa no topo, `ui/call.tsx`)
- Posição: primeira linha do grid de `.app` (`.app--call`), empurra a lista e a conversa; nunca cobre nada. Altura 48 px (recebida 52 px).
- Recebida: fundo `--bt-color-success-soft`, borda inferior verde a 28%, avatar com anel pulsante (2 s). Ordem dos botões: Recusar, Mensagem (menu com 3 textos prontos), Atender (verde, `--bt-color-success`).
- Em curso, chamando e encerrada: fundo `--bt-color-navy-900` (fixo, também no tema escuro, com borda inferior no escuro), ponto verde, nome sublinhado que abre a conversa, timer com `tabular-nums`.
- Botões: pílulas de 32 px. Mudo e seletor de saída translúcidos (Mudo ligado vira branco cheio); Encerrar e Cancelar em `--bt-color-danger`. No tema escuro os botões verde e vermelho usam texto `#0b1220` (cores claras remapeadas).
- Aviso de erro HTTP: texto curto na própria faixa, sem modal. Esc nunca recusa a chamada; só fecha o menu de mensagens.
- Entrada: 200 ms, `--bt-ease-out`, opacidade + 6 px. Saída: fade de 200 ms nos últimos 200 ms dos 2 s do motivo de término. Pressionar botão: `scale(.97)`.
- `prefers-reduced-motion`: sem animação de entrada, saída, anel e menu; sobram só trocas de cor.
- Ligar: telefone no cabeçalho (32 px, `--bt-color-action-soft`, desabilitado se já há chamada) e atalho na linha da lista, só com mouse (`hover: hover`) ou foco de teclado; irmão do `chat-item`, nunca filho. Grupo, WhatsApp desconectado e servidor sem o recurso: sem botão.
- Celular (≤ 820 px): a faixa quebra em duas linhas, botões embaixo.
