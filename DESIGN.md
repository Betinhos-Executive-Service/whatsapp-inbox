# DESIGN.md

Decisões visuais registradas por tela. Tokens vêm de `ui/design-tokens.css` e `ui/ds/`; nada de cor solta.

## Abertura do app (`rust/inbox-desktop/src/opening.rs`, só Windows)
- A janela aparece antes do banco, do servidor e da página: fundo `--bt-color-canvas` do tema da última abertura, ícone de 56 px e "Abrindo…" em 15 px no centro. Desenhada pelo Windows (Segoe UI), porque o WebView2 ainda não existe.
- Sem animação nem barra de progresso: dura pouco e não há porcentagem real para mostrar. Some quando a página da conta termina de carregar.

## Movimento (fichas em `ui/motion.ts` e `ui/styles/motion.css`)
- Direção "C · Expressiva": molas (`spring(ms, quique)`) com quique na entrada. Sem número solto: o CSS usa as variáveis, o script usa `MOTION`; os dois lados mudam juntos (há teste).
- `fast` (220, .18): menus, seletores e barras pequenas. `panel` (360, .24): modais, gavetas e painéis. `move` (420, .22): o que se desloca (lista, conversa, imagem). `bubble` (440, .38): balão novo. `detail` (460, .45): reação, contador, enviar, tique.
- Motor sem `linear()` (WebKitGTK antigo): cubic-bezier com quique no tempo percebido (os números entre parênteses), sem a cauda da mola.
- Conversa: balão novo nasce do canto dele (22 px, escala .7, desfoque de 6 px só nele) e os anteriores sobem com `move`; abrir faz cascata dos 8 balões visíveis mais próximos do fim, do mais novo para o mais antigo, sem desfoque. Abrir outra conversa em menos de 600 ms não anima. No Minimalista os meus balões crescem da esquerda, onde o texto está.
- Menus e seletores crescem do clique ou do botão (`growFrom`): escala .8, e .9 no seletor de emoji (painel grande viaja menos); saída `.95` rumo à origem.
- Itens do menu em cascata só nos 4 primeiros (o resto entra com o 4º: menu legível em ~170 ms); emojis do seletor de reação até o 6º; trocar de painel ou filtrar não refaz a cascata.
- Modais (de .86, 18 px abaixo), Configurações (.94, 12 px), gavetas e painéis laterais (32 px do lado deles) entram com `panel`, o conteúdo em cascata de 38 ms até o 6º bloco (a cascata é só da abertura: bloco que troca depois, como a lista e o aviso de vazio na busca do Encaminhar, troca no lugar com `data-settled`); "Nova conversa" desliza de fora, recortada na lista (`.contacts-slot`).
- Saídas de modais, painéis, menus e seletores partem de onde o painel está: a entrada pausa e a saída (sem `from`) roda por cima. Reabrir durante a saída remonta o conteúdo.
- Contador que muda na tela rola (`ui/rolling-count.tsx`); tique se revela da esquerda para a direita (`TICK_IN`); status do cabeçalho troca subindo (`STATUS_IN`).
- Abas da lista e das Configurações: um destaque único desliza até a escolhida (`ui/tab-indicator.tsx`, ficha `fast`; a cor do texto anda junto; nas abas da lista no Clássico, em vez disso, uma cópia dos rótulos na cor de escolhida é recortada com `clip-path` no retângulo do destaque, para a letra ter contraste em todo quadro). Só a troca desliza: aparecer, mudar de tamanho ou de estilo reposiciona na hora. Aba nova: `<TabIndicator />` como último filho do `tablist` e o visual em `.tab-indicator` de cada estilo.
- Na lista, o número de não lidas rola e o selo quica (`detail`); a linha que sobe desliza com `move`.
- Avisos em pilha: o novo entra por cima (`panel`) e cada um atrás desce 9 px, encolhe 6% e apaga 18% (`move`); quem sai sobe 12 px (`exit`). Em chamada, espelhada no rodapé.
- Mouse em cima ou foco de teclado abre a pilha em lista (`fast`) e para o tempo dos avisos que somem sozinhos; no toque, tocar num aviso de trás abre.
- `exit` e `fade`: 170 ms, curva `--bt-ease-out`. Toda saída usa `exit`: mais curta que a entrada e sem quique. Cascata: 38 ms entre itens, 45 ms entre balões.
- Só `transform`, `opacity`, `clip-path` e `filter`; desfoque só em coisa pequena (balão, ícone, texto de status, item de menu), nunca em painel, modal ou imagem.
- Campo: o ícone do enviar chega girando 90° (`detail`); o do microfone volta ao contrário (`fast`). Gravação e seleção saem por cima de quem volta, sem ocupar lugar.
- A altura do campo não anima. Enviar fecha a barra de resposta e a bandeja na hora, sem saída (ela faria a conversa descer depois de a mensagem aparecer).
- Hover, pressionar e troca de cor seguem os tokens `--bt-duration-*` do Design System.
- "Reduzir animações" e `prefers-reduced-motion` zeram tudo; animação por script passa sempre por `animate()`.

## Chamadas de voz (faixa no topo, `ui/call.tsx`)
- Posição: primeira linha do grid de `.app` (`.app--call`), empurra a lista e a conversa; nunca cobre nada. Altura 52 px em todos os estados (atender não faz o app pular). A troca de estado (verde → azul-marinho) faz transição de cor de 200 ms.
- Recebida: fundo `--bt-color-success-soft`, borda inferior verde a 28%, avatar com anel pulsante (2 s), nome clicável (abre a conversa) e telefone do Atender balançando a cada 1,8 s. Ordem dos botões: Recusar, Mensagem (menu com 3 textos prontos), Atender (verde, `--bt-color-success`).
- Em curso, chamando e encerrada: fundo `--bt-color-navy-900` (fixo, também no tema escuro, com borda inferior no escuro), ponto verde (pulsa só em chamando/conectando; em curso fica parado), nome sublinhado que abre a conversa, timer com `tabular-nums`.
- Botões: pílulas de 32 px. Mudo e seletor de saída translúcidos (Mudo ligado vira branco cheio); Encerrar e Cancelar em `--bt-color-danger`. No tema escuro os botões verde e vermelho usam texto `#0b1220` (cores claras remapeadas).
- Aviso de erro HTTP: texto curto na própria faixa, sem modal. Esc nunca recusa a chamada; só fecha o menu de mensagens.
- Entrada: ficha `fast` (mola), opacidade + 10 px descendo. Saída: ficha `exit` (170 ms, sem quique, mais curta que a entrada) nos últimos 170 ms dos 2 s do motivo de término (acaba junto com a remoção). Mudança de estado dentro da faixa troca só o conteúdo (sobe 6 px, `fast`). Pressionar botão: `scale(.97)`; Atender e Encerrar escurecem 12% no hover (só mouse). Botão ocupado só esmaece se a resposta passar de 150 ms (sem piscar). Erro entra com a ficha `fade` (170 ms). A faixa não anima a altura: o app desce de uma vez para não refazer o layout da conversa a cada quadro.
- `prefers-reduced-motion`: sem animação de entrada, saída, anel, ponto, balanço do telefone, erro e menu; sobram só trocas de cor.
- Ligar: telefone no cabeçalho (32 px, `--bt-color-action-soft`, desabilitado se já há chamada). No cabeçalho da conversa aberta e na vista Ligações: a lista de conversas não tem atalho de ligar (decisão do Renan em 14/12/2026, para evitar ligação acidental). Grupo, WhatsApp desconectado e servidor sem o recurso: sem botão.
- Celular (≤ 820 px): a faixa quebra em duas linhas, botões embaixo.
- Apertar para falar: selo de 24 px depois do timer, contorno translúcido "Segure <tecla> para falar" e cheio em `--bt-color-success` "Falando". Com tecla que digita e o cursor num campo de texto, o contorno diz "Clique fora do campo para falar". Sem transição nem anúncio para leitor de tela (é resposta a tecla, muitas vezes por chamada). "Mudo ligado" esconde o selo.

## Vídeo recebido (painel ao lado da conversa, `ui/call-video.tsx`, experimental)
- Só com a opção ligada (Configurações → Chamadas). Tocando: a mesma faixa, com "chamada de vídeo". Atendida: painel de 380 px à direita (≥ 1100 px); abaixo disso cobre a área da conversa, e abrir uma conversa o recolhe. Com o painel aberto a faixa não aparece; **Recolher** volta para ela, que ganha "Ver vídeo". Por cima da conversa (ampliado ou em janela estreita), ela não marca mensagem como lida nem recebe os atalhos; pedir uma conversa ou a busca (lista, resultado, Ctrl+K) tira o painel da frente.
- Cabeçalho: nome (abre a conversa), "Vídeo · mm:ss", Ampliar/Reduzir (ampliado ocupa a área da conversa, a lista continua) e Recolher. Corpo `--bt-color-navy-900` com a imagem inteira, sem cortar. Rodapé: estado do apertar para falar e botões redondos de 44 px (mudo e encerrar). Sem controle desabilitado de enfeite.
- Sem imagem: avatar e uma linha ("Conectando vídeo…", "Câmera desligada", "Vídeo indisponível").
- Entrada `panel` de 32 px do lado dele, saída `exit`; ampliar e reduzir são instantâneos. Esc no painel só reduz, nunca encerra.

## Janela flutuante do vídeo (só no app desktop, `ui/call-float.tsx`, `rust/inbox-desktop/src/float.rs`)
- Aparece quando o Inbox perde o foco (ou é minimizado) numa chamada de vídeo atendida com a imagem do contato; fecha quando ele volta. Uma só, 320×220, sem moldura, fora da barra de tarefas, no canto inferior direito da tela do Inbox (ou onde foi deixada nesta execução), arrastável por onde não há botão. Nunca ganha o foco sozinha; sem animação própria.
- Só o vídeo do contato e uma barra de 44 px: nome, **Voltar** (também Esc) e **Encerrar**. Sem a própria imagem, sem mensagens.
- Câmera do contato desligada: avatar e "Câmera desligada"; depois de 30 s a janela fecha. Fim da chamada, app bloqueado, conversa trancada com a pasta fechada ou vídeo indisponível: fecha.
- Wayland não garante "sempre por cima": a janela abre e pode ficar atrás.
- Comportamento conhecido, a conferir no Windows: um diálogo do próprio Inbox (Anexar, Salvar como) tira o foco da janela e faz a flutuante aparecer; o Alt+Tab mostra a miniatura dela com o vídeo; e Encerrar por ela pode trazer o Inbox para a frente.

## Própria câmera e pedido de vídeo (só com a opção ligada)
- Cabeçalho da conversa: "Ligar com vídeo" ao lado do telefone; em cabeçalho com menos de 400 px, "Notas" fica só com o ícone. O painel abre já chamando, com "Vídeo · chamando".
- Miniatura da própria imagem no canto de baixo, à direita, espelhada (só no desenho); "Abrindo câmera…" até o primeiro quadro. Some com a câmera desligada, sem lugar reservado.
- Rodapé do painel: botão redondo de câmera (cheio quando desligada, como o Mudo) e, só com 2 ou mais, a lista de câmeras. A troca vale só para a chamada.
- Na faixa: "Pedir vídeo" na chamada de voz. O que pede decisão vai numa 2ª linha da faixa: "Pedido de vídeo" (Ignorar, Aceitar), "Aguardando resposta do vídeo" (Cancelar pedido) e o motivo inteiro da câmera indisponível (Tentar de novo).
- No painel, com mais de uma câmera, o seletor fica também com a escolhida indisponível. Controle que some com o foco (aviso respondido) passa o foco ao botão de câmera ou ao Mudo.
- Conversa trancada com a pasta fechada: nenhuma imagem; a faixa mantém "Desligar câmera".

## Teste da câmera (Configurações → Chamadas → Vídeo, `ui/camera-settings.tsx`)
- Aparece só com a chamada de vídeo marcada e num app com câmera: seletor **Câmera**, botão **Testar câmera** (vira **Parar**) e, rodando, a prévia 16:9 de até 420 px sobre `--bt-color-navy-900`, com a imagem inteira e espelhada (só no desenho) e o selo "Câmera ligada". Antes da primeira imagem, "Abrindo a câmera".
- Sem câmera: "Nenhuma câmera encontrada" e o botão desabilitado. Aviso de erro ou do prazo de 2 minutos em `hint--warning`, abaixo do botão. Trocar de câmera, minimizar ou esconder a janela param a prévia.

## Perfil do grupo: link e permissões (`ui/group-admin.tsx`)
- Ordem no painel: Descrição, Link de convite, Permissões, Participantes; mesmas seções e eyebrows do perfil.
- Link em texto quebrável, selecionável com um clique, e abaixo Copiar (secundário, com texto; confirma "Copiado" por 1,5 s) e Redefinir (ghost, só admin, sempre com o diálogo de ação irreversível). Para admin a seção já nasce no lugar, com os botões desabilitados, para os interruptores não descerem sob o cursor.
- Permissões são interruptores (efeito imediato, sem Salvar): mudam na hora e voltam sozinhos, com aviso, se o WhatsApp recusar. Durante o envio não esmaecem.
- Quem não é admin vê os interruptores desabilitados e "Só admins podem mudar."; o link só aparece se o WhatsApp o entregar.

## Conexão (QR ou número, `ui/pair.tsx`)
- Mesmo cartão da tela do QR. "Conectar com número de telefone" é botão secundário abaixo do QR; só aparece se o servidor anuncia o recurso. No caminho por número, "Voltar ao QR" (ghost) fica sempre à vista.
- Código em dois blocos (`ABCD-1234`), `--bt-font-size-34`, `--bt-font-family-mono`, caixa `--bt-color-surface-soft` de 72 px (a mesma altura enquanto gera, para nada pular). Embaixo, "Vale até HH:MM" (hora fixa, sem contagem regressiva). Código que deixou de valer sai da tela junto com o passo a passo: fica o aviso e "Gerar outro código" vira o botão principal.
- O caminho por número entra só com opacidade, na ficha `fade` (`--bt-motion-fade`, `--bt-ease-out`); a volta ao QR é instantânea. Com animações reduzidas a entrada também é instantânea (regra global dos tokens).

## Ligações (`ui/call-history.tsx`)
- Entra pelo telefone no cabeçalho da lista e desliza sobre ela, como o painel "Nova conversa"; fica aberta enquanto a conversa é lida ao lado. Esc fecha só com o foco no painel.
- Filtro Todas/Perdidas em controle segmentado. Linha: avatar, nome, ícone de direção com o tipo e a duração, quando à direita e botão de ligar (mesmas regras do cabeçalho). Perdida em `--bt-color-danger`.

## Bloqueio do app (`ui/lock.tsx`, `ui/lock-settings.tsx`)
- Tela de bloqueio: um cartão `.surface` de até 400 px no centro do fundo `--bt-color-canvas`, com o ícone azul da tela de conexão. Nada do app aparece em volta: nem lista, nem contas, nem versão borrada (o app não é montado).
- Sem animação para bloquear nem desbloquear: é ação de teclado, repetida o dia todo.
- Senha errada: erro no próprio campo e a espera no botão ("Tente de novo em 4 s"), desabilitado. Sem tremer e sem toast.
- Durante uma chamada feita ou atendida o app não bloqueia: aviso "Encerre a chamada antes de bloquear o app.", para o Encerrar nunca sumir com o microfone aberto. Chamada recebida com o app bloqueado: só o aviso do sistema, sem nome.
- A tela de bloqueio tem só o campo, o erro ou a espera e o botão Desbloquear: não há recuperação de senha. Como tirar a senha (remover o `app-lock.json`) fica em um aviso sempre visível em Configurações → Bloqueio do app.
- Configurações: formulário de senha com até 360 px, dentro da própria seção; cada ação vale na hora, sem o "Salvar alterações".

## Conversas trancadas (`ui/locked.tsx`)
- Entrada "Trancadas" no topo da lista, no estilo de "Arquivadas", sem contagem: aparece assim que há um código definido, mesmo sem conversa trancada, para não revelar se existe alguma. Some durante a busca.
- A pasta desliza por cima da lista com a moldura do painel de contatos e usa as mesmas linhas e o mesmo menu da lista. Ela só aparece com a lista pronta e sai da tela na hora; se o servidor não confirmar, um aviso de erro fica à vista enquanto a tela tenta de novo e termina com "Tentar de novo". Seta e Esc fecham (com uma conversa aberta e o foco fora da pasta, o Esc é da conversa), e o foco volta para "Trancadas"; abrir conversa de fora, Ctrl+K, recarregar ou bloquear o app também. Fechar tira da tela a conversa trancada aberta.
- Código: `FormModal`, sem confirmação de descarte. Errado: erro no campo e a espera no botão, como na tela de bloqueio.
- Conversa trancada não mostra nenhum botão de IA (classificar, sugerir, traduzir, transcrever, resumo, perfil).
- Avisos de trancar e destrancar não dizem o nome da conversa.

## Inbox nativo (`native/`)
- Protótipo aprovado: `docs/features/inbox-nativo/prototipo.html`. Cores em `native/src/tema.rs`: neutros em grafite e o azul do projeto só em ação, não lida e foco. O tema segue o sistema.
- Lista de 360 px em fundo recuado: título, busca em pílula, filtro de status em pílulas (a ativa invertida) e linhas de 60 px com raio 10. A linha aberta ganha a superfície da conversa e um fio; não muda de cor.
- Só a conversa que recebeu mensagem se mexe. Com a lista rolada, o que está à vista fica parado.
- A busca vale para o filtro ligado; sem resultado, o aviso diz em qual outro filtro há. Ctrl+F vai para a busca, Enter abre a primeira conversa e Esc limpa.
- Bolha de até 74% da largura, raio 14 com o canto de 4 do lado de quem falou: recebida no recuo, própria em azul suave. Dia em pílula no centro.
- Conversa com não lidas abre na faixa azul suave "N mensagens não lidas", que fica até a pessoa sair da conversa; sem não lidas, abre no fim.
- Entrega ao lado da hora, só nas minhas: relógio enviando, um traço enviada, dois entregue, dois em azul lida.
- Longe do fim aparece a seta redonda de 40 px no canto, com o contador do que chegou; quem está lendo mais acima nunca é levado ao fim sozinho. Perto do fim (120 px), a mensagem nova rola a conversa e entra em 220 ms.
