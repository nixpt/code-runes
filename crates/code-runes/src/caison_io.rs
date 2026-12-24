//! CAISON input: rune order files and the executor config.
//!
//! Parsing is done by the `caison` crate; this module only maps the
//! projected JSON onto runes and config fields.

use rune_grammar::{encode, FieldValue, Op};
use serde_json::Value;

use crate::exec::Config;

/// The most `[` and `{` a document may hold. The parser recurses once per
/// level of nesting, so this bounds the stack it can use.
pub const MAX_BRACKETS: usize = 1024;

fn parse(text: &str) -> Result<Value, String> {
    // Counts every bracket, quoted or not: simple, and never under the depth.
    if text.bytes().filter(|b| matches!(b, b'[' | b'{')).count() > MAX_BRACKETS {
        return Err(format!("more than {MAX_BRACKETS} brackets in the document"));
    }
    let doc = caison::CaisonParser::new(text).parse()?;
    doc.project().map_err(|e| e.to_string())
}

/// Strip a `{"$value": ..}` wrapper (a node that carried confidence or
/// annotations) down to its value.
fn bare(v: &Value) -> &Value {
    match v {
        Value::Object(m) if m.contains_key("$value") => &m["$value"],
        _ => v,
    }
}

fn scalar(v: &Value) -> Option<String> {
    match bare(v) {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// One converted entry of an order's `runes` array.
#[derive(Debug)]
pub struct Converted {
    /// Position in the `runes` array, from 0.
    pub index: usize,
    /// The wire op, or why the record could not be converted.
    pub op: Result<Op, String>,
    /// Record fields that are not part of the grammar (`why`, `see`, ...),
    /// dropped from the wire form.
    pub dropped: Vec<String>,
}

/// Convert a CAISON order (`runes: [{ op: "PLAN", goal: .., steps: [..] }]`)
/// into rune ops in canonical form. Field names are the record names
/// (`steps`, `criteria`) or the wire keys.
pub fn order_to_ops(text: &str) -> Result<Vec<Converted>, String> {
    let root = parse(text)?;
    let runes = root
        .get("runes")
        .map(bare)
        .and_then(Value::as_array)
        .ok_or("no `runes` array in the document")?;
    let g = crate::packs::grammar();
    let mut out = Vec::new();
    for (index, entry) in runes.iter().enumerate() {
        let Some(obj) = bare(entry).as_object() else {
            out.push(Converted {
                index,
                op: Err("entry is not an object".into()),
                dropped: vec![],
            });
            continue;
        };
        let Some(intent) = obj.get("op").and_then(scalar) else {
            out.push(Converted {
                index,
                op: Err("entry has no `op`".into()),
                dropped: vec![],
            });
            continue;
        };
        let spec = g.intent(&intent).map(|(_, s)| s);
        let mut fields: Vec<(&str, FieldValue)> = Vec::new();
        let mut dropped = Vec::new();
        for (k, v) in obj {
            if k == "op" {
                continue;
            }
            let known = spec.is_some_and(|s| {
                s.fields
                    .iter()
                    .any(|f| f.record_name() == k || f.key() == k)
            });
            if !known {
                dropped.push(k.clone());
                continue;
            }
            let fv = match bare(v) {
                Value::Array(items) => FieldValue::List(items.iter().filter_map(scalar).collect()),
                other => match scalar(other) {
                    Some(s) => FieldValue::One(s),
                    None => {
                        dropped.push(k.clone());
                        continue;
                    }
                },
            };
            fields.push((k.as_str(), fv));
        }
        dropped.sort();
        out.push(Converted {
            index,
            op: encode(&g, &intent, &fields).map_err(|e| e.to_string()),
            dropped,
        });
    }
    Ok(out)
}

/// Apply a CAISON config file to `cfg`. Recognised keys: `max_hits`,
/// `max_list`, `max_read_lines`, `max_file_bytes`, `skip_dirs` (array).
/// Unknown keys are an error so typos do not pass silently.
pub fn apply_config(cfg: &mut Config, text: &str) -> Result<(), String> {
    let root = parse(text)?;
    let obj = bare(&root)
        .as_object()
        .ok_or("config root is not an object")?;
    for (k, v) in obj {
        let v = bare(v);
        let as_usize = || {
            // CAISON numbers are f64; accept only whole, non-negative ones.
            v.as_f64()
                .filter(|n| *n >= 0.0 && n.fract() == 0.0 && *n <= u32::MAX as f64)
                .map(|n| n as usize)
                .ok_or_else(|| format!("{k}: want a whole number"))
        };
        match k.as_str() {
            "max_hits" => cfg.max_hits = as_usize()?,
            "max_list" => cfg.max_list = as_usize()?,
            "max_read_lines" => cfg.max_read_lines = as_usize()?,
            "max_file_bytes" => cfg.max_file_bytes = as_usize()? as u64,
            "skip_dirs" => {
                cfg.skip_dirs = v
                    .as_array()
                    .ok_or("skip_dirs: want an array")?
                    .iter()
                    .filter_map(scalar)
                    .collect()
            }
            other => return Err(format!("unknown config key {other:?}")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_an_order() {
        let text = r#"@caison("1.0")
id: "demo"
runes: [
  { op: "RECALL", key: "grammar", context: "spec table" },
  { op: "PLAN", goal: "ship", steps: ["grammar", "pack"], why: "prose stays out of the wire" },
  { op: "READ", spans: ["src/lib.rs#1-20", "Cargo.toml"] },
  { op: "REPORT", commit: "abc123", gate: "green", tests: "41_passed" },
  { op: "NOPE", x: "y" },
]
"#;
        let conv = order_to_ops(text).unwrap();
        let wire: Vec<String> = conv
            .iter()
            .map(|c| {
                c.op.as_ref()
                    .map(|o| o.to_compact())
                    .unwrap_or_else(|e| format!("ERR {e}"))
            })
            .collect();
        assert_eq!(wire[0], "[RECALL:key=grammar:context=spec table]");
        assert_eq!(wire[1], "[PLAN:goal=ship:step0=grammar:step1=pack]");
        assert_eq!(conv[1].dropped, vec!["why".to_string()]);
        assert_eq!(wire[2], "[READ:span0=src/lib.rs#1-20:span1=Cargo.toml]");
        assert_eq!(wire[3], "[REPORT:commit=abc123:tests=41_passed:gate=green]");
        assert!(wire[4].starts_with("ERR"));
    }

    #[test]
    fn the_deepest_document_fits_a_server_thread() {
        let n = MAX_BRACKETS;
        for deep in [
            format!("a: {}{}", "[".repeat(n), "]".repeat(n)),
            format!("a: {}1{}", "{a: ".repeat(n), "}".repeat(n)),
            format!("a: {}1{}", "{a: ".repeat(n), " @x ~0.5}".repeat(n)),
            format!("runes: {}1{}", "[{a: ".repeat(n / 2), "}]".repeat(n / 2)),
        ] {
            // An overflow aborts the whole test run.
            std::thread::Builder::new()
                .stack_size(crate::http::STACK)
                .spawn(move || drop(order_to_ops(&deep)))
                .unwrap()
                .join()
                .unwrap();
        }
    }

    #[test]
    fn reads_config() {
        let mut cfg = Config::new(".");
        apply_config(&mut cfg, "max_hits: 7\nskip_dirs: [\"vendor\"]\n").unwrap();
        assert_eq!(cfg.max_hits, 7);
        assert_eq!(cfg.skip_dirs, vec!["vendor".to_string()]);
        assert!(apply_config(&mut cfg, "max_hitz: 7\n").is_err());
    }
}
