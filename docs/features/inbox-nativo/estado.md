# Inbox nativo (sem WebView)

- Objetivo: um plano aprovado do Inbox nativo, com a estrutura nova do código, a UI repensada e a spec da 1ª fatia (contrato anterior, da medição, cumprido em 01/01/2027)
- Pronto quando: o Renan viu a UI nova num protótipo e escolheu a direção; a estrutura do código e a spec da 1ª fatia estão no repositório; ele deu o Go num card
- Fora do escopo: construir (depois do Go), conectar ao WhatsApp real, publicar versão, mexer no app atual, as outras fatias (grupos, chamadas, IA, configurações)
- Nível: 2 (reescrita de interface, decisão de tecnologia)
- Etapa: 4 de 7 Construir
- Próximo passo: com o #225 na `main`, tarefas 7 e 8 numa sessão de nuvem (ver "Retomada"); card para cada merge · sozinho
- Inventário, estrutura e spec: `inventario.md`, `estrutura.md` e `spec.md` nesta pasta
- Branch e PR: claude/inbox-nativo · #216 (mergeado na `main` em 01/01/2027, v0.0.221); tarefa 5: claude/nativo-base · #221 (mergeado na `main` em 01/01/2027, v0.0.223); tarefa 6a: claude/nativo-casca · #224 (mergeado na `main` em 02/01/2027); tarefa 6b: claude/nativo-conversa · #225; banco: claude/backend-rapido · #217
- Protótipo: pasta `native/`, GPUI puro, somente leitura
- Conceito: Calma por padrão · a tela é o app de mensagem que ele já conhece: lista por horário, conversa ao lado, e só a conversa que recebeu mensagem chama
- Direção: cena: Renan no PC, app aberto o dia todo, claro e escuro pelo sistema · cor contida: grafite neutro, azul de ação do projeto, bolha própria em azul suave · densidade: linha de 60 px com foto · assinatura: faixa de áudio de barras grossas e redondas · Manrope, filtro de status em pílulas, campo de mensagem em pílula
- Go: 02/01/2027, Renan, em card: tarefas 5 a 10 (dados fictícios, cada merge com ok). A tarefa 11 (conta real) não está liberada: card próprio antes
- PROD: ainda não
- Atualizado: 02/01/2027 10:12

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 01/01/2027 | Contrato confirmado, ampliado com "otimizar o banco de dados e todo o backend" | pedido no card | Renan |
| 01/01/2027 | Primeiras fatias, se seguir: ler e responder texto, áudio e anexos | uso do dia a dia | Renan |
| 01/01/2027 | GPUI (`gpui-pre`) | texto e emoji pelo DirectWrite, acessibilidade, já usado no RenanDock; plano B é Direct2D direto | Claude |
| 01/01/2027 | `native/` com workspace próprio | não dispara o CI pesado nem entra no app publicado | Claude |
| 01/01/2027 | Medir pela tela capturada, igual para todas as versões | marca interna favoreceria um dos lados | Claude |
| 01/01/2027 | Não abrir dados de app com senha | o protótipo não tem a tela de senha | Claude |
| 01/01/2027 | "Resolve, planejar": refazer o app por partes | nativo 235 ms contra 1.138 ms do instalado, no PC dele | Renan |
| 01/01/2027 | O plano inclui repensar a estrutura do código e a UI, não só portar as telas | "ja vamos entao repensar a estrutura do codigo e a UI" | Renan |
| 02/01/2027 | Um único dono da pasta de dados por vez, com trava de arquivo; o nativo chama o domínio no mesmo processo, sem HTTP (proposta, vale com o Go) | dois apps na mesma sessão derrubam a conexão um do outro | Claude |
| 02/01/2027 | Contrato do plano confirmado; incômodo da UI atual: "visual datado" | card | Renan |
| 02/01/2027 | Recusou três caminhos que mudavam a ideia da tela (fila por quem espera, lista calma com áreas à esquerda, conversa com resumo e resposta sugerida): "mantem direcionamento de app de ensagem comum" | card | Renan |
| 02/01/2027 | Aprovou o protótipo de app de mensagem comum com acabamento novo ("É essa") | card, protótipo no chat da thread | Renan |
| 02/01/2027 | Sem crate novo de domínio: o nativo depende de `inbox-server` e chama `actions` direto | o MCP precisa do servidor HTTP de qualquer forma | Claude |
| 02/01/2027 | Merge do #225 sem card, com todos os checks verdes; tarefas 7 a 10 numa sessão de nuvem | "quando sair faz merge e continue o resto, e se der, faça em sessao de nuvem" | Renan |
| 02/01/2027 | Seguir o fim da conversa por conta própria, sem o `FollowMode::Tail` do GPUI | ele perde a folga de 120 px e mostraria a seta em conversa curta aberta no divisor | Claude |

## Tarefas e provas
| # | Tarefa | Depende de | Cenários (IDs da spec) | Modelo | Feita |
|---|---|---|---|---|---|
| 1 | Protótipo de lista e conversa | | | Opus | sim |
| 2 | Medir no CI ao lado do publicado | 1 | | Opus | sim (35ff70a) |
| 3 | Medir e otimizar banco e backend, em PR próprio | | | Opus | sim, #217 na v0.0.218 |
| 4 | Conferir no PC do Renan, com ok | 2 | | Opus | sim, na mesma régua (b2d2325); falta a 1ª abertura depois de ligar o PC |
| 5 | Base: trava de pasta nos dois apps, regras de `routes.rs` para `actions`, eventos tipados, nativo sobe o domínio no mesmo processo | | C2, C16 | Opus | sim, #221 mergeado, 24 de 24 checks verdes em 092f052 (C2 provado nos dois apps; abertura do nativo a frio 347 ms de mediana, com o domínio junto) |
| 6 | Casca: `tema.rs`, `modelo/`, lista e conversa no acabamento aprovado, ao vivo (skill `design-ui`) | 5 | C1, C3, C4, C5, C6, C8 | Sonnet | sim, em duas fatias: 6a lista ao vivo (C1, C3, C4, C8; #224, 261 ms a frio) e 6b conversa ao vivo (C5 e a parte local de C6; #225, 262 ms a frio). Falta C6 no celular, na 11 |
| 7 | Tipos de mensagem da fatia: foto, documento, linha-resumo (`design-ui`) | 6 | C7 | Sonnet | |
| 8 | Campo de texto: enviar, envio otimista, reenviar, rascunho (`design-ui`); decide GPUI ou plano B | 6 | C9, C10, C11 | Opus | |
| 9 | Áudio: tocar e gravar em Ogg/Opus (`design-ui` na faixa e no gravador) | 8 | C12, C13 | Opus | |
| 10 | Anexos: escolher, arrastar, colar, bandeja, álbum (`design-ui`) | 8 | C14, C15 | Sonnet | |
| 11 | Prova com a conta real (cópia da pasta e card próprio antes) e skill `verificar-nativo` | 9, 10 | C13, C15, C16 | Opus | |

Cada tarefa de 5 a 10 é um PR próprio, provado no CI com `WA_DISABLED=1` e dados fictícios; só a 11 toca a conta real.

## Retomada das tarefas 7 a 10 (sessão de nuvem)
- Uma branch e um PR por tarefa, base `main`. 7 e 8 não dependem uma da outra, mas as duas mexem em `telas/conversa.rs`; 9 e 10 esperam a 8. O merge é do Renan, com card para cada PR; a sessão de nuvem não faz merge. A tarefa 11 não está liberada.
- A VM é Linux e o nativo só compila e abre no Windows: toda prova sai do `nativo.yml` (`testes`, `executavel` e `medir`, cerca de 20 min). Push novo no PR cancela a rodada em curso: junte as correções.
- Caminho de um evento: domínio → `modelo/` (regras puras, com teste) → `telas/`. Nada de banco, disco ou rede na thread da tela. Peça repetida fica em `pecas/`, cor e medida em `tema.rs`, decisão visual em `DESIGN.md`.
- A `ListState` da conversa precisa ter sempre tantos itens quanto as mensagens carregadas; a releitura guarda o lugar pela mensagem do topo.
- Cena nova: `Cena` em `native/ci/mede.ps1`, dados em `native/ci/banco.mjs`, mouse e captura em `native/ci/Olho.cs`. O script para na primeira falha, então uma cena vermelha esconde as seguintes. Os prints saem no artefato `prova-nativo`, inclusive quando falha.
- Comparar ponto a ponto: recorte só o que deve ficar parado. Duas rodadas caíram por 1 px da lista dentro do recorte das mensagens (a borda da linha escolhida muda de lugar quando a conversa sobe).
- Tempo no CI varia com a máquina: o mesmo código da 6a deu 261 ms numa rodada e 368 ms em outra (rolagem de 16,4 e 21,7 ms por quadro). Compare com mais de uma rodada antes de chamar de piora.
- Limites aceitos na 6b: o divisor pode errar por uma mensagem se outra chegar entre a leitura e o desenho; falha ao marcar como lida só é tentada de novo no evento seguinte.

## Medições (ms, mediana / pior, conversas na tela)
| Rodada | Versão | Abertura a frio | A quente |
|---|---|---|---|
| bee785a | publicado (v0.0.216) | 4.584 / 13.538 | 1.331 / 4.439 |
| bee785a | abertura rápida (#215) | 3.399 / 16.152 | 1.066 / 1.141 |
| bee785a | nativo | 363 / 10.476 | 190 / 202 |
| 35ff70a | publicado (v0.0.217, com a abertura rápida) | 2.764 / 3.855 | 1.136 / 3.099 |
| 35ff70a | v0.0.216 | 4.498 / 5.339 | 1.452 / 3.022 |
| 35ff70a | nativo | **368 / 469** | 205 / 213 |
| b2d2325 | publicado (v0.0.217) | 2.954 / 3.128 | 946 / 2.866 |
| b2d2325 | nativo | **310 / 368** | 174 / 205 |
| 2d047b5 | publicado | 2.758 / 6.932 | 692 / 2.717 |
| 2d047b5 | nativo, com lista e conversa ao vivo | **262 / 281** | 102 / 116 |

Nas rodadas ruins outras versões também travaram, e o nativo só chegou ao próprio código aos 5 s: indício de travamento da máquina do CI. Em 35ff70a o travamento não se repetiu (controle de disco: 11 ms na mediana, 15 no pior caso), então a causa continua sem prova. O CI não reproduz a primeira abertura depois de ligar o PC.

### PC do Renan, mesma régua (b2d2325, banco fictício, `native/ci/mede-pc.ps1`)
Sete rodadas alternadas, com o Inbox fechado antes, até a lista existir na tela. O cache do Windows não foi esvaziado.

| Versão | Mediana / pior | Duas primeiras rodadas |
|---|---|---|
| Instalado (v0.0.218) | 1.138 / 1.708 | 1.708 e 1.523 |
| Nativo | **235 / 446** | 446 e 442 |
| Nativo com vídeo em paralelo | 194 / 324 | 324 e 234 |

- Até "gpui criado" (fontes e COM) vão cerca de 100 ms depois do `main`; o driver de vídeo, cerca de 35 ms. Nenhum dos dois repetiu os 0,7 s da medição anterior, feita com o app publicado aberto e o banco real: a causa daquela diferença não foi isolada.
- O ganho do vídeo em paralelo pode estar inflado: essa variante sempre rodou logo depois do nativo comum. Fica desligada.
- Os tempos vêm das marcas internas. No CI, a do nativo sai uns 40 ms antes de a lista aparecer na tela.

### PC do Renan, primeira medição (bee785a, banco real só leitura, sem esvaziar o cache)
Sete aberturas até a lista na tela: 1844 (primeira), 1094, 966, 1065, 1004, 1518 e 461 ms; mediana 1065. Rolagem: mediana 8,8 ms por quadro.

| Trecho | Mediana |
|---|---|
| Processo criado até `main` | 96 ms |
| `main` até GPUI pronto (fontes, COM e driver de vídeo) | **706 ms** |
| GPUI pronto até janela criada | 180 ms |
| Janela criada até a lista na tela | 86 ms |

- O banco é lido em paralelo, em cerca de 34 ms: não é o gargalo. No CI, a quente, o trecho até o GPUI pronto leva cerca de 60 ms, e lá o vídeo é emulado.
- App 0.0.217 no mesmo PC: página carregada em 2124 ms após instalar e 1173 ms na abertura seguinte. Página carregada não é lista na tela: não compare direto.
- Hipótese a testar: driver de vídeo (Intel Iris Xe) ou consulta às fontes do sistema. A marca "gpui criado" separa os dois, e NATIVO_PREPARA_VIDEO testa carregar o driver em paralelo.
- Sem medição depois de reiniciar o PC nem de horas fechado.

## Pendências e fora de escopo
- Tarefa 6: o protótipo usava um cinza abaixo de 4,5:1 na hora da mensagem; o nativo usa um tom mais escuro (claro) e mais claro (escuro). Botões do protótipo ainda sem função (nova conversa, busca na conversa, menu) ficam fora até terem o que fazer.
- Tarefa 5: o nativo sobe o domínio com o WhatsApp desligado (`wa_disabled` fixo em `native/src/dominio.rs`); quem liga é a tarefa 11, com card próprio.
- Tarefa 5: o app atual espera até 2 s pela pasta antes de avisar "O Inbox já está aberto", porque ao se reiniciar sozinho ele abre o novo antes de o antigo soltar a trava.
- Tarefa 5: o #221 nasceu empilhado sobre o #216; com o #216 mergeado, a base passou para a `main` em 01/01/2027 e o `pr.yml` (testes de `tests/`) passou a rodar nele.
- Contrato da medição cumprido em 01/01/2027; o contrato do plano (etapa 3) espera a confirmação em card.
- 1ª abertura depois de ligar o PC: sem medida.
- GPUI puro é otimista: o app final precisa de campo de texto, áudio e imagens, que pesam na abertura.
