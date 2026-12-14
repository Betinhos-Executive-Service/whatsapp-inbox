# Popup de atualização/instalação do WhatsApp Inbox no Windows, num processo à parte.
#
# Mostra installer/splash.gif (a cena de desktop/splash/index.html, gerada por
# scripts/splash/make-splash.py) enquanto o instalador roda e o app está fechado. Roda no
# powershell.exe, não no "WhatsApp Inbox.exe": o instalador encerra todos os processos com esse
# nome (installer.nsh) e mataria a janela junto.
#
# Quem inicia: o app, logo antes de instalar uma atualização (desktop/updates.ts), e o instalador
# na primeira instalação (customInit em installer.nsh).
# Sinais, na pasta -Pasta (%TEMP%\whatsapp-inbox-splash):
#   exibindo  gravado aqui quando a janela aparece; o app espera por ele antes de fechar.
#   pronto    gravado pelo app novo ao abrir; a janela some. Sem ele, some em 2 minutos.
# Um clique também fecha.
param(
  [string]$Pasta = (Join-Path $env:TEMP 'whatsapp-inbox-splash')
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace WaInbox -Name Nativo -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("dwmapi.dll")] public static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int value, int size);
'@

$limite = (Get-Date).AddMinutes(2)
New-Item -ItemType Directory -Force -Path $Pasta | Out-Null
$pronto = Join-Path $Pasta 'pronto'
$log = Join-Path $Pasta 'splash.log'
function Registra([string]$texto) {
  try { Add-Content -LiteralPath $log -Value "$(Get-Date -Format o) $texto" } catch { }
}
# Sinal velho (de outra atualização) não fecha esta janela.
Remove-Item -LiteralPath $pronto -Force -ErrorAction SilentlyContinue
Registra 'abrindo'
Registra "script: $PSCommandPath"

# Qualquer erro até a janela fechar vai para o splash.log: sem isso o processo morria calado
# depois do 'abrindo' e o app só via "Popup do instalador não apareceu em 6 s".
try {

  # Nitidez em telas com escala: a janela segue os DPI reais e o GIF (2x) é reduzido com qualidade.
  [void][WaInbox.Nativo]::SetProcessDPIAware()
  $tela = [System.Drawing.Graphics]::FromHwnd([IntPtr]::Zero)
  $escala = $tela.DpiX / 96
  $tela.Dispose()

  # Lido para a memória: o arquivo não fica preso enquanto o instalador troca a pasta do app.
  # Sem o prefixo \\?\ (caminho que o app Tauri passa): com ele o Join-Path do PowerShell 5.1 falha
  # ("drive" nulo) e o popup morria antes de aparecer (v0.0.176 a v0.0.196).
  $raiz = $PSScriptRoot -replace '^\\\\\?\\', ''
  $bytes = [System.IO.File]::ReadAllBytes((Join-Path $raiz 'splash.gif'))
  $gif = [System.Drawing.Image]::FromStream((New-Object System.IO.MemoryStream(, $bytes)))
  $dimensao = New-Object System.Drawing.Imaging.FrameDimension($gif.FrameDimensionsList[0])
  $total = $gif.GetFrameCount($dimensao)
  $quadro = 0

  $janela = New-Object System.Windows.Forms.Form
  $janela.Text = 'WhatsApp Inbox'
  $janela.FormBorderStyle = 'None'
  $janela.StartPosition = 'CenterScreen'
  $janela.ShowInTaskbar = $false
  $janela.TopMost = $true
  $janela.BackColor = [System.Drawing.Color]::White
  $janela.ClientSize = New-Object System.Drawing.Size([int](440 * $escala), [int](264 * $escala))
  $janela.Cursor = [System.Windows.Forms.Cursors]::Default
  $janela.GetType().GetProperty('DoubleBuffered', [System.Reflection.BindingFlags]'NonPublic,Instance').SetValue($janela, $true, $null)

  $janela.Add_Paint({
    param($s, $e)
    $e.Graphics.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $e.Graphics.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    [void]$gif.SelectActiveFrame($dimensao, $script:quadro)
    $e.Graphics.DrawImage($gif, 0, 0, $janela.ClientSize.Width, $janela.ClientSize.Height)
  })

  $saindo = $false
  $fechar = { $script:saindo = $true }
  $janela.Add_Click($fechar)

  $janela.Add_Shown({
    # Windows 11: cantos arredondados como os das janelas do sistema (no 10, sem efeito).
    $redondo = 2
    [void][WaInbox.Nativo]::DwmSetWindowAttribute($janela.Handle, 33, [ref]$redondo, 4)
    Set-Content -LiteralPath (Join-Path $Pasta 'exibindo') -Value (Get-Date -Format o)
    Registra 'exibindo'
  })

  # Um relógio só (na thread da janela): troca o quadro a 20 por segundo e olha o sinal de pronto.
  $relogio = New-Object System.Windows.Forms.Timer
  $relogio.Interval = 50
  $passos = 0
  $relogio.Add_Tick({
    try {
      if ($script:saindo) {
        # Fecha direto: esmaecer pela Opacity no relógio nunca chegava ao fim no Windows do CI.
        # Na atualização, o popup "Atualizado" do app já cobre esta janela quando ela some.
        $relogio.Stop()
        $janela.Close()
        [System.Windows.Forms.Application]::ExitThread()
        return
      }
      $script:quadro = ($script:quadro + 1) % $total
      $janela.Invalidate()
      $script:passos++
      if ($script:passos % 5 -eq 0) {
        if ([System.IO.File]::Exists($pronto)) { Registra 'sinal pronto'; $script:saindo = $true }
        elseif ((Get-Date) -gt $limite) { Registra 'tempo esgotado'; $script:saindo = $true }
      }
    } catch {
      # Erro no relógio: registra e fecha, para a janela nunca ficar presa na tela.
      Registra "erro no relógio: $_"
      $relogio.Stop()
      $janela.Close()
    }
  })
  $relogio.Start()

  [System.Windows.Forms.Application]::Run($janela)
  Registra 'fechou'
  $gif.Dispose()
} catch {
  Registra "erro: $($_.Exception.GetType().FullName): $($_.Exception.Message) (linha $($_.InvocationInfo.ScriptLineNumber))"
  [Environment]::Exit(1)
}
[Environment]::Exit(0)
