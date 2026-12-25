# DESIGN.md

Decisões visuais registradas por tela. Tokens vêm de `ui/design-tokens.css` e `ui/ds/`; nada de cor solta.

## Chamadas de voz (faixa no topo, `ui/call.tsx`)
- Posição: primeira linha do grid de `.app` (`.app--call`), empurra a lista e a conversa; nunca cobre nada. Altura 52 px em todos os estados (atender não faz o app pular). A troca de estado (verde → azul-marinho) faz transição de cor de 200 ms.
- Recebida: fundo `--bt-color-success-soft`, borda inferior verde a 28%, avatar com anel pulsante (2 s), nome clicável (abre a conversa) e telefone do Atender balançando a cada 1,8 s. Ordem dos botões: Recusar, Mensagem (menu com 3 textos prontos), Atender (verde, `--bt-color-success`).
- Em curso, chamando e encerrada: fundo `--bt-color-navy-900` (fixo, também no tema escuro, com borda inferior no escuro), ponto verde (pulsa só em chamando/conectando; em curso fica parado), nome sublinhado que abre a conversa, timer com `tabular-nums`.
- Botões: pílulas de 32 px. Mudo e seletor de saída translúcidos (Mudo ligado vira branco cheio); Encerrar e Cancelar em `--bt-color-danger`. No tema escuro os botões verde e vermelho usam texto `#0b1220` (cores claras remapeadas).
- Aviso de erro HTTP: texto curto na própria faixa, sem modal. Esc nunca recusa a chamada; só fecha o menu de mensagens.
- Entrada: 200 ms, `--bt-ease-out`, opacidade + 6 px. Saída: fade de 150 ms (mais curta que a entrada) nos últimos 200 ms dos 2 s do motivo de término. Pressionar botão: `scale(.97)`; Atender e Encerrar escurecem 12% no hover (só mouse). Botão ocupado só esmaece se a resposta passar de 150 ms (sem piscar). Erro entra com fade de 150 ms. A faixa não anima a altura: o app desce de uma vez para não refazer o layout da conversa a cada quadro.
- `prefers-reduced-motion`: sem animação de entrada, saída, anel, ponto, balanço do telefone, erro e menu; sobram só trocas de cor.
- Ligar: telefone no cabeçalho (32 px, `--bt-color-action-soft`, desabilitado se já há chamada). Só no cabeçalho da conversa aberta: a lista não tem atalho de ligar (decisão do Renan em 14/12/2026, para evitar ligação acidental). Grupo, WhatsApp desconectado e servidor sem o recurso: sem botão.
- Celular (≤ 820 px): a faixa quebra em duas linhas, botões embaixo.

## Conexão (QR ou número, `ui/pair.tsx`)
- Mesmo cartão da tela do QR. "Conectar com número de telefone" é botão secundário abaixo do QR; só aparece se o servidor anuncia o recurso. No caminho por número, "Voltar ao QR" (ghost) fica sempre à vista.
- Código em dois blocos (`ABCD-1234`), `--bt-font-size-34`, `--bt-font-family-mono`, caixa `--bt-color-surface-soft` de 72 px (a mesma altura enquanto gera, para nada pular). Embaixo, "Vale até HH:MM" (hora fixa, sem contagem regressiva). Código que deixou de valer sai da tela junto com o passo a passo: fica o aviso e "Gerar outro código" vira o botão principal.
- O caminho por número entra só com opacidade, 150 ms `--bt-ease-out`; a volta ao QR é instantânea. Com animações reduzidas a entrada também é instantânea (regra global dos tokens).
