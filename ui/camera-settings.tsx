// Escolha e teste da câmera (Configurações → Chamadas). A prévia não grava nem envia nada, e a câmera só
// fica ligada enquanto ela está na tela.
import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "./api.ts";
import { createPainter } from "./call-video-draw.ts";
import { openFeed } from "./call-video-feed.ts";
import { Button, Field, Select } from "./ds/index.ts";

function CameraPreview({ id, onEnd }: { id: string; onEnd: (why: string | null) => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const [live, setLive] = useState(false);
  useEffect(() => {
    const painter = createPainter(canvas.current!);
    let shown = false;
    const close = openFeed(`/api/calls/camera?id=${encodeURIComponent(id)}`, stage.current!, painter.paint, {
      frame: () => {
        shown = true;
        setLive(true);
      },
      // Sem motivo e sem imagem: o servidor recusou a conexão.
      close: (why) => onEnd(why ?? (shown ? null : "Não foi possível abrir a prévia. Há outra prévia ou uma chamada em andamento.")),
    });
    return () => {
      close();
      painter.dispose();
    };
  }, [id, onEnd]);
  return (
    <div ref={stage} className="camera-test">
      <canvas ref={canvas} className="camera-test__canvas" role="img" aria-label="Prévia da câmera" hidden={!live} />
      <span role="status" className={live ? "badge badge--info camera-test__badge" : undefined}>
        {live ? "Câmera ligada" : "Abrindo a câmera"}
      </span>
    </div>
  );
}

export function CameraSettings({ value, onChange }: { value: string | null; onChange: (id: string) => void }) {
  const [cameras, setCameras] = useState<{ id: string; name: string }[] | null>(null);
  const [testing, setTesting] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  // Sem o recurso (404) não há o que mostrar.
  const load = useCallback(() => api.cameras().then((r) => setCameras(r.cameras)).catch(() => undefined), []);
  // Ao abrir e quando a prévia acaba: a câmera escolhida pode ter sido ligada ou desligada.
  useEffect(() => {
    if (!testing) void load();
  }, [testing, load]);
  const ended = useCallback((why: string | null) => {
    setTesting(false);
    setNotice(why);
  }, []);
  useEffect(() => {
    if (!testing) return;
    // Janela minimizada ou escondida não mostra a prévia: a câmera não fica ligada sem ninguém ver.
    const hide = () => document.hidden && ended(null);
    document.addEventListener("visibilitychange", hide);
    return () => document.removeEventListener("visibilitychange", hide);
  }, [testing, ended]);
  if (!cameras) return null;
  const chosen = cameras.find((c) => c.id === value) ?? cameras[0];
  return (
    <>
      {chosen ? (
        <Field label="Câmera" hint={value && chosen.id !== value ? "A câmera escolhida não foi encontrada. Usando a primeira." : undefined}>
          <Select
            aria-label="Câmera"
            searchable={false}
            clearable={false}
            value={chosen.id}
            onChange={(id) => {
              if (!id) return;
              ended(null);
              onChange(id);
            }}
            options={cameras.map((c) => ({ value: c.id, label: c.name }))}
          />
        </Field>
      ) : (
        <p className="hint">Nenhuma câmera encontrada</p>
      )}
      <div className="cluster">
        <Button
          variant="secondary"
          size="compact"
          disabled={!chosen}
          onClick={() => {
            setNotice(null);
            // A câmera escolhida pode ter sido desligada desde que a aba abriu.
            if (!testing) void load();
            setTesting(!testing);
          }}
        >
          {testing ? "Parar" : "Testar câmera"}
        </Button>
      </div>
      {testing && chosen && <CameraPreview id={chosen.id} onEnd={ended} />}
      {notice && (
        <p className="hint hint--warning" role="alert">
          {notice}
        </p>
      )}
    </>
  );
}
