// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//! dk::py: the shared helpers' tests, values checked against `python3.14`, and generated inputs (proptest).

use proptest::prelude::*;
use serde_json::json;

use super::*;

#[test]
fn values_read_as_in_python() {
    assert_eq!(str_of(&json!("Hades")), "Hades");
    assert_eq!(str_of(&json!(null)), "None");
    assert_eq!(str_of(&json!(true)), "True");
    assert_eq!(str_of(&json!(1e16)), "1e+16");
    assert_eq!(
        str_of(&json!(["a", 1, {"b": false}])),
        "['a', 1, {'b': False}]"
    );
    assert_eq!(str_of(&json!([1, "a", 2.5, true])), "[1, 'a', 2.5, True]");
    assert_eq!(str_of(&json!({"a": 1.0})), "{'a': 1.0}");
    assert!(!truthy(&json!(0.0)) && truthy(&json!([0])) && !truthy(&json!({})));
    assert!(!truthy(&json!(-0.0)) && truthy(&json!(0.1)));
}

#[test]
fn str_matches_python() {
    // python3.14: str(json.loads(text))
    let text = r#"[1, 2.5, 1e16, 1e-5, -0.0, 1e22, 123456789.125, null, true, "it's", "a\"b'c", "\u0000\t"]"#;
    let value: Value = serde_json::from_str(text).unwrap();
    let python = r#"[1, 2.5, 1e+16, 1e-05, -0.0, 1e+22, 123456789.125, None, True, "it's", 'a"b\'c', '\x00\t']"#;
    assert_eq!(str_of(&value), python);
    assert_eq!(str_of(&json!({"k": {"x": []}})), "{'k': {'x': []}}");
}

#[test]
fn plain_str_keeps_nul_markers_as_text() {
    assert_eq!(str_of(&json!("\0inf")), "\0inf");
    assert_eq!(str_of(&json!(["\0inf"])), "['\\x00inf']");
}

#[test]
fn text_as_python() {
    assert_eq!(strip("\x1f \t x y\u{3000}\n"), "x y");
    assert_eq!(strip("\u{3000} a b\u{85}\n"), "a b");
    assert_eq!(strip("\x1f a \n"), "a");
    assert_eq!(head("zażółć", 3), "zaż");
    assert_eq!(head("żółw", 2), "żó");
    assert_eq!(head("ab", 5), "ab");
    assert_eq!(
        splitlines("a\r\nb\rc\n\nd\x1ce"),
        ["a", "b", "c", "", "d", "e"]
    );
    assert_eq!(
        splitlines("a\r\nb\rc\x0bd\n\ne\n"),
        ["a", "b", "c", "d", "", "e"]
    );
    assert_eq!(
        splitlines("a\r\nb\rc\n\nd\u{2028}"),
        ["a", "b", "c", "", "d"]
    );
    assert_eq!(splitlines("a\n"), ["a"]);
    assert!(splitlines("").is_empty());
}

#[test]
fn text_matches_python() {
    // python3.14: s.splitlines(), s.strip()
    assert_eq!(splitlines("x\u{85}y\u{2028}z\r\n"), ["x", "y", "z"]);
    assert_eq!(
        splitlines("\x0b\x0c\x1c\x1d\x1e\x1f"),
        ["", "", "", "", "", "\x1f"]
    );
    assert_eq!(splitlines("a\r\rb\n\r\n"), ["a", "", "b", ""]);
    assert_eq!(strip("x\u{85}y\u{2028}z\r\n"), "x\u{85}y\u{2028}z");
    assert_eq!(strip("\x0b\x0c\x1c\x1d\x1e\x1f"), "");
    assert_eq!(strip("\u{3000}\u{a0} a\u{200b} \u{2029}"), "a\u{200b}");
}

#[test]
fn space_is_what_the_older_ports_used() {
    // FSR4Injector and DeckyReshade had `char::is_whitespace` plus 0x1C-0x1F: the same set, for every character
    let older = |c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c);
    for c in (0..=0x10ffff).filter_map(char::from_u32) {
        assert_eq!(is_space(c), older(c), "U+{:04X}", c as u32);
    }
}

proptest! {
    #[test]
    fn splitlines_drops_only_line_breaks(text in "(\\PC|[\\r\\n\\x0b\\x0c\\x1c-\\x1e\\u{85}\\u{2028}\\u{2029}]){0,24}") {
        let lines = splitlines(&text);
        prop_assert!(lines.iter().all(|l| !l.contains(breaks)));
        let kept: String = text.chars().filter(|c| !breaks(*c)).collect();
        prop_assert_eq!(lines.concat(), kept);
    }

    #[test]
    fn strip_and_head_cut_where_python_does(text in "(\\PC|\\s|[\\x1c-\\x1f]){0,24}", n in 0usize..30) {
        let s = strip(&text);
        prop_assert!(text.contains(s));
        prop_assert!(!s.starts_with(is_space) && !s.ends_with(is_space));
        let h = head(&text, n);
        prop_assert!(text.starts_with(h));
        prop_assert_eq!(h.chars().count(), n.min(text.chars().count()));
    }
}
