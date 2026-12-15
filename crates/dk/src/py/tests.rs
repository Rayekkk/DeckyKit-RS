// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//! dk::py: the ports' own tests, values checked against `python3.14`, and generated inputs (proptest).

use proptest::prelude::*;
use serde_json::json;

use super::unicode_tables::{CASEFOLD, SPACE};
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
    assert_eq!(
        repr(&json!({"a": [1, 2.5, null, true, "x"]})),
        "{'a': [1, 2.5, None, True, 'x']}"
    );
    assert!(!truthy(&json!(0.0)) && truthy(&json!([0])) && !truthy(&json!({})));
    assert!(!truthy(&json!(-0.0)) && truthy(&json!(0.1)));
    assert_eq!(type_name(&json!(1.0)), "float");
    assert_eq!(key(&json!(true)).unwrap(), Some("1".into()));
    assert_eq!(key(&json!(70.0)).unwrap(), Some("70".into()));
    assert_eq!(key(&json!(70.5)).unwrap(), None);
    assert_eq!(key(&json!("70")).unwrap(), None);
    assert_eq!(key(&json!([70])).unwrap_err().name(), "TypeError");
    assert_eq!(
        key(&json!({})).unwrap_err().message(),
        "unhashable type: 'dict'"
    );
}

#[test]
fn str_and_repr_match_python() {
    // python3.14: str(json.loads(text))
    let text = r#"[1, 2.5, 1e16, 1e-5, -0.0, 1e22, 123456789.125, null, true, "it's", "a\"b'c", "\u0000\t"]"#;
    let value: Value = serde_json::from_str(text).unwrap();
    let python = r#"[1, 2.5, 1e+16, 1e-05, -0.0, 1e+22, 123456789.125, None, True, "it's", 'a"b\'c', '\x00\t']"#;
    assert_eq!(str_of(&value), python);
    assert_eq!(str_of_marked(&value), python);
    assert_eq!(str_of(&json!({"k": {"x": []}})), "{'k': {'x': []}}");
}

#[test]
fn markers_read_as_python_floats_only_when_asked() {
    let value = json::loads("[1e999, -Infinity, NaN]").unwrap();
    assert_eq!(str_of_marked(&value), "[inf, -inf, nan]");
    assert_eq!(repr_marked(&value), "[inf, -inf, nan]");
    assert_eq!(str_of_marked(&json::loads("1e999").unwrap()), "inf");
    // a text that merely holds a NUL, as Python sees it
    assert_eq!(str_of(&json!("\0inf")), "\0inf");
    assert_eq!(repr(&json!(["\0inf"])), "['\\x00inf']");
}

#[test]
fn equality_as_python() {
    for eq in [eq, eq_as_floats] {
        assert!(eq(&json!(1), &json!(1.0)) && eq(&json!(true), &json!(1)));
        assert!(eq(&json!(2.0), &json!(2)) && !eq(&json!(""), &json!(0)));
        assert!(eq(
            &json!({"a": 1, "b": [2.0]}),
            &json!({"b": [2], "a": 1.0})
        ));
        assert!(eq(&json!({"a": [1]}), &json!({"a": [1.0]})));
        assert!(!eq(&json!("1"), &json!(1)) && !eq(&json!(null), &json!(false)));
        assert!(!eq(&json!(null), &json!(0)) && eq(&json!(null), &json!(null)));
        assert!(!eq(&json!([]), &json!({})));
    }
    // python3.14: 9007199254740993 == 9007199254740992 is False; DeckyReshade's port says True
    let (a, b) = (
        json!(9_007_199_254_740_993_i64),
        json!(9_007_199_254_740_992_i64),
    );
    assert!(!eq(&a, &b));
    assert!(eq_as_floats(&a, &b));
    let (a, b) = (json!(u64::MAX), json!(u64::MAX - 1));
    assert!(!eq(&a, &b) && eq_as_floats(&a, &b));
}

#[test]
fn text_as_python() {
    assert_eq!(strip("\x1f \t x y\u{3000}\n"), "x y");
    assert_eq!(strip("\u{3000} a b\u{85}\n"), "a b");
    assert_eq!(strip("\x1f a \n"), "a");
    assert_eq!(casefold("Straße ΣΑΣ"), "strasse σασ");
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
    assert_eq!(lines(b"a\r\nb\rc\n\xff"), ["a", "b", "c", "\u{fffd}"]);
    assert!(lines(b"").is_empty());
    assert_eq!(lines(b"\n\n"), ["", ""]);
}

#[test]
fn text_matches_python() {
    // python3.14: s.splitlines(), s.strip(), s.casefold()
    assert_eq!(splitlines("x\u{85}y\u{2028}z\r\n"), ["x", "y", "z"]);
    assert_eq!(
        splitlines("\x0b\x0c\x1c\x1d\x1e\x1f"),
        ["", "", "", "", "", "\x1f"]
    );
    assert_eq!(splitlines("a\r\rb\n\r\n"), ["a", "", "b", ""]);
    assert_eq!(strip("x\u{85}y\u{2028}z\r\n"), "x\u{85}y\u{2028}z");
    assert_eq!(strip("\x0b\x0c\x1c\x1d\x1e\x1f"), "");
    assert_eq!(strip("\u{3000}\u{a0} a\u{200b} \u{2029}"), "a\u{200b}");
    assert_eq!(
        casefold("\u{1c5}ungla \u{130}stanbul \u{fb03}"),
        "\u{1c6}ungla i\u{307}stanbul ffi"
    );
    assert_eq!(
        casefold("\u{3a3}\u{391}\u{3a3} \u{df} \u{1e9e} \u{1c4}"),
        "\u{3c3}\u{3b1}\u{3c3} ss ss \u{1c6}"
    );
    assert_eq!(casefold("\u{1e900}\u{1e9e}"), "\u{1e922}ss");
}

#[test]
fn isclose_as_python() {
    assert!(isclose(1.0, 1.00001, 0.0001, 0.00001) && !isclose(1.0, 1.1, 0.0001, 0.00001));
    assert!(isclose(0.0, 0.000001, 0.0001, 0.00001) && !isclose(f64::INFINITY, 1.0, 0.1, 0.1));
    // python3.14: math.isclose(a, b, rel_tol=..., abs_tol=...)
    assert!(isclose(1.0, 1.0001, 1e-4, 0.0));
    assert!(!isclose(0.0, 1e-10, 1e-9, 0.0));
    assert!(!isclose(1e308, -1e308, 1.0, 0.0));
    assert!(isclose(100.0, 101.0, 0.0, 1.0));
    assert!(isclose(f64::INFINITY, f64::INFINITY, 0.0, 0.0));
}

#[test]
fn space_is_what_the_older_ports_used() {
    // FSR4Injector and DeckyReshade had `char::is_whitespace` plus 0x1C-0x1F: the same set, for every character
    let older = |c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c);
    for c in (0..=0x10ffff).filter_map(char::from_u32) {
        assert_eq!(is_space(c), older(c), "U+{:04X}", c as u32);
    }
}

#[test]
fn tables_are_sorted_ranges() {
    use super::unicode_tables::{BLANK_MARKS, CONTROL_FORMAT, DISGUISING, MARKS};
    for table in [DISGUISING, CONTROL_FORMAT, BLANK_MARKS, MARKS, SPACE] {
        assert!(table.iter().all(|(a, b)| a <= b));
        assert!(table.windows(2).all(|w| w[0].1 + 1 < w[1].0));
    }
    assert!(CASEFOLD.windows(2).all(|w| w[0].0 < w[1].0));
    assert!(within(DISGUISING, '\u{200b}') && within(DISGUISING, '\u{e000}'));
    assert!(within(DISGUISING, '\u{378}') && !within(DISGUISING, 'a'));
    assert!(within(BLANK_MARKS, '\u{301}') && within(BLANK_MARKS, ' '));
    assert!(within(MARKS, '\u{903}') && !within(BLANK_MARKS, '\u{903}'));
    assert!(within(CONTROL_FORMAT, '\u{ad}') && !within(CONTROL_FORMAT, '\u{2028}'));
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
    fn lines_never_hold_a_line_end(data in prop::collection::vec(any::<u8>(), 0..48)) {
        prop_assert!(lines(&data).iter().all(|l| !l.contains(['\r', '\n'])));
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

    #[test]
    fn casefold_is_stable(text in "\\PC{0,24}") {
        // python3.14: c.casefold().casefold() == c.casefold() for every character
        let folded = casefold(&text);
        prop_assert_eq!(casefold(&folded), folded);
    }

    #[test]
    fn values_never_panic_and_equal_themselves(text in "[\\[\\]{}\":,0-9eE.+\\-a-zA-Z ]{0,32}") {
        if let Ok(value) = json::loads(&text) {
            let _ = (str_of(&value), str_of_marked(&value), truthy(&value), key(&value));
            // a marked NaN equals itself here as text; Python's nan does not
            prop_assert!(eq(&value, &value) && eq_as_floats(&value, &value));
        }
    }

    #[test]
    fn the_two_equalities_agree_below_2_pow_53(a in -(1i64 << 53)..(1i64 << 53), b in -(1i64 << 53)..(1i64 << 53)) {
        let (a, b) = (json!([a]), json!([b]));
        prop_assert_eq!(eq(&a, &b), eq_as_floats(&a, &b));
    }

    #[test]
    fn isclose_is_symmetric(a in any::<f64>(), b in any::<f64>(), rel in 0.0f64..1.0, abs in 0.0f64..1.0) {
        prop_assert_eq!(isclose(a, b, rel, abs), isclose(b, a, rel, abs));
    }
}
