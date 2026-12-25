# WhatsApp Inbox

Inbox local e leve para gerir e classificar as conversas do seu WhatsApp. Roda no seu PC, sem Docker e sem banco externo.

- **Conversas por status:** Abertas, Aguardando e Resolvidas. Mensagem nova reabre a conversa; resposta sua passa para Aguardando.
- **Etiquetas** editáveis (Cotação, Reserva, Operação…): a principal vem da IA ou de você; dá para somar etiquetas extras.
- **Responder** pelo próprio app: texto, anexos e mensagem de voz, citando, mencionando com @ e com formatação do WhatsApp. Ticks de entrega/leitura, reações, editar (até 15 min), apagar e encaminhar.
- **Mais que texto:** enquete (criar, votar e ver quem votou), localização (link do mapa ou coordenadas), contato, figurinhas já recebidas e prévia de link ao enviar URL. Chegam legíveis também evento, convite de grupo (com **Entrar no grupo**), ligações (recebida, perdida, atendida no celular) e avisos do grupo (entrou, saiu, mudou o nome).
- **Contatos:** **Nova conversa** abre a agenda em ordem alfabética, com busca, **Novo contato** e **Novo grupo**. Salve, edite ou exclua contatos pelo cabeçalho da conversa, por **Dados do contato** ou pelo cartão de contato recebido; tudo grava na conta do WhatsApp (e pede para ir à agenda do celular) antes de mudar aqui.
- **Como no WhatsApp:** nova conversa por número, marcar como não lida, favoritar mensagens (lista de favoritas no topo), fixar mensagem por 24 h, 7 ou 30 dias, responder em particular a quem escreveu no grupo, bloquear contato e mensagens temporárias.
- **Grupos:** criar grupo, adicionar e remover pessoas, tornar ou tirar admin e mudar nome e descrição (pelo perfil do grupo, se você for admin).
- **Organizar:** fixar no topo, arquivar, silenciar notificações e adiar (some das abertas e volta sozinha na hora marcada). Rascunho guardado por conversa.
- **Busca** em nomes, números e no texto de todo o histórico, sem acento; o resultado abre a conversa na mensagem.
- **Atalhos:** `Ctrl+K` busca, `Alt+↓/↑` próxima/anterior conversa, `Ctrl+Enter` resolve, `?` mostra todos.
- Conversas individuais e grupos; status, canais e comunidades ficam de fora. No app Tauri dá para fazer e atender ligação de voz 1:1, ver o histórico em **Ligações** e usar **apertar para falar**; vídeo e ligação em grupo ficam no celular (no app antigo, Electron, toda ligação), e mídia de visualização única só abre no celular.

## Instalar e usar

Baixe o instalador `WhatsApp Inbox Setup <versão>.exe` em [Releases](https://github.com/Betinhos-Executive-Service/whatsapp-inbox/releases/latest) e abra. O app instala sozinho (sem pedir administrador), cria atalho na área de trabalho e abre.

Na primeira vez, leia o código QR pelo celular (WhatsApp › Aparelhos conectados › Conectar aparelho). A sessão fica salva.

- Fechar a janela deixa o app na **bandeja** (perto do relógio), recebendo mensagens e classificando. Para sair, clique com o botão direito no ícone › **Sair**.
- No mesmo menu: **Iniciar com o Windows**.
- **Ao voltar depois de um tempo** (ou de suspender o PC): o app reconecta na hora e mostra **Atualizando** no topo enquanto o WhatsApp entrega o que chegou nesse meio-tempo. A conversa aberta se atualiza sozinha, e as últimas 30 conversas abertas reabrem na hora, com o que já estava na tela, enquanto a versão nova carrega.
- **Atualização:** o app verifica a cada 2 minutos e, quando sai versão nova no GitHub, mostra uma vez um aviso no canto com o que mudou em linguagem simples (e o botão **Ver versões** para o histórico). **Atualizar agora** baixa, fecha por alguns segundos e reabre na versão nova. As conversas e a conexão continuam.

O Windows pode mostrar "O Windows protegeu o computador" na primeira instalação, porque o instalador não tem assinatura digital paga. Clique em **Mais informações › Executar assim mesmo**.

## Bloqueio do app

Em **Configurações › Bloqueio do app** (só no app Tauri) dá para pedir uma senha ao abrir, depois de um tempo parado ou com `Ctrl+Shift+L`. É uma tranca de tela: o banco não é cifrado e o Claude Code conectado continua lendo e enviando.

Não há recuperação de senha. Quem esquecer fecha o app (na bandeja, **Sair**), apaga o arquivo `app-lock.json` da pasta do app e abre de novo, sem perder conversas nem contas. A pasta é `%APPDATA%\WhatsApp Inbox` no Windows e `~/.config/WhatsApp Inbox` no Linux.

## Conversas trancadas

Clique com o botão direito em uma conversa › **Trancar conversa** (só no app Tauri). Na primeira vez o app pede para definir um código, com pelo menos 6 caracteres, que vale para todas as contas. A conversa trancada some da lista, da busca, das favoritas, dos contatos, das não lidas, dos avisos do Windows, da IA e do Claude Code conectado, e só aparece em **Trancadas**, no topo da lista, com o código. Sair da pasta, recarregar ou bloquear o app tranca de novo. Trancar também recolhe os avisos do Windows desta conta e apaga as cópias temporárias de arquivos abertos, copiados ou lidos pelo Claude Code. Para destrancar, abra a pasta e use o mesmo menu.

Apagar a conversa ou zerar o app não a destranca: se a pessoa voltar a escrever, ela volta trancada. Enquanto está trancada, chamada recebida dela não toca no app e lembrete dela não avisa. O texto que ficou por enviar vale só enquanto o app estiver aberto. O backup só a inclui, com nome e número, se for baixado com a pasta aberta.

Limites conhecidos:

- É uma tranca de tela: o banco não é cifrado, com a pasta aberta outro programa deste computador consegue ler a conversa pela API local, e o servidor Node antigo ignora a tranca.
- Num grupo que não está trancado, a pessoa continua aparecendo como participante, sem foto e sem perfil.
- Mensagem que chega por um identificador (LID) cujo número o app ainda não conhece aparece destrancada até o par ser descoberto.
- Enquanto uma chamada de conversa trancada está tocando, outra chamada recebe "ocupado".
- Não dá para trocar o código pelo app.
- O total de gasto com IA continua somando o que a conversa gastou antes de ser trancada, sem dizer de quem é.
- Em disco, `envios.log` e `conexao.log` citam números, e o arquivo da foto leva o número no nome.
- O Claude Code só consulta o perfil de quem tem conversa no app (trancada ou inexistente, a resposta é a mesma).

Não há recuperação de código. Quem esquecer ou quiser trocar o código fecha o app (na bandeja, **Sair**) e apaga o arquivo `chat-lock.json`, na mesma pasta do `app-lock.json`. As conversas continuam trancadas, e o próximo acesso a **Trancadas** define um código novo.

## Classificação (Jev ou DeepSeek)

Em **Configurações › IA**, escolha quem classifica: **Jev** (chave do Jev, ou `JEV_API_KEY` em `.env.local`) ou **DeepSeek** (mesma chave usada em rascunho e resumo, ou `DEEPSEEK_API_KEY`). Sem chave do escolhido, o app usa o outro que tiver chave.

Cada classificação devolve etiqueta, se a conversa espera resposta, urgência e **prioridade** (alta, média ou baixa) pensada para o número de gestão: serviço em andamento com problema, cobrança vencida ou decisão só da gestão é alta; cotação, reserva ou aprovação com prazo nos próximos dias é média; aviso, agradecimento ou assunto resolvido é baixa. A DeepSeek ainda explica o motivo em uma frase. A prioridade aparece na lista e manda na ordem **Responder primeiro**.

Com a classificação automática ligada, cada conversa que recebe mensagem é classificada 15 s depois da última mensagem da rajada. A IA recebe o nome do contato e o texto das últimas 30 mensagens, sem identificadores do WhatsApp. Etiqueta escolhida à mão nunca é sobrescrita.

## Claude Code (servidor MCP)

Em **Configurações › IA › Claude Code**, clique em **Conectar**: o app registra um servidor MCP (`whatsapp-inbox`, escopo do usuário) no Claude Code deste PC. Nas sessões do Claude você passa a ter `listar_conversas`, `ler_mensagens`, `buscar_mensagens`, `ler_midia` (áudio vira transcrição, imagem vem como imagem), `perfil_contato`, `marcar_lida`, `atualizar_conversa`, `abrir_conversa`, `propor_resposta`, `propor_midia` e `propor_voucher` (gera o PDF do voucher de confirmação com o modelo da Tela Voucher e deixa como rascunho).

No app Tauri (MCP em Rust, `rust/inbox-server/src/mcp_server.rs`) a lista é maior: `ler_mensagens` já traz a transcrição salva de cada áudio (com `transcrever: true`, transcreve os que faltam pelo Groq), e há busca na conversa, recibos, histórico do celular, resumo, favoritas, lembretes, contatos, participantes e respostas rápidas, e `atualizar_conversa` também fixa, arquiva, silencia, adia e marca como não lida.

**Envio e ações direto (só no app Tauri):** `enviar_mensagem`, `enviar_arquivo`, `enviar_rascunho`, `enviar_localizacao`, `enviar_contatos`, `enviar_enquete`, `reagir`, `editar_mensagem`, `encaminhar_mensagem`, `fixar_mensagem`, `apagar_mensagem`, `apagar_conversa`, `bloquear_contato`, `mensagens_temporarias`, `criar_grupo`, `editar_grupo`, `gerenciar_participantes` e `sair_do_grupo` executam na hora e devolvem o resumo do que foi feito (conta, número e conteúdo). Não há código nem segunda etapa: o "sim" do usuário no chat basta. As destrutivas (`apagar_mensagem`, `apagar_conversa`, `bloquear_contato`, `sair_do_grupo` e `gerenciar_participantes`) vão marcadas como destrutivas e a descrição manda o Claude confirmar em texto antes de chamar, salvo se você já pediu exatamente aquilo; o Claude Code só pede autorização se as permissões dele não a liberarem (regra de allow, modo auto ou bypass).

**Várias contas:** `listar_contas` mostra as contas do app (id, nome, número, se está conectada, a ativa e a principal), e todas as ferramentas aceitam `conta` (id ou nome); sem ela, vale a principal. Conversas e mensagens são de cada conta, então repita a mesma `conta` em todas as chamadas. O resumo de cada ação diz por qual conta e número ela saiu. Conta inexistente ou com nome repetido é erro, nunca outra no lugar; ler o histórico salvo de uma conta desconectada funciona.

Sem pedido de envio direto, o Claude usa `propor_*`, que cria um **rascunho pendente** na conversa, que aparece no composer com **Enviar**, **Editar** e **Descartar**. O processo MCP fala com o app pela API local (`x-inbox-token`); o app grava porta e token de cada conta nesta execução em `mcp.json` (pasta de dados; em dev `data/mcp.json`), então o Inbox precisa estar aberto. Reinicie as sessões do Claude Code depois de conectar. Em desenvolvimento, o comando registrado é `node server/mcp-main.ts`; no app instalado é o próprio executável em modo Node com `dist-electron/mcp.mjs`.

O botão Claude da conversa (analisar e agendar) foi removido; o agendamento pelo Claude Code agora é só pelo MCP acima, com `propor_voucher` e `propor_resposta` (o PDF do voucher é impresso pelo Edge ou Chrome em modo headless).

## Dados

No app instalado, tudo fica em `%APPDATA%\WhatsApp Inbox\data` (no modo de desenvolvimento, em `data/` do projeto):

- `inbox.db`: conversas, mensagens, etiquetas e configurações (SQLite);
- `auth/`: sessão do WhatsApp. Apagar a pasta desconecta o PC.

Desinstalar o app não apaga essa pasta.

O servidor só escuta em `127.0.0.1` e recusa pedidos de outras origens. Anexo recebido só abre no navegador se for mídia, PDF ou texto puro; HTML, SVG e XML sempre saem como download, porque abertos como página rodariam script com acesso às conversas.

## Desenvolvimento

```bash
pnpm dev        # navegador: http://127.0.0.1:38291, recompila a cada mudança
pnpm app        # abre o app desktop sem instalar
pnpm exe        # gera o instalador em release/ sem publicar
pnpm release    # usado pelo workflow da main (envia o instalador ao rascunho); não rodar à mão
pnpm test       # testes (node --test)
pnpm typecheck
```

A versão é automática: cada alteração na `main` dispara o workflow `release` (GitHub Actions), que incrementa a versão, faz o commit `release: vX` e cria a release em rascunho (`scripts/release.mjs prepare`); em paralelo, gera o instalador do Windows e o AppImage do Linux e roda typecheck e testes; no fim libera a release (`finish`) e os apps instalados passam a avisar da versão nova. Se só o Linux falhar, a versão sai sem o AppImage. Não rode `pnpm release` à mão.

Feche o app instalado antes de rodar `pnpm dev` ou `pnpm app` com a mesma sessão: dois clientes com a mesma sessão derrubam um ao outro.

Pilha: Electron 44 (Node 24, `node:sqlite`), Baileys (protocolo multi-device do WhatsApp), React + esbuild, Design System Betinhos 1.4.0.

**Risco:** Baileys é um cliente não oficial do WhatsApp. Há risco de restrição da conta, principalmente com envios em massa. Use para atender as suas conversas, não para disparos.
