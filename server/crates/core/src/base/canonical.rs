//! Contractual compact JSON. Float formatting is specified independently of language.
use crate::{Error, Result};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
mod value;

pub fn to_string<T: Serialize + ?Sized>(value: &T) -> Result<String> {
    let value = value::to_value(value)?;
    let mut output = String::new();
    encode(&value, &mut output)?;
    Ok(output)
}

fn encode(value: &Value, out: &mut String) -> Result<()> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(v) => out.push_str(if *v { "true" } else { "false" }),
        Value::String(v) => out
            .push_str(&serde_json::to_string(v).map_err(|_| Error::invalid("Invalid JSON text."))?),
        Value::Number(v) => {
            let raw = v.to_string();
            if raw.contains(['.', 'e', 'E']) {
                let float = raw
                    .parse::<f64>()
                    .map_err(|_| Error::invalid("Invalid JSON number."))?;
                if !float.is_finite() {
                    return Err(Error::invalid("Nonfinite JSON numbers are forbidden."));
                }
                out.push_str(&canonical_float(float));
            } else if raw == "-0" {
                out.push('0');
            } else {
                out.push_str(&raw);
            }
        }
        Value::Array(values) => {
            out.push('[');
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                encode(value, out)?;
            }
            out.push(']');
        }
        Value::Object(values) => {
            out.push('{');
            let mut keys = values.keys().collect::<Vec<_>>();
            keys.sort();
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(
                    &serde_json::to_string(key).map_err(|_| Error::invalid("Invalid JSON key."))?,
                );
                out.push(':');
                encode(&values[key], out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

fn canonical_float(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0"
        } else {
            "0.0"
        }
        .to_owned();
    }
    // The standard formatter supplies shortest round-trip digits; only layout and
    // exponent padding differ in the established wire contract.
    let raw = value.abs().to_string();
    let (mantissa, exponent) = raw
        .split_once(['e', 'E'])
        .map_or((raw.as_str(), 0), |(m, e)| {
            (m, e.parse::<i32>().unwrap_or(0))
        });
    let decimal = mantissa.find('.').unwrap_or(mantissa.len()) as i32;
    let digits = mantissa.replace('.', "");
    let leading = digits.bytes().take_while(|b| *b == b'0').count();
    let significant = digits[leading..].trim_end_matches('0');
    let decimal_exponent = exponent + decimal - leading as i32 - 1;
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if !(-4..16).contains(&decimal_exponent) {
        let fraction = if significant.len() > 1 {
            format!(".{}", &significant[1..])
        } else {
            String::new()
        };
        let exponent_sign = if decimal_exponent < 0 { '-' } else { '+' };
        format!(
            "{sign}{}{fraction}e{exponent_sign}{:02}",
            &significant[..1],
            decimal_exponent.abs()
        )
    } else {
        let point = decimal_exponent + 1;
        if point <= 0 {
            format!("{sign}0.{}{}", "0".repeat((-point) as usize), significant)
        } else if point as usize >= significant.len() {
            format!(
                "{sign}{}{}.0",
                significant,
                "0".repeat(point as usize - significant.len())
            )
        } else {
            format!(
                "{sign}{}.{}",
                &significant[..point as usize],
                &significant[point as usize..]
            )
        }
    }
}

pub fn sha256<T: Serialize + ?Sized>(value: &T) -> Result<String> {
    Ok(hex::encode(Sha256::digest(to_string(value)?.as_bytes())))
}

pub fn request_digest<T: Serialize + ?Sized>(operation: &str, value: &T) -> Result<Vec<u8>> {
    let request = value::to_value(value)?;
    let document = serde_json::json!({"operation":operation,"request":request});
    Ok(Sha256::digest(to_string(&document)?.as_bytes()).to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn nonfinite_typed_values_cannot_alias_null_at_any_depth() {
        #[derive(Serialize)]
        struct Nested {
            scores: Vec<Option<f64>>,
        }
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(to_string(&invalid).is_err());
            let nested = Nested {
                scores: vec![Some(1.0), Some(invalid)],
            };
            assert!(to_string(&nested).is_err());
            assert!(request_digest("fixture", &nested).is_err());
        }
        assert!(to_string(&[f32::INFINITY]).is_err());
        assert_eq!(
            to_string(&Nested {
                scores: vec![None, Some(-0.0)]
            })
            .expect("finite"),
            "{\"scores\":[null,-0.0]}"
        );
        let large: Value =
            serde_json::from_str("1234567890123456789012345678901234567890").expect("integer");
        assert_eq!(
            to_string(&large).expect("precision"),
            "1234567890123456789012345678901234567890"
        );
    }
    #[test]
    fn contractual_float_and_unicode_vectors() {
        for (value, expected) in [
            (1e-7, "1e-07"),
            (1e-5, "1e-05"),
            (1e-4, "0.0001"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (-0.0, "-0.0"),
            (1.25, "1.25"),
        ] {
            assert_eq!(to_string(&value).expect("finite vector"), expected);
        }
        assert_eq!(
            sha256(&json!({"value":1e-7})).expect("vector"),
            "aece37dfda4992947222ea73b79996bba4aa181345a1fbb7f8c2b56b3fbd6a44"
        );
        assert_eq!(
            to_string(&json!({"한":"é","a":1})).expect("vector"),
            "{\"a\":1,\"한\":\"é\"}"
        );
        assert_ne!(
            sha256(&json!({"value":1})).expect("integer"),
            sha256(&json!({"value":1.0})).expect("float")
        );
    }
}
