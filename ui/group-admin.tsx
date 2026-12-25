import { Link2, RefreshCw, Shield } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, type GroupPermissions } from "./api.ts";
import { CopyButton } from "./copy-button.tsx";
import { Button, Switch } from "./ds/index.ts";
import type { Confirm } from "./profile.tsx";

const PERMISSIONS = [
  ["editInfo", "Só admins editam os dados"],
  ["sendMessages", "Só admins enviam mensagens"],
  ["addMembers", "Só admins adicionam pessoas"],
  ["approval", "Aprovar quem entra"],
] as const;

/** Do tamanho de um link de verdade: ocupa o lugar enquanto a busca não volta. */
const LINK_PLACEHOLDER = `https://chat.whatsapp.com/${"•".repeat(22)}`;

type Link = { state: "loading" } | { state: "hidden" } | { state: "ok"; link: string } | { state: "error"; message: string };

/** Link de convite e permissões do grupo, no painel de perfil. */
export function GroupAdmin({ jid, meAdmin, connected, initial, ask, notify }: {
  jid: string;
  meAdmin: boolean;
  connected: boolean;
  initial: GroupPermissions;
  /** Confirmação do painel (ação irreversível). */
  ask: (confirm: Confirm) => void;
  notify: (kind: "error" | "success", text: string) => void;
}) {
  const [link, setLink] = useState<Link>({ state: "loading" });
  const [permissions, setPermissions] = useState(initial);
  const saving = useRef(new Set<string>());

  useEffect(() => {
    let alive = true;
    api
      .inviteLink(jid)
      .then((r) => alive && setLink({ state: "ok", link: r.link }))
      .catch((e: Error) => {
        // Quem não é admin só vê o link se o WhatsApp entregar.
        if (alive) setLink(meAdmin ? { state: "error", message: e.message } : { state: "hidden" });
      });
    return () => {
      alive = false;
    };
  }, [jid]);

  const change = async (key: keyof GroupPermissions, on: boolean) => {
    // Um pedido por opção: o segundo clique antes da resposta não faz nada.
    if (saving.current.has(key)) return;
    saving.current.add(key);
    const value = key === "approval" ? on : on ? "admins" : "all";
    const previous = permissions[key];
    setPermissions((p) => ({ ...p, [key]: value }));
    try {
      await api.setGroupSettings(jid, { [key]: value });
    } catch (e) {
      setPermissions((p) => ({ ...p, [key]: previous }));
      notify("error", `A permissão não mudou. ${(e as Error).message}`);
    } finally {
      saving.current.delete(key);
    }
  };

  const reset = () =>
    ask({
      title: "Redefinir o link de convite?",
      text: "O link atual deixa de valer: quem o tiver não consegue mais entrar por ele. Não dá para desfazer.",
      action: "Redefinir link",
      run: async () => {
        const r = await api.resetInviteLink(jid);
        setLink({ state: "ok", link: r.link });
        notify("success", "Link de convite redefinido.");
      },
    });

  return (
    <>
      {/* Admin: a seção já nasce no lugar, para os interruptores não descerem sob o cursor. */}
      {(link.state === "ok" || link.state === "error" || (link.state === "loading" && meAdmin)) && (
        <section className="stack profile__section">
          <h5 className="eyebrow">
            <Link2 size={14} aria-hidden /> Link de convite
          </h5>
          {link.state === "error" ? (
            <p className="hint hint--warning">Não foi possível buscar o link. {link.message}</p>
          ) : (
            <>
              <p className="profile__link" aria-busy={link.state === "loading"}>{link.state === "ok" ? link.link : LINK_PLACEHOLDER}</p>
              <div className="cluster">
                <CopyButton text={link.state === "ok" ? link.link : ""} label="Copiar link" withText disabled={link.state !== "ok"} />
                {meAdmin && connected && (
                  <Button variant="ghost" size="compact" icon={<RefreshCw size={14} aria-hidden />} disabled={link.state !== "ok"} onClick={reset}>
                    Redefinir
                  </Button>
                )}
              </div>
            </>
          )}
        </section>
      )}
      <section className="stack profile__section">
        <h5 className="eyebrow">
          <Shield size={14} aria-hidden /> Permissões
        </h5>
        {PERMISSIONS.map(([key, label]) => (
          <Switch
            key={key}
            label={label}
            checked={key === "approval" ? permissions.approval : permissions[key] === "admins"}
            disabled={!meAdmin || !connected}
            onChange={(e) => void change(key, e.target.checked)}
          />
        ))}
        {!meAdmin && <span className="hint">Só admins podem mudar.</span>}
      </section>
    </>
  );
}
