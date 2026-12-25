// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The JSON readers every Mekanism recipe parser shares, and the refusal a malformed recipe
//! reports (`SerializationConstants.java` names, `SerializerHelper.java` validators).
//!
//! Java decodes a recipe through a `MapCodec` built from `RecordCodecBuilder`, which reports a
//! missing or mistyped field through DFU's `DataResult`. Here a recipe's parser reads the same
//! object with the helpers below and returns a [`RecipeJsonError`], which the mod API's
//! `RecipeSerializer::decode` turns into its `String` refusal (the file is skipped, the load goes
//! on: `docs/modding/src/how-to/items/reload-stable-recipes.md`).

use mod_api::serde_json::{Map, Value};
use std::fmt;

/// Why a recipe's JSON could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecipeJsonError {
    /// The recipe is not a JSON object.
    NotAnObject,
    /// A field the recipe needs is absent.
    MissingField(&'static str),
    /// A field is present but is not of the type or range the recipe needs.
    InvalidField {
        /// The field's name, as it appears in the recipe file.
        field: &'static str,
        /// What was wrong with it.
        reason: String,
    },
}

impl RecipeJsonError {
    /// A refusal for `field` because of `reason`.
    pub fn invalid(field: &'static str, reason: impl Into<String>) -> Self {
        Self::InvalidField {
            field,
            reason: reason.into(),
        }
    }
}

impl fmt::Display for RecipeJsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnObject => f.write_str("recipe is not a JSON object"),
            Self::MissingField(field) => write!(f, "missing required field `{field}`"),
            Self::InvalidField { field, reason } => write!(f, "invalid field `{field}`: {reason}"),
        }
    }
}

impl std::error::Error for RecipeJsonError {}

/// The recipe as an object.
pub fn object(value: &Value) -> Result<&Map<String, Value>, RecipeJsonError> {
    value.as_object().ok_or(RecipeJsonError::NotAnObject)
}

/// A field the recipe cannot do without, as `fieldOf` does.
pub fn required<'a>(
    object: &'a Map<String, Value>,
    field: &'static str,
) -> Result<&'a Value, RecipeJsonError> {
    object
        .get(field)
        .ok_or(RecipeJsonError::MissingField(field))
}

/// A string field, or `None` when absent (`optionalFieldOf(name)`).
pub fn string<'a>(
    object: &'a Map<String, Value>,
    field: &'static str,
) -> Result<Option<&'a str>, RecipeJsonError> {
    match object.get(field) {
        None => Ok(None),
        Some(value) => value.as_str().map(Some).ok_or_else(|| {
            RecipeJsonError::invalid(field, format!("expected a string, found {value}"))
        }),
    }
}

/// A boolean field, or `default` when absent (`Codec.BOOL.optionalFieldOf(name, default)`).
pub fn boolean(
    object: &Map<String, Value>,
    field: &'static str,
    default: bool,
) -> Result<bool, RecipeJsonError> {
    match object.get(field) {
        None => Ok(default),
        Some(value) => value.as_bool().ok_or_else(|| {
            RecipeJsonError::invalid(field, format!("expected a boolean, found {value}"))
        }),
    }
}

/// A non-negative float field, or `default` when absent (`ExtraCodecs.NON_NEGATIVE_FLOAT`,
/// `optionalFieldOf(name, default)`). A negative value or NaN is refused, as the codec does.
pub fn non_negative_float(
    object: &Map<String, Value>,
    field: &'static str,
    default: f32,
) -> Result<f32, RecipeJsonError> {
    let Some(value) = object.get(field) else {
        return Ok(default);
    };
    let Some(number) = value.as_f64() else {
        return Err(RecipeJsonError::invalid(
            field,
            format!("expected a number, found {value}"),
        ));
    };
    // The codec tests `value >= 0`, which NaN fails; say that without a negated comparison.
    if number.is_nan() || number < 0.0 {
        return Err(RecipeJsonError::invalid(
            field,
            format!("expected a non-negative number, found {value}"),
        ));
    }
    Ok(number as f32)
}

/// An integer field, or `default` when absent (`Codec.INT.optionalFieldOf(name, default)`).
pub fn integer(
    object: &Map<String, Value>,
    field: &'static str,
    default: i32,
) -> Result<i32, RecipeJsonError> {
    let Some(value) = object.get(field) else {
        return Ok(default);
    };
    value
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(|| {
            RecipeJsonError::invalid(field, format!("expected a 32-bit integer, found {value}"))
        })
}

/// A non-negative integer field, or `default` when absent (`ExtraCodecs.NON_NEGATIVE_INT`).
pub fn non_negative_integer(
    object: &Map<String, Value>,
    field: &'static str,
    default: i32,
) -> Result<i32, RecipeJsonError> {
    let value = integer(object, field, default)?;
    if value < 0 {
        return Err(RecipeJsonError::invalid(
            field,
            format!("expected a non-negative integer, found {value}"),
        ));
    }
    Ok(value)
}

/// A positive (`>= 1`) integer field, or `default` when absent (`ExtraCodecs.POSITIVE_INT`).
pub fn positive_integer(
    object: &Map<String, Value>,
    field: &'static str,
    default: i32,
) -> Result<i32, RecipeJsonError> {
    let value = integer(object, field, default)?;
    if value < 1 {
        return Err(RecipeJsonError::invalid(
            field,
            format!("expected a positive integer, found {value}"),
        ));
    }
    Ok(value)
}

/// A required non-empty string id (`Identifier.CODEC` as a string).
pub fn identifier(
    object: &Map<String, Value>,
    field: &'static str,
) -> Result<String, RecipeJsonError> {
    match required(object, field)? {
        Value::String(id) if !id.is_empty() => Ok(id.clone()),
        other => Err(RecipeJsonError::invalid(
            field,
            format!("expected an identifier string, found {other}"),
        )),
    }
}

/// An item stack template — `{"id": …, "count": n, "components": {…}}` — resolved through the
/// context's recipe reader (`Host::recipe_result`, `ItemStackTemplate.CODEC`). Unknown items,
/// counts outside `1..=99` and component patches the game refuses leave no stack, which refuses
/// the field.
pub fn item_stack<H: crate::context::RecipeHost + ?Sized>(
    host: &H,
    field: &'static str,
    value: &Value,
) -> Result<mod_api::ItemStack, RecipeJsonError> {
    host.recipe_result(&value.to_string())
        .map_err(|error| RecipeJsonError::invalid(field, format!("item stack decode failed: {error:?}")))?
        .ok_or_else(|| {
            RecipeJsonError::invalid(
                field,
                format!("not an item stack the game knows (an id, a count of 1..=99 and components): {value}"),
            )
        })
}

/// A fluid stack — `{"id": "minecraft:water", "amount": n}` — resolved against the fluid registry
/// the host holds (`FluidStack.MAP_CODEC`). The amount is required and positive; a data component
/// patch is refused rather than silently dropped, because no Mekanism recipe file carries one.
pub fn fluid_stack<H: crate::context::RecipeHost + ?Sized>(
    host: &H,
    field: &'static str,
    value: &Value,
) -> Result<mod_api::FluidStack, RecipeJsonError> {
    let object = value.as_object().ok_or_else(|| {
        RecipeJsonError::invalid(
            field,
            format!("expected a fluid stack object, found {value}"),
        )
    })?;
    if object.contains_key("components") {
        return Err(RecipeJsonError::invalid(
            field,
            "fluid stack components are not supported by the port yet".to_owned(),
        ));
    }
    let id = identifier(object, "id")?;
    let amount = non_negative_integer(object, "amount", 0)?;
    if amount < 1 {
        return Err(RecipeJsonError::invalid(
            "amount",
            format!("expected a positive amount, found {amount}"),
        ));
    }
    let key = host
        .fluid_key(&id)
        .ok_or_else(|| RecipeJsonError::invalid("id", format!("unknown fluid `{id}`")))?;
    Ok(mod_api::FluidStack::new(key, amount as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object_of(text: &str) -> Map<String, Value> {
        mod_api::serde_json::from_str::<Value>(text)
            .unwrap()
            .as_object()
            .unwrap()
            .clone()
    }

    #[test]
    fn field_readers_refuse_what_the_codecs_refuse() {
        let recipe = object_of(
            r#"{"experience":1.00000005E-4,"duration":200,"energy_multiplier":1,
                "per_tick_usage":false,"input":"minecraft:clay"}"#,
        );

        // A datagen value: `experience` defaults to 0 and must not be negative.
        assert_eq!(
            non_negative_float(&recipe, "experience", 0.0),
            Ok(1.00000005E-4_f32)
        );
        assert_eq!(non_negative_float(&recipe, "group", 0.0), Ok(0.0));
        assert!(non_negative_float(&object_of(r#"{"x":-0.1}"#), "x", 0.0).is_err());

        // Integers keep their ranges apart: `duration` is a plain int, `energy_multiplier` positive.
        assert_eq!(integer(&recipe, "duration", 0), Ok(200));
        assert_eq!(positive_integer(&recipe, "energy_multiplier", 1), Ok(1));
        assert_eq!(positive_integer(&recipe, "missing", 1), Ok(1));
        assert!(
            positive_integer(
                &object_of(r#"{"energy_multiplier":0}"#),
                "energy_multiplier",
                1
            )
            .is_err()
        );
        assert!(non_negative_integer(&object_of(r#"{"x":-1}"#), "x", 0).is_err());

        // Booleans and strings, present and absent.
        assert_eq!(boolean(&recipe, "per_tick_usage", true), Ok(false));
        assert_eq!(boolean(&recipe, "missing", true), Ok(true));
        assert_eq!(string(&recipe, "input"), Ok(Some("minecraft:clay")));
        assert_eq!(string(&recipe, "missing"), Ok(None));
        assert_eq!(
            identifier(&recipe, "input"),
            Ok("minecraft:clay".to_owned())
        );

        // A recipe that is not an object cannot be read at all.
        assert_eq!(object(&Value::Null), Err(RecipeJsonError::NotAnObject));
        assert_eq!(
            required(&recipe, "output"),
            Err(RecipeJsonError::MissingField("output"))
        );
    }
}
