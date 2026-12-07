//! Paridade com o TypeScript: corpos de requisição, leitura das respostas e mensagens de erro de
//! Jev, DeepSeek, Claude (API), Groq e do redator da vigilância. Esperados: `bench/ai-fixtures.ts`.

mod comum;

use std::sync::Arc;

use comum::*;
use inbox_ai::claude::{Claude, ClaudeCfg, ClaudeOptions};
use inbox_ai::deepseek::{DeepSeek, DeepSeekOptions};
use inbox_ai::groq;
use inbox_ai::http::new_client;
use inbox_ai::jev::Jev;
use serde_json::{Value, json};

fn falhas(v: Vec<String>) {
    assert!(v.is_empty(), "{} divergência(s):\n{}", v.len(), v.join("\n---\n"));
}

fn resposta_json<T: serde::Serialize>(chave: &str, valor: &T, usage: inbox_ai::pricing::TokenUsage) -> Value {
    json!({ chave: valor, "usage": usage_json(usage) })
}

#[tokio::test]
async fn jev_corpos_e_respostas() {
    let exp = expected();
    let c = cases();
    let (msgs, labels_all, ex) = (messages(&c["messages"]), labels(&c["labels"]), examples(&c["examples"]));
    let mut f = vec![];
    for caso in exp["jev"].as_array().unwrap() {
        let nome = caso["name"].as_str().unwrap();
        let fake = fake(caso["replies"].as_array().unwrap().iter().map(reply_from).collect()).await;
        let mut jev = Jev::new(new_client());
        jev.base_url = Some(fake.base.clone());
        let (m, l, e): (Vec<_>, Vec<_>, Vec<_>) = match nome {
            "sem texto" => (vec![{ let mut x = msgs[0].clone(); x.text = String::new(); x.kind = "image".into(); x }], labels_all.clone(), vec![]),
            "uma etiqueta" => (msgs.clone(), labels_all[..1].to_vec(), vec![]),
            _ => (msgs.clone(), labels_all.clone(), ex.clone()),
        };
        let r = jev.classify("jev-key", if nome == "sem texto" || nome == "uma etiqueta" { "X" } else { "Ana Souza" }, &m, &l, &e, 30, nome == "grupo").await;
        let obtido = r.map(|(cl, u)| json!({ "result": classificacao_json(&cl), "usage": usage_json(u) })).map_err(|e| e.to_string());
        f.extend(confere_pedidos(&format!("jev/{nome}"), &caso["requests"], &fake.requests()));
        f.extend(confere_resultado(&format!("jev/{nome}"), caso, obtido));
    }
    falhas(f);
}

fn opcoes_deepseek(nome: &str) -> DeepSeekOptions {
    let raw = match nome {
        "off" => r#"{"thinking":"off","contextMessages":20,"messageChars":300,"draft":{"maxTokens":700,"temperature":0.9},"summary":{"maxTokens":500,"temperature":0},"classify":{"maxTokens":250,"temperature":0.3}}"#,
        "high" => r#"{"thinking":"high"}"#,
        "max" => r#"{"thinking":"max","contextMessages":40}"#,
        _ => "{}",
    };
    DeepSeekOptions::parse(Some(raw))
}

#[tokio::test]
async fn deepseek_corpos_e_respostas() {
    let exp = expected();
    let c = cases();
    let (msgs, labels_all, ex) = (messages(&c["messages"]), labels(&c["labels"]), examples(&c["examples"]));
    let audio = c["audioText"].as_str().unwrap().to_string();
    let mut f = vec![];
    for caso in exp["deepseek"].as_array().unwrap() {
        let nome = caso["name"].as_str().unwrap();
        let fake = fake(caso["replies"].as_array().unwrap().iter().map(reply_from).collect()).await;
        let mut ds = DeepSeek::new(new_client());
        ds.endpoint = format!("{}/chat/completions", fake.base);
        let (tarefa, opt) = nome.rsplit_once(' ').filter(|(_, o)| ["padrao", "off", "high", "max"].contains(o)).unwrap_or((nome, "padrao"));
        let o = opcoes_deepseek(opt);
        let model = "deepseek-v4-pro";
        let contato = "Ana Souza";
        let obtido: Result<Value, String> = match tarefa {
            "rascunho" | "rascunho com preço" => ds.draft("k", model, &o, contato, &msgs, "Responda curto.", "").await.map(|(t, u)| json!({ "text": t, "usage": usage_json(u) })),
            "polir" => ds.draft("k", model, &o, contato, &msgs, "x", "ola ana confirmado").await.map(|(t, u)| json!({ "text": t, "usage": usage_json(u) })),
            "resumo" | "resumo sem rótulos" | "erro 401" | "erro 402" | "erro 429" | "erro 500" | "erro 503" | "resposta vazia" => {
                ds.summarize("k", model, &o, contato, &msgs).await.map(|(s, u)| resposta_json("summary", &s, u))
            }
            "resumo de áudio" | "áudio sem json" => ds.summarize_audio("k", model, &o, contato, &audio).await.map(|(s, u)| resposta_json("summary", &s, u)),
            "perfil" => ds.persona("k", model, &o, contato, &msgs).await.map(|(p, u)| resposta_json("persona", &p, u)),
            "classificar" => ds.classify("k", model, &o, contato, &msgs, &labels_all, &ex, opt == "high").await.map(|(r, u)| json!({ "result": classificacao_json(&r), "usage": usage_json(u) })),
            "classificar etiqueta desconhecida" => ds.classify("k", model, &o, contato, &msgs, &labels_all, &[], false).await.map(|(r, u)| json!({ "result": classificacao_json(&r), "usage": usage_json(u) })),
            "classificar com uma etiqueta" => ds.classify("k", model, &o, contato, &msgs, &labels_all[..1], &[], false).await.map(|(r, u)| json!({ "result": classificacao_json(&r), "usage": usage_json(u) })),
            outro => panic!("caso de DeepSeek sem mapa: {outro}"),
        }
        .map_err(|e| e.to_string());
        // O TS guarda `{url, init}`; aqui vira o mesmo formato dos outros provedores.
        let esperados: Vec<Value> = caso["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let url = r["url"].as_str().unwrap();
                json!({ "method": r["init"]["method"], "url": url.strip_prefix("https://api.deepseek.com").unwrap_or(url), "headers": r["init"]["headers"], "body": r["init"]["body"] })
            })
            .collect();
        f.extend(confere_pedidos(&format!("deepseek/{nome}"), &Value::Array(esperados), &fake.requests()));
        f.extend(confere_resultado(&format!("deepseek/{nome}"), caso, obtido));
    }
    falhas(f);
}

#[tokio::test]
async fn claude_api_corpos_e_respostas() {
    let exp = expected();
    let c = cases();
    let msgs = messages(&c["messages"]);
    let audio = c["audioText"].as_str().unwrap().to_string();
    let mut f = vec![];
    for caso in exp["claude"].as_array().unwrap() {
        let nome = caso["name"].as_str().unwrap();
        let fake = fake(caso["replies"].as_array().unwrap().iter().map(reply_from).collect()).await;
        let mut cl = Claude::new(new_client(), std::env::temp_dir().join("inbox-ai-teste"));
        cl.api_base = Some(fake.base.clone());
        let (tarefa, tag) = nome.rsplit_once(' ').filter(|(_, t)| t.contains('/')).unwrap_or((nome, "sonnet/default"));
        let (modelo, esforco) = tag.split_once('/').unwrap();
        let cfg = ClaudeCfg {
            model: modelo.into(),
            options: ClaudeOptions::parse(Some(&format!(r#"{{"backend":"api","effort":"{esforco}","contextMessages":20,"messageChars":400}}"#))),
            api_key: if nome == "sem chave" { None } else { Some("sk-ant-test".into()) },
        };
        let contato = "Ana Souza";
        let obtido: Result<Value, String> = match tarefa {
            "rascunho" => cl.draft(&cfg, contato, &msgs, "Responda curto.", "").await.map(|(t, u)| json!({ "text": t, "usage": usage_json(u) })),
            "polir" => cl.draft(&cfg, contato, &msgs, "x", "ola ana confirmado").await.map(|(t, u)| json!({ "text": t, "usage": usage_json(u) })),
            "resumo de áudio" => cl.summarize_audio(&cfg, contato, &audio).await.map(|(s, u)| resposta_json("summary", &s, u)),
            "perfil" => cl.persona(&cfg, contato, &msgs).await.map(|(p, u)| resposta_json("persona", &p, u)),
            _ => cl.summarize(&cfg, contato, &msgs).await.map(|(s, u)| resposta_json("summary", &s, u)),
        }
        .map_err(|e| e.to_string());
        f.extend(confere_pedidos(&format!("claude/{nome}"), &caso["requests"], &fake.requests()));
        f.extend(confere_resultado(&format!("claude/{nome}"), caso, obtido));
    }
    falhas(f);
}

#[tokio::test]
async fn groq_multipart_e_erros() {
    let exp = expected();
    let mut f = vec![];
    for caso in exp["groq"].as_array().unwrap() {
        let nome = caso["name"].as_str().unwrap();
        let fake = fake_multipart(vec![reply_from(&caso["reply"])]).await;
        let r = groq::transcribe_audio(&new_client(), &format!("{}/openai/v1/audio/transcriptions", fake.base), "groq-key", "áudio-fake-123".as_bytes().to_vec(), caso["mime"].as_str().unwrap())
            .await
            .map(|t| json!(t))
            .map_err(|e| e.to_string());
        let esperados: Vec<Value> = caso["calls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let mut h = c["headers"].clone();
                h["content-type"] = json!("multipart/form-data");
                json!({ "method": c["method"], "url": "/openai/v1/audio/transcriptions", "headers": h, "body": c["form"] })
            })
            .collect();
        f.extend(confere_pedidos(&format!("groq/{nome}"), &Value::Array(esperados), &fake.requests()));
        f.extend(confere_resultado(&format!("groq/{nome}"), caso, r));
    }
    falhas(f);
}

#[tokio::test]
async fn groq_cache_usa_o_mesmo_nome_de_arquivo() {
    let exp = expected();
    let dir = std::env::temp_dir().join(format!("inbox-ai-cache-{}", std::process::id()));
    let jid = cases()["jid"].as_str().unwrap().to_string();
    groq::save_transcript(&dir, &jid, "AUD1", "texto do áudio").await.unwrap();
    let nome = format!("{}.txt", exp["groqMeta"]["cacheName"].as_str().unwrap());
    assert!(dir.join(&nome).exists(), "o TS usaria {nome}");
    assert_eq!(groq::cached_transcript(&dir, &jid, "AUD1").await.as_deref(), Some("texto do áudio"));
    assert_eq!(groq::cached_transcript(&dir, &jid, "OUTRO").await, None);
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn redator_corpos_e_respostas() {
    let exp = expected();
    let cs = cases();
    let avs: Vec<_> = cs["redator"].as_array().unwrap().iter().map(|i| comum_av(&cs["avaliar"][i.as_u64().unwrap() as usize])).collect();
    let mut f = vec![];
    for (i, caso) in exp["redator"].as_array().unwrap().iter().enumerate() {
        let nome = caso["name"].as_str().unwrap();
        let av = if i < avs.len() { &avs[i] } else { &avs[0] };
        let fake = fake(caso["replies"].as_array().unwrap().iter().map(reply_from).collect()).await;
        let chave: Option<String> = if nome == "sem chave" { None } else { Some("sk-ant-test".into()) };
        let mut r = inbox_ai::vigilancia::mensagem::Redator::new(new_client(), Arc::new(move || chave.clone()));
        r.api_base = Some(fake.base.clone());
        let red = r.redigir(av).await;
        let obtido = json!({ "texto": red.texto, "usage": red.usage.map(usage_json), "reserva": red.reserva, "erro": red.erro });
        f.extend(confere_pedidos(&format!("redator/{nome}"), &caso["requests"], &fake.requests()));
        f.extend(confere_resultado(&format!("redator/{nome}"), caso, Ok(obtido)));
    }
    falhas(f);
}

/// Avaliação (regras) de uma entrada do fixture.
fn comum_av(entrada: &Value) -> inbox_ai::vigilancia::tipos::Avaliacao {
    let e = comum::entrada::Entrada::de(entrada);
    inbox_ai::vigilancia::regras::avaliar(&e.como_ref())
}
