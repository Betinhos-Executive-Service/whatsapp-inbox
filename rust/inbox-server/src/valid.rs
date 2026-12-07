//! Validação do corpo das rotas com as mesmas mensagens do zod 4 que o servidor Node usa:
//! o erro é sempre a mensagem do primeiro problema, em 400. Os campos são lidos na ordem do schema.

use inbox_core::js::js_trim;
use regex::Regex;
use serde_json::{Map, Value};

use crate::http::HttpError;

pub type V<T> = Result<T, HttpError>;

pub fn bad(msg: impl Into<String>) -> HttpError {
    HttpError::new(400, msg)
}

pub fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn expected(exp: &str, got: Option<&Value>) -> HttpError {
    bad(format!("Invalid input: expected {exp}, received {}", got.map_or("undefined", kind)))
}

/// Tamanho como o `.length` do JavaScript (unidades UTF-16).
fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Regras de string: `trim`, `min`/`max` e padrão, com a mensagem própria do schema quando houver.
#[derive(Clone, Copy, Default)]
pub struct Str {
    pub trim: bool,
    pub min: Option<(usize, Option<&'static str>)>,
    pub max: Option<usize>,
    pub re: Option<(&'static str, Option<&'static str>)>,
}

pub const fn s() -> Str {
    Str { trim: false, min: None, max: None, re: None }
}

impl Str {
    pub const fn trim(mut self) -> Self {
        self.trim = true;
        self
    }
    pub const fn min(mut self, n: usize) -> Self {
        self.min = Some((n, None));
        self
    }
    pub const fn min_msg(mut self, n: usize, msg: &'static str) -> Self {
        self.min = Some((n, Some(msg)));
        self
    }
    pub const fn max(mut self, n: usize) -> Self {
        self.max = Some(n);
        self
    }
    pub const fn re(mut self, pattern: &'static str, msg: &'static str) -> Self {
        self.re = Some((pattern, Some(msg)));
        self
    }

    pub fn check(&self, text: &str) -> V<String> {
        let text = if self.trim { js_trim(text) } else { text };
        let n = js_len(text);
        if let Some((min, msg)) = self.min {
            if n < min {
                return Err(bad(msg.map(String::from).unwrap_or_else(|| format!("Too small: expected string to have >={min} characters"))));
            }
        }
        if let Some(max) = self.max {
            if n > max {
                return Err(bad(format!("Too big: expected string to have <={max} characters")));
            }
        }
        if let Some((pattern, msg)) = self.re {
            let re = regex_of(pattern);
            if !re.is_match(text) {
                return Err(bad(msg.map(String::from).unwrap_or_else(|| format!("Invalid string: must match pattern /{}/", pattern.replace("[0-9]", "\\d")))));
            }
        }
        Ok(text.to_string())
    }
}

/// Padrões compilados uma vez só.
fn regex_of(pattern: &'static str) -> &'static Regex {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static Regex>>> = OnceLock::new();
    let mut map = CACHE.get_or_init(Default::default).lock().unwrap();
    map.entry(pattern).or_insert_with(|| Box::leak(Box::new(Regex::new(pattern).expect("padrão válido"))))
}

/// Regras de número.
#[derive(Clone, Copy, Default)]
pub struct Num {
    pub int: bool,
    pub positive: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

pub const fn n() -> Num {
    Num { int: false, positive: false, min: None, max: None }
}

impl Num {
    pub const fn int(mut self) -> Self {
        self.int = true;
        self
    }
    pub const fn positive(mut self) -> Self {
        self.positive = true;
        self
    }
    pub const fn min(mut self, v: f64) -> Self {
        self.min = Some(v);
        self
    }
    pub const fn max(mut self, v: f64) -> Self {
        self.max = Some(v);
        self
    }

    pub fn check(&self, v: f64) -> V<f64> {
        if self.int && v.fract() != 0.0 {
            return Err(bad("Invalid input: expected int, received number"));
        }
        if self.positive && v <= 0.0 {
            return Err(bad("Too small: expected number to be >0"));
        }
        if let Some(min) = self.min {
            if v < min {
                return Err(bad(format!("Too small: expected number to be >={}", inbox_core::js::js_number(min))));
            }
        }
        if let Some(max) = self.max {
            if v > max {
                return Err(bad(format!("Too big: expected number to be <={}", inbox_core::js::js_number(max))));
            }
        }
        Ok(v)
    }
}

/// O corpo já é um objeto: leitura de campos na ordem do schema.
#[derive(Clone, Copy)]
#[derive(Debug)]
pub struct Obj<'a>(&'a Map<String, Value>);

pub fn object(v: &Value) -> V<Obj<'_>> {
    match v {
        Value::Object(m) => Ok(Obj(m)),
        other => Err(expected("object", Some(other))),
    }
}

impl<'a> Obj<'a> {
    pub fn raw(&self, k: &str) -> Option<&'a Value> {
        self.0.get(k)
    }

    fn string_of(&self, k: &str, rule: &Str) -> V<Option<String>> {
        match self.0.get(k) {
            None => Ok(None),
            Some(Value::String(t)) => rule.check(t).map(Some),
            other => Err(expected("string", other)),
        }
    }

    pub fn str(&self, k: &str, rule: Str) -> V<String> {
        self.string_of(k, &rule)?.ok_or_else(|| expected("string", None))
    }
    pub fn opt_str(&self, k: &str, rule: Str) -> V<Option<String>> {
        self.string_of(k, &rule)
    }
    /// `.nullable().optional()`: ausente = `None`, `null` = `Some(None)`.
    pub fn null_str(&self, k: &str, rule: Str) -> V<Option<Option<String>>> {
        match self.0.get(k) {
            Some(Value::Null) => Ok(Some(None)),
            _ => Ok(self.string_of(k, &rule)?.map(Some)),
        }
    }

    fn number_of(&self, k: &str, rule: &Num) -> V<Option<f64>> {
        match self.0.get(k) {
            None => Ok(None),
            Some(Value::Number(x)) => rule.check(x.as_f64().unwrap_or(f64::NAN)).map(Some),
            other => Err(expected("number", other)),
        }
    }
    pub fn num(&self, k: &str, rule: Num) -> V<f64> {
        self.number_of(k, &rule)?.ok_or_else(|| expected("number", None))
    }
    pub fn opt_num(&self, k: &str, rule: Num) -> V<Option<f64>> {
        self.number_of(k, &rule)
    }
    pub fn null_num(&self, k: &str, rule: Num) -> V<Option<Option<f64>>> {
        match self.0.get(k) {
            Some(Value::Null) => Ok(Some(None)),
            _ => Ok(self.number_of(k, &rule)?.map(Some)),
        }
    }

    pub fn bool(&self, k: &str) -> V<bool> {
        self.opt_bool(k)?.ok_or_else(|| expected("boolean", None))
    }
    pub fn opt_bool(&self, k: &str) -> V<Option<bool>> {
        match self.0.get(k) {
            None => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            other => Err(expected("boolean", other)),
        }
    }

    fn enum_of(&self, k: &str, options: &[&str]) -> V<Option<String>> {
        match self.0.get(k) {
            None => Ok(None),
            Some(Value::String(t)) if options.contains(&t.as_str()) => Ok(Some(t.clone())),
            _ => Err(bad(format!("Invalid option: expected one of {}", options.iter().map(|o| format!("\"{o}\"")).collect::<Vec<_>>().join("|")))),
        }
    }
    pub fn enumv(&self, k: &str, options: &[&str]) -> V<String> {
        // Campo obrigatório ausente também cai em "Invalid option".
        self.enum_of(k, options)?.ok_or_else(|| bad(format!("Invalid option: expected one of {}", options.iter().map(|o| format!("\"{o}\"")).collect::<Vec<_>>().join("|"))))
    }
    pub fn opt_enum(&self, k: &str, options: &[&str]) -> V<Option<String>> {
        self.enum_of(k, options)
    }
    pub fn null_enum(&self, k: &str, options: &[&str]) -> V<Option<Option<String>>> {
        match self.0.get(k) {
            Some(Value::Null) => Ok(Some(None)),
            _ => Ok(self.enum_of(k, options)?.map(Some)),
        }
    }

    /// Lista (`None` = ausente): o tipo é conferido aqui; tamanho com `len_check`.
    pub fn arr(&self, k: &str) -> V<Option<&'a Vec<Value>>> {
        match self.0.get(k) {
            None => Ok(None),
            Some(Value::Array(a)) => Ok(Some(a)),
            other => Err(expected("array", other)),
        }
    }
    pub fn req_arr(&self, k: &str) -> V<&'a Vec<Value>> {
        self.arr(k)?.ok_or_else(|| expected("array", None))
    }

    /// Lista de strings: elementos primeiro, depois os limites de tamanho.
    pub fn str_list(&self, k: &str, item: Str, min: usize, max: usize) -> V<Vec<String>> {
        let list = self.req_arr(k)?;
        let out = str_items(list, item)?;
        len_check(list.len(), min, max, None)?;
        Ok(out)
    }
    pub fn opt_str_list(&self, k: &str, item: Str, min: usize, max: usize, max_msg: Option<&'static str>) -> V<Option<Vec<String>>> {
        let Some(list) = self.arr(k)? else { return Ok(None) };
        let out = str_items(list, item)?;
        len_check(list.len(), min, max, max_msg)?;
        Ok(Some(out))
    }
}

pub fn str_items(list: &[Value], item: Str) -> V<Vec<String>> {
    list.iter()
        .map(|v| match v {
            Value::String(t) => item.check(t),
            other => Err(expected("string", Some(other))),
        })
        .collect()
}

pub fn len_check(len: usize, min: usize, max: usize, max_msg: Option<&'static str>) -> V<()> {
    if len < min {
        return Err(bad(format!("Too small: expected array to have >={min} items")));
    }
    if len > max {
        return Err(bad(max_msg.map(String::from).unwrap_or_else(|| format!("Too big: expected array to have <={max} items"))));
    }
    Ok(())
}

/// `z.union([z.literal(a), z.literal(b)...])`: qualquer outro valor é "Invalid input".
pub fn literal_union(o: Obj<'_>, k: &str, allowed: &[i64], nullable: bool) -> V<Option<i64>> {
    match o.raw(k) {
        Some(Value::Null) if nullable => Ok(None),
        Some(Value::Number(x)) if x.as_f64().is_some_and(|f| allowed.iter().any(|a| *a as f64 == f)) => Ok(x.as_f64().map(|f| f as i64)),
        _ => Err(bad("Invalid input")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mensagens_do_zod() {
        let v = json!({"a": "x", "n": 1.5, "arr": ["x"]});
        let o = object(&v).unwrap();
        assert_eq!(o.str("a", s().min(2)).unwrap_err().message, "Too small: expected string to have >=2 characters");
        assert_eq!(o.num("n", n().int()).unwrap_err().message, "Invalid input: expected int, received number");
        assert_eq!(o.str("zz", s()).unwrap_err().message, "Invalid input: expected string, received undefined");
        assert_eq!(o.enumv("a", &["x2", "y"]).unwrap_err().message, "Invalid option: expected one of \"x2\"|\"y\"");
        assert_eq!(object(&json!([1])).unwrap_err().message, "Invalid input: expected object, received array");
        assert_eq!(o.str_list("arr", s(), 2, 3).unwrap_err().message, "Too small: expected array to have >=2 items");
    }
}
