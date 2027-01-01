# CI (Windows): compara o tempo de abertura de duas versões do app, a frio, na mesma máquina e com o mesmo banco.
# Mede do início do processo até a janela aparecer e até a lista de conversas aparecer. Grava prova\abertura.md.
param(
  [Parameter(Mandatory)] [string] $Antes,
  [Parameter(Mandatory)] [string] $Depois,
  [int] $Rodadas = 5,
  [int] $LimiteJanelaMs = 1300,
  # Folga das conversas sobre a publicada: a do PR é compilada sem otimização, e depois do release as duas empatam.
  [double] $FolgaConversas = 1.25
)
$ErrorActionPreference = 'Stop'
$env:WA_DISABLED = '1'
$env:INBOX_DEVTOOLS_PORT = '9222'
$raiz = Join-Path $env:RUNNER_TEMP 'abertura'
New-Item -ItemType Directory -Force $raiz, prova | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Diagnostics; using System.Runtime.InteropServices; using System.Text; using System.Threading;
public static class Ab {
  delegate bool Cb(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Cb f, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("ntdll.dll")] static extern int NtSetSystemInformation(int c, ref int v, int n);
  [DllImport("ntdll.dll")] static extern int RtlAdjustPrivilege(int p, bool on, bool thread, out bool old);
  // Esvazia o cache de arquivos do Windows, para toda abertura ser a frio.
  public static int Esfria() {
    bool old; RtlAdjustPrivilege(13, true, false, out old);
    int grava = 3, solta = 4;
    NtSetSystemInformation(80, ref grava, 4);
    return NtSetSystemInformation(80, ref solta, 4);
  }
  public static long EsperaJanela(int pid, int prazo) {
    var t = Stopwatch.StartNew(); bool achou = false;
    while (t.ElapsedMilliseconds < prazo) {
      EnumWindows((h, l) => {
        uint p; GetWindowThreadProcessId(h, out p);
        if (p != pid || !IsWindowVisible(h)) return true;
        var s = new StringBuilder(64); GetWindowText(h, s, 64);
        if (s.ToString() == "WhatsApp Inbox") { achou = true; return false; }
        return true;
      }, IntPtr.Zero);
      if (achou) return DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
      Thread.Sleep(5);
    }
    throw new Exception("A janela não apareceu.");
  }
}
'@
function Foto($arquivo) {
  $tela = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $img = New-Object System.Drawing.Bitmap($tela.Width, $tela.Height)
  [System.Drawing.Graphics]::FromImage($img).CopyFromScreen($tela.Location, [System.Drawing.Point]::Empty, $tela.Size)
  $img.Save("$PWD\prova\$arquivo", [System.Drawing.Imaging.ImageFormat]::Png)
}
function Abre($exe) {
  $info = New-Object System.Diagnostics.ProcessStartInfo $exe
  $info.UseShellExecute = $false
  $inicio = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  @{ Inicio = $inicio; Proc = [System.Diagnostics.Process]::Start($info) }
}
# Fecha o processo que este script abriu e os filhos dele (o WebView2), pelo PID. A porta do DevTools livre
# mostra que o WebView2 saiu e que a próxima abertura cria outro.
function Encerra($proc) {
  taskkill /PID $proc.Id /T /F | Out-Null
  $proc.WaitForExit()
  for ($i = 0; $i -lt 60; $i++) {
    if (-not (Get-NetTCPConnection -State Listen -LocalPort 9222 -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 500; return }
    Start-Sleep -Milliseconds 250
  }
  throw 'O WebView2 da abertura anterior não fechou.'
}

# Cada versão roda da própria cópia da pasta instalada.
$exes = @{}
foreach ($v in @(@('antes', $Antes), @('depois', $Depois))) {
  $p = Start-Process -PassThru $v[1] -ArgumentList '/S'; $p.WaitForExit()
  if ($p.ExitCode -ne 0) { throw "Instalador $($v[1]) terminou com código $($p.ExitCode)." }
  Copy-Item -Recurse "$env:LOCALAPPDATA\WhatsApp Inbox" "$raiz\$($v[0])"
  $exes[$v[0]] = "$raiz\$($v[0])\WhatsApp Inbox.exe"
}
# Banco: a versão antiga cria o arquivo, o script enche de conversas inventadas e cada versão usa uma cópia.
$env:INBOX_USER_DATA = "$raiz\dados-antes"
$a = Abre $exes.antes
[Ab]::EsperaJanela($a.Proc.Id, 60000) | Out-Null
Start-Sleep -Seconds 5
Encerra $a.Proc
node scripts/ci/abertura-banco.mjs "$raiz\dados-antes\data\inbox.db"
if ($LASTEXITCODE -ne 0) { throw 'Falha ao montar o banco fictício.' }
Copy-Item -Recurse "$raiz\dados-antes" "$raiz\dados-depois"
# O registro de contas guarda o caminho da pasta de dados: a cópia aponta para a dela.
Get-ChildItem "$raiz\dados-depois" -Filter *.json | ForEach-Object {
  $t = [IO.File]::ReadAllText($_.FullName)
  if ($t.Contains('dados-antes')) { [IO.File]::WriteAllText($_.FullName, $t.Replace('dados-antes', 'dados-depois')) }
}

$tempos = @{ antes = @(); depois = @() }
for ($r = 0; $r -le $Rodadas; $r++) {
  foreach ($v in 'antes', 'depois') {
    $env:INBOX_USER_DATA = "$raiz\dados-$v"
    $frio = [Ab]::Esfria()
    if ($frio -ne 0) { throw "Não consegui esvaziar o cache de arquivos (código $frio)." }
    $saida = "$raiz\lista.txt"
    $a = Abre $exes[$v]
    $lista = Start-Process -PassThru -NoNewWindow node -ArgumentList 'scripts/ci/abertura-lista.mjs' -RedirectStandardOutput $saida
    $null = $lista.Handle
    $janela = [Ab]::EsperaJanela($a.Proc.Id, 60000) - $a.Inicio
    # A rodada 0 só aquece e tira as fotos: capturar a tela atrasaria a medida.
    if ($r -eq 0) { Start-Sleep -Milliseconds 60; Foto "abertura-$v-1-janela.png" }
    $lista.WaitForExit()
    if ($lista.ExitCode -ne 0) { Foto "abertura-$v-erro.png"; throw "A lista não apareceu em '$v'." }
    $conversas = [long](Get-Content $saida) - $a.Inicio
    if ($r -eq 0) { Start-Sleep -Milliseconds 400; Foto "abertura-$v-2-conversas.png" }
    else { $tempos[$v] += , @($janela, $conversas) }
    "Rodada $r, ${v}: janela $janela ms, conversas $conversas ms"
    Encerra $a.Proc
  }
}
Copy-Item "$raiz\dados-depois\logs\abertura.log" prova\
function Mediana($v, $i) { $s = @($tempos[$v] | ForEach-Object { $_[$i] } | Sort-Object); $s[[int][Math]::Floor($s.Count / 2)] }
$linhas = @("| Abertura a frio, mediana de $Rodadas | Antes | Depois | Redução |", '|---|---|---|---|')
foreach ($m in @(@('Janela na tela', 0), @('Conversas na tela', 1))) {
  $x = Mediana 'antes' $m[1]; $y = Mediana 'depois' $m[1]
  $linhas += "| $($m[0]) | $x ms | $y ms | $([Math]::Round(100 * (1 - $y / $x)))% |"
}
$linhas | Tee-Object prova\abertura.md
if ($env:GITHUB_STEP_SUMMARY) { $linhas | Add-Content $env:GITHUB_STEP_SUMMARY }
$janela = Mediana 'depois' 0
if ($janela -gt $LimiteJanelaMs) { throw "A janela levou $janela ms para aparecer (limite: $LimiteJanelaMs ms)." }
$limite = [Math]::Round((Mediana 'antes' 1) * $FolgaConversas)
if ((Mediana 'depois' 1) -gt $limite) { throw "As conversas levaram $(Mediana 'depois' 1) ms para aparecer (limite: $limite ms, a versão publicada mais a folga)." }
# O último comando externo é o taskkill, que devolve erro se um filho já tinha saído; o Actions usaria esse código.
exit 0
