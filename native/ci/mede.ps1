# CI (Windows): tempo do clique até as conversas na tela, a frio e a quente, do nativo ao lado do app publicado,
# na mesma máquina e com o mesmo banco fictício. Passar da meta não reprova: o resultado sai na tabela. Grava prova\tempos.md, prova\tempos.csv e as fotos.
param(
  [Parameter(Mandatory)] [string] $Publicado,
  [Parameter(Mandatory)] [string] $Nativo,
  [Parameter(Mandatory)] [string] $Anterior,
  [int] $Frias = 10,
  [int] $Quentes = 5,
  [int] $MetaMs = 1300
)
$ErrorActionPreference = 'Stop'
$env:WA_DISABLED = '1'
$env:INBOX_DEVTOOLS_PORT = '9222'
$raiz = Join-Path $env:RUNNER_TEMP 'nativo'
New-Item -ItemType Directory -Force $raiz, prova, "$env:RUNNER_TEMP\fotos" | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Path "$PSScriptRoot\Olho.cs"

function Foto($arquivo) {
  $tela = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $img = New-Object System.Drawing.Bitmap($tela.Width, $tela.Height)
  [System.Drawing.Graphics]::FromImage($img).CopyFromScreen($tela.Location, [System.Drawing.Point]::Empty, $tela.Size)
  $img.Save("$PWD\prova\$arquivo.png", [System.Drawing.Imaging.ImageFormat]::Png)
}
function Abre($exe) {
  $info = New-Object System.Diagnostics.ProcessStartInfo $exe
  $info.UseShellExecute = $false
  $inicio = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  @{ Inicio = $inicio; Proc = [System.Diagnostics.Process]::Start($info) }
}
# Fecha só o processo que este script abriu e os filhos dele, pelo PID.
function Encerra($proc) {
  taskkill /PID $proc.Id /T /F | Out-Null
  $proc.WaitForExit()
  for ($i = 0; $i -lt 60; $i++) {
    if (-not (Get-NetTCPConnection -State Listen -LocalPort 9222 -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 400; return }
    Start-Sleep -Milliseconds 250
  }
  throw 'O WebView2 da abertura anterior não fechou.'
}
function EsperaArquivo($arquivo, $contem, $prazo) {
  $ate = (Get-Date).AddSeconds($prazo)
  while ((Get-Date) -lt $ate) {
    if ((Test-Path $arquivo) -and (Get-Content -Raw $arquivo) -match $contem) { return }
    Start-Sleep -Milliseconds 50
  }
  throw "Não apareceu '$contem' em $arquivo."
}

# Fotos de perfil inventadas: doze, em 640 px, o tamanho que o WhatsApp entrega, com detalhe para custar a abrir como uma foto.
$sorte = New-Object Random 1
for ($i = 0; $i -lt 12; $i++) {
  $img = New-Object System.Drawing.Bitmap(640, 640)
  $g = [System.Drawing.Graphics]::FromImage($img)
  $g.Clear([System.Drawing.Color]::FromArgb(60 + $i * 12, 200 - $i * 10, 90 + ($i * 37) % 130))
  for ($k = 0; $k -lt 400; $k++) {
    $pincel = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(50, $sorte.Next(256), $sorte.Next(256), $sorte.Next(256)))
    $g.FillEllipse($pincel, $sorte.Next(-40, 640), $sorte.Next(-40, 640), $sorte.Next(4, 90), $sorte.Next(4, 90))
  }
  $g.FillEllipse([System.Drawing.Brushes]::White, 200, 140, 240, 240)
  $img.Save("$env:RUNNER_TEMP\fotos\$i.jpg", [System.Drawing.Imaging.ImageFormat]::Jpeg)
}

$versoes = [ordered]@{ publicado = $null; 'v0.0.216' = $null }
foreach ($v in @($versoes.Keys)) {
  $inst = if ($v -eq 'publicado') { $Publicado } else { $Anterior }
  $p = Start-Process -PassThru $inst -ArgumentList '/S'; $p.WaitForExit()
  if ($p.ExitCode -ne 0) { throw "Instalador $inst terminou com código $($p.ExitCode)." }
  Copy-Item -Recurse "$env:LOCALAPPDATA\WhatsApp Inbox" "$raiz\$v"
  $versoes[$v] = "$raiz\$v\WhatsApp Inbox.exe"
}
New-Item -ItemType Directory -Force "$raiz\nativo" | Out-Null
Copy-Item $Nativo "$raiz\nativo\inbox-nativo.exe"
$versoes['nativo'] = "$raiz\nativo\inbox-nativo.exe"

# O app publicado cria o banco; o script enche; cada versão usa uma cópia.
$base = "$raiz\dados-publicado"
$env:INBOX_USER_DATA = $base
$a = Abre $versoes.publicado
$ate = (Get-Date).AddSeconds(60)
while (-not (Test-Path "$base\data\inbox.db")) { if ((Get-Date) -gt $ate) { throw 'O app publicado não criou o banco.' }; Start-Sleep -Milliseconds 200 }
Start-Sleep -Seconds 6
Encerra $a.Proc
Copy-Item -Recurse $base "$raiz\dados-vazio"
node native/ci/banco.mjs "$base\data"
if ($LASTEXITCODE -ne 0) { throw 'Falha ao montar o banco fictício.' }
function Aponta-Contas($pasta) {
  Get-ChildItem $pasta -Filter *.json | ForEach-Object {
    $t = [IO.File]::ReadAllText($_.FullName)
    if ($t.Contains('dados-publicado')) { [IO.File]::WriteAllText($_.FullName, $t.Replace('dados-publicado', (Split-Path -Leaf $pasta))) }
  }
}
foreach ($v in @($versoes.Keys) -ne 'publicado') { Copy-Item -Recurse $base "$raiz\dados-$v"; Aponta-Contas "$raiz\dados-$v" }
Aponta-Contas "$raiz\dados-vazio"

# Arquivo de controle, que nenhuma versão usa: lido antes de cada abertura a frio, mostra se o disco da máquina travou.
$controle = "$raiz\controle.bin"
$bytes = New-Object byte[] (16MB); (New-Object Random 1).NextBytes($bytes); [IO.File]::WriteAllBytes($controle, $bytes)

$linhas = @()
$total = $Frias + $Quentes
# A rodada 0 só aquece e tira as fotos.
for ($r = 0; $r -le $total; $r++) {
  $tipo = if ($r -eq 0) { 'aquece' } elseif ($r -le $Frias) { 'fria' } else { 'quente' }
  foreach ($v in $versoes.Keys) {
    $env:INBOX_USER_DATA = "$raiz\dados-$v"
    $log = "$raiz\fases.txt"; $env:NATIVO_LOG = $log
    Remove-Item $log -ErrorAction SilentlyContinue
    [Olho]::Aponta(2, 2)
    if ($tipo -ne 'quente') { $frio = [Olho]::Esfria(); if ($frio -ne 0) { throw "Não consegui esvaziar o cache de arquivos (código $frio)." } }
    $disco = if ($tipo -ne 'quente') { [long](Measure-Command { [IO.File]::ReadAllBytes($controle) | Out-Null }).TotalMilliseconds } else { '' }
    $a = Abre $versoes[$v]
    $olho = [Olho]::new($a.Proc.Id, $a.Inicio)
    $interna = ''
    try {
      if ($v -eq 'nativo') {
        EsperaArquivo $log 'quadro com a lista' 60
        $interna = ((Get-Content $log | Where-Object { $_ -like 'quadro com a lista*' }) -split "`t")[1]
      } else {
        $interna = [long](node scripts/ci/abertura-lista.mjs) - $a.Inicio
        if ($LASTEXITCODE -ne 0) { throw 'A lista não apareceu na página.' }
      }
      Start-Sleep -Milliseconds 1500
      $olho.Para()
    } catch { Foto "erro-$v"; throw }
    $texto = $olho.Pronta(80, 340); $tudo = $olho.Pronta(8, 340)
    if ($r -eq 0) { Foto "lista-$v" }
    if ($texto -lt 0) { Foto "erro-$v"; throw "O olho não achou a lista em '$v'." }
    if ($v -eq 'nativo') { Copy-Item $log "prova\fases-$r-$tipo.txt" }
    $linhas += [pscustomobject]@{ rodada = $r; tipo = $tipo; versao = $v; janela = $olho.JanelaMs; conversas = $texto; fotos = $tudo; interna = $interna; capturas = $olho.Capturas; disco = $disco }
    "$tipo $r, ${v}: janela $($olho.JanelaMs), conversas $texto, com fotos $tudo, marca interna $interna ms ($($olho.Capturas) quadros diferentes; disco de controle $disco ms)"
    Encerra $a.Proc
  }
}
$linhas | Export-Csv prova\tempos.csv -NoTypeInformation
function Mediana($valores) {
  $s = @($valores | Sort-Object)
  ($s[[int][Math]::Floor(($s.Count - 1) / 2)] + $s[[int][Math]::Floor($s.Count / 2)]) / 2
}
function Resumo($v, $tipo, $campo) {
  $s = @($linhas | Where-Object { $_.versao -eq $v -and $_.tipo -eq $tipo } | ForEach-Object { [double]$_.$campo } | Sort-Object)
  "{0:N0} / {1:N0}" -f (Mediana $s), $s[-1]
}
$md = @("Milissegundos do clique até aparecer na tela, mediana / pior caso. $Frias aberturas a frio e $Quentes a quente, 600 conversas e 93 mil mensagens fictícias.", '',
  '| Versão | Abertura | Janela | Conversas | Com as fotos |', '|---|---|---|---|---|')
foreach ($tipo in 'fria', 'quente') { foreach ($v in $versoes.Keys) { $md += "| $v | $tipo | $(Resumo $v $tipo janela) | **$(Resumo $v $tipo conversas)** | $(Resumo $v $tipo fotos) |" } }
$mediana = Mediana ($linhas | Where-Object { $_.versao -eq 'nativo' -and $_.tipo -eq 'fria' } | ForEach-Object conversas)
$md += '', "Meta do nativo (mediana a frio até $MetaMs ms): **$(if ($mediana -le $MetaMs) { 'atingida' } else { 'não atingida' })** ($mediana ms)."
$video = (Get-CimInstance Win32_VideoController | ForEach-Object Name) -join ', '
$md += "Máquina: $env:NUMBER_OF_PROCESSORS núcleos, vídeo $video. Esvaziar o cache de arquivos não reproduz a primeira abertura depois de ligar o PC."
$d = @($linhas | Where-Object tipo -eq 'fria' | ForEach-Object { [double]$_.disco } | Sort-Object)
$md += "Disco: 16 MB de controle lidos em $(Mediana $d) ms na mediana e $($d[-1]) ms no pior caso."
$md | Tee-Object prova\tempos.md

# Cenas do nativo: rolagem, conversa aberta e os estados de borda.
function Cena($nome, $dados, [scriptblock] $faz) {
  $env:INBOX_USER_DATA = $dados; $env:NATIVO_LOG = "$raiz\cena.txt"
  Remove-Item $env:NATIVO_LOG -ErrorAction SilentlyContinue
  $a = Abre $versoes.nativo
  try {
    EsperaArquivo $env:NATIVO_LOG 'quadro com a lista' 60
    Start-Sleep -Milliseconds 800
    & $faz
  } finally { Foto $nome; Encerra $a.Proc }
}
$env:NATIVO_PROVA_ROLAGEM = '1'
Cena 'rolagem' "$raiz\dados-nativo" { EsperaArquivo $env:NATIVO_LOG 'fim' 60; Get-Content $env:NATIVO_LOG | Where-Object { $_ -like 'rolagem*' } | Tee-Object -Append prova\tempos.md }
Remove-Item Env:NATIVO_PROVA_ROLAGEM
$j = $olho.Janela; $x = $j[0] + 200; $y = $j[1] + 32 + 120
Cena 'conversa' "$raiz\dados-nativo" { [Olho]::Clica($x, $y + 30); Start-Sleep -Milliseconds 900 }
Cena 'conversa-grupo-rolada' "$raiz\dados-nativo" { [Olho]::Clica($x, $y + 270); Start-Sleep -Milliseconds 600; [Olho]::Aponta($j[2] - 200, $y + 200); [Olho]::Roda(20); [Olho]::Aponta($x, $y + 200); [Olho]::Roda(-15); Start-Sleep -Milliseconds 600 }
# C1 no tema escuro do Windows.
$temas = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
if (-not (Test-Path $temas)) { New-Item -Force $temas | Out-Null }
Set-ItemProperty $temas AppsUseLightTheme 0 -Type DWord
try { Cena 'escuro' "$raiz\dados-nativo" { [Olho]::Clica($x, $y + 270); Start-Sleep -Milliseconds 900 } } finally { Set-ItemProperty $temas AppsUseLightTheme 1 -Type DWord }

# C8: busca por nome sem acento e por telefone, busca sem resultado e filtro de status.
function Busca($texto) { [Olho]::Clica($j[0] + 150, $y - 61); Start-Sleep -Milliseconds 200; [System.Windows.Forms.SendKeys]::SendWait($texto); Start-Sleep -Milliseconds 500 }
Cena 'busca-nome' "$raiz\dados-nativo" { Busca 'assuncao'; [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep -Milliseconds 900 }
Cena 'busca-telefone' "$raiz\dados-nativo" { Busca '00-0123' }
Cena 'busca-sem-resultado' "$raiz\dados-nativo" { Busca 'zzz' }
Cena 'aguardando' "$raiz\dados-nativo" { [Olho]::Clica($j[0] + 160, $y - 25); Start-Sleep -Milliseconds 500 }

# C3 e C4: a mensagem entra pelo domínio, como a conexão do WhatsApp entregaria, e só a linha dela se mexe.
Copy-Item -Recurse $base "$raiz\dados-mensagem"; Aponta-Contas "$raiz\dados-mensagem"
$env:NATIVO_PROVA_MENSAGEM = "$raiz\pedido.txt"
$laLista = $j[0] + 10
function Chega($c, $vez = 1) {
  [IO.File]::WriteAllText($env:NATIVO_PROVA_MENSAGEM, ('55110000{0:d5}@s.whatsapp.net' -f $c))
  EsperaArquivo $env:NATIVO_LOG "mensagem recebida ${vez}: ok" 30
  Start-Sleep -Milliseconds 800
}
function Iguais($oque, $antes, $depois) {
  $n = [Olho]::Diferentes($antes, $depois)
  if ($n -ne 0) { throw "$oque`: $n pontos mudaram na tela." }
}
Cena 'mensagem-depois' "$raiz\dados-mensagem" {
  EsperaArquivo $env:NATIVO_LOG 'domínio no ar' 60
  [Olho]::Aponta(2, 2); Start-Sleep -Milliseconds 500
  Foto 'mensagem-antes'
  # A conversa 7 é a sexta linha; a primeira é fixada, então ela sobe para a segunda.
  $acima = [Olho]::Recorte($laLista, $y + 60, 330, 240); $abaixo = [Olho]::Recorte($laLista, $y + 360, 330, 150); $fixada = [Olho]::Recorte($laLista, $y, 330, 60)
  Chega 7
  Iguais 'C3, conversa fixada' $fixada ([Olho]::Recorte($laLista, $y, 330, 60))
  Iguais 'C3, conversas que desceram uma linha' $acima ([Olho]::Recorte($laLista, $y + 120, 330, 240))
  Iguais 'C3, conversas abaixo' $abaixo ([Olho]::Recorte($laLista, $y + 360, 330, 150))
}
Cena 'mensagem-rolada' "$raiz\dados-mensagem" {
  EsperaArquivo $env:NATIVO_LOG 'domínio no ar' 60
  $topo = [Olho]::Recorte($laLista, $y, 330, 500)
  [Olho]::Aponta($x, $y + 200); [Olho]::Roda(-10); [Olho]::Aponta(2, 2); Start-Sleep -Milliseconds 800
  $antes = [Olho]::Recorte($laLista, $y, 330, 500)
  if ([Olho]::Diferentes($topo, $antes) -eq 0) { throw 'C4: a lista não rolou.' }
  Chega 401
  Iguais 'C4, lista rolada' $antes ([Olho]::Recorte($laLista, $y, 330, 500))
}
# C5 e C6: a conversa aberta ao vivo.
Copy-Item -Recurse $base "$raiz\dados-conversa"; Aponta-Contas "$raiz\dados-conversa"
$env:NATIVO_PROVA_CONVERSA = '1'
function NaoLidas($c) {
  $n = node native/ci/nao-lidas.mjs "$raiz\dados-conversa\data" $c
  if ($LASTEXITCODE -ne 0) { throw 'Não consegui ler o banco da prova.' }
  [int]$n
}
function EsperaLida($oque, $c) {
  for ($i = 0; $i -lt 20; $i++) { if ((NaoLidas $c) -eq 0) { return }; Start-Sleep -Milliseconds 250 }
  throw "$oque`: a conversa $c continua com $(NaoLidas $c) não lidas."
}
# Miolo das mensagens, sem a seta do canto nem a borda da linha escolhida na lista (ela muda de lugar quando a conversa sobe).
function Mensagens { [Olho]::Recorte($j[0] + 372, $j[1] + 100, 548, $j[3] - $j[1] - 120) }
function NasMensagens($cliques) { [Olho]::Aponta($j[2] - 200, $y + 200); [Olho]::Roda($cliques); [Olho]::Aponta(2, 2); Start-Sleep -Milliseconds 800 }
Cena 'conversa-nao-lidas' "$raiz\dados-conversa" {
  EsperaArquivo $env:NATIVO_LOG 'domínio no ar' 60
  if ((NaoLidas 11) -ne 11) { throw 'C6: a conversa 11 devia começar com 11 não lidas.' }
  [Olho]::Clica($x, $y + 548); [Olho]::Aponta(2, 2); Start-Sleep -Milliseconds 900
  EsperaLida 'C6, conversa aberta' 11
}
Cena 'conversa-anteriores' "$raiz\dados-conversa" {
  [Olho]::Clica($x, $y + 30); Start-Sleep -Milliseconds 900
  for ($i = 0; $i -lt 40 -and (Get-Content -Raw $env:NATIVO_LOG) -notmatch '155 mensagens na conversa'; $i++) { NasMensagens 20 }
  EsperaArquivo $env:NATIVO_LOG '155 mensagens na conversa' 5
  NasMensagens -10; $antes = Mensagens
  NasMensagens 5; if ([Olho]::Diferentes($antes, (Mensagens)) -eq 0) { throw 'C5: a conversa não rolou.' }
  NasMensagens -5; Iguais 'C5, conversa rolada e devolvida' $antes (Mensagens)
  NasMensagens 200
}
Cena 'conversa-ao-vivo' "$raiz\dados-conversa" {
  EsperaArquivo $env:NATIVO_LOG 'domínio no ar' 60
  [Olho]::Clica($x, $y + 90); [Olho]::Aponta(2, 2); Start-Sleep -Milliseconds 900
  EsperaLida 'C6, conversa aberta' 1
  $antes = Mensagens
  Chega 1
  if ([Olho]::Diferentes($antes, (Mensagens)) -eq 0) { throw 'C5: a mensagem nova não apareceu na conversa aberta.' }
  EsperaLida 'C6, mensagem nova com a janela em uso' 1
  $janela = [Olho]::Minimiza(); Start-Sleep -Milliseconds 800
  Chega 1 2
  if ((NaoLidas 1) -ne 1) { throw 'C6: a mensagem foi marcada como lida com a janela fora de uso.' }
  [Olho]::Restaura($janela); Start-Sleep -Milliseconds 800
  EsperaLida 'C6, de volta à janela' 1
}
Cena 'conversa-no-fim' "$raiz\dados-conversa" {
  EsperaArquivo $env:NATIVO_LOG 'domínio no ar' 60
  [Olho]::Clica($x, $y + 210); Start-Sleep -Milliseconds 900
  NasMensagens 20; $antes = Mensagens
  Chega 3
  Iguais 'C5, mensagem nova com a conversa rolada' $antes (Mensagens)
  Foto 'conversa-nova-abaixo'
  [Olho]::Clica($j[2] - 48, $j[3] - 44); [Olho]::Aponta(2, 2); Start-Sleep -Milliseconds 800
  if ([Olho]::Diferentes($antes, (Mensagens)) -eq 0) { throw 'C5: a seta não levou ao fim da conversa.' }
}
Remove-Item Env:NATIVO_PROVA_CONVERSA
Remove-Item Env:NATIVO_PROVA_MENSAGEM
'C3: a mensagem numa conversa de baixo levou só a linha dela para o topo; as outras ficaram iguais, ponto a ponto. C4: com a lista rolada, nenhum ponto da lista mudou quando chegou mensagem em outra conversa.' | Tee-Object -Append prova\tempos.md
'C5: rolar para cima trouxe as 155 mensagens da conversa; com ela rolada, mensagem nova não mexeu em nenhum ponto do que se lia, e a seta levou ao fim. C6: abrir a conversa zerou as não lidas no banco; mensagem nova com a janela em uso também foi marcada, com a janela minimizada não, e ao voltar sim.' | Tee-Object -Append prova\tempos.md

Cena 'vazio' "$raiz\dados-vazio" {}
New-Item -ItemType Directory -Force "$raiz\dados-ausente" | Out-Null
Cena 'ausente' "$raiz\dados-ausente" {}
Copy-Item -Recurse "$raiz\dados-nativo" "$raiz\dados-ocupado"
Get-ChildItem "$raiz\dados-ocupado" -Filter accounts.json | Remove-Item
$dono = Start-Process -PassThru -NoNewWindow node -ArgumentList '-e', "`"const {DatabaseSync}=require('node:sqlite');const d=new DatabaseSync(process.argv[1]);d.exec('pragma locking_mode=exclusive;begin exclusive;update chats set unread=unread');setTimeout(()=>d.exec('rollback'),60000)`"", "`"$raiz\dados-ocupado\data\inbox.db`""
Start-Sleep -Seconds 2
Cena 'ocupado' "$raiz\dados-ocupado" {}
taskkill /PID $dono.Id /T /F | Out-Null

# C2, um Inbox por pasta: o primeiro sobe o domínio e fixa uma conversa por ele; o segundo só avisa.
Copy-Item -Recurse $base "$raiz\dados-trava"; Aponta-Contas "$raiz\dados-trava"
$env:INBOX_USER_DATA = "$raiz\dados-trava"
$env:NATIVO_PROVA_DOMINIO = '1'
$env:NATIVO_LOG = "$raiz\primeiro.txt"
$primeiro = Abre $versoes.nativo
try {
  try { EsperaArquivo "$raiz\primeiro.txt" 'ação pelo domínio: ok' 60; Start-Sleep -Milliseconds 800 } finally { Foto 'dominio'; Copy-Item "$raiz\primeiro.txt" prova\c2-primeiro.txt -ErrorAction SilentlyContinue }
  Remove-Item Env:NATIVO_PROVA_DOMINIO
  $env:NATIVO_LOG = "$raiz\segundo.txt"
  $segundo = Abre $versoes.nativo
  try {
    EsperaArquivo "$raiz\segundo.txt" 'quadro com a lista' 60
    Start-Sleep -Milliseconds 1500
    $fases = Get-Content -Raw "$raiz\segundo.txt"
    if ($fases -notmatch 'já aberto') { throw 'O segundo nativo não avisou que o Inbox já está aberto.' }
    if ($fases -match 'banco lido|domínio') { throw 'O segundo nativo leu o banco ou subiu o domínio com a pasta em uso.' }
  } finally { Foto 'ja-aberto'; Copy-Item "$raiz\segundo.txt" prova\c2-segundo.txt -ErrorAction SilentlyContinue; Encerra $segundo.Proc }
} finally { Encerra $primeiro.Proc }
# Fechado o primeiro, a pasta fica livre: o próximo abre e sobe o domínio.
Cena 'depois-de-fechar' "$raiz\dados-trava" { EsperaArquivo $env:NATIVO_LOG 'domínio no ar' 60 }
'C2: o primeiro nativo subiu o domínio e fixou uma conversa por ele; o segundo avisou "O Inbox já está aberto" sem ler o banco; fechado o primeiro, o seguinte abriu normalmente.' | Tee-Object -Append prova\tempos.md
if ($env:GITHUB_STEP_SUMMARY) { Get-Content prova\tempos.md | Add-Content $env:GITHUB_STEP_SUMMARY }
exit 0
