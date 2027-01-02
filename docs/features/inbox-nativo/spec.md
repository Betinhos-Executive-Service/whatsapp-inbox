# Spec · Inbox nativo, 1ª fatia

- Projeto: feature avulsa
- Objetivo: ler e responder conversas (texto, áudio e anexos) num Inbox nativo com cara de app de mensagem comum, que abre em até 1,3 s
- Fora do escopo: grupos (administrar), contatos, chamadas, IA, etiquetas e filtros além de status, lembretes, trancas e senha, configurações, notificações e bandeja, várias contas, atualização automática, publicar para outras pessoas, retirar o app atual

## Cenários de aceite
Uma linha por cenário. O ID nunca muda nem é reaproveitado; cenário que sai vira `retirado`.

| ID | Cenário (ação → resultado) | Estado | Prova |
|---|---|---|---|
| C1 | abrir o nativo do zero com 600 conversas → lista por horário na tela em até 1,3 s (mediana) | passou (CI, 02/01/2027, #224 em 2b6ff0b) | `nativo.yml`, `prova/tempos.md`: 261 ms na mediana de 10 aberturas a frio, 293 ms no pior caso |
| C2 | abrir o nativo com o app atual aberto (ou o contrário) → aviso "O Inbox já está aberto" e o segundo não conecta | passou (CI, 01/01/2027, #221 em 092f052) | `nativo.yml` (job `medir`: `prova/c2-primeiro.txt`, `c2-segundo.txt`, fotos `dominio` e `ja-aberto`) e `tauri.yml` (passos "App aberto segura a pasta" e "Segundo Inbox avisa e não abre") |
| C3 | olhar a janela → lista à esquerda por horário com foto, nome, prévia, hora e contador; conversa à direita; no acabamento do protótipo aprovado, claro e escuro pelo sistema (conceito) | passou (CI, 02/01/2027, #224 em 2b6ff0b) | `nativo.yml`, fotos `conversa` (claro), `escuro`, `aguardando`, `vazio`; `tempos.md`, linha C3 |
| C4 | chega mensagem em outra conversa → só aquela linha sobe e ganha contador; nada mais se mexe (conceito) | passou (CI, 02/01/2027, #224 em 2b6ff0b) | `nativo.yml`, fotos `mensagem-antes`, `mensagem-depois` e `mensagem-rolada`, comparadas ponto a ponto; `tempos.md`, linhas C3 e C4 |
| C5 | clicar numa conversa → mensagens com separador de dia, divisor de não lidas e fim da conversa à vista; rolar para cima carrega as anteriores | passou (CI, 02/01/2027, #225 em 2d047b5) | `nativo.yml`, fotos `conversa-nao-lidas`, `conversa-anteriores`, `conversa-ao-vivo`, `conversa-nova-abaixo` e `conversa-no-fim`; `tempos.md`, linha C5 |
| C6 | ficar com a conversa aberta e a janela em foco → marcada como lida aqui e no celular | não provado (aqui passou no CI, 02/01/2027, #225 em 2d047b5; no celular só com a conta real, tarefa 11) | `nativo.yml`, `tempos.md`, linha C6: o banco zera ao abrir, com a janela em uso e ao voltar; minimizada, não |
| C7 | receber foto, documento e tipos ainda não cobertos → foto com miniatura que amplia, documento que abre no app padrão, o resto como linha-resumo (sem sumir) | pendente | — |
| C8 | digitar na busca → conversas filtradas por nome ou telefone | passou (CI, 02/01/2027, #224 em 2b6ff0b) | `nativo.yml`, fotos `busca-nome` ("assuncao" acha "Assunção"), `busca-telefone`, `busca-sem-resultado` |
| C9 | escrever e apertar Enter → a mensagem aparece na hora com estado de envio e depois as marcas de entrega; Shift+Enter quebra a linha | pendente | — |
| C10 | envio falha ou passa de 95 s → "Reenviar" e "Descartar" na mensagem | pendente | — |
| C11 | escrever, trocar de conversa e voltar → o rascunho continua lá e a lista mostra "Rascunho:" | pendente | — |
| C12 | tocar um áudio recebido → toca com posição arrastável e 1, 1,5 e 2x; tocar outro pausa o primeiro | pendente | — |
| C13 | gravar áudio → medidor enquanto grava, pausar, ouvir antes, descartar ou enviar; chega como nota de voz no celular do destinatário | pendente | — |
| C14 | escolher, arrastar ou colar arquivos → bandeja com miniatura, legenda e remover; até 10 arquivos e 100 MB, com aviso acima disso | pendente | — |
| C15 | enviar 1 imagem, várias imagens e 1 documento → imagem com miniatura, álbum e documento chegam certos no celular | pendente | — |
| C16 | usar o app atual depois de usar o nativo → tudo o que foi lido e enviado está lá, e o app atual funciona como antes | parcial: "funciona como antes" passou (CI, 01/01/2027, #221 em 092f052); ler e enviar pelo nativo vêm nas tarefas 6 a 9 | `rust.yml`, `tauri.yml` e `pr.yml` (testes de `tests/`) do #221 |

Estados: `pendente` · `em andamento` · `passou` · `passou (local)` · `falhou` · `não provado` · `retirado`.
`passou` só com prova na superfície que ele usa (link do print, vídeo, PR ou saída). Código pronto sem essa prova é `em andamento`.

## Dados e schema
Sem mudança de schema. Arquivo novo na pasta de dados: a trava (`inbox.lock`). Mesmos `data/inbox.db` e `wa-rust/whatsapp.db`.

## Quem depende do que muda
- App atual (`rust/inbox-desktop`): ganha a trava e passa a usar `inbox-plataforma` → C2 e C16.
- MCP e interface atual (HTTP e SSE): as regras saem de `routes.rs` para `actions` → C16 e os testes de `tests/` no CI.

## Irreversível
O nativo conectado à conta real escreve no banco e na sessão reais. Antes da primeira abertura com dado real: cópia da pasta de dados e card próprio, sem recomendação. Envio de mensagem real em teste: só para um número combinado com o Renan.
