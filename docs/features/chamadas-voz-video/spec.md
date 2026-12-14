# Spec: chamadas de voz 1:1 (1º corte)

## Objetivo
No app Tauri, atender, recusar e fazer chamadas de voz do WhatsApp com clientes e motoristas, sem largar a conversa. Tela: variação C (faixa no topo), `prototipo/c-faixa-topo.html`.

## Fora de escopo
Vídeo e câmera (2º PR, com protótipo próprio), chamadas em grupo, app Electron e servidor Node (Baileys não faz chamadas; lá os botões não aparecem), tela de histórico de chamadas, janela flutuante (PiP), gravação, transferência.

## Cenários de aceite (ação → resultado)
1. Contato liga → faixa verde no topo com nome, "está ligando · chamada de voz", toque, botões Recusar / Mensagem / Atender. Janela minimizada → notificação do sistema com Atender e Recusar.
2. Atender → faixa navy "Em chamada com <nome> · 00:00" contando; os dois se ouvem; o celular da conta para de tocar.
3. Recusar → faixa some, o contato vê "recusada"; no chat entra a mensagem "chamada perdida" que já existe hoje.
4. Mensagem → recusa e envia um texto pronto escolhido num menu curto ("Não posso atender agora, já te retorno." e mais dois).
5. Atendida no celular ou desistência de quem ligou → faixa some sozinha; o registro no chat segue igual ao de hoje.
6. Botão Ligar no cabeçalho de uma conversa individual (ou o telefone ao passar o mouse na linha da lista) → faixa "Chamando <nome>…" com Cancelar; quando atendem, vira a faixa em curso.
7. Em curso: Mudo liga e desliga o microfone (o outro lado vê o aviso de mudo); o seletor troca o dispositivo de áudio sem derrubar a chamada; Encerrar desliga para os dois e grava "chamada de voz · mm:ss" no chat.
8. Segunda chamada durante uma em curso → recusada sozinha e registrada como perdida.
9. Conversa de grupo, app Electron ou WhatsApp desconectado → sem botão Ligar; nenhuma faixa.
10. Fone sem eco: em viva-voz o outro lado não ouve a própria voz de volta (AEC).

## Dados e protocolo (verificado no código)
- `whatsapp-rust` 0.8.0 (`rust/inbox-wa/Cargo.toml:16`) com a feature `voip` (mlow + libopus + relay nativo). Não precisa do rev git do Zeus. `voip-libopus` compila o libopus por cmake (Linux e Windows MSVC).
- API: `client.voip().call(&jid)` / `.accept(&incoming)` → `.audio(src, sink).start()` → `CallHandle` (`terminate`, `set_muted`, `take_events`, `wait_ended`); `client.voip().reject(&incoming)`. Eventos `Event::IncomingCall`, `MissedCall`, `CallEndedElsewhere`; `CallEvent::MediaConnected`, `Closed(..)`.
- Áudio é do app: PCM i16 mono 16 kHz em quadros de 960 amostras. Captura e reprodução no Rust com `cpal` (WASAPI no Windows, ALSA/Pulse no Linux), reamostragem linear, AEC `sonora` (port Rust do WebRTC AEC3, sem C++), toque sintetizado. O WebView não toca no microfone: nenhuma permissão nova no Tauri.
- Caminho até a UI: novo `WaEvent::Call` (`rust/inbox-core/src/wa.rs:287`) → SSE `call` (`rust/inbox-server/src/events.rs:110`) → `es.addEventListener("call")` (`ui/main.tsx:3318`). Ações: `POST /api/chats/:jid/call`, `/api/calls/:id/accept|reject|hangup|mute|device` (`routes.rs`, `actions.rs`, método novo em `WaClient`). Sem tabela nova: o registro no chat continua por `Core::on_call` (`rust/inbox-wa/src/ingest.rs:695`).

## O que depende do que muda
- `Core::on_call` e as mensagens "chamada perdida"/"chamada de voz": continuam como hoje (cenários 3, 5 e 7 conferem).
- Notificações (`rust/inbox-desktop/src/toast.rs`, `Action { Open, MarkRead }`): ganham `Accept`/`Reject`; as notificações de mensagem seguem iguais.
- Build do Windows e Linux (`rust.yml`, `tauri.yml`): passam a precisar de cmake (já vem nos runners).
- UI no Electron: o servidor Node não tem as rotas; a UI só mostra Ligar quando o backend anuncia o recurso (cenário 9).

## Irreversível
Nada. Sem schema, sem dado existente alterado, sem PROD. Teste real só com números da equipe.
