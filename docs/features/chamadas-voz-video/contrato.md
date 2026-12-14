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
| `POST /api/chats/:jid/call` | — | `Call` (`calling`); 409 se já há chamada; 400 em grupo |
| `POST /api/calls/:id/accept` | — | `Call` |
| `POST /api/calls/:id/reject` | `{ "message"?: string }` | `Call` (`ended`); com `message`, envia o texto no chat |
| `POST /api/calls/:id/hangup` | — | `Call` (`ended`) |
| `POST /api/calls/:id/mute` | `{ "muted": bool }` | `Call` |
| `POST /api/calls/device` | `{ "id": string \| null }` | `{ "device": id \| null }` |

- WhatsApp desconectado: rotas de ação dão 503, como as de envio.
- A interface descobre o recurso por `GET /api/calls`: 404 (Node/Electron) ou `supported: false` = sem botão Ligar e sem faixa.
