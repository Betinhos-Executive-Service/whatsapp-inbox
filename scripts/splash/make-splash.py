#!/usr/bin/env python3
"""Gera installer/splash.gif a partir de desktop/splash/index.html (a mesma cena do popup do app).

O GIF é o que o installer/splash.ps1 mostra enquanto o instalador roda (atualização e primeira
instalação no Windows), quando o app já fechou. Renderiza cada quadro no Chrome headless em 2x
(?quadro=<segundos> congela a animação) e junta com o Pillow: 20 quadros por segundo, um ciclo de
2,4 s, uma paleta única para não piscar.

Uso:  python3 scripts/splash/make-splash.py --chrome /caminho/do/chrome [--fonte manrope.woff2]
Precisa de Pillow e de um Chrome/Chromium. Rode de novo só quando a cena mudar e faça commit do GIF.
"""
import argparse
import shutil
import subprocess
import tempfile
from pathlib import Path

from PIL import Image

RAIZ = Path(__file__).resolve().parents[2]
CENA = RAIZ / "desktop" / "splash" / "index.html"
FONTE = RAIZ / "node_modules" / "@fontsource-variable" / "manrope" / "files" / "manrope-latin-wght-normal.woff2"
SAIDA = RAIZ / "installer" / "splash.gif"
W, H, ESCALA = 440, 264, 2
CICLO, FPS = 2.4, 20


def main() -> None:
    args = argparse.ArgumentParser()
    args.add_argument("--chrome", required=True)
    args.add_argument("--fonte", default=str(FONTE))
    args.add_argument("--saida", default=str(SAIDA))
    opts = args.parse_args()

    with tempfile.TemporaryDirectory() as tmp:
        pasta = Path(tmp)
        shutil.copy(CENA, pasta / "index.html")
        shutil.copy(opts.fonte, pasta / "manrope.woff2")
        quadros = []
        total = round(CICLO * FPS)
        for i in range(total):
            png = pasta / f"q{i:03}.png"
            url = f"{(pasta / 'index.html').as_uri()}?modo=atualizando&quadro={i / FPS:.4f}"
            subprocess.run(
                [opts.chrome, "--headless", "--disable-gpu", "--hide-scrollbars", "--allow-file-access-from-files",
                 f"--window-size={W},{H}", f"--force-device-scale-factor={ESCALA}", f"--screenshot={png}", url],
                check=True, capture_output=True,
            )
            quadros.append(Image.open(png).convert("RGB"))
            print(f"\rquadro {i + 1}/{total}", end="", flush=True)
        print()

        paleta = quadros[0].quantize(colors=96, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)
        gif = [q.quantize(palette=paleta, dither=Image.Dither.NONE) for q in quadros]
        gif[0].save(opts.saida, save_all=True, append_images=gif[1:], duration=round(1000 / FPS), loop=0, optimize=True, disposal=1)
    print(f"{opts.saida}: {Path(opts.saida).stat().st_size // 1024} KB, {len(gif)} quadros")


if __name__ == "__main__":
    main()
