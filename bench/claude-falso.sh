#!/bin/sh
# Claude Code falso para a paridade: guarda o "registro" do MCP num arquivo ($FAKE_CLAUDE_STATE) e nada mais.
# Lê todo o stdin antes de responder: o Node sempre escreve nele e cairia com EPIPE se ninguém lesse.
cat >/dev/null
case "$1 $2" in
  "mcp get")
    if [ -f "$FAKE_CLAUDE_STATE" ]; then echo "whatsapp-inbox:"; echo "  Type: stdio"; exit 0; fi
    echo "No MCP server found with name: $3" >&2
    exit 1
    ;;
  "mcp add") echo "$@" > "$FAKE_CLAUDE_STATE"; echo "Added"; exit 0 ;;
  "mcp remove") rm -f "$FAKE_CLAUDE_STATE"; echo "Removed"; exit 0 ;;
esac
echo "claude falso: comando sem suporte: $*" >&2
exit 2
