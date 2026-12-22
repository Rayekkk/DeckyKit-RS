// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! A method's arguments as the types it works with: `(String, bool)` for the panel's `["a", true]`, with defaults for the
//! ones the panel leaves out. A wrong number or type is one error, [`BAD_ARGUMENTS`].
//!
//! Deliberately not here: checking the values themselves (a range, a known name): the method does that and refuses with
//! a text for the user.

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::Error;

/// The name of the error for a wrong number or type of arguments. Its text says which argument, never its value.
pub const BAD_ARGUMENTS: &str = "BadArguments";

/// The arguments of a method: a tuple of anything `serde` reads (`()`, `(bool,)`, `(String, Option<u32>)`, a struct with
/// `Deserialize` in it). `[Value; N]` and `Vec<Value>` take them as they came.
pub trait Args: Sized {
    /// Whether this holds `count` arguments.
    fn fits(count: usize) -> bool;

    /// Reads all the arguments.
    fn read(values: Vec<Value>) -> Result<Self, Error>;
}

impl Args for Vec<Value> {
    fn fits(_count: usize) -> bool {
        true
    }

    fn read(values: Vec<Value>) -> Result<Self, Error> {
        Ok(values)
    }
}

impl<const N: usize> Args for [Value; N] {
    fn fits(count: usize) -> bool {
        count == N
    }

    fn read(values: Vec<Value>) -> Result<Self, Error> {
        values
            .try_into()
            .map_err(|values: Vec<Value>| wrong_count(N, N, values.len()))
    }
}

impl Args for () {
    fn fits(count: usize) -> bool {
        count == 0
    }

    fn read(values: Vec<Value>) -> Result<Self, Error> {
        <[Value; 0]>::read(values).map(|[]| ())
    }
}

macro_rules! tuple {
    ($count:literal: $($name:ident)*) => {
        impl<$($name: DeserializeOwned),*> Args for ($($name,)*) {
            fn fits(count: usize) -> bool {
                count == $count
            }

            fn read(values: Vec<Value>) -> Result<Self, Error> {
                let mut values = (1..).zip(<[Value; $count]>::read(values)?);
                Ok(($(one::<$name>(values.next())?,)*))
            }
        }
    };
}
tuple!(1: A);
tuple!(2: A B);
tuple!(3: A B C);
tuple!(4: A B C D);
tuple!(5: A B C D E);
tuple!(6: A B C D E F);
tuple!(7: A B C D E F G);

/// serde's own text is left out: it quotes the value, which may be private.
fn one<T: DeserializeOwned>(argument: Option<(u32, Value)>) -> Result<T, Error> {
    let (place, value) = argument.expect("counted by the array");
    serde_json::from_value(value)
        .map_err(|_| Error::new(BAD_ARGUMENTS, format!("argument {place} has a wrong type")))
}

/// The arguments `args` of a method that takes `required` and then `optional` (name, default) ones.
///
/// ```
/// use dk::{args, json};
///
/// let (path, times): (String, u32) = args::bind(vec![json!("a")], &["path"], &[("times", json!(1))]).unwrap();
/// assert_eq!((path.as_str(), times), ("a", 1));
/// ```
pub fn bind<A: Args>(
    mut args: Vec<Value>,
    required: &[&str],
    optional: &[(&str, Value)],
) -> Result<A, Error> {
    let (given, most) = (args.len(), required.len() + optional.len());
    if given < required.len() || given > most {
        return Err(wrong_count(required.len(), most, given));
    }
    let defaults = &optional[given - required.len()..];
    args.extend(defaults.iter().map(|(_, value)| value.clone()));
    A::read(args)
}

fn wrong_count(least: usize, most: usize, given: usize) -> Error {
    let wanted = match least == most {
        true => least.to_string(),
        false => format!("{least} to {most}"),
    };
    Error::new(
        BAD_ARGUMENTS,
        format!("the number of arguments is {given}, not {wanted}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn refused<A: Args>(args: Value, required: &[&str], optional: &[(&str, Value)]) -> String {
        let args = args.as_array().unwrap().clone();
        let e = bind::<A>(args, required, optional).err().expect("refused");
        assert_eq!((e.name(), e.is_refusal()), (BAD_ARGUMENTS, false));
        e.message().to_owned()
    }

    #[test]
    fn defaults_fill_what_the_panel_leaves_out() {
        type Typed = (String, i64, Option<bool>);
        let optional = [("b", json!(1)), ("c", json!(null))];
        let typed = |args| bind::<Typed>(args, &["a"], &optional).unwrap();
        assert_eq!(typed(vec![json!("x")]), ("x".into(), 1, None));
        assert_eq!(typed(vec![json!("x"), json!(5)]), ("x".into(), 5, None));
        let all = vec![json!("x"), json!(5), json!(true)];
        assert_eq!(typed(all), ("x".into(), 5, Some(true)));
        bind::<()>(vec![], &[], &[]).unwrap();
    }

    #[test]
    fn values_are_taken_as_they_came() {
        let optional = [("b", json!(1))];
        let raw: [Value; 2] = bind(vec![json!("x")], &["a"], &optional).unwrap();
        assert_eq!(raw, [json!("x"), json!(1)]);
        let raw: Vec<Value> = bind(vec![json!("x")], &["a"], &optional).unwrap();
        assert_eq!(raw, [json!("x"), json!(1)]);
    }

    #[test]
    fn a_wrong_count_is_refused() {
        assert_eq!(
            refused::<(bool,)>(json!([]), &["a"], &[]),
            "the number of arguments is 0, not 1"
        );
        assert_eq!(
            refused::<()>(json!([1]), &[], &[]),
            "the number of arguments is 1, not 0"
        );
        assert_eq!(
            refused::<()>(json!([1]), &["a"], &[]),
            "the number of arguments is 1, not 0",
            "one that the method does not take"
        );
        let optional = [("b", json!(1))];
        for args in [json!([]), json!([1, 2, 3])] {
            let given = args.as_array().unwrap().len();
            assert_eq!(
                refused::<[Value; 2]>(args, &["a"], &optional),
                format!("the number of arguments is {given}, not 1 to 2")
            );
        }
    }

    #[test]
    fn a_wrong_type_is_refused_without_its_value() {
        let second = "argument 2 has a wrong type";
        for value in [json!("token123"), json!(1), json!(null), json!([true])] {
            let args = json!(["x", value]);
            assert_eq!(refused::<(String, bool)>(args, &["a", "b"], &[]), second);
        }
        for value in [json!(1.5), json!(-1), json!(256), json!("1"), json!(true)] {
            let args = json!([value]);
            assert_eq!(
                refused::<(u8,)>(args, &["a"], &[]),
                "argument 1 has a wrong type"
            );
        }
        // a default is read like a value of the panel
        let optional = [("b", json!("yes"))];
        assert_eq!(
            refused::<(String, bool)>(json!(["x"]), &["a"], &optional),
            second
        );
    }

    /// Every size of tuple keeps the order.
    #[test]
    fn tuples_up_to_seven() {
        let args = |n: u8| (1..=n).map(|i| json!(i)).collect::<Vec<_>>();
        type T = u8;
        assert_eq!(<(T,)>::read(args(1)).unwrap(), (1,));
        assert_eq!(<(T, T)>::read(args(2)).unwrap(), (1, 2));
        assert_eq!(<(T, T, T)>::read(args(3)).unwrap(), (1, 2, 3));
        assert_eq!(<(T, T, T, T)>::read(args(4)).unwrap(), (1, 2, 3, 4));
        assert_eq!(<(T, T, T, T, T)>::read(args(5)).unwrap(), (1, 2, 3, 4, 5));
        assert_eq!(
            <(T, T, T, T, T, T)>::read(args(6)).unwrap(),
            (1, 2, 3, 4, 5, 6)
        );
        assert_eq!(
            <(T, T, T, T, T, T, T)>::read(args(7)).unwrap(),
            (1, 2, 3, 4, 5, 6, 7)
        );
        for n in 0..9 {
            assert_eq!(<(T, T, T, T, T, T, T)>::fits(n), n == 7);
            assert_eq!(<()>::fits(n), n == 0);
            assert_eq!(<[Value; 3]>::fits(n), n == 3);
        }
    }
}
