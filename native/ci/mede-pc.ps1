# PC de uso real: mesma régua do CI (até a lista de conversas existir na tela), alternando o app instalado e o nativo, com o
# mesmo banco fictício e WA_DISABLED=1. Não esvazia o cache do Windows (exigiria administrador) e não tira foto da tela.
# O app instalado só aceita uma cópia: com ele já aberto, o script para sem fechar nada.
param(
  [Parameter(Mandatory)] [string] $Nativo,
  [Parameter(Mandatory)] [string] $Pasta,
  [string] $Instalado = "$env:LOCALAPPDATA\WhatsApp Inbox\WhatsApp Inbox.exe",
  [int] $Rodadas = 7
)
$ErrorActionPreference = 'Stop'
if (Get-Process -Name 'WhatsApp Inbox' -ErrorAction SilentlyContinue) { throw 'Feche o WhatsApp Inbox antes de medir.' }
if (Get-NetTCPConnection -State Listen -LocalPort 9222 -ErrorAction SilentlyContinue) { throw 'A porta 9222 está em uso.' }
if (Test-Path $Pasta) { throw "A pasta $Pasta já existe." }
$env:WA_DISABLED = '1'; $env:INBOX_DEVTOOLS_PORT = '9222'; $env:RUNNER_TEMP = $Pasta; $env:INBOX_USER_DATA = "$Pasta\dados"
$env:NATIVO_LOG = "$Pasta\fases.txt"
New-Item -ItemType Directory -Force "$Pasta\fotos", $env:INBOX_USER_DATA | Out-Null
Add-Type -AssemblyName System.Drawing
for ($i = 0; $i -lt 12; $i++) {
  $img = New-Object System.Drawing.Bitmap(640, 640)
  [System.Drawing.Graphics]::FromImage($img).Clear([System.Drawing.Color]::FromArgb(60 + $i * 12, 200 - $i * 10, 120))
  $img.Save("$Pasta\fotos\$i.jpg", [System.Drawing.Imaging.ImageFormat]::Jpeg)
}

function Abre($exe) {
  $info = New-Object System.Diagnostics.ProcessStartInfo $exe
  $info.UseShellExecute = $false
  $script:inicio = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  $script:aberto = [System.Diagnostics.Process]::Start($info)
}
# Fecha só o processo que este script abriu e os filhos dele, pelo PID.
function Encerra {
  if (-not $script:aberto) { return }
  taskkill /PID $script:aberto.Id /T /F | Out-Null
  $script:aberto.WaitForExit(); $script:aberto = $null
  for ($i = 0; $i -lt 40 -and (Get-NetTCPConnection -State Listen -LocalPort 9222 -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 250 }
  Start-Sleep -Milliseconds 700
}
function EsperaArquivo($arquivo, $contem) {
  $ate = (Get-Date).AddSeconds(30)
  while (-not ((Test-Path $arquivo) -and (Get-Content -Raw $arquivo) -match $contem)) {
    if ((Get-Date) -gt $ate) { throw "Não apareceu '$contem' em $arquivo." }
    Start-Sleep -Milliseconds 50
  }
}

try {
  Abre $Instalado
  $ate = (Get-Date).AddSeconds(30)
  while (-not (Test-Path "$env:INBOX_USER_DATA\data\inbox.db")) { if ((Get-Date) -gt $ate) { throw 'O app instalado não criou o banco.' }; Start-Sleep -Milliseconds 200 }
  Start-Sleep -Seconds 5
  Encerra
  node "$PSScriptRoot\banco.mjs" "$env:INBOX_USER_DATA\data" | Out-Null
  if ($LASTEXITCODE -ne 0) { throw 'Falha ao montar o banco fictício.' }
  for ($r = 1; $r -le $Rodadas; $r++) {
    foreach ($v in 'instalado', 'nativo', 'nativo com vídeo em paralelo') {
      Remove-Item $env:NATIVO_LOG, Env:NATIVO_PREPARA_VIDEO -ErrorAction SilentlyContinue
      if ($v -eq 'instalado') {
        Abre $Instalado
        $ms = [long](node "$PSScriptRoot\..\..\scripts\ci\abertura-lista.mjs" 30000) - $inicio
        if ($LASTEXITCODE -ne 0) { throw 'A lista não apareceu no app instalado.' }
        $fases = ''
      } else {
        if ($v -ne 'nativo') { $env:NATIVO_PREPARA_VIDEO = '1' }
        Abre $Nativo
        EsperaArquivo $env:NATIVO_LOG 'quadro com a lista'
        $linhas = Get-Content -Encoding UTF8 $env:NATIVO_LOG
        $ms = [double]::Parse((($linhas -like 'quadro com a lista*') -split "`t")[1], [Globalization.CultureInfo]::InvariantCulture)
        $fases = ($linhas -replace "`t", ' ') -join '; '
      }
      [pscustomobject]@{ rodada = $r; versao = $v; ms = [math]::Round($ms); fases = $fases } | Export-Csv -Append -NoTypeInformation -Encoding UTF8 "$Pasta\tempos.csv"
      Encerra
    }
  }
} finally { Encerra }
