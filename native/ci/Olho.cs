// Olha a tela como a pessoa: captura quadros sem parar e descobre, no fim, em qual deles a lista já estava pronta.
// Vale igual para o app com WebView e para o nativo, sem depender de marca interna de nenhum dos dois.
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text; using System.Threading;
public class Olho {
  delegate bool Cb(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] struct Ret { public int E, T, D, B; }
  [DllImport("user32.dll")] static extern bool EnumWindows(Cb f, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Ret r);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, int x, int y, int d, IntPtr e);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int modo);
  [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr h);
  [DllImport("gdi32.dll")] static extern IntPtr CreateDIBSection(IntPtr h, int[] bi, uint u, out IntPtr bits, IntPtr s, uint o);
  [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr h, IntPtr o);
  [DllImport("gdi32.dll")] static extern bool BitBlt(IntPtr d, int x, int y, int w, int a, IntPtr s, int sx, int sy, uint op);
  [DllImport("ntdll.dll")] static extern int NtSetSystemInformation(int c, ref int v, int n);
  [DllImport("ntdll.dll")] static extern int RtlAdjustPrivilege(int p, bool on, bool thread, out bool old);

  // Esvazia o cache de arquivos do Windows, para a abertura ser a frio.
  public static int Esfria() {
    bool old; RtlAdjustPrivilege(13, true, false, out old);
    int grava = 3, solta = 4;
    NtSetSystemInformation(80, ref grava, 4);
    return NtSetSystemInformation(80, ref solta, 4);
  }
  public static void Clica(int x, int y) { SetCursorPos(x, y); Thread.Sleep(60); mouse_event(2, 0, 0, 0, IntPtr.Zero); mouse_event(4, 0, 0, 0, IntPtr.Zero); }
  // Minimiza a janela em uso e a devolve, para restaurar depois.
  public static IntPtr Minimiza() { IntPtr h = GetForegroundWindow(); ShowWindow(h, 6); return h; }
  public static void Restaura(IntPtr h) { ShowWindow(h, 9); }
  public static void Aponta(int x, int y) { SetCursorPos(x, y); }
  public static void Roda(int cliques) { for (int i = 0; i < Math.Abs(cliques); i++) { mouse_event(0x800, 0, 0, cliques < 0 ? -120 : 120, IntPtr.Zero); Thread.Sleep(15); } }

  // Recorte da tela agora, e quantos pontos mudaram entre dois recortes do mesmo tamanho.
  public static int[] Recorte(int x, int y, int w, int h) {
    IntPtr tela = GetDC(IntPtr.Zero), mem = CreateCompatibleDC(tela), bits;
    SelectObject(mem, CreateDIBSection(tela, new[] { 40, w, -h, 1 | (32 << 16), 0, 0, 0, 0, 0, 0 }, 0, out bits, IntPtr.Zero, 0));
    BitBlt(mem, 0, 0, w, h, tela, x, y, 0x00CC0020);
    var cru = new int[w * h]; Marshal.Copy(bits, cru, 0, cru.Length); return cru;
  }
  public static int Diferentes(int[] a, int[] b) { int n = 0; for (int i = 0; i < a.Length; i++) if (((a[i] ^ b[i]) & 0xffffff) != 0) n++; return n; }

  const int Passo = 2;
  readonly int pid, larg, alt, c, l;
  readonly long inicio;
  readonly List<KeyValuePair<long, byte[]>> quadros = new List<KeyValuePair<long, byte[]>>();
  volatile bool para; Thread fio; Exception erro;
  public long JanelaMs = -1; public int Capturas { get { return quadros.Count; } }
  public int[] Janela;
  static long Agora() { return DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(); }

  public Olho(int pid, long inicio) {
    this.pid = pid; this.inicio = inicio;
    larg = GetSystemMetrics(0); alt = GetSystemMetrics(1); c = larg / Passo; l = alt / Passo;
    fio = new Thread(() => { try { Olha(); } catch (Exception e) { erro = e; } }); fio.IsBackground = true; fio.Start();
  }
  bool AchaJanela() {
    bool achou = false;
    EnumWindows((h, x) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p != pid || !IsWindowVisible(h)) return true;
      var s = new StringBuilder(64); GetWindowText(h, s, 64);
      if (!s.ToString().StartsWith("WhatsApp Inbox")) return true;
      Ret r; GetWindowRect(h, out r); if (r.D - r.E < 300) return true;
      Janela = new[] { r.E, r.T, r.D, r.B }; achou = true; return false;
    }, IntPtr.Zero);
    return achou;
  }
  void Olha() {
    IntPtr tela = GetDC(IntPtr.Zero), mem = CreateCompatibleDC(tela), bits;
    SelectObject(mem, CreateDIBSection(tela, new[] { 40, larg, -alt, 1 | (32 << 16), 0, 0, 0, 0, 0, 0 }, 0, out bits, IntPtr.Zero, 0));
    var cru = new int[larg * alt]; byte[] antes = null;
    while (!para) {
      if (JanelaMs < 0) { if (AchaJanela()) JanelaMs = Agora() - inicio; else { Thread.Sleep(3); continue; } }
      long t = Agora() - inicio;
      BitBlt(mem, 0, 0, larg, alt, tela, 0, 0, 0x00CC0020);
      Marshal.Copy(bits, cru, 0, cru.Length);
      var q = new byte[c * l];
      for (int y = 0; y < l; y++) for (int x = 0; x < c; x++) { int p = cru[y * Passo * larg + x * Passo]; q[y * c + x] = (byte)(((p & 255) + ((p >> 8) & 255) * 2 + ((p >> 16) & 255)) / 4); }
      // Quadro igual ao anterior não é guardado: a memória fica pequena e o horário do primeiro é o que vale.
      if (antes == null || !((ReadOnlySpan<byte>)q).SequenceEqual(antes)) { quadros.Add(new KeyValuePair<long, byte[]>(t, q)); antes = q; }
      Thread.Sleep(5);
    }
    AchaJanela();
  }
  public void Para() { para = true; fio.Join(); if (erro != null) throw erro; }

  // Primeiro quadro em que 90% dos pontos escritos da região (no quadro final) já estão no lugar.
  // x0..x1 em pontos a partir da borda esquerda da janela; a região vertical é o miolo da lista.
  public long Pronta(int x0, int x1) {
    var fim = quadros[quadros.Count - 1].Value; int w = Janela[2] - Janela[0], h = Janela[3] - Janela[1];
    int ex = Math.Max(0, Janela[0] + x0) / Passo, dx = Math.Min(larg, Janela[0] + x1) / Passo;
    int ty = (Janela[1] + h * 40 / 100) / Passo, by = Math.Min(alt - 60, Janela[1] + h * 92 / 100) / Passo;
    var conta = new int[256]; var pontos = new List<int>();
    for (int y = ty; y < by; y++) for (int x = ex; x < dx; x++) conta[fim[y * c + x]]++;
    int fundo = Array.IndexOf(conta, MaxDe(conta));
    for (int y = ty; y < by; y++) for (int x = ex; x < dx; x++) if (Math.Abs(fim[y * c + x] - fundo) > 40) pontos.Add(y * c + x);
    if (pontos.Count < (by - ty) * (dx - ex) / 50) return -1;
    foreach (var q in quadros) {
      int iguais = 0; foreach (int p in pontos) if (Math.Abs(q.Value[p] - fim[p]) <= 24) iguais++;
      if (iguais >= pontos.Count * 0.9) return q.Key;
    }
    return -1;
  }
  static int MaxDe(int[] v) { int m = 0; foreach (int i in v) if (i > m) m = i; return m; }
}
