# Inbox nativo (sem WebView)

- Objetivo: descobrir, com medição, se um Inbox sem WebView abre do zero com as conversas na tela em até 1,3 s; deixar banco e backend mais rápidos
- Pronto quando: o CI mostra mediana e pior caso do protótipo ao lado do app publicado, na mesma máquina e com 600 conversas fictícias, com fotos da lista e de uma conversa com acentos e emoji; depois, conferência no PC do Renan com o ok dele. Acima de 1,3 s: "não atingiu" e onde o tempo foi
- Fora do escopo: conectar ao WhatsApp, enviar mensagem, telas definitivas, PR #215, publicar versão, RenanDock
- Nível: 2 (reescrita de interface, decisão de tecnologia)
- Etapa: 3 de 7 Spec e plano
- Próximo passo: card do contrato novo (plano: estrutura do código, UI repensada, spec da 1ª fatia) · com o Renan
- Inventário: `inventario.md` nesta pasta
- Branch e PR: claude/inbox-nativo · #216; banco: claude/backend-rapido · #217
- Protótipo: pasta `native/`, GPUI puro, somente leitura
- Conceito: conceito da tela atual
- Direção: sistema denso, tokens de `ui/design-tokens.css`, linha de 60 px
- Go: pendente
- PROD: ainda não
- Atualizado: 02/01/2027 00:30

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

## Tarefas e provas
| # | Tarefa | Depende de | Cenários (IDs da spec) | Modelo | Feita |
|---|---|---|---|---|---|
| 1 | Protótipo de lista e conversa | | | Opus | sim |
| 2 | Medir no CI ao lado do publicado | 1 | | Opus | sim (35ff70a) |
| 3 | Medir e otimizar banco e backend, em PR próprio | | | Opus | sim, #217 na v0.0.218 |
| 4 | Conferir no PC do Renan, com ok | 2 | | Opus | sim, na mesma régua (b2d2325); falta a 1ª abertura depois de ligar o PC |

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
- O CI do nativo não roda quando só `rust/inbox-core` muda: o protótipo pode deixar de compilar sem aviso. Separar os testes num workflow próprio se ele virar produto.
- Contrato da medição cumprido em 01/01/2027; o contrato do plano (etapa 3) espera a confirmação em card.
- 1ª abertura depois de ligar o PC: sem medida.
- GPUI puro é otimista: o app final precisa de campo de texto, áudio e imagens, que pesam na abertura.
