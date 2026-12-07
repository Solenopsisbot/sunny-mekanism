// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! JSON/serde helpers porting `mekanism.api.codec.DependentMapCodec` and `mekanism.api.SerializerHelper`.
//!
//! Mojang's DFU `Codec` / `MapCodec` / `RecordCodecBuilder` map onto `serde` / `serde_json` and
//! `mod_api::Wire` (or `mod_api::DatapackFieldKind::Dispatch` for datapack schemas).

use serde::Serialize;
use serde_json::{Map, Value};
use std::fmt;

/// Error returned by [`decode_dependent_field`] and [`SerializerHelper`](self) validation helpers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecError(pub String);

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CodecError {}

/// Decodes a field `field_name` from `input` whose parser depends on a sibling dependency decoded
/// from the same map (port of `DependentMapCodec#decode`).
pub fn decode_dependent_field<E, D>(
    input: &Map<String, Value>,
    field_name: &str,
    decode_dependency: impl FnOnce(&Map<String, Value>) -> Result<D, CodecError>,
    decode_element: impl FnOnce(D, &Value) -> Result<E, CodecError>,
) -> Result<E, CodecError> {
    let value = input
        .get(field_name)
        .ok_or_else(|| CodecError(format!("No key {field_name} in {input:?}")))?;
    let dependency = decode_dependency(input)?;
    decode_element(dependency, value)
}

/// Encodes `element` and its derived dependency into `output` (port of `DependentMapCodec#encode`).
pub fn encode_dependent_field<E, D>(
    element: &E,
    field_name: &str,
    get_dependency: impl FnOnce(&E) -> D,
    encode_element: impl FnOnce(&D, &E) -> Result<Value, CodecError>,
    encode_dependency: impl FnOnce(&D, &mut Map<String, Value>) -> Result<(), CodecError>,
    output: &mut Map<String, Value>,
) -> Result<(), CodecError> {
    let dependency = get_dependency(element);
    let encoded = encode_element(&dependency, element)?;
    output.insert(field_name.to_owned(), encoded);
    encode_dependency(&dependency, output)
}

/// Validates that `value >= 0.0` (`SerializerHelper.NON_NEGATIVE_DOUBLE`).
pub fn validate_non_negative_f64(value: f64) -> Result<f64, CodecError> {
    if value >= 0.0 {
        Ok(value)
    } else {
        Err(CodecError(format!("Value must be non-negative: {value}")))
    }
}

/// Validates that `value >= 1.0` (`SerializerHelper.ONE_OR_GREATER_DOUBLE`).
pub fn validate_one_or_greater_f64(value: f64) -> Result<f64, CodecError> {
    if value >= 1.0 {
        Ok(value)
    } else {
        Err(CodecError(format!(
            "Value must be greater than or equal to one: {value}"
        )))
    }
}

/// Validates that when `primary` is `Some(_)`, `dependent` is also `Some(_)`
/// (`SerializerHelper.dependentOptionality`).
pub fn validate_dependent_optional<P, T>(
    primary: &Option<P>,
    dependent: Option<T>,
) -> Result<Option<T>, CodecError> {
    if primary.is_some() && dependent.is_none() {
        Err(CodecError("Missing value".to_owned()))
    } else {
        Ok(dependent)
    }
}

/// Validates that at least one of `other` or `dependent` is `Some(_)`
/// (`SerializerHelper.oneRequired`).
pub fn validate_one_required<P, T>(
    other: &Option<P>,
    dependent: Option<T>,
    field_name: &str,
) -> Result<Option<T>, CodecError> {
    if other.is_none() && dependent.is_none() {
        Err(CodecError(format!("{field_name} is required")))
    } else {
        Ok(dependent)
    }
}

/// Encodes `value` to a JSON string, falling back to [`fmt::Display`] on serialization failure
/// (`SerializerHelper.stringify`).
pub fn stringify<T: Serialize + fmt::Display>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| value.to_string())
}

/// Serde adapter enforcing [`validate_non_negative_f64`].
pub mod serde_non_negative_f64 {
    use super::validate_non_negative_f64;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(*value)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        let value = f64::deserialize(deserializer)?;
        validate_non_negative_f64(value).map_err(serde::de::Error::custom)
    }
}

/// Serde adapter enforcing [`validate_one_or_greater_f64`].
pub mod serde_one_or_greater_f64 {
    use super::validate_one_or_greater_f64;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(*value)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        let value = f64::deserialize(deserializer)?;
        validate_one_or_greater_f64(value).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dependent_map_roundtrip() {
        #[derive(Debug, PartialEq)]
        enum Payload {
            Int(i64),
            Text(String),
        }

        let mut map = Map::new();
        encode_dependent_field(
            &Payload::Int(42),
            "value",
            |p| match p {
                Payload::Int(_) => "int",
                Payload::Text(_) => "text",
            },
            |_, p| match p {
                Payload::Int(v) => Ok(json!(v)),
                Payload::Text(s) => Ok(json!(s)),
            },
            |kind, out| {
                out.insert("kind".to_owned(), json!(kind));
                Ok(())
            },
            &mut map,
        )
        .unwrap();

        let decoded = decode_dependent_field(
            &map,
            "value",
            |m| {
                m.get("kind")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| CodecError("missing kind".to_owned()))
            },
            |kind, val| match kind.as_str() {
                "int" => val
                    .as_i64()
                    .map(Payload::Int)
                    .ok_or_else(|| CodecError("expected int".to_owned())),
                "text" => val
                    .as_str()
                    .map(|s| Payload::Text(s.to_owned()))
                    .ok_or_else(|| CodecError("expected string".to_owned())),
                other => Err(CodecError(format!("unknown kind {other}"))),
            },
        )
        .unwrap();
        assert_eq!(decoded, Payload::Int(42));
    }

    #[test]
    fn serializer_helper_validators() {
        assert_eq!(validate_non_negative_f64(0.0), Ok(0.0));
        assert!(validate_non_negative_f64(-0.01).is_err());
        assert_eq!(validate_one_or_greater_f64(1.0), Ok(1.0));
        assert!(validate_one_or_greater_f64(0.99).is_err());

        assert_eq!(
            validate_dependent_optional(&None::<i32>, None::<i32>),
            Ok(None)
        );
        assert!(validate_dependent_optional(&Some(1), None::<i32>).is_err());
        assert_eq!(validate_dependent_optional(&Some(1), Some(2)), Ok(Some(2)));

        assert_eq!(validate_one_required(&Some(1), None::<i32>, "b"), Ok(None));
        assert_eq!(
            validate_one_required(&None::<i32>, Some(2), "b"),
            Ok(Some(2))
        );
        assert_eq!(
            validate_one_required(&None::<i32>, None::<i32>, "b")
                .unwrap_err()
                .to_string(),
            "b is required"
        );
    }
}
