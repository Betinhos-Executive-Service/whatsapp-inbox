---
name: verificar-codeql
description: "Verifica a análise de segurança do CodeQL no CI (.github/workflows/codeql.yml e codeql-rust.yml): linguagens, envio do resultado e filtro do Rust. Use após mudar esses arquivos ou a configuração do CodeQL no GitHub."
---
# Verificar CodeQL

## Cobre
- `.github/workflows/codeql.yml`: actions, javascript-typescript e python em todo PR, na `main` e toda segunda.
- `.github/workflows/codeql-rust.yml`: Rust só quando `rust/**` ou o próprio arquivo muda, e toda segunda.

## Preparar ambiente
- Nada local: a prova é a execução no PR. Comandos com `gh api`, `R=repos/betinhos-executive-service/whatsapp-inbox`.

## Roteiro
1. `python3 -c "import yaml,sys;[yaml.safe_load(open(f)) for f in sys.argv[1:]]" .github/workflows/codeql.yml .github/workflows/codeql-rust.yml` → sem saída.
2. `gh api $R/code-scanning/default-setup --jq .state` → `not-configured`. Com `configured`, o GitHub recusa o envio e os jobs falham com "CodeQL analyses from advanced configurations cannot be processed when the default setup is enabled".
3. Push no PR → `gh api "$R/commits/<sha>/check-runs?per_page=100" --jq '.check_runs[]|"\(.name) \(.conclusion)"'` mostra `analyze (actions)`, `analyze (javascript-typescript)` e `analyze (python)` com `success` (~1 min cada).
4. PR que mexe em `rust/**` ou no `codeql-rust.yml`: aparece também `analyze` com `success` (~13 min).
5. `gh api $R/actions/jobs/<id do job> --jq .conclusion` e `gh api $R/actions/jobs/<id do job>/logs | grep "Successfully uploaded results"` em cada job → uma linha. Job verde sem essa linha não conta.

## Casos de borda
- O filtro `paths` compara o PR inteiro com a `main`, não só o último commit: num PR que já mexeu em Rust, todo push roda o Rust de novo.
- Mudar a `category` cria uma configuração nova no Code scanning e deixa os alertas da antiga parados.

## Evidência obrigatória
- Link das execuções `codeql` e `codeql-rust` e a saída do passo 5.

## Limites
- PR sem Rust não rodar o `codeql-rust` só dá para ver num PR aberto depois do merge na `main`.
- Ligar ou desligar a configuração padrão exige administrador do repositório; o token da nuvem recebe 403.
