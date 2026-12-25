# Spec · Funções do Zeus no Inbox

- Projeto: feature avulsa (continua `docs/features/chamadas-voz-video`, que deixou o vídeo para um 2º PR)
- Objetivo: o WhatsApp Inbox (app Tauri) ganha do Zeus chamada de vídeo 1:1 com janela flutuante, aba Ligações, push to talk, link de convite e permissões de grupo, conectar por número de telefone, trancar conversa com código e bloqueio do app por senha.
- Fora do escopo: chamada em grupo e link de chamada (Renan, 25/12/2026), canais, mensagens interativas, GIF e figurinhas, conversas favoritas, arquivo cifrado, ajustes de privacidade, proxy, macOS, app Electron, ferramentas novas no MCP.

## Cenários de aceite
Uma linha por cenário. O ID nunca muda nem é reaproveitado; cenário que sai vira `retirado`.

| ID | Cenário (ação → resultado) | Estado | Prova |
|---|---|---|---|
| G1 | Admin abre o perfil do grupo → vê "Link de convite" e Copiar; clicar copia o link | passou (local) | nível 4: roteiro no navegador (link visível, Copiar grava na área de transferência), print `prints/grupos-admin.png`; falta grupo real |
| G2 | Admin clica Redefinir link e confirma → aparece o link novo; o antigo deixa de valer | passou (local) | nível 4: cancelar não chama a rota, confirmar mostra o link novo; print `prints/grupos-confirmar-redefinir.png`; falta grupo real |
| G3 | Admin muda quem pode editar os dados, enviar mensagens, adicionar pessoas e se a entrada precisa de aprovação → a opção fica gravada e reaparece ao reabrir | passou (local) | nível 4: teste `group_tests::link_e_permissoes_chegam_ao_whatsapp` e roteiro no navegador; falta grupo real |
| G4 | Quem não é admin → vê as permissões sem poder mudar, com o motivo; só vê o link se o grupo permitir | passou (local) | nível 4: interruptores desabilitados com o motivo, sem Redefinir; print `prints/grupos-nao-admin.png` |
| G5 | WhatsApp recusa ou está desconectado → aviso curto e a tela volta ao valor anterior | passou (local) | nível 4: testes `nao_grupo_400_e_recusa_do_whatsapp_vira_erro` e `whatsapp_desligado_responde_erro`; print `prints/grupos-recusa.png` |
| P1 | Tela de conexão → "Conectar com número de telefone" → digita o número com DDI → aparece o código de 8 caracteres e o passo a passo | passou (local) | nível 4: roteiro no navegador com respostas simuladas e `pair::tests::sucesso_manda_so_digitos_e_devolve_o_codigo`; prints `numero-*.png` no #206 |
| P2 | Digita o código no celular → o app conecta e abre as conversas (WhatsApp real) | não provado | só com evento falso; falta parear com um celular de verdade no app instalado |
| P3 | Número inválido ou código vencido → mensagem clara, Gerar outro código e Voltar ao QR | passou (local) | nível 4: `numero_invalido_nao_chama_o_whatsapp`, `falhas_do_whatsapp_viram_status`, roteiro e prints no #206 |
| P4 | Conta nova (várias contas) também pode ser conectada por número | não provado | só por leitura do código: o app desktop não roda na nuvem |
| B1 | Configurações → Bloqueio do app → define senha (6+ caracteres, digitada duas vezes) → `Ctrl+Shift+L` bloqueia e a janela mostra só a tela de bloqueio | passou (local) | nível 4: roteiro `bloqueio.mjs` no navegador e testes de `lock::tests`; prints `bloqueio-*.png` no #207. No app instalado (Windows, CI do #207): `Ctrl+Shift+L` com teclado de verdade bloqueou, a página ficou só com a tela de bloqueio e a senha digitada desbloqueou |
| B2 | Senha certa → volta onde estava; senha errada → erro e espera crescente entre tentativas | passou (local) | nível 4: `espera_e_imposta_e_sobrevive_a_reabrir`, `tentativas_em_paralelo_contam_uma_a_uma` e roteiro |
| B3 | Bloqueio automático: ao abrir o app e depois do tempo parado escolhido (nunca, 1, 5, 15 ou 60 min) | passou (local) | nível 4: `bloqueia_ao_abrir_e_pelo_tempo_parado`, `uso_depois_do_prazo_avisa_as_paginas`; no roteiro bloqueou em 59 s com 1 min |
| B4 | App bloqueado e chega mensagem → o aviso do sistema mostra só "Nova mensagem", sem nome nem texto | passou (local) | nível 4: `bloqueado_so_mostra_nova_mensagem` (conteúdo do aviso); falta o aviso real no Windows |
| B5 | Trocar ou remover a senha pede a senha atual. Não há recuperação: quem esquece fecha o app e apaga `app-lock.json` na pasta do app (nada é apagado e nenhuma conta sai) | passou (local) | nível 4: testes de trocar e remover, arquivo ausente = sem senha, arquivo ilegível abre bloqueado, e roteiro `bloqueio.mjs`; aviso em Configurações e no README (#207) |
| T1 | Menu da conversa → Trancar (na 1ª vez define o código) → ela some da lista, da busca e do contador de não lidas | passou (local) | nível 4: roteiro `trancadas.mjs` no navegador e `trancada_fica_fora_de_todas_as_consultas`; prints `trancadas-*.png` no #213 |
| T2 | Lista → Trancadas → código certo → vê as trancadas e usa a conversa normalmente; sair da pasta tranca de novo | passou (local) | nível 4: roteiro `trancadas.mjs` (abrir, usar, sair, Esc, recarregar, bloquear o app); falta enviar e receber de verdade com a pasta aberta |
| T3 | Mensagem nova em conversa trancada → sem aviso do sistema e sem classificação, resumo ou tradução por IA | passou (local) | nível 4: testes do servidor (eventos, aviso e IA de trancada); falta o aviso real do Windows |
| T4 | MCP (`listar_conversas`, `ler_mensagens`, `buscar_mensagens`, envio e ações) → a trancada não aparece e pedir por número devolve "conversa não encontrada" | passou (local) | nível 4: `mcp_responde_como_se_a_trancada_nao_existisse` percorre todas as ferramentas, trancada × inexistente; falta o MCP registrado |
| T5 | Destrancar pela pasta → a conversa volta à lista normal | passou (local) | nível 4: roteiro `trancadas.mjs` |
| T6 | Código errado → erro e espera crescente; a API local não entrega mensagem de trancada sem a pasta aberta | passou (local) | nível 4: roteiro e testes do código (espera crescente que sobrevive a reabrir; 12 tentativas em paralelo contam uma a uma) |
| L1 | Lista → Ligações → histórico de chamadas feitas, recebidas e perdidas de todas as conversas, mais recentes primeiro, com filtro Perdidas | passou (local) | nível 4: `historico_de_ligacoes_ordena_filtra_e_pagina`, `historico_de_ligacoes_pela_rota` e roteiro no navegador; prints `ligacoes-*.png` no #209 |
| L2 | Clicar numa linha abre a conversa na ligação; o botão ao lado liga de volta | passou (local) | nível 4: roteiro (abre na ligação; ligar de volta chama a rota uma vez e trata o erro); falta ligação real |
| L3 | Ligação de conversa trancada não aparece na aba (mesmo com a pasta aberta; ela continua dentro da conversa) | passou (local) | nível 4: `historico_de_ligacoes_ordena_filtra_e_pagina` e prova por API na integração (7 ligações antes de trancar, 6 depois) |
| L4 | Configurações → Chamadas → Apertar para falar (tecla Espaço por padrão) → na chamada o microfone só abre com a tecla pressionada, e a faixa mostra o estado | passou (local) | nível 4: `tests/ptt.test.ts` e roteiro com chamada simulada (segurar, soltar, perder o foco, repetição, campo de texto); falta chamada real |
| L5 | Com Apertar para falar desligado, a chamada de voz funciona como hoje | passou (local) | nível 4: roteiro sem pedido automático de mudo com a opção desligada; testes de chamada existentes sem mudança |
| V1 | Botão de vídeo no cabeçalho → chamando com a própria câmera à vista → o outro atende → vídeo dos dois lados | pendente | — |
| V2 | Chamada de vídeo recebida → faixa com Atender → abre a tela de vídeo no desenho escolhido | pendente | — |
| V3 | Durante o vídeo: mudo, ligar e desligar a câmera, trocar câmera, microfone e saída, encerrar; voltar às conversas deixa a chamada na faixa | pendente | — |
| V4 | Sem câmera ou câmera em uso por outro programa → a chamada segue só recebendo vídeo, com aviso | pendente | — |
| V5 | O Inbox perde o foco durante o vídeo → janela flutuante sempre no topo com o vídeo do outro, Voltar e Encerrar | em andamento | página: `prints/video-flutuante-claro.png`; janela real não provada |
| V6 | Rede ruim → a imagem fica no último quadro bom e volta sozinha, sem blocos borrados | pendente | — |
| V7 | Fim da chamada → registro no chat "Chamada de vídeo · mm:ss" (perdida e recusada como na voz) | pendente | — |
| V8 | Configurações → Chamadas → escolher a câmera e Testar câmera mostra a prévia sem gravar | pendente | — |

Estados: `pendente` · `em andamento` · `passou` · `passou (local)` · `falhou` · `não provado` · `retirado`.
`passou` só com prova na superfície que ele usa (link do print, vídeo, PR ou saída). Código pronto sem essa prova é `em andamento`.
Na nuvem a prova vai até o nível 4 (testes Rust e da interface, prints com a fake-api). P2, G1–G3 num grupo real, L4 e V1–V8 só fecham no PC do Renan, pelo instalador do PR.

## Dados e schema
- `inbox.db` (SQLite local, por conta): coluna nova `chats.locked` (0/1). Senha do app e código das trancadas: só o verificador (PBKDF2-HMAC-SHA256 com sal, 600 mil rodadas, pelo `ring` que já está no `Cargo.lock`) nas preferências do servidor; a senha nunca é gravada nem registrada em log.
- Preferências novas: bloqueio automático (minutos), apertar para falar (ligado, tecla), câmera escolhida.
- Biblioteca: `whatsapp-rust` 0.8.0, a mesma de hoje (`groups().get_invite_link/set_locked/set_announce/set_member_add_mode/set_membership_approval`, pareamento por código do `Bot`, `voip` com vídeo). Vídeo traz dependências novas: `openh264` e leitura de câmera por sistema (Windows e Linux).
- Código portado do Zeus (MIT): manter o aviso de licença em `THIRD-PARTY` do app.

## Quem depende do que muda
- `list_chats`, `search`, `list_starred`, contador de não lidas, aviso do sistema, classificação/resumo/tradução por IA, exportação e todas as rotas usadas pelo MCP leem `chats`: cada um ganha o filtro de trancadas (T1, T3, T4, T6, L3).
- Tela de conexão por QR (`ui/main.tsx`) e a de várias contas (`ui/settings.tsx`): ganham o caminho por número sem mudar o QR (P1, P4).
- Faixa de chamada de voz (`ui/call.tsx`) e o contrato `docs/features/chamadas-voz-video/contrato.md`: ganham vídeo e apertar para falar sem mudar a voz (L5).
- App Electron (`desktop/`, `server/`): não muda; as funções novas só aparecem quando o servidor Rust as anuncia.

## Irreversível
- Redefinir o link de convite invalida o anterior no WhatsApp (G2 pede confirmação).
- Esquecer a senha do app ou o código das trancadas: não há recuperação nem botão. A saída é fechar o app e apagar o arquivo da senha (ou do código) na pasta do app; nada é apagado e nenhuma conta sai (B5).
