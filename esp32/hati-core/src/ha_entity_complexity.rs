//! A provisional structural limit for experimental entity JSON.
#[cfg(test)]
use serde_json::Value;

/// Counts object/array openings, colons and commas outside JSON strings.
pub const MAX_JSON_STRUCTURE: usize = 4096;

pub(crate) fn message_within_limit(data: &[u8]) -> bool {
    let mut count = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for &byte in data {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else if byte == b'"' {
            in_string = true;
        } else if matches!(byte, b'{' | b'[' | b':' | b',') {
            count += 1;
            if count > MAX_JSON_STRUCTURE {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
pub(crate) fn value_structure(value: &Value) -> Option<usize> {
    fn count(value: &Value, total: &mut usize) -> Option<()> {
        match value {
            Value::Array(values) => {
                let structure = 1usize.checked_add(values.len().saturating_sub(1))?;
                *total = total.checked_add(structure)?;
                if *total > MAX_JSON_STRUCTURE {
                    return None;
                }
                for value in values {
                    count(value, total)?;
                }
            }
            Value::Object(values) => {
                let structure = 1usize.checked_add(values.len())?.checked_add(values.len().saturating_sub(1))?;
                *total = total.checked_add(structure)?;
                if *total > MAX_JSON_STRUCTURE {
                    return None;
                }
                for value in values.values() {
                    count(value, total)?;
                }
            }
            _ => {}
        }
        Some(())
    }

    let mut total = 0;
    count(value, &mut total)?;
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, string::String};

    #[test]
    fn structural_limit_counts_only_json_punctuation_outside_strings() {
        let value: Value = serde_json::from_str(r#"{"a":[1,{"b":2}],"x":",:{[\\\""}"#).unwrap();
        assert_eq!(value_structure(&value), Some(8));
        let text = format!(r#"{{"text":"{}"}}"#, ",:{[".repeat(MAX_JSON_STRUCTURE));
        assert!(message_within_limit(text.as_bytes()));
        assert!(serde_json::from_str::<Value>(&text).is_ok());

        let exact = format!("[{}0]", "0,".repeat(MAX_JSON_STRUCTURE - 1));
        let too_many = format!("[{}0]", "0,".repeat(MAX_JSON_STRUCTURE));
        assert!(message_within_limit(exact.as_bytes()));
        assert!(!message_within_limit(too_many.as_bytes()));
        assert_eq!(value_structure(&serde_json::from_str::<Value>(&exact).unwrap()), Some(MAX_JSON_STRUCTURE));
        assert_eq!(value_structure(&serde_json::from_str::<Value>(&too_many).unwrap()), None);
        assert!(message_within_limit(String::from(r#"{"escaped":"\\\",:{["}"#).as_bytes()));
    }
}
