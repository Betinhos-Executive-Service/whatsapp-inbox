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
- Conversas individuais e grupos; status, canais e comunidades ficam de fora. Ligações são atendidas no celular (o app só avisa), e mídia de visualização única só abre no celular.

## Instalar e usar

Baixe o instalador `WhatsApp Inbox Setup <versão>.exe` em [Releases](https://github.com/Betinhos-Executive-Service/whatsapp-inbox/releases/latest) e abra. O app instala sozinho (sem pedir administrador), cria atalho na área de trabalho e abre.

Na primeira vez, leia o código QR pelo celular (WhatsApp › Aparelhos conectados › Conectar aparelho). A sessão fica salva.

- Fechar a janela deixa o app na **bandeja** (perto do relógio), recebendo mensagens e classificando. Para sair, clique com o botão direito no ícone › **Sair**.
- No mesmo menu: **Iniciar com o Windows**.
- **Ao voltar depois de um tempo** (ou de suspender o PC): o app reconecta na hora e mostra **Atualizando** no topo enquanto o WhatsApp entrega o que chegou nesse meio-tempo. A conversa aberta se atualiza sozinha, e as últimas 30 conversas abertas reabrem na hora, com o que já estava na tela, enquanto a versão nova carrega.
- **Atualização:** o app verifica a cada 2 minutos e, quando sai versão nova no GitHub, mostra uma vez um aviso no canto com o que mudou em linguagem simples (e o botão **Ver versões** para o histórico). **Atualizar agora** baixa, fecha por alguns segundos e reabre na versão nova. As conversas e a conexão continuam.

O Windows pode mostrar "O Windows protegeu o computador" na primeira instalação, porque o instalador não tem assinatura digital paga. Clique em **Mais informações › Executar assim mesmo**.

## Classificação (Jev ou DeepSeek)

Em **Configurações › IA**, escolha quem classifica: **Jev** (chave do Jev, ou `JEV_API_KEY` em `.env.local`) ou **DeepSeek** (mesma chave usada em rascunho e resumo, ou `DEEPSEEK_API_KEY`). Sem chave do escolhido, o app usa o outro que tiver chave.

Cada classificação devolve etiqueta, se a conversa espera resposta, urgência e **prioridade** (alta, média ou baixa) pensada para o número de gestão: serviço em andamento com problema, cobrança vencida ou decisão só da gestão é alta; cotação, reserva ou aprovação com prazo nos próximos dias é média; aviso, agradecimento ou assunto resolvido é baixa. A DeepSeek ainda explica o motivo em uma frase. A prioridade aparece na lista e manda na ordem **Responder primeiro**.

Com a classificação automática ligada, cada conversa que recebe mensagem é classificada 15 s depois da última mensagem da rajada. A IA recebe o nome do contato e o texto das últimas 30 mensagens, sem identificadores do WhatsApp. Etiqueta escolhida à mão nunca é sobrescrita.

## Claude Code (servidor MCP)

Em **Configurações › IA › Claude Code**, clique em **Conectar**: o app registra um servidor MCP (`whatsapp-inbox`, escopo do usuário) no Claude Code deste PC. Nas sessões do Claude você passa a ter `listar_conversas`, `ler_mensagens`, `buscar_mensagens`, `ler_midia` (áudio vira transcrição, imagem vem como imagem), `perfil_contato`, `marcar_lida`, `atualizar_conversa`, `abrir_conversa`, `propor_resposta`, `propor_midia` e `propor_voucher` (gera o PDF do voucher de confirmação com o modelo da Tela Voucher e deixa como rascunho).

No app Tauri (MCP em Rust, `rust/inbox-server/src/mcp_server.rs`) a lista é maior: `ler_mensagens` já traz a transcrição salva de cada áudio (com `transcrever: true`, transcreve os que faltam pelo Groq), e há busca na conversa, recibos, histórico do celular, resumo, favoritas, lembretes, contatos, participantes e respostas rápidas, e `atualizar_conversa` também fixa, arquiva, silencia, adia e marca como não lida.

**Envio direto com dupla validação (só no app Tauri):** `enviar_mensagem`, `enviar_arquivo`, `enviar_rascunho`, `enviar_localizacao`, `enviar_contatos`, `enviar_enquete`, `reagir`, `editar_mensagem`, `encaminhar_mensagem`, `fixar_mensagem`, `apagar_mensagem`, `apagar_conversa`, `bloquear_contato`, `mensagens_temporarias`, `criar_grupo`, `editar_grupo`, `gerenciar_participantes` e `sair_do_grupo` não executam: devolvem uma prévia e um código de 6 caracteres (uso único, 10 minutos). O Claude mostra a prévia, pergunta se você tem certeza e só então chama `confirmar_acao` com o código. A ferramenta vai marcada como destrutiva, mas o Claude Code só pede autorização se as permissões dele não a liberarem (regra de allow, modo auto ou bypass). `cancelar_acao` descarta. O agente de agendamento nunca recebe `confirmar_acao`.

Sem pedido de envio direto, o Claude usa `propor_*`, que cria um **rascunho pendente** na conversa, que aparece no composer com **Enviar**, **Editar** e **Descartar**. O processo MCP fala com o app pela API local (`x-inbox-token`); o app grava porta e token da execução em `mcp.json` (pasta de dados; em dev `data/mcp.json`), então o Inbox precisa estar aberto. Reinicie as sessões do Claude Code depois de conectar. Em desenvolvimento, o comando registrado é `node server/mcp-main.ts`; no app instalado é o próprio executável em modo Node com `dist-electron/mcp.mjs`.

## Botão Claude: agendar pela conversa

O botão com a marca do Claude, no topo da conversa, prepara o agendamento com o Claude Code deste PC (skill `assistente-betinhos`):

1. **Analisar:** o Claude lê as últimas mensagens (áudio e imagem pelo MCP) e consulta o Dataverse de produção **só para leitura**. Acima do campo de mensagem aparece o resumo do serviço para conferir. Se faltar dado, ele deixa como rascunho a mensagem pedindo o que falta; se não for agendamento, só avisa.
2. **Agendar:** só depois de você clicar em **Agendar**, ele cria a OS como *Solicitado*, vincula os passageiros e deixa na conversa o rascunho com o **voucher em PDF** e a mensagem de confirmação. Se o serviço já existia, o botão vira **Gerar voucher**.

Nada é enviado ao cliente sem você clicar em **Enviar**. Cada etapa leva de 1 a 3 minutos e continua se você trocar de conversa. O app registra o MCP no Claude Code sozinho, se ainda não estiver registrado. O PDF é impresso pelo Edge (ou Chrome) em modo headless; contatos do suporte e política de cancelamento usam o padrão da Tela Voucher.

## Vigilância da operação

Em **Configurações › Vigilância**, o Inbox cruza, a cada 5 minutos, as OS das próximas 2 horas (Dataverse PROD) com a posição dos carros (Infleet) e o tempo de trajeto com trânsito (TomTom; sem chave, OSRM sem trânsito) e avisa um grupo interno do WhatsApp **só quando uma OS entra em risco ou muda de situação**: risco de atraso, atenção (folga menor que a margem), carro parado ou sem sinal perto da hora, OS sem motorista ou veículo, e "normalizou" quando volta ao normal. A redação do aviso usa a API da Anthropic (chave na aba IA); sem chave ou com erro, sai um texto fixo com os mesmos dados.

Precisa de: um grupo do WhatsApp, um app registration no Entra ID com *application user* só de leitura no Dataverse PROD (URL, Tenant ID, Client ID e Client Secret), o token da Infleet e, opcionalmente, uma chave da TomTom (plano grátis: 2.500 rotas/dia). Os acessos ficam no `inbox.db` deste PC, ou em `.env.local` (`DV_ENVIRONMENT_URL`, `DV_TENANT_ID`, `DV_CLIENT_ID`, `DV_CLIENT_SECRET`, `INFLEET_TOKEN`, `TOMTOM_KEY`).

**Modo ensaio** mostra na tela o que seria enviado sem mandar nada: use antes de apontar para o grupo da operação. Roda enquanto o app estiver aberto ou na bandeja. Falhas de fonte por 3 ciclos seguidos geram um aviso no grupo (no máximo um por hora) e outro quando normaliza. As chamadas à API aparecem em **Gastos com IA** como "Vigilância da operação".

## Dados

No app instalado, tudo fica em `%APPDATA%\WhatsApp Inbox\data` (no modo de desenvolvimento, em `data/` do projeto):

- `inbox.db`: conversas, mensagens, etiquetas e configurações (SQLite);
- `auth/`: sessão do WhatsApp. Apagar a pasta desconecta o PC.

Desinstalar o app não apaga essa pasta.

O servidor só escuta em `127.0.0.1` e recusa pedidos de outras origens.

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
