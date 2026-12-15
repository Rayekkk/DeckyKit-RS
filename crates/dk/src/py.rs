// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! What the Python plugins got from Python itself, where an answer or a file shows the result: `str()`, `repr()`,
//! `==` and truthiness of JSON values, dict keys, `str.isspace`/`strip`/`splitlines`/`casefold`, text-mode lines,
//! `math.isclose`, and `json.loads` with its own error texts ([`mod@json`]).
//!
//! Temporary: only for ports that must answer byte for byte like their Python originals. New code should not use it.
//! It is removed once the last port no longer needs it (target: after stage 6 of the DeckyKit 2 plan).
//!
//! Where the ports' copies differed, each behaviour is kept under its own name: [`eq`] and [`eq_as_floats`],
//! [`str_of`]/[`repr`] and [`str_of_marked`]/[`repr_marked`].

pub mod json;
pub mod unicode_tables;

use serde_json::Value;

use crate::Error;
use crate::json::{float_repr, py_repr};
use unicode_tables::{CASEFOLD, SPACE};

/// Whether `c` is in a table of sorted, non-overlapping ranges ([`unicode_tables`]).
pub fn within(table: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    table
        .binary_search_by(|&(a, b)| {
            if b < c {
                std::cmp::Ordering::Less
            } else if a > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// `str(value)` of a JSON value as Python holds it (`repr` inside lists and dicts).
pub fn str_of(value: &Value) -> String {
    str_with(value, false)
}

/// `repr(value)`.
pub fn repr(value: &Value) -> String {
    repr_with(value, false)
}

/// [`str_of`] of a value read by [`json::loads`]: a non-finite float's marker reads `inf`, `-inf` or `nan`.
pub fn str_of_marked(value: &Value) -> String {
    str_with(value, true)
}

/// [`repr`] of a value read by [`json::loads`], markers as in [`str_of_marked`].
pub fn repr_marked(value: &Value) -> String {
    repr_with(value, true)
}

fn marked(s: &str, honour: bool) -> Option<&'static str> {
    if honour { json::non_finite(s) } else { None }
}

fn str_with(value: &Value, honour: bool) -> String {
    match value {
        Value::String(s) => marked(s, honour).map_or_else(|| s.clone(), str::to_owned),
        other => repr_with(other, honour),
    }
}

fn repr_with(value: &Value, honour: bool) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(n) if n.is_f64() => float_repr(n.as_f64().unwrap_or_default()),
        Value::Number(n) => n.to_string(),
        Value::String(s) => marked(s, honour).map_or_else(|| py_repr(s), str::to_owned),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(|v| repr_with(v, honour)).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(map) => {
            let items: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr(k), repr_with(v, honour)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

/// `bool(value)`.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python's type name of a JSON value.
pub fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// `a == b` as Python compares values read from JSON: `True == 1 == 1.0`, dicts in any order, two ints exactly.
pub fn eq(a: &Value, b: &Value) -> bool {
    eq_with(a, b, true)
}

/// [`eq`] with every number compared as a float, so two ints beyond 2**53 that round to the same float are equal
/// (Python says they differ). The DeckyReshade port answers so; keep it there until that port drops it.
pub fn eq_as_floats(a: &Value, b: &Value) -> bool {
    eq_with(a, b, false)
}

fn eq_with(a: &Value, b: &Value, exact: bool) -> bool {
    let numeric = |v: &Value| match v {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Number(n) => n.as_f64(),
        _ => None,
    };
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| eq_with(p, q, exact))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| eq_with(v, w, exact)))
        }
        (Value::Bool(_) | Value::Number(_), Value::Bool(_) | Value::Number(_)) => {
            let (x, y) = (numeric(a), numeric(b));
            if !exact {
                return x == y;
            }
            // an int and a float beyond 2**53 still compare as floats; no port reads such numbers
            match (a.as_i64(), b.as_i64()) {
                (Some(i), Some(j)) => i == j,
                _ => match (a.as_u64(), b.as_u64()) {
                    (Some(i), Some(j)) => i == j,
                    _ => x == y,
                },
            }
        }
        _ => a == b,
    }
}

/// A dict key: `Some(n)` for a value equal to the integer `n` (an int, a bool, a whole float), `None` for one that
/// equals no integer key, `TypeError` for a list or dict.
pub fn key(value: &Value) -> Result<Option<String>, Error> {
    Ok(match value {
        Value::Bool(b) => Some(u8::from(*b).to_string()),
        Value::Number(n) if !n.is_f64() => Some(n.to_string()),
        Value::Number(n) => n
            .as_f64()
            .filter(|f| f.fract() == 0.0 && f.abs() < 1e18)
            .map(|f| (f as i64).to_string()),
        Value::Array(_) | Value::Object(_) => {
            return Err(Error::new(
                "TypeError",
                format!("unhashable type: '{}'", type_name(value)),
            ));
        }
        _ => None,
    })
}

/// `c.isspace()`.
pub fn is_space(c: char) -> bool {
    within(SPACE, c)
}

/// `text.strip()`.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text[:n]` (by characters, as Python counts).
pub fn head(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        Some((i, _)) => &text[..i],
        None => text,
    }
}

/// `text.casefold()`.
pub fn casefold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match CASEFOLD.binary_search_by_key(&(c as u32), |&(k, _)| k) {
            Ok(i) => out.push_str(CASEFOLD[i].1),
            Err(_) => out.push(c),
        }
    }
    out
}

/// A line break for `str.splitlines()`.
fn breaks(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r'
            | '\x0b'
            | '\x0c'
            | '\x1c'
            | '\x1d'
            | '\x1e'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// `text.splitlines()`: every line break Python knows, each line without it.
pub fn splitlines(text: &str) -> Vec<&str> {
    let mut lines = vec![];
    let (mut start, mut chars) = (0, text.char_indices().peekable());
    while let Some((at, c)) = chars.next() {
        if breaks(c) {
            lines.push(&text[start..at]);
            start = at + c.len_utf8();
            if c == '\r' && chars.peek().is_some_and(|&(_, n)| n == '\n') {
                chars.next();
                start += 1;
            }
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// The lines of a text file read in Python's text mode (universal newlines, undecodable bytes replaced), each
/// without its line end.
pub fn lines(data: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(data)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// `math.isclose(a, b, rel_tol=rel, abs_tol=abs)`.
pub fn isclose(a: f64, b: f64, rel: f64, abs: f64) -> bool {
    if a == b {
        return true;
    }
    if a.is_infinite() || b.is_infinite() {
        return false;
    }
    let diff = (b - a).abs();
    diff <= (rel * b).abs() || diff <= (rel * a).abs() || diff <= abs
}

#[cfg(test)]
mod tests;
