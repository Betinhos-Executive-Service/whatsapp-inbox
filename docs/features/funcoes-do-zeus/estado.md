# Funções do Zeus no Inbox

- Objetivo: o WhatsApp Inbox (app Tauri) ganha do Zeus chamada de vídeo 1:1 com janela flutuante, aba Ligações, push to talk, link de convite e permissões de grupo, conectar por número de telefone, trancar conversa com código e bloqueio do app por senha.
- Pronto quando: cada tema tem PR com CI verde e prints com dado fictício, e o que depende de WhatsApp real é testado no app instalado. Desde 25/12 o teste fica com o Claude (sessão local no PC); o Renan usa no merge final.
- Fora do escopo: chamada em grupo e link de chamada, canais, mensagens interativas, GIF e figurinhas, conversas favoritas, arquivo cifrado, ajustes de privacidade, proxy, macOS, app Electron, ferramentas novas no MCP.
- Nível: 2 (várias telas, protocolo, áudio e vídeo; não cabe numa sessão)
- Etapa: 6 de 7 Revisar e verificar (Grupos, conectar por número, bloqueio, Ligações e trancar conversa); 5 de 7 Construir para o vídeo (fatia 1 de 6 feita)
- Próximo passo: fatias 2 a 6 do vídeo na `claude/video`; depois a `claude/video` entra na integração (#211) e o Renan usa o app do PR único antes do merge · com Claude
- Branch e PR: **integração `claude/integracao-funcoes-zeus` #211 (é o PR do merge final)** · Grupos e docs `claude/focused-gates-9akqjx` #205 · conectar por número `claude/conectar-por-numero` #206 · bloqueio `claude/bloqueio-do-app` #207 · Ligações `claude/ligacoes` #209 · roteiro de animações `claude/roteiro-animacoes-gravacao` #210 · trancar conversa `claude/trancar-conversa` #213 (em cima do bloqueio) · vídeo `claude/video` #212 (em cima da integração) · código do ensaio do vídeo em `claude/video-ensaio` (descartável, sem PR)
- Protótipo: aprovado, variação C (painel ao lado da conversa, com Ampliar) em `prototipo/video-variantes.html?variant=C`; demais telas seguem o `DESIGN.md`, sem protótipo
- Go: 25/12/2026 00:18 · Renan (card): tudo, na ordem do plano; um PR por tema em branches `claude/<tema>` saindo da `main`; sem merge sem o ok dele
- PROD: ainda não
- Atualizado: 25/12/2026 17:40

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 25/12/2026 | Contrato confirmado (objetivo, pronto quando, fora do escopo) | — | Renan (card) |
| 25/12/2026 | Chamada em grupo e link de chamada ficam de fora por enquanto | Experimental no próprio Zeus (vídeo trava, o WhatsApp pode recusar por conta); mantém a decisão de 14/12 | Renan (card) |
| 25/12/2026 | Conversa trancada fica fora de tudo: lista, busca, avisos, IA e MCP | Só abre com o código | Renan (card) |
| 25/12/2026 | Ordem: dos temas menores para o maior | Resposta dele foi "tudo" (sem preferência); três entregas curtas antes do vídeo | Claude (assumido) |
| 25/12/2026 | Um PR por tema, cada um saindo da `main`; nenhum merge sem o ok dele (merge publica release) | Regra do projeto e PR pequeno | Claude (assumido) |
| 25/12/2026 | Bloqueio do app como no Zeus: senha de 6+ caracteres, tranca ao abrir, por tempo parado e por atalho; é tranca de tela, o `inbox.db` continua sem cifragem | Paridade com o Zeus; cifrar o banco está fora do escopo | Claude (assumido) |
| 25/12/2026 | Conversa trancada funciona normalmente com a pasta aberta (no Zeus é só leitura) | Menos código e mais útil para atendimento | Claude (assumido) |
| 25/12/2026 | Tela de vídeo: variação C, painel ao lado da conversa, com Ampliar | Dá para digitar e consultar a conversa durante a chamada | Renan (card) |
| 25/12/2026 | Com o app bloqueado, o MCP continua lendo e enviando | O bloqueio esconde só a tela; parar junto derrubaria as automações a cada bloqueio automático. Trancada segue fora do MCP | Renan (card) |
| 25/12/2026 | Vídeo começa por um ensaio técnico de uma sessão (tarefa 12) | Provar no PC dele que os quadros chegam à interface sem travar antes de abrir os PRs de vídeo | Claude (proposto), Renan (Go) |
| 25/12/2026 | Segurança (Grupos): sem superfície tocada | Sem segredo, entrada nova sem autenticação além das rotas locais já existentes, nem dependência nova | Claude |
| 25/12/2026 | Bloqueio sem "Esqueci a senha": quem esquece fecha o app e apaga `app-lock.json` na pasta do app | É tranca de tela; o botão sairia de todas as contas e apagaria os dados locais, porta de mão única que ele não quis | Renan (card) |
| 25/12/2026 | O Renan não testa PR por PR: os testes ficam com o Claude e ele usa no merge final | Resposta dele no card ("testa vc e eu uso no merge final") | Renan (card) |
| 25/12/2026 | Segurança (conectar por número, Ligações): sem superfície nova além das rotas locais já protegidas pelo `guard` | Sem segredo nem dependência nova | Claude |
| 25/12/2026 | Segurança (bloqueio): revisado, 9 achados corrigidos; o fluxo destrutivo saiu inteiro e os 52 alertas do CodeQL (todos em código de teste) foram corrigidos | 1 aberto de baixa severidade: no Linux, avisos anteriores ao bloqueio ficam na central de notificações | Claude |
| 25/12/2026 | Código das trancadas sem recuperação, como a senha do app: um código para todas as contas, em arquivo próprio na pasta do app | Mesma decisão do bloqueio (tranca de tela); apagar o arquivo deixa definir um código novo | Claude (assumido) |
| 25/12/2026 | Falha do roteiro de animações fora do diff vira PR próprio (#210) | Corrida do roteiro na "gravação enviada", vista no #205 e no #206; não é defeito do app | Claude |
| 25/12/2026 | Vídeo: construir tudo (as 6 fatias do `ensaio-video.md`) | Escolha dele contra a recomendação de começar só por receber; risco registrado: nenhuma chamada real de prova até ele usar | Renan (card) |
| 25/12/2026 | Merge final num PR único de integração | Um merge e um release; os PRs por tema ficam como referência e fecham junto. Ponto fraco: o revert tira tudo | Renan (card) |
| 25/12/2026 | Vídeo atrás de uma opção desligada por padrão, com a biblioteca do WhatsApp na 0.8.0 | Sem chamada real de prova, não pode afetar quem só usa voz; a 0.9.0 migra o banco da sessão sem volta testada e só entra com teste real e cópia da sessão | Claude (assumido) |
| 25/12/2026 | Vídeo construído numa branch só, em fatias, em cima da integração | Mexe nos mesmos arquivos de Ligações e do bloqueio; seis PRs separados não mudam o merge final | Claude (assumido) |
| 25/12/2026 | Botão de ligar de volta só na vista Ligações; a lista de conversas continua sem atalho de ligar | Ajusta a decisão de 14/12 sem desfazê-la | Claude (assumido) |
| 25/12/2026 | Toda branch recebe a `main` antes do merge final | A `main` ganhou o sistema de movimento (v0.0.214): deu conflito em Ligações e no bloqueio, e um teste novo pegou um tempo de animação solto no conectar por número | Claude |
| 25/12/2026 | Ensaio do vídeo: cabe no webview, com codec e câmera nativos em Rust e quadros por WebSocket local; veredito e plano em `ensaio-video.md` | Medido na VM; nada provado contra celular nem no WebView2 | Claude (ensaio) |
| 25/12/2026 | Sem troca de biblioteca: `whatsapp-rust` 0.8.0 já tem convite, permissões, pareamento por código e vídeo | Conferido no código da crate | Claude |
| 25/12/2026 | A tranca mora numa tabela própria (`locked_chats`), fora de `chats` | Apagar a conversa ou zerar o app não pode destrancar; a pessoa escrevendo de novo nasce trancada | Claude (assumido) |
| 25/12/2026 | Para o MCP, trancada responde exatamente como conversa que não existe; pelo número de telefone, como número sem WhatsApp; perfil pelo MCP só de quem tem conversa visível | Qualquer diferença de resposta revela a tranca a quem tem o token | Claude (assumido) |
| 25/12/2026 | Aceitos nas trancadas (README, "Limites conhecidos"): contato trancado aparece como participante de grupo; LID sem par aparece destrancado até o par chegar; chamada tocando de trancada responde ocupado; totais de gasto com IA contam a trancada; logs e arquivo de foto em disco citam o número | Mesma classe do banco sem cifra: é tranca de tela | Claude (assumido) |
| 25/12/2026 | Trocar o código das trancadas fica fora; fechar para a bandeja fecha a pasta | Trocar é o mesmo caminho de quem esqueceu (apagar `chat-lock.json`) | Claude (assumido) |
| 25/12/2026 | Ligação de conversa trancada sai da aba Ligações mesmo com a pasta aberta (L3) | "Fora de tudo"; a ligação continua dentro da conversa | Claude (assumido) |
| 25/12/2026 | Segurança (trancadas): revisado em duas passadas; 1ª: 9 achados corrigidos (3 altos); 2ª: os 3 altos fechados e 9 achados novos (2 médios: API com token distinguia trancada de inexistente; troca de número destrancava), 8 corrigidos e 1 aceito (totais de gasto com IA). Total: 17 corrigidos | Revisor independente com prova executada; os roteiros dele passaram de 9 respostas diferentes para 0 | Claude |
| 25/12/2026 | Vídeo, fatia 1: depois de uma perda a imagem fica parada até o quadro-chave (o Zeus volta a mostrar a imagem danificada após 1 s) | Sem blocos borrados (V6); se o celular não responder ao pedido, a imagem não volta: observar na primeira chamada real | Claude (assumido) |
| 25/12/2026 | Segurança (vídeo, fatia 1): revisado, 1 achado alto e 3 baixos corrigidos | Imagem malformada de quem liga derrubava o app (divisão por zero); teste que falha sem a correção | Claude |
| 25/12/2026 | Vídeo, fatia 2 (painel ao lado): revisão independente achou 6 pontos (2 médios, 4 baixos); 5 corrigidos. Sem superfície nova de segurança (só consome a rota da fatia 1) | Conversa coberta pelo painel era marcada como lida; pedir a conversa não tirava o painel da frente | Claude |
| 25/12/2026 | Vídeo, fatia 3 (câmera): só o app desktop liga a câmera real; uma prévia por vez no app inteiro; a prévia para em 2 minutos, no bloqueio e com a janela escondida; a seguinte espera até 2 s a anterior soltar a câmera | A câmera não fica ligada sem ninguém ver; "Parar" e "Testar" em seguida não dá erro | Claude (assumido) |
| 25/12/2026 | PR do vídeo (#212) com base `main`, em rascunho, só para rodar o CI completo; o merge é pelo #211 | `pr.yml` só roda em PR com base `main`; o codec precisava compilar no Windows (passou) | Claude |
| 25/12/2026 | Roteiro de animações: imagem que demora abre sem voo (plano B do app) e a cena 7 abre de novo; prazo de tempo real medido com o navegador parado (quadro acima de 100 ms) é só relatado | Falhou no #206 e no #212 com o runner travado no clique; não é defeito do app. Correção no #210 | Claude |
| 25/12/2026 | Segurança (anexo recebido; o defeito já estava na `main` publicada): anexo HTML ou SVG abria como página na origem do app e o script dele lia a API local. Corrigido no #214 e trazido para cá. Revisado: 4 achados, 2 altos e 1 baixo corrigidos, 1 baixo aceito | Só abre no navegador mídia, PDF e texto puro; o tipo devolvido nunca repete o texto de quem enviou (o Chromium lê `image/png, text/html` como HTML). Aceito: o cache de quem já abriu o anexo malicioso antes da correção | Claude |
| 25/12/2026 | Segurança (vídeo, fatia 3): revisado, 5 achados baixos; 4 corrigidos e 1 anotado (driver de câmera travado no Windows). A espera pela câmera anterior passou de 2 s para 5 s e a prévia fecha quando a página passa 5 s sem pedir quadro | A prévia abria com o app bloqueado durante a espera; a câmera ficava ligada com a página parada; JPEG hostil gastava memória; a lista de câmeras respondia a outro site | Claude |
| 25/12/2026 | Vídeo de conversa trancada: com a pasta fechada, a chamada em curso segue sem vídeo na tela, a rota de vídeo recusa e a conexão aberta fecha; ao abrir a pasta o vídeo volta | Achado ao juntar trancadas e vídeo: o nome sumia, mas a imagem de quem liga continuava aparecendo. Segue a decisão "trancadas fora de tudo" | Claude (assumido) |
| 25/12/2026 | Segurança (vídeo, fatia 4): revisado, 16 achados no núcleo (1 alto, 5 médios, 10 baixos) e 8 na tela (3 médios, 5 baixos); todos corrigidos com teste, menos a leitura sem prazo da câmera no Windows, que ganhou só um vigia de 5 s (o aparelho fica preso até a leitura voltar). Nada vindo do outro lado, do MCP ou de outra origem liga a câmera; ligar exige a origem da página | Revisões Opus (segurança) e Sonnet (código e tela) | Claude |
| 25/12/2026 | Vídeo, fatia 4: envio fixo em até 640 px, 15 imagens/s e 500 kbit/s até a fatia 5; atender chamada de vídeo liga a câmera, e pelo botão da notificação do Windows atende sem câmera; desligar a câmera vale sempre (opção desligada, app bloqueado); o registro da chamada mantém o formato de duração que a voz já usa | Assumido; o Renan pode mudar | Claude |
| 25/12/2026 | Vídeo, fatia 5: a câmera enviada parte de 640×480 e 500 kbit/s, desce até 320×240 e 120 kbit/s com perda acima de 10% ou descarte na fila, e sobe devagar até 960×540 e 1,2 Mbit/s em rede limpa, sempre a 15 imagens/s. Teto em 960 e não 1280 pelo custo de codificar por software. O controle reage a perda, não a atraso (fica como melhoria depois das chamadas reais). Revisado (Opus): `unsafe` do codificador conferido contra o cabeçalho do OpenH264; 2 achados médios e 7 baixos corrigidos com teste | Versão enxuta do controle do Zeus; relatórios simulados, sem rede real | Claude |
| 25/12/2026 | Vídeo, fatia 6: janela flutuante de 320×220 sempre por cima quando o Inbox perde o foco com vídeo ativo; quem decide é o Rust do desktop (regra pura testada); fecha ao voltar, no fim da chamada, no bloqueio, ao trancar a pasta, ao sair e após 30 s com a câmera do contato desligada; fechada pela pessoa, só reabre depois de voltar ao Inbox. Segurança: revisado (Opus), nenhum achado alto ou médio, 9 baixos corrigidos ou documentados; a janela tem só a permissão de arrastar e a ponte. A conferir no Windows: diálogo nativo do Inbox abre a flutuante, Encerrar por ela pode trazer o Inbox para a frente, miniatura no Alt+Tab | Ensaio §4; a janela real não se prova na nuvem | Claude |

## Tarefas e provas
Modelo Sonnet salvo indicação; Opus em segurança (bloqueio, trancadas) e tempo real (vídeo). Cada tarefa de tela carrega `emil-design-eng` antes da primeira edição de UI.

| # | Tarefa | Depende de | Cenários (IDs da spec) | Modelo | Feita |
|---|---|---|---|---|---|
| 1 | PR Grupos: `invite_link` e `set_group_setting` no `WaClient`, rotas, seção no perfil do grupo (tela: emil-design-eng), fake-api e testes | — | G1–G5 | Sonnet |25/12/2026: código, testes e prints no #205; falta grupo real |
| 2 | PR Conectar por número: pedido de código no `inbox-wa`, rota, caminho novo na tela de conexão e em Contas (tela: emil-design-eng), testes | — | P1–P4 | Sonnet | 25/12/2026: código, testes e prints no #206; falta parear com celular real |
| 3 | PR Bloqueio do app: verificador no servidor, rotas `lock`, tela de bloqueio, bloqueio automático, atalho, aviso sem conteúdo (tela: emil-design-eng) | — | B1–B5 | Opus | 25/12/2026: código, testes e prints no #207; sem "Esqueci a senha"; atalho e senha provados no app instalado pelo CI (Windows); falta o aviso real do Windows |
| 4 | PR Trancar conversa: tabela `locked_chats`, filtro em toda consulta que atravessa conversas, portão por JID, pasta Trancadas, MCP e IA de fora (tela: emil-design-eng) | 3 | T1–T6 | Opus | 25/12/2026: código, testes, roteiro e prints no #213; duas revisões de segurança; falta WhatsApp real |
| 5 | PR Ligações: aba com histórico e filtro Perdidas (tela: emil-design-eng) | 4 (só L3) | L1–L3 | Sonnet | 25/12/2026: no #209; L3 feito na integração (#211) |
| 6 | Mesmo PR de Ligações: apertar para falar (preferência, tecla, microfone fechado, indicador na faixa) | — | L4–L5 | Sonnet | 25/12/2026: no #209; falta chamada real |
| 7 | (substituída em 25/12 pelas 6 fatias do `ensaio-video.md` §7, que valem para as tarefas 7 a 10) PR Vídeo 1: oferta e aceite com vídeo no `inbox-wa`, `openh264` para codificar e decodificar, controle de banda e de perda portados do Zeus, registro no chat | 12 | V1, V2, V6, V7 | Opus | 25/12/2026: fatias 1 (receber) e 2 (painel) no #212; fatias 3 (câmera) e 4 (ligar com vídeo e mandar a própria câmera) no #212; fatia 5 (qualidade acompanha a rede) no #212; fatia 6 (janela flutuante) no #212; as 6 fatias feitas, sem chamada real nem janela real |
| 8 | PR Vídeo 1: câmera por sistema (Windows e Linux), escolha e teste em Configurações | 7 | V4, V8 | Opus | — |
| 9 | PR Vídeo 2: painel de vídeo ao lado da conversa e modo Ampliar (variação C), quadros do servidor para a interface (tela: emil-design-eng) | 7, 8 | V1–V3 | Sonnet | — |
| 10 | PR Vídeo 3: janela flutuante sempre no topo | 9 | V5 | Sonnet | — |
| 12 | Ensaio técnico do vídeo (descartável): quadros do decodificador até a interface web, medido no PC do Renan; decide webview ou janela nativa | 6 | viabilidade de V1 e V6 | Opus | 25/12/2026: feito na VM (`ensaio-video.md`); a medida no PC ficou para o primeiro PR com chamada real |
| 11 | Teste real de cada PR no app instalado (sessão local no PC do Renan, instalador do PR) | cada PR | P2, P4, G1–G3, B1, B4, L2, L4, V1–V8 | Claude | — |

## Ações críticas (só nível 3)
| # | Ação | Alvo real (ambiente, tabela, registros) | Simulação | Backup conferido | Plano de volta | Executada em |
|---|---|---|---|---|---|---|

## Pendências e fora de escopo
- Vídeo é a parte longa (estimativa: várias sessões). No Zeus são cerca de 5 mil linhas de câmera, codec e controle de banda, e no Inbox falta decidir como os quadros chegam à interface web (a decisão de 14/12 já previa janela nativa se o vídeo no webview travar).
- Chamada em grupo e link de chamada: a `whatsapp-rust` 0.8.0 já tem (`group_call_by_id`, `call_link`); fica para um pedido futuro.
- MCP sem ferramentas novas para convite, permissões ou pareamento (não pedido).
- Vídeo: o plano do ensaio troca as tarefas 7 a 10 por 6 PRs (~3.300 linhas, estimativa). Antes de construir, o Renan decide: `whatsapp-rust` 0.8.0 ou 0.9.0, parar depois do PR 2 ou seguir os 6, o que a câmera faz ao bloquear o app e o Wayland sem "sempre por cima". Chamada de vídeo real pede um segundo aparelho e alguém do outro lado.
- Conectar por número, abertos de baixo impacto: "Gerar outro" logo depois de digitar o código no celular pode abortar o pareamento; com duas janelas, uma fica com o código antigo; depois de "Voltar ao QR" em rede lenta, "Já estou gerando" por até 30 s.
- Ligações, abertos de baixo impacto: recarregar no meio da chamada volta com o Mudo ligado; Ctrl ou Shift como tecla de falar abre o microfone em atalhos; ligação que chega durante a primeira carga do painel pode só aparecer na próxima atualização.
- Roteiro de animações: falhou uma vez no #206 (saída das Notas medida em 1,2 s num runner lento; passou no re-run) e, já com a `main` nova, no #205 e no #206 na "gravação enviada" (corrida do roteiro; correção no #210). No #209 a falha era do próprio PR (escuta de foco na raiz do app) e foi corrigida lá.
- Vídeo, aberto de baixo impacto (não confirmado): a resposta atrasada do botão Mudo pode apagar o aviso "câmera desligada" do contato até o próximo evento da chamada.
- Câmera: se o driver travar na leitura sem devolver erro, a câmera fica ligada e a prévia seguinte é recusada até reiniciar o app (não há como interromper a leitura).
- Anexos: recusar em todas as rotas `/api/` o pedido que o navegador marca como vindo de outro site (`Sec-Fetch-Site`), como segunda barreira. Ficou fora do #214 para não arriscar regressão sem teste em aparelho.
- Publicar o #214 antes do merge final (gera versão para todos) é decisão do Renan.
- Skill de layout `ui-ux-pro-max` e MCP de referências não existem na VM cloud; referências usadas: tela de chamada do Zeus e a faixa de voz do próprio Inbox.

## Retro
-
