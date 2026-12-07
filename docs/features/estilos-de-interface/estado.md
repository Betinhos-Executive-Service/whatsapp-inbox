# Estilos de interface

- Nível: 2 (pedido vago, várias telas)
- Etapa: 7 de 7 Entregar
- Próximo passo: Renan valida no instalador do PR #158 e decide o merge · com ele
- Branch e PR: feat/estilos-de-interface · PR #158 (base `main`; o #157 entrou em 07/12/2026), CI verde em c716b46
- Protótipo: aprovado em 07/12/2026 (Minimalista e Vidro; `prototipos/`)
- Go: 07/12/2026 03:24 por Renan (clique no card)
- PROD: ainda não
- Atualizado: 07/12/2026 08:02

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 07/12/2026 | Estilos são opções selecionáveis em Configurações › Aparência e reestilizam o app inteiro | Poder trocar quando quiser, sem perder o visual atual | Renan |
| 07/12/2026 | Cada estilo pode mudar visual e layout (lista, conversa, cabeçalho, barra lateral) | "Reformular a UI do zero" | Renan |
| 07/12/2026 | Direções: Minimalista claro, Escuro premium, Nativo de mensagens e Moderno Apple em vidro | Escolha dele; "Denso operacional" ficou de fora | Renan |
| 07/12/2026 | PR novo empilhado no #157 | Os estilos aproveitam a aba Aparência e as prefs criadas nele | Renan |
| 07/12/2026 | Entram Minimalista e Apple em vidro; Escuro premium e Nativo de mensagens saem | "Gosto apenas do atual, do minimalista e do apple em vidro" | Renan |
| 07/12/2026 | O visual atual fica como "Clássico" e continua padrão | Ninguém é surpreendido na atualização | Renan |
| 07/12/2026 | Tema só onde faz sentido: Vidro claro e escuro, Minimalista só claro | Escolha no card | Renan |
| 07/12/2026 | Protótipos seguem sem ajuste; detalhes finos na construção | Escolha no card | Renan |

## Antes
App atual em `prints/antes-app-claro.png` e `prints/antes-app-escuro.png` (1440x900, seed fictício, `WA_DISABLED=1`, primeira conversa aberta).

## Tarefas e provas
| # | Tarefa | Depende de | Cenário (ação → resultado) | Prova | Nível | Resultado |
|---|---|---|---|---|---|---|
| 1 | Pref `uiStyle`, `data-style` e seletor em cartões na aba Aparência (`server/prefs.ts`, `ui/api.ts`, `ui/theme.ts`, `ui/index.html`, `ui/settings.tsx`, `ui/app.css`, `tests/prefs.test.ts`) · Sonnet | - | Aparência → cartão de estilo → `data-style` muda e persiste ao recarregar | `pnpm test` de prefs + print do seletor | 2 | ok: `tests/prefs.test.ts` 3/3, `tsc` limpo, `prints/depois-seletor-estilo.png`; troca classic → minimal (tema claro, seletor de tema desabilitado) → glass → Descartar volta ao classic |
| 2 | Estilo Minimalista, só claro, com seletor de tema desabilitado (CSS escopado; `ui/settings.tsx`, `ui/theme.ts`) · Sonnet | 1 | Cenários 3 a 6 da spec no Minimalista | prints: app, conversa, Configurações, 640px | 2 | ok: `ui/styles/minimal.css` todo escopado em `[data-style='minimal']`; pelo caminho real (cartão → Salvar → recarregar) `data-style=minimal` e tema claro desde a primeira pintura, sem rolagem da página, 0 erros; `prints/depois-minimalista-{app,config,notas,600}.png`. Limites: sem avatar na lista e no cabeçalho; contagem de não lidas vira ponto |
| 3 | Estilo Vidro, claro e escuro, com queda para opaco (CSS escopado) · Sonnet | 1 | Cenários 1, 2, 4 a 6 e 8 no Vidro | prints: claro, escuro, Configurações, 640px | 2 | ok: `ui/styles/glass.css` todo escopado em `[data-style='glass']`, com queda para opaco em `@supports not (backdrop-filter)` e em animações reduzidas; caminho real claro e escuro, 0 erros; `prints/depois-vidro-{app-claro,app-escuro,config-claro,config-escuro,notas-escuro,600}.png`. Não exercitado: navegador sem `backdrop-filter`, visualizador de mídia, emoji, 600 a 820 px |
| 4 | Regressão do Clássico e `verificar-interface` com o passo dos estilos · Sonnet | 2, 3 | Cenário 7: Clássico igual aos prints de antes | comparação com `prints/antes-*` + `pnpm typecheck` e `pnpm test` no CI | 2 | ok: `tests/estilos-escopo.test.ts` 2/2 (nenhuma regra dos estilos fora do `[data-style]`); `prints/depois-classico-{claro,escuro}.png` depois de passar pelo Vidro e voltar; a comparação com `antes-*` só difere em dado (divisor de não lidas, aviso do Claude, hora do selo de versão); passo 7c na `verificar-interface` |

## Verificação (etapa 6)
- Simplificação: 2 passadas (4 revisores Sonnet + releitura do diff). Saíram regras mortas e duplicadas e a variável `lightOnly` de módulo.
- Revisão de código (high): 2 achados importantes corrigidos (popups translúcidos no Vidro; tema antes da pintura com `inbox:appearance` inválido) e 2 menores (teste de escopo mais rígido; dica ligada ao rádio).
- Fluxo no navegador, pelos três estilos: cartão pelo teclado → muda na hora → Esc → "Descartar alterações?" → volta ao Clássico; Salvar → recarregar mantém; sem rolagem da página em 1440 e 600 px; 0 erros de console. Contraste de texto medido: horário da lista no Minimalista subiu de 4,3 para 4,9.
- Não verificado: app desktop (Electron), navegador sem `backdrop-filter`, menus de menção e reações abertos de verdade (exigem WhatsApp conectado; medido só o fundo da regra), visualizador de mídia e seletor de emoji nos estilos novos.

## Pendências e fora de escopo
- Desfoques empilhados no Vidro (cabeçalho, campo de resposta e barra de seleção sobre painel já desfocado): medir consumo de GPU no app real antes de mexer.
- Aba ativa do Vidro usa seletor de especificidade alta (`html:root[...]`) para vencer a cor de destaque; a troca por token no `app.css` mexe no Clássico e fica para PR próprio.
- Estilos "Denso operacional", "Escuro premium" e "Nativo de mensagens": não escolhidos.
- Minimalista escuro: fora de escopo.

## Retro
- Funcionou: protótipos lado a lado antes de construir (dois estilos saíram sem custo); CSS todo preso ao `[data-style]` com teste que trava, o que tornou a regressão do Clássico uma prova e não uma comparação de prints.
- Errou: os prints claro e escuro do Vidro foram o mesmo arquivo copiado duas vezes e só o tamanho idêntico no `git diff --stat` denunciou. Trava: prints de temas diferentes saem de contextos diferentes no mesmo roteiro, com `data-theme` impresso ao lado (passo 7c da `verificar-interface`).
- Errou: um agente clicou no botão Claude do servidor de teste, contra o limite da `verificar-interface`. No brief de agente que abre o app, repetir os limites da skill em vez de só apontar para ela.
- Errou: PR empilhado não roda o CI (o workflow só dispara para a `main`); a suíte só rodou depois do merge do #157. Em pilha, avisar isso no alinhamento.
- Print tirado logo após o clique pega a transição pela metade: esperar ~500 ms antes do print.
