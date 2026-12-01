# Velocidade e garantia de recebimento e envio, e o "Atualizando"

- Nível: 2 (desempenho em servidor, banco e interface; usuário com muitas mensagens)
- Etapa: 2 de 7 Protótipo
- Próximo passo: escolher a variação do "Atualizando" · com você
- Branch e PR: t3/velocidade-recebimento · ainda não
- Protótipo: pendente
- Go: pendente
- PROD: ainda não
- Atualizado: 01/12/2026 11:03

## Fatos medidos (notebook Betinhos-Renan, 01/12/2026)
- Texto enviado: média de 0,6 s em 3.055 envios; 22 passaram de 3 s (envios.log).
- A fila offline terminou pelo limite de 90 s em 51 de 71 conexões, com 0 a 86 mensagens; a tela fica em "Atualizando" esse tempo todo (conexao.log).
- Os 13 envios que falharam no outro notebook caíram no segundo de uma queda 428 (Wi-Fi/DNS); tratado no PR #146.

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 01/12/2026 | Dores a atacar: demora para abrir, mensagem que chega tarde ou some, envio que falha ou demora | relato do power user | Renan |
| 01/12/2026 | Volume de referência: 1 a 3 mil conversas | conta do power user | Renan |
| 01/12/2026 | "Atualizando" com progresso real ("Recebendo N mensagens"), que some quando param de chegar, com o app livre para uso | hoje espera 90 s à toa | Renan |
| 01/12/2026 | Escopo: abrir rápido e Atualizando real; receber em lote; envio rápido para grupo e índice do reenvio; lista leve | mapeamento de gargalos (itens 1 a 5) | Renan |
| 01/12/2026 | IA (classificação e transcrição) das mensagens que chegaram com o app fechado: só nas conversas abertas | economiza tokens e tempo na abertura | Renan |
| 01/12/2026 | Garantia de envio continua como hoje (relógio, tique, aviso com Reenviar); sem fila persistente | escolha do Renan | Renan |

## Tarefas e provas
| # | Tarefa | Depende de | Cenário (ação → resultado) | Prova | Nível | Resultado |
|---|---|---|---|---|---|---|

## Pendências e fora de escopo
- Fila de envio que sobrevive a fechar o app: fora de escopo (decisão de 01/12/2026).
- fsync por chave de sessão (H3): fora de escopo, é a proteção do PR #142; risco alto.
- Busca FTS e virtualização da conversa aberta: fora de escopo, não são dores do power user.

## Retro
-
