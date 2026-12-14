# Transição Electron → Tauri

- Nível: 2 (release, instalador e troca do app de todos os usuários)
- Etapa: 6 de 7 Revisar e verificar
- Próximo passo: piloto na máquina do Renan (artefato `instalador-tauri-windows` do PR #160) · com Renan
- Branch e PR: t3/transicao-tauri-main (da main) · PR #160 foi mergeado em t3/reescrita-rust-performance depois que o #159 já estava na main; a transição volta à main por um PR novo (rascunho até o piloto)
- Protótipo: sem protótipo
- Go: 07/12/2026 08:25 por Renan (card)
- PROD: ainda não
- Atualizado: 07/12/2026 09:11

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 07/12/2026 | Linux (AppImage) migra junto | o AppImage só troca de arquivo, mesma pasta de dados | Renan |
| 07/12/2026 | Piloto na máquina do Renan antes do merge | voltar ao Electron depois de publicado deixaria dois apps | Renan |
| 07/12/2026 | `desktop/` (Electron) fica no repo por ora | remoção em PR posterior, depois de estável | Renan |

## Tarefas e provas
| # | Tarefa | Depende de | Cenário (ação → resultado) | Prova | Nível | Resultado |
|---|---|---|---|---|---|---|
| 1 | `tauri.conf.json` (versão, mainBinaryName, hooks NSIS, appimage) + `installer/tauri-hooks.nsh` | — | 2, 3, 4 | CI Windows (run 47813117740) | 3 | ✅ Electron removido, 1 desinstalador, atalhos e Run limpos, dados preservados |
| 2 | `scripts/tauri.mjs` (`pnpm exe:tauri` / `release:tauri`): build UI, tauri build, renomear, latest*.yml, envio | 1 | 1 | CI Windows e Linux | 3 | ✅ instalador e AppImage gerados, sha512/size do feed conferem |
| 3 | `tauri.yml`: instalador Tauri no PR + prova da migração (instala Electron v0.0.169, roda o Tauri por cima, confere) | 1, 2 | 2, 3, 4 | log e print do job | 3 | ✅ app Tauri aberto após migrar e após Tauri → Tauri (print) |
| 4 | `release.yml`: job `installer` usa Rust + `release:tauri` | 2 | 1 | revisão (só roda na main) | 1 | ✅ revisão Opus; mesmo script provado no CI |
| 5 | Piloto | 1–4 | 5 | Renan | — | — |
| 6 | Hotfix v0.0.170 (PR #162): Sair fecha o app; roda e teclado voltam à página (sem `set_focus` no evento de foco da janela) | 1–4 | — | CI Windows com entrada real do `user32` (runs 47840516791 e seguinte) | 1 | ✅ rolagem 300 → 600, "abc" no campo, `document.hasFocus` true; falta o Renan conferir abrir pela bandeja e digitar sem clicar |

## Pendências e fora de escopo
- Remover `desktop/` e o electron-builder (outro PR); no mesmo PR, trocar o instalador Electron do `pr.yml` pelo Tauri.
- Apagar `%LOCALAPPDATA%\whatsapp-inbox-updater` (cache do electron-updater) depois da migração: feito no betinhos-renan em 07/12/2026 (111 MB); nas outras máquinas, fica até o PR que remove o Electron.
- Instalador aberto com janela (sem `/S`) mostra o assistente do Tauri; só o caminho silencioso foi desenhado.
- Reabertura pelo `/R` pode não herdar `WA_DISABLED` (só afeta o CI).
- `INBOX_DEVTOOLS_PORT` abre o DevTools do WebView2 no app publicado (usado só pelo teste de entrada do CI); avaliar um gate se virar preocupação.

## Retro
-
