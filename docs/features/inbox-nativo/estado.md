# Inbox nativo (sem WebView)

- Objetivo: descobrir, com medição, se um Inbox sem WebView abre do zero com as conversas na tela em até 1,3 s; deixar banco e backend mais rápidos
- Pronto quando: o CI mostra mediana e pior caso do protótipo ao lado do app publicado, na mesma máquina e com 600 conversas fictícias, com fotos da lista e de uma conversa com acentos e emoji; depois, conferência no PC do Renan com o ok dele. Acima de 1,3 s: "não atingiu" e onde o tempo foi
- Fora do escopo: conectar ao WhatsApp, enviar mensagem, telas definitivas, PR #215, publicar versão, RenanDock
- Nível: 2 (reescrita de interface, decisão de tecnologia)
- Etapa: 2 de 7 Protótipo
- Próximo passo: ler a medição do CI com o controle de disco · sozinho
- Branch e PR: claude/inbox-nativo · #216; banco: claude/backend-rapido · #217
- Protótipo: pasta `native/`, GPUI puro, somente leitura
- Conceito: conceito da tela atual
- Direção: sistema denso, tokens de `ui/design-tokens.css`, linha de 60 px
- Go: pendente
- PROD: ainda não
- Atualizado: 01/01/2027 20:34

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 01/01/2027 | Contrato confirmado, ampliado com "otimizar o banco de dados e todo o backend" | pedido no card | Renan |
| 01/01/2027 | Primeiras fatias, se seguir: ler e responder texto, áudio e anexos | uso do dia a dia | Renan |
| 01/01/2027 | GPUI (`gpui-pre`) | texto e emoji pelo DirectWrite, acessibilidade, já usado no RenanDock; plano B é Direct2D direto | Claude |
| 01/01/2027 | `native/` com workspace próprio | não dispara o CI pesado nem entra no app publicado | Claude |
| 01/01/2027 | Medir pela tela capturada, igual para todas as versões | marca interna favoreceria um dos lados | Claude |
| 01/01/2027 | Não abrir dados de app com senha | o protótipo não tem a tela de senha | Claude |

## Tarefas e provas
| # | Tarefa | Depende de | Cenários (IDs da spec) | Modelo | Feita |
|---|---|---|---|---|---|
| 1 | Protótipo de lista e conversa | | | Opus | sim |
| 2 | Medir no CI ao lado do publicado | 1 | | Opus | em andamento: 2 rodadas, falta a do controle de disco |
| 3 | Medir e otimizar banco e backend, em PR próprio | | | Opus | #217, falta a última medição |
| 4 | Conferir no PC do Renan, com ok | 2 | | Opus | |

## Medições (ms, mediana / pior, conversas na tela)
| Rodada | Versão | Abertura a frio | A quente |
|---|---|---|---|
| bee785a | publicado (v0.0.216) | 4.584 / 13.538 | 1.331 / 4.439 |
| bee785a | abertura rápida (#215) | 3.399 / 16.152 | 1.066 / 1.141 |
| bee785a | nativo | 363 / 10.476 | 190 / 202 |

Nas rodadas ruins outras versões também travaram, e o nativo só chegou ao próprio código aos 5 s: indício de disco da máquina do CI, a confirmar com o controle. O CI não reproduz a primeira abertura depois de ligar o PC.

## Pendências e fora de escopo
- O CI do nativo não roda quando só `rust/inbox-core` muda: o protótipo pode deixar de compilar sem aviso. Separar os testes num workflow próprio se ele virar produto.
- Inventário de telas, spec e migração em fatias: só depois do "Isso resolve?".
- GPUI puro é otimista: o app final precisa de campo de texto, áudio e imagens, que pesam na abertura.
