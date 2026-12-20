use super::*;
use alloc::{format, string::ToString};
use serde_json::Value as SerdeValue;

fn assert_matches(value: &Value, expected: &SerdeValue) {
    match (value, expected) {
        (Value::Null, SerdeValue::Null) => {}
        (Value::Bool(left), SerdeValue::Bool(right)) => assert_eq!(left, right),
        (Value::Number(left), SerdeValue::Number(right)) => {
            assert_eq!(left.as_i64(), right.as_i64());
            assert_eq!(left.as_u64(), right.as_u64());
            assert_eq!(left.as_f64(), right.as_f64());
        }
        (Value::String(left), SerdeValue::String(right)) => assert_eq!(left, right),
        (Value::Array(left), SerdeValue::Array(right)) => {
            assert_eq!(left.len(), right.len());
            for (left, right) in left.iter().zip(right) {
                assert_matches(left, right);
            }
        }
        (Value::Object(left), SerdeValue::Object(right)) => {
            assert_eq!(left.len(), right.len());
            for (key, value) in left {
                assert_matches(value, &right[key]);
            }
        }
        _ => panic!("custom bounded JSON value differs from serde_json"),
    }
}

#[test]
fn fallible_parser_matches_json_values_and_duplicate_key_semantics() {
    for data in [
        r#"{"state":"on","attributes":{"unicode":"snowman \u2603 \ud83d\ude00","bool":true,"null":null,"num":-2,"fraction":1.25e2,"duplicate":1,"duplicate":2}}"#,
        r#"{"deep":[{"temperature":{"1h":2.5,"3h":"4.0"}},{"rgb":[1,2,3]}],"text":"line\nbreak \"quoted\""}"#,
        r#"{"large":18446744073709551616,"tiny":1e-300,"negative_zero":-0}"#,
        r#"{"escaped key \u2603":{"x":[{},[]]}}"#,
    ] {
        let value = from_slice(data.as_bytes()).unwrap();
        let expected = serde_json::from_str::<SerdeValue>(data).unwrap();
        assert_matches(&value, &expected);
        assert_eq!(
            value.serialized_len().unwrap(),
            expected.to_string().len(),
            "{data}; parsed={value:?}; expected={expected}",
        );
    }
}

#[test]
fn malformed_numbers_and_strings_are_rejected() {
    for data in [
        "[01]",
        "[1.]",
        "[1e]",
        "[--1]",
        r#"{"x":"\ud800"}"#,
        r#"{"x":"\udc00"}"#,
        r#"{"x":"\ud800\u0041"}"#,
        r#"{"x":"bad\q"}"#,
        r#"{"x":1,}"#,
        "[1,]",
    ] {
        assert_eq!(from_slice(data.as_bytes()), Err(Error::Invalid), "{data}");
    }
}

#[test]
fn nesting_is_bounded_and_structure_limit_is_enforced() {
    let at_limit = format!("{}0{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
    assert!(from_slice(at_limit.as_bytes()).is_ok());
    let too_deep = format!("{}0{}", "[".repeat(MAX_DEPTH + 1), "]".repeat(MAX_DEPTH + 1));
    assert_eq!(from_slice(too_deep.as_bytes()), Err(Error::TooLarge));

    let too_wide = format!("[{}0]", "0,".repeat(crate::ha_entity_complexity::MAX_JSON_STRUCTURE));
    assert_eq!(from_slice(too_wide.as_bytes()), Err(Error::TooLarge));
}
