# Estrutura do código do Inbox nativo (proposta, vale com o Go)

Princípio: o nativo é uma interface nova sobre o mesmo domínio em Rust. Nada de regra de negócio duplicada; o app atual segue funcionando sobre as mesmas funções até o nativo cobrir tudo.

## Camadas
| Camada | Onde | Papel | O que muda |
|---|---|---|---|
| Dados | `rust/inbox-core` | banco, tipos, `trait WaClient` | ganha a trava de pasta (`TravaDePasta`, arquivo com trava do sistema), usada pelos dois apps |
| WhatsApp | `rust/inbox-wa` | sessão, envio, recebimento | nada |
| Domínio | `rust/inbox-server` (`actions`, `app`) | ações e estado, chamáveis sem HTTP | recebe as regras que hoje moram em `routes.rs` ("digitando", sincronização do `PATCH`, validação, guard de conversa trancada) e um canal de eventos tipado (`enum Evento`); o SSE passa a ser esse mesmo evento escrito em texto |
| HTTP e SSE | `rust/inbox-server` (`http`, `routes`) | app atual e MCP | fica fino: só traduz pedido em ação. O nativo também o liga, depois do primeiro quadro, porque o MCP depende dele |
| Áudio | `rust/inbox-audio` | captura e reprodução | ganha gravar em Ogg/Opus com forma de onda e tocar arquivo de áudio (hoje só chamada) |
| Plataforma | `rust/inbox-plataforma` (novo) | área de transferência, abrir arquivo, toast | extraído de `rust/inbox-desktop`, que passa a usá-lo |
| Interface nova | `native/` | GPUI | ver abaixo |
| Interface atual | `ui/`, `rust/inbox-desktop` | app que o Renan usa | só a trava de pasta; sai quando o nativo cobrir tudo, em decisão própria |

Sem crate novo de domínio: o nativo precisa do servidor HTTP de qualquer forma (MCP), então depende de `inbox-server` e chama `actions::*` direto.

## `native/`
```
native/src/
  main.rs        abertura: trava, banco, primeira lista, janela; o resto sobe depois do primeiro quadro
  fases.rs       marcas de tempo da abertura (já existe)
  modelo/        estado da interface: conversas, conversa aberta, rascunhos, envios em curso
  telas/         lista, conversa, campo de mensagem, bandeja de anexos
  pecas/         foto, bolha, faixa de áudio, botão, pílula, menu
  prova.rs       provas que o CI pede por variável de ambiente; só valem com a pasta de dados trocada
  tema.rs        cores do protótipo aprovado (`prototipo.html`), claro e escuro; a cor de ação é a de `ui/design-tokens.css`
```
Regras:
1. Um sentido só: evento do domínio → `modelo` → tela. Tela não lê banco nem chama o WhatsApp.
2. Nada de banco, rede ou disco na thread da interface; leitura em segundo plano, resultado entra pelo `modelo`.
3. `tema.rs` tem teste de contraste (4,5:1 em todo texto, nos dois temas) e compara a cor de ação com `ui/design-tokens.css`. Os neutros em grafite são só do nativo: cor nova entra em `tema.rs`, e o teste cobre o par.
4. A abertura não pode piorar: o CI reprova mediana acima de 1,3 s com as 600 conversas fictícias (hoje 310 ms no CI, 235 ms no PC).
5. `native/` continua com workspace próprio e dependências por caminho; o `nativo.yml` passa a rodar também quando `rust/inbox-core`, `inbox-server`, `inbox-wa`, `inbox-audio` ou `inbox-plataforma` mudam.

## Convivência dos dois apps
- Só um abre por vez na mesma pasta de dados: quem chega depois mostra "O Inbox já está aberto" e sai. Sem isso, um derruba a conexão do outro.
- Rascunhos e preferências do app atual (`localStorage`) não passam para o nativo.
- App com senha: o nativo recusa abrir até ter a tela de senha (fatia futura).

## Ponto mais fraco e alternativa
GPUI em versão de pré-lançamento (`gpui-pre` 0.3.11): campo de texto com IME, acessibilidade e arrastar arquivo podem custar mais do que o previsto. A tarefa 4 (campo de texto) é o teste: se travar, o plano B é Direct2D com DirectWrite direto, mantendo `modelo/` e tudo abaixo dele.
