# Contrato das chamadas (backend ↔ áudio ↔ interface)

Fonte única para as tarefas 2, 3 e 4. Mudou aqui, muda nas três.

## Áudio (`rust/inbox-core/src/call_audio.rs`)
`trait CallAudio` (`open`, `ring`, `devices`, `set_device`, `device`) e `NullAudio`. PCM i16 mono 16 kHz, quadros de 960 amostras. O `inbox-wa` recebe um `Arc<dyn CallAudio>`; o app Tauri passa o real (`inbox-audio`), os testes passam `NullAudio`.

## Objeto `Call` (JSON, camelCase)
```json
{
  "id": "ABC123",
  "peer": "5521999999999@s.whatsapp.net",
  "chatJid": "5521999999999@s.whatsapp.net",
  "name": "Ana Souza",
  "direction": "in",
  "state": "ringing",
  "muted": false,
  "startedAt": null,
  "endReason": null
}
```
- `direction`: `in` | `out`.
- `state`: `ringing` (recebida tocando) | `calling` (feita, esperando atender) | `connecting` (atendida, mídia subindo) | `active` | `ended`.
- `startedAt`: epoch em ms quando ficou `active`; a interface conta o tempo a partir dele.
- `endReason` (só em `ended`): `rejected` | `missed` | `hangup` | `remoteHangup` | `elsewhere` | `busy` | `failed`.

## Eventos (SSE em `GET /api/events`)
- `call`: o `Call` inteiro a cada mudança. Depois de `ended`, a interface tira a faixa (pode mostrar o motivo por ~2 s).

## Rotas (servidor Rust; o Node não tem nenhuma)
| Método e caminho | Corpo | Resposta |
|---|---|---|
| `GET /api/calls` | — | `{ "supported": true, "current": Call \| null, "devices": [{ "id", "name" }], "device": id \| null }` |
| `POST /api/chats/:jid/call` | `{ "video"?: bool }` ou vazio | `Call` (`calling`); 409 se já há chamada; 400 em grupo. `video: true`: ver "A própria câmera na chamada" |
| `POST /api/calls/:id/accept` | `{ "camera"?: bool }` ou vazio | `Call`. Chamada de vídeo atende com a câmera ligada, salvo `camera: false` |
| `POST /api/calls/:id/reject` | `{ "message"?: string }` | `Call` (`ended`); com `message`, envia o texto no chat |
| `POST /api/calls/:id/hangup` | — | `Call` (`ended`) |
| `POST /api/calls/:id/mute` | `{ "muted": bool }` | `Call` |
| `POST /api/calls/:id/camera` | `{ "on": bool, "id"?: string }` | `Call`: liga, troca (`id` de `GET /api/calls/cameras`) ou desliga a própria câmera |
| `POST /api/calls/:id/video` | `{ "accept"?: bool }` | `Call`: pede vídeo numa chamada de voz; com `accept: true`, aceita o pedido do outro lado |
| `POST /api/calls/device` | `{ "id": string \| null }` | `{ "device": id \| null }` |
| `GET /api/calls/history?missed=1&before=<cursor>` | — | `{ "items": [Item], "next": cursor \| null }`, 50 por página, mais recentes primeiro |

- `Item`: `chatJid`, `id` (mensagem da ligação), `at`, `name`, `isGroup`, `direction` (`in` | `out`), `missed` (recebida e não atendida), `outcome` (`connected`, `missed`, `rejected`…; `null` em registro antigo), `video`, `seconds` (ou `null`).
- O histórico lê só o banco: vale com o WhatsApp desligado. A vista "Ligações" depende só desta rota (404 = sem botão). A consulta é `Store::list_calls`.

- WhatsApp desconectado: rotas de ação dão 503, como as de envio.
- A interface descobre o recurso por `GET /api/calls`: 404 (Node/Electron) ou `supported: false` = sem botão Ligar e sem faixa.

## Vídeo recebido (experimental, preferência `videoCalls`, desligada por padrão)
- `Call.video: true` quando o outro lado manda vídeo; ausente na de voz ou se o decodificador não abriu.
- `Call.peerCameraOff: true` enquanto o outro lado está com a câmera desligada ou pausada (vem em novo evento `call`; ausente com a câmera ligada e na chamada de voz). A conexão do vídeo fica aberta e a imagem volta quando ele religa.
- `GET /api/calls/video` (WebSocket, só com `Origin` da própria página): abra quando `state` for `active` e `video` for `true`. Mande um texto com a largura máxima em pixels (`0` = original) e receba um binário com a imagem mais nova; peça a próxima depois de desenhar. Fecha no fim da chamada e no bloqueio do app.
- Binário: 4 `u32` little-endian (largura, altura, quartos de volta no sentido horário para ficar em pé, número da imagem) e o I420 sem folga (Y, U, V). A largura pedida vale para a imagem já em pé.
- Recusas: 404 com `x-inbox-token`, 403 outra origem ou sem `Origin`, 423 app bloqueado, 409 sem vídeo ou opção desligada.
- Chamada de conversa trancada com a pasta fechada: o `Call` chega sem `video` (além de sem nome e número), a rota responde o mesmo 409 e a conexão já aberta fecha. Ao abrir a pasta a tela relê a chamada e o vídeo volta.
- Depois de uma perda a imagem fica parada até o próximo quadro-chave, pedido de novo a cada 1 s, sem prazo: se o celular não responder, ela não volta (o Zeus volta a mostrar depois de 1 s, mesmo danificada).
- Desligar `videoCalls` no meio da chamada não fecha a conexão aberta: vale para a próxima abertura; a tela fecha o painel.
- Outro método na rota responde como rota inexistente.

## A própria câmera na chamada (só com `videoCalls`)
Campos do `Call`, ausentes quando não se aplicam; toda mudança chega num evento `call`:
- `camera`: `starting` (abrindo) | `on` | `unavailable`. Ausente = desligada.
- `cameraReason`: texto pronto para a tela, só com `unavailable` (sem câmera, não abriu, parou de responder ou ficou 5 s sem mandar imagem, em uso, o outro lado não recebeu o vídeo). A chamada segue recebendo; `POST …/camera {"on":true}` tenta de novo.
- `videoRequest`: `in` (o outro lado pediu vídeo) | `out` (o meu pedido espera resposta). Some sozinho em ~5,5 s sem resposta (pedir de novo antes disso não renova o prazo), e o `in` também some se o outro lado parar a câmera; o `in` não tem recusa a mandar: ignorar basta.

Quem liga a câmera: só `call` com `video: true`, `accept` sem `camera: false`, `…/camera {"on":true}` e `…/video`. A resposta vem antes de a câmera abrir (`starting`); o resultado vem no evento. A câmera é `prefs.camera` (a primeira se sumiu), salvo `id` em `…/camera`, que vale só para essa ligação da câmera e não grava a preferência.
- `…/camera {"on":false}` solta o aparelho e avisa o outro lado; vale sempre, mesmo com `videoCalls` desligado ou o app bloqueado. Com `videoRequest: "out"`, retira o pedido.
- `…/video` numa chamada de voz: a câmera abre e só então o pedido sai. Aceito, `video` vira `true`; recusado ou sem resposta, a câmera desliga e a chamada segue de voz. Sem câmera, nada é pedido (`unavailable`). Se já havia pedido do outro lado, `…/video` sem `accept` também o aceita. Numa chamada que já é de vídeo, `…/video` só liga a câmera.
- Aceitar o pedido vira vídeo na hora, mesmo que a câmera depois não abra (só recebe).
- O outro lado encerrar o vídeo (não só pausar) devolve a chamada a voz: `video`, `peerCameraOff` e `camera` somem.
- Fim da chamada, por qualquer caminho, solta a câmera; o `Call` `ended` vem sem os três campos.
- Bloqueio do app desliga a câmera (na hora da mudança; pedida no mesmo instante, em até 5 s) e a chamada segue com áudio; desbloquear não religa. Bloqueio ou opção desligada enquanto a chamada ainda sai, ou o aceite de vídeo ainda vai, também vencem: a chamada fica sem câmera. O botão de bloquear continua recusado (409) durante chamada: o caso é o do tempo parado na volta da suspensão. Desligar `videoCalls` em Configurações também a solta.
- Conversa trancada com a pasta fechada: `video`, `peerCameraOff` e `videoRequest` somem; `camera` e `cameraReason` ficam, para a tela mostrar que a câmera está ligada e deixar desligar.

`GET /api/calls/own-video` (WebSocket): a própria imagem como sai para o outro lado (não espelhada; espelhar é da tela), com o mesmo pedido, binário e travas de `GET /api/calls/video`. Abra com `camera: "on"`. Trocar de câmera mantém a conexão; desligar, falhar, bloquear ou terminar fecha. 409 com a câmera fora de `on`, a opção desligada ou conversa trancada com a pasta fechada.

Recusas do que liga a câmera (`call` com `video: true`, `…/camera {"on":true}`, `…/video`): 404 com `x-inbox-token` (o MCP não liga câmera) ou chamada que não é a atual, 403 sem o `Origin` da página do app (outro processo deste PC), 501 com `videoCalls` desligado, 423 app bloqueado, 503 desconectado, 409 ainda não atendida, chamada de voz sem pedido (`…/camera {"on":true}`) ou pedido do outro lado já vencido. `accept` nesses casos não falha: atende sem câmera, e isso inclui o botão Atender da notificação do Windows, que não manda `Origin`. `…/camera {"on":false}` só recusa o MCP (404), chamada que não é a atual (404) e servidor sem chamadas (501).

Envio: 15 imagens por segundo, com tamanho e taxa que acompanham a rede (`inbox-wa/src/video_rate.rs`). Começa em até 640 px no lado maior e 500 kbit/s; vai de 320 px e 120 kbit/s a 960 px (540 no lado menor) e 1,2 Mbit/s, sem aumentar a imagem da câmera. A taxa inclui a correção de erro que a biblioteca manda junto. Nada disso aparece no `Call`; o tamanho da imagem em `own-video` muda no meio da conexão, junto com o enviado. Cada câmera ligada recomeça do ponto de partida.

## Câmera: escolha e teste (só o app Rust)
- Preferência `prefs.camera`: id do aparelho ou `null` (a primeira). Id que não existe mais vale como `null`; a tela avisa. Os ids são do sistema (`/dev/videoN` no Linux, link simbólico no Windows), não os do webview.
- `GET /api/calls/cameras` → `{ "cameras": [{ "id", "name" }] }`, sem ligar câmera nenhuma. 404 num servidor sem câmera (Node, `inbox-server` sozinho): a tela não mostra o seletor. 403 para outro site (`Sec-Fetch-Site` diferente de `same-origin` ou `Origin` que não é o do app); processo local, sem os dois cabeçalhos, vale. Com prévia aberta, espera a vez até 5 s e responde a última lista lida, sem enumerar. Com a câmera ligada numa chamada, responde na hora a lista lida quando ela abriu. A tela recarrega a lista ao abrir a aba, ao clicar em "Testar câmera" (sem segurar a prévia) e quando a prévia termina. O seletor só aparece com `videoCalls` marcado.
- `GET /api/calls/camera?id=` (WebSocket): prévia, no mesmo pedido e binário do vídeo recebido. A câmera só fica ligada enquanto a conexão existe. Não depende de `videoCalls` salvo (dá para testar antes de salvar).
- Uma prévia por vez no app inteiro (as contas dividem a vez): a seguinte espera até 5 s a anterior soltar a câmera antes do 409, e bloqueio e chamada são conferidos de novo depois da espera. Fecha no bloqueio, quando a página passa 5 s sem pedir quadro (sem texto; só na prévia, não no vídeo da chamada) e, sozinha, em 2 minutos; a tela a fecha quando a janela é minimizada ou escondida. Antes de fechar por conta própria o servidor manda um **texto** com o motivo (sem câmera, não abriu, parou de responder, prazo).
- Recusas: 404 com `x-inbox-token` ou sem câmera no servidor, 403 outra origem ou sem `Origin`, 423 app bloqueado, 409 com chamada em curso (inclusive tocando, ou de outra conta com a câmera ligada) ou outra prévia aberta. Chamada que chega com a prévia aberta não a fecha (nem a de conversa trancada); ligar a câmera na chamada fecha, com o texto "A chamada vai usar a câmera.".

## Apertar para falar (só interface; `ui/ptt.ts`)
- Preferência `prefs.pushToTalk`: `{ "enabled": false, "key": "Space" }` (`key` = `KeyboardEvent.code`; `Escape` e `Tab` não valem). Ausente no Node: a seção Chamadas não aparece.
- Ligada: a interface pede `mute` com `muted: true` já em `calling`/`connecting` e de novo ao virar `active`; a tecla abre (`false`) e soltar, perder o foco ou ocultar a janela fecha. Tocando (`ringing`) não há pedido. Atendendo (`connecting` sem mídia ainda) o servidor guarda o pedido e o aplica ao anexar.
- Com o foco num campo de texto só vale tecla que não digita nem edita (F1–F12, Ctrl, Alt, Shift, Windows, Caps Lock); com as demais a faixa diz "Clique fora do campo para falar". Os pedidos saem um de cada vez (só o mais novo); falha ao fechar tenta 3 vezes.
- "Mudo" vira trava manual: ligado, a tecla não abre. Desligar a preferência no meio da chamada deixa o microfone como está; ligar com o mudo já ligado mantém a trava.

