// Conectar com número de telefone, a alternativa ao QR. Só aparece quando o servidor anuncia o recurso
// (`GET /api/pair-code`); Node/Electron não tem.
import { Copy, LoaderCircle } from "lucide-react";
import { useEffect, useReducer, useRef, useState } from "react";
import { api, type Connection } from "./api.ts";
import { Button, Field, Input } from "./ds/index.ts";
import { formatTime } from "./format.ts";
import { formatPairCode, PAIR_START, pairReducer, type PairState } from "./pair-state.ts";

export type PairingController = PairState & {
  supported: boolean;
  phone: string;
  setPhone: (phone: string) => void;
  open: () => void;
  back: () => void;
  request: () => void;
};

/** Fica no App: passo, número e aviso sobrevivem quando a tela de conexão sai numa reconexão. */
export function usePairing({ status, pairError }: Connection): PairingController {
  const [supported, setSupported] = useState(false);
  const [phone, setPhone] = useState("+55 ");
  const [state, dispatch] = useReducer(pairReducer, PAIR_START);
  // Só a resposta do pedido mais recente vale; "Voltar ao QR" descarta a que estiver a caminho.
  const turn = useRef(0);
  const pending = useRef(false);
  const drop = () => {
    turn.current++;
    pending.current = false;
  };
  const reset = () => {
    drop();
    dispatch({ type: "back" });
  };
  // Um pedido ainda a caminho vai junto: a resposta traria um código morto.
  const lose = (error: string) => {
    drop();
    dispatch({ type: "lost", error });
  };

  useEffect(() => {
    if (status !== "qr" || supported) return;
    api.pairSupported().then((r) => setSupported(r.supported)).catch(() => undefined);
  }, [status, supported]);
  useEffect(() => {
    if (status === "conectado") reset();
    else if (status !== "qr") lose("A conexão caiu e o código deixou de valer.");
  }, [status]);
  useEffect(() => {
    if (pairError) lose(pairError);
  }, [pairError]);
  useEffect(() => {
    if (!state.code) return;
    const t = setTimeout(() => dispatch({ type: "lost", error: "Este código venceu." }), state.expiresAt - Date.now());
    return () => clearTimeout(t);
  }, [state.code, state.expiresAt]);

  return {
    ...state,
    supported,
    phone,
    setPhone,
    open: () => dispatch({ type: "open" }),
    back: () => {
      reset();
      api.cancelPairCode().catch(() => undefined);
    },
    request: () => {
      // Duplo clique: o segundo chega antes de a tela desabilitar o botão.
      if (pending.current) return;
      pending.current = true;
      const mine = ++turn.current;
      dispatch({ type: "request" });
      api.pairCode(phone).then(
        ({ code, expiresIn }) => {
          if (mine !== turn.current) return;
          pending.current = false;
          dispatch({ type: "code", code, expiresAt: Date.now() + expiresIn * 1000 });
        },
        (e: Error) => {
          if (mine !== turn.current) return;
          pending.current = false;
          dispatch({ type: "fail", error: e.message });
        },
      );
    },
  };
}

function CopyCode({ code }: { code: string }) {
  const [label, setLabel] = useState("Copiar");
  const flash = (text: string) => {
    setLabel(text);
    setTimeout(() => setLabel("Copiar"), 2000);
  };
  const copy = () => void navigator.clipboard.writeText(code).then(() => flash("Copiado"), () => flash("Não copiou"));
  return (
    <Button variant="secondary" icon={<Copy size={16} aria-hidden />} onClick={copy}>
      {label}
    </Button>
  );
}

export function PhonePairing({ pairing }: { pairing: PairingController }) {
  const back = (
    <Button variant="ghost" onClick={pairing.back}>
      Voltar ao QR
    </Button>
  );
  if (pairing.step === "phone") {
    return (
      <form
        className="connect__phone"
        onSubmit={(e) => {
          e.preventDefault();
          pairing.request();
        }}
      >
        <Field label="Seu número de WhatsApp" hint="Com o código do país. O do Brasil é +55." error={pairing.error}>
          <Input
            type="tel"
            autoComplete="tel"
            autoFocus
            maxLength={24}
            value={pairing.phone}
            onFocus={(e) => e.target.setSelectionRange(e.target.value.length, e.target.value.length)}
            onChange={(e) => pairing.setPhone(e.target.value)}
          />
        </Field>
        <Button variant="primary" type="submit" loading={pairing.busy}>
          Gerar código
        </Button>
        {back}
      </form>
    );
  }
  return (
    <div className="connect__phone">
      {(pairing.code || pairing.busy) && (
        <ol className="connect__steps">
          <li>Abra o WhatsApp no celular.</li>
          <li>Toque em Mais opções ou Configurações e depois em Aparelhos conectados.</li>
          <li>Toque em Conectar um aparelho e depois em Conectar com número de telefone.</li>
          <li>Digite o código abaixo.</li>
        </ol>
      )}
      {pairing.code ? (
        <output className="connect__code" aria-label={`Código: ${[...pairing.code].join(" ")}`}>
          {formatPairCode(pairing.code)}
        </output>
      ) : pairing.busy ? (
        <div className="connect__code connect__code--loading" aria-busy="true">
          <LoaderCircle className="spin" size={20} aria-hidden /> Gerando código…
        </div>
      ) : (
        <p className="hint hint--warning" role="alert">
          {pairing.error}
        </p>
      )}
      {pairing.code && <p className="hint">Vale até {formatTime(pairing.expiresAt)}.</p>}
      <div className="cluster connect__actions">
        {pairing.code && <CopyCode code={pairing.code} />}
        <Button variant={pairing.error ? "primary" : "secondary"} disabled={pairing.busy} onClick={pairing.request}>
          Gerar outro código
        </Button>
      </div>
      {back}
    </div>
  );
}
