import { useEffect, useState, type RefObject } from "react";

/**
 * Imagem grande mostrada bem menor (folha A4 numa bolha de 320 px, ou ajustada ao visualizador) sai
 * serrilhada no Chromium: o texto miúdo vira borrão. `createImageBitmap` com `resizeQuality: "high"`
 * reduz com filtro bom; este hook gera essa versão no tamanho exato em pixels da tela e devolve
 * `srcSet`/`sizes` em que o tamanho intrínseco continua o do original (o layout não muda). Usa descritor
 * `w`: com ele o `src` não entra como candidato 1x, que o navegador escolheria no lugar da versão reduzida.
 * O arquivo original segue intacto para zoom, cópia e download.
 */

/** Só vale a pena a partir desta redução (original / tamanho na tela); abaixo disso o Chromium já reduz bem. */
export const MIN_RATIO = 2;
const CACHE_MAX = 60;
const cache = new Map<string, Promise<string | null>>();

/** Solta as versões reduzidas das mídias de uma conversa. */
export function forgetCrisp(jid: string) {
  for (const [key, made] of cache) {
    if (!key.includes(encodeURIComponent(jid))) continue;
    cache.delete(key);
    void made.then((url) => url && URL.revokeObjectURL(url));
  }
}

/** Largura em pixels de tela para uma imagem exibida com `cssWidth`, ou null se não compensa reduzir. */
export function crispTarget(naturalWidth: number, cssWidth: number, dpr: number): number | null {
  const w = Math.ceil(cssWidth * dpr);
  if (!naturalWidth || w < 8 || naturalWidth / w < MIN_RATIO) return null;
  return w;
}

export type Crisp = { srcSet: string; sizes: string };

/** Mostra `url` (largura `w`) com o tamanho intrínseco do original (`naturalWidth`). */
export const crispAttrs = (url: string, w: number, naturalWidth: number): Crisp => ({ srcSet: `${url} ${w}w`, sizes: `${naturalWidth}px` });

async function reduce(src: string, w: number, h: number): Promise<string | null> {
  try {
    const blob = await (await fetch(src)).blob();
    const bitmap = await createImageBitmap(blob, { resizeWidth: w, resizeHeight: h, resizeQuality: "high" });
    const canvas = new OffscreenCanvas(w, h);
    canvas.getContext("2d")!.drawImage(bitmap, 0, 0);
    bitmap.close();
    return URL.createObjectURL(await canvas.convertToBlob({ type: "image/png" }));
  } catch {
    return null; // sem suporte ou falha: fica o original
  }
}

function reduced(src: string, w: number, h: number): Promise<string | null> {
  const key = `${src}|${w}x${h}`;
  let p = cache.get(key);
  if (!p) {
    p = reduce(src, w, h);
    cache.set(key, p);
    if (cache.size > CACHE_MAX) {
      const [oldKey, old] = cache.entries().next().value!;
      cache.delete(oldKey);
      void old.then((url) => url && URL.revokeObjectURL(url));
    }
  }
  return p;
}

/**
 * `srcSet`/`sizes` nítidos para a `<img>` em `ref` quando ela aparece bem menor que o original. `enabled` falso
 * (figurinha animada, zoom aplicado) volta ao original. Mede o tamanho de layout (sem transforms).
 */
export function useCrispSrcSet(ref: RefObject<HTMLImageElement | null>, src: string, enabled = true): Crisp | undefined {
  const [measured, setNatural] = useState<{ src: string; w: number; h: number } | null>(null);
  const [box, setBox] = useState({ w: 0, h: 0 });
  const [srcSet, setSrcSet] = useState<{ key: string; value: Crisp } | null>(null);

  useEffect(() => {
    const img = ref.current;
    if (!img || !enabled || typeof createImageBitmap !== "function" || typeof OffscreenCanvas !== "function") return;
    const read = () => {
      // Tamanho do original: só confiável enquanto a imagem mostrada é o próprio `src`.
      if (img.complete && img.naturalWidth && !img.currentSrc.startsWith("blob:")) setNatural((n) => (n && n.src === src && n.w === img.naturalWidth && n.h === img.naturalHeight ? n : { src, w: img.naturalWidth, h: img.naturalHeight }));
      setBox((b) => (b.w === img.offsetWidth && b.h === img.offsetHeight ? b : { w: img.offsetWidth, h: img.offsetHeight }));
    };
    read();
    img.addEventListener("load", read);
    const ro = new ResizeObserver(read);
    ro.observe(img);
    return () => {
      img.removeEventListener("load", read);
      ro.disconnect();
    };
  }, [ref, src, enabled]);

  // Tamanho natural de outra imagem (a galeria trocou o `src` no mesmo elemento) não serve.
  const natural = measured && measured.src === src ? measured : null;
  // Com `object-fit: cover` (tile de álbum) a escala é a do lado que preenche: vale a maior das duas.
  const cssWidth = natural ? natural.w * Math.max(box.w / natural.w, box.h / natural.h) : 0;
  const w = natural && enabled ? crispTarget(natural.w, cssWidth, typeof devicePixelRatio === "number" ? devicePixelRatio : 1) : null;
  const key = w && natural ? `${src}|${w}` : "";

  useEffect(() => {
    if (!key || !natural || !w) return;
    let live = true;
    const h = Math.max(1, Math.round((natural.h * w) / natural.w));
    void reduced(src, w, h).then((url) => {
      if (live && url) setSrcSet({ key, value: crispAttrs(url, w, natural.w) });
    });
    return () => {
      live = false;
    };
  }, [key, src, w, natural]);

  return srcSet && srcSet.key === key ? srcSet.value : undefined;
}
