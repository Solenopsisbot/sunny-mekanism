// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Shared NBT and JSON codec helpers matching Mojang DFU `Codec` / `NbtOps` / `JsonOps`
//! conventions used by Mekanism's data components.

use mekanism_api::resource::{LargeResourceStack, ResourceTagCodec};
use mekanism_api::text::TextColor;
use mod_api::text::{TextContent, TextStyle};
use mod_api::{
    ComponentId, Compound, Host, ItemResource, ItemStack, JavaString, StackError, Tag, Text,
};
use serde_json::{Map, Number, Value};
use std::fmt;

/// Error returned when decoding or encoding a Mekanism data component fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComponentCodecError {
    /// Expected a different NBT/JSON shape or missing required field.
    InvalidFormat(String),
    /// A numeric or structural invariant failed validation.
    InvalidValue(String),
    /// The underlying item stack rejected a component write.
    Stack(StackError),
}

impl fmt::Display for ComponentCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat(msg) => f.write_str(msg),
            Self::InvalidValue(msg) => f.write_str(msg),
            Self::Stack(err) => write!(f, "stack write error: {err:?}"),
        }
    }
}

impl std::error::Error for ComponentCodecError {}

impl From<StackError> for ComponentCodecError {
    fn from(err: StackError) -> Self {
        Self::Stack(err)
    }
}

/// Host-aware data component descriptor for Mekanism components whose NBT encoding or decoding
/// depends on registry lookups (such as `ItemResource` or `FluidResource`).
///
/// Sunrise's [`mod_api::Component`] trait does not pass `&dyn Host` to `encode`/`decode`, so
/// host-independent components implement [`mod_api::Component`] directly while host-dependent
/// components implement [`HostComponentCodec`] and read/write via [`ItemResource::value`] and
/// [`ItemResource::with_component`].
pub trait HostComponentCodec: Send + Sync {
    /// Decoded component value type.
    type Value;

    /// Canonical `namespace:path` component ID.
    fn id(&self) -> &'static str;

    /// Validated [`ComponentId`] for [`ItemResource`] reads and writes.
    fn component_id(&self) -> ComponentId {
        ComponentId::new(self.id()).expect("static component id must be valid")
    }

    /// Encodes `value` into its canonical NBT [`Tag`].
    fn encode(&self, host: &dyn Host, value: &Self::Value) -> Option<Tag>;

    /// Decodes a value from its NBT [`Tag`].
    fn decode(&self, host: &dyn Host, tag: &Tag) -> Option<Self::Value>;

    /// Reads the effective component value from an [`ItemResource`] (override or item default).
    fn read_from_resource(&self, host: &dyn Host, resource: &ItemResource) -> Option<Self::Value> {
        let tag = resource.value(host, &self.component_id())?;
        self.decode(host, &tag)
    }

    /// Returns `resource` with this component set to `value`.
    fn write_to_resource(
        &self,
        host: &dyn Host,
        resource: &ItemResource,
        value: &Self::Value,
    ) -> Result<ItemResource, ComponentCodecError> {
        let tag = self.encode(host, value).ok_or_else(|| {
            ComponentCodecError::InvalidValue(format!("failed to encode component {}", self.id()))
        })?;
        Ok(resource.with_component(host, &self.component_id(), tag)?)
    }

    /// Returns `resource` with this component removed.
    fn remove_from_resource(&self, host: &dyn Host, resource: &ItemResource) -> ItemResource {
        resource.without_component(host, &self.component_id())
    }

    /// Reads the effective component value from an [`ItemStack`].
    fn read_from_stack(&self, host: &dyn Host, stack: &ItemStack) -> Option<Self::Value> {
        self.read_from_resource(host, &ItemResource::of(stack))
    }

    /// Writes `value` into `stack`'s component patch.
    fn write_to_stack(
        &self,
        host: &dyn Host,
        stack: &mut ItemStack,
        value: &Self::Value,
    ) -> Result<(), ComponentCodecError> {
        let tag = self.encode(host, value).ok_or_else(|| {
            ComponentCodecError::InvalidValue(format!("failed to encode component {}", self.id()))
        })?;
        let mut patch = Compound::new();
        patch.insert(JavaString::from(self.id()), tag);
        stack.apply_components(&patch)?;
        Ok(())
    }
}

/// Reads an NBT numeric tag as an `i32` (`NbtOps` number coercion).
pub fn tag_as_i32(tag: &Tag) -> Option<i32> {
    match *tag {
        Tag::Byte(v) => Some(i32::from(v)),
        Tag::Short(v) => Some(i32::from(v)),
        Tag::Int(v) => Some(v),
        Tag::Long(v) => i32::try_from(v).ok(),
        _ => None,
    }
}

/// Reads an NBT numeric tag as an `i64` (`NbtOps` number coercion).
pub fn tag_as_i64(tag: &Tag) -> Option<i64> {
    match *tag {
        Tag::Byte(v) => Some(i64::from(v)),
        Tag::Short(v) => Some(i64::from(v)),
        Tag::Int(v) => Some(i64::from(v)),
        Tag::Long(v) => Some(v),
        _ => None,
    }
}

/// Reads an NBT numeric tag as an `f64` (`NbtOps` number coercion).
pub fn tag_as_f64(tag: &Tag) -> Option<f64> {
    match *tag {
        Tag::Byte(v) => Some(f64::from(v)),
        Tag::Short(v) => Some(f64::from(v)),
        Tag::Int(v) => Some(f64::from(v)),
        Tag::Long(v) => Some(v as f64),
        Tag::Float(bits) => Some(f64::from(f32::from_bits(bits))),
        Tag::Double(bits) => Some(f64::from_bits(bits)),
        _ => None,
    }
}

/// Reads an NBT boolean tag (`Tag::Byte(0 | 1)`, matching `NbtOps.getBooleanValue`).
pub fn tag_as_bool(tag: &Tag) -> Option<bool> {
    match *tag {
        Tag::Byte(v) => Some(v != 0),
        _ => None,
    }
}

/// Encodes a boolean as an NBT byte tag (`1` for `true`, `0` for `false`).
pub const fn bool_tag(value: bool) -> Tag {
    Tag::Byte(if value { 1 } else { 0 })
}

/// Encodes a 128-bit UUID in Mojang `UUIDUtil.CODEC` big-endian `[i32; 4]` format.
pub fn uuid_to_int_array(uuid: u128) -> [i32; 4] {
    [
        ((uuid >> 96) & 0xFFFF_FFFF) as u32 as i32,
        ((uuid >> 64) & 0xFFFF_FFFF) as u32 as i32,
        ((uuid >> 32) & 0xFFFF_FFFF) as u32 as i32,
        (uuid & 0xFFFF_FFFF) as u32 as i32,
    ]
}

/// Decodes a 128-bit UUID from Mojang `UUIDUtil.CODEC` big-endian `[i32; 4]` format.
pub fn uuid_from_int_array(parts: [i32; 4]) -> u128 {
    (u128::from(parts[0] as u32) << 96)
        | (u128::from(parts[1] as u32) << 64)
        | (u128::from(parts[2] as u32) << 32)
        | u128::from(parts[3] as u32)
}

/// Splits a 128-bit UUID into Java `(mostSignificantBits, leastSignificantBits)`.
pub const fn uuid_to_msb_lsb(uuid: u128) -> (i64, i64) {
    (((uuid >> 64) as u64) as i64, (uuid as u64) as i64)
}

/// Joins Java `(mostSignificantBits, leastSignificantBits)` into a 128-bit UUID.
pub const fn uuid_from_msb_lsb(msb: i64, lsb: i64) -> u128 {
    ((msb as u64) as u128) << 64 | ((lsb as u64) as u128)
}

/// Formats a 128-bit UUID as a lowercase hyphenated string (`xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`).
pub fn format_uuid(uuid: u128) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (uuid >> 96) as u32,
        ((uuid >> 80) & 0xFFFF) as u16,
        ((uuid >> 64) & 0xFFFF) as u16,
        ((uuid >> 48) & 0xFFFF) as u16,
        (uuid & 0xFFFF_FFFF_FFFF) as u64,
    )
}

/// Parses a hyphenated or bare 32-hex-digit UUID string.
pub fn parse_uuid_str(raw: &str) -> Option<u128> {
    let trimmed = raw.trim();
    if trimmed.len() == 36 {
        let bytes = trimmed.as_bytes();
        if bytes[8] != b'-' || bytes[13] != b'-' || bytes[18] != b'-' || bytes[23] != b'-' {
            return None;
        }
        let hex: String = trimmed.chars().filter(|&c| c != '-').collect();
        u128::from_str_radix(&hex, 16).ok()
    } else if trimmed.len() == 32 {
        u128::from_str_radix(trimmed, 16).ok()
    } else {
        None
    }
}

/// Encodes a UUID into Mojang's `UUIDUtil.CODEC` NBT form (`Tag::IntArray` of 4 ints).
pub fn encode_uuid_tag(uuid: u128) -> Tag {
    Tag::IntArray(uuid_to_int_array(uuid).to_vec())
}

/// Decodes a UUID from `Tag::IntArray([i32; 4])`, a 4-element `Tag::List` of ints, or a
/// hyphenated/compact `Tag::String`.
pub fn decode_uuid_tag(tag: &Tag) -> Option<u128> {
    match tag {
        Tag::IntArray(arr) if arr.len() == 4 => {
            Some(uuid_from_int_array([arr[0], arr[1], arr[2], arr[3]]))
        }
        Tag::List(items) if items.len() == 4 => {
            let parts = [
                tag_as_i32(&items[0])?,
                tag_as_i32(&items[1])?,
                tag_as_i32(&items[2])?,
                tag_as_i32(&items[3])?,
            ];
            Some(uuid_from_int_array(parts))
        }
        Tag::String(s) => parse_uuid_str(&s.to_string_lossy()),
        _ => None,
    }
}

/// Encodes a [`LargeResourceStack`] matching `LargeResourceStack.StackHelper.optionalCodec`:
/// `{}` when empty, `{ "type": <resource>, "amount": <long> }` when non-empty.
pub fn encode_optional_large_stack<R>(
    host: &dyn Host,
    codec: &dyn ResourceTagCodec<R>,
    stack: &LargeResourceStack<R>,
) -> Option<Tag> {
    if stack.is_empty() {
        Some(Tag::Compound(Compound::new()))
    } else {
        codec.encode_stack(host, stack)
    }
}

/// Decodes a [`LargeResourceStack`] matching `LargeResourceStack.StackHelper.orEmptyCodec`:
/// `{}` decodes to empty, valid `{ "type", "amount" }` decodes to the stack, and any malformed
/// tag logs an error and falls back to empty.
pub fn decode_or_empty_large_stack<R>(
    host: &dyn Host,
    codec: &dyn ResourceTagCodec<R>,
    tag: &Tag,
) -> LargeResourceStack<R> {
    match tag {
        Tag::Compound(map) if map.is_empty() => LargeResourceStack::empty(),
        _ => match codec.decode_stack(host, tag) {
            Some(stack) => stack,
            None => {
                log::error!("Tried to load invalid resource stack from NBT tag: {tag:?}");
                LargeResourceStack::empty()
            }
        },
    }
}

/// Encodes a [`Text`] component into vanilla `ComponentSerialization.CODEC` NBT form.
///
/// Plain unstyled literals without children encode as a bare `Tag::String`; richer components
/// encode as a `Tag::Compound` with standard Minecraft keys (`text`, `translate`, `fallback`,
/// `with`, `keybind`, `color`, `bold`, `italic`, `underlined`, `strikethrough`, `obfuscated`,
/// `extra`).
pub fn encode_text_tag(text: &Text) -> Tag {
    let style_is_empty = text.style == TextStyle::default();
    if let TextContent::Literal(ref s) = text.content
        && style_is_empty
        && text.children.is_empty()
    {
        return Tag::String(JavaString::from(s.as_str()));
    }

    let mut map = Compound::new();
    match &text.content {
        TextContent::Literal(s) => {
            map.insert(
                JavaString::from("text"),
                Tag::String(JavaString::from(s.as_str())),
            );
        }
        TextContent::Translatable {
            key,
            fallback,
            arguments,
        } => {
            map.insert(
                JavaString::from("translate"),
                Tag::String(JavaString::from(key.as_str())),
            );
            if let Some(fb) = fallback {
                map.insert(
                    JavaString::from("fallback"),
                    Tag::String(JavaString::from(fb.as_str())),
                );
            }
            if !arguments.is_empty() {
                map.insert(
                    JavaString::from("with"),
                    Tag::List(arguments.iter().map(encode_text_tag).collect()),
                );
            }
        }
        TextContent::Keybind(key) => {
            map.insert(
                JavaString::from("keybind"),
                Tag::String(JavaString::from(key.as_str())),
            );
        }
        TextContent::Selector { pattern, separator } => {
            map.insert(
                JavaString::from("selector"),
                Tag::String(JavaString::from(pattern.as_str())),
            );
            if let Some(sep) = separator {
                map.insert(JavaString::from("separator"), encode_text_tag(sep));
            }
        }
        TextContent::Score { name, objective } => {
            map.insert(
                JavaString::from("score"),
                Tag::compound([
                    ("name", Tag::String(JavaString::from(name.as_str()))),
                    (
                        "objective",
                        Tag::String(JavaString::from(objective.as_str())),
                    ),
                ]),
            );
        }
        _ => {
            map.insert(JavaString::from("text"), Tag::String(JavaString::from("")));
        }
    }

    if let Some(color) = &text.style.color {
        // `TextStyle::color` is already the serialized form: a named colour or `#RRGGBB`.
        map.insert(
            JavaString::from("color"),
            Tag::String(JavaString::from(color.as_str())),
        );
    }
    if let Some(b) = text.style.bold {
        map.insert(JavaString::from("bold"), bool_tag(b));
    }
    if let Some(b) = text.style.italic {
        map.insert(JavaString::from("italic"), bool_tag(b));
    }
    if let Some(b) = text.style.underlined {
        map.insert(JavaString::from("underlined"), bool_tag(b));
    }
    if let Some(b) = text.style.strikethrough {
        map.insert(JavaString::from("strikethrough"), bool_tag(b));
    }
    if let Some(b) = text.style.obfuscated {
        map.insert(JavaString::from("obfuscated"), bool_tag(b));
    }
    if !text.children.is_empty() {
        map.insert(
            JavaString::from("extra"),
            Tag::List(text.children.iter().map(encode_text_tag).collect()),
        );
    }

    Tag::Compound(map)
}

/// Decodes a [`Text`] component from vanilla `ComponentSerialization.CODEC` NBT form.
pub fn decode_text_tag(tag: &Tag) -> Option<Text> {
    match tag {
        Tag::String(s) => Some(Text::literal(s.to_string_lossy())),
        Tag::List(items) => {
            let mut iter = items.iter();
            let mut first = decode_text_tag(iter.next()?)?;
            for item in iter {
                first.children.push(decode_text_tag(item)?);
            }
            Some(first)
        }
        Tag::Compound(map) => {
            let content = if let Some(Tag::String(key)) = map.get(&JavaString::from("translate")) {
                let fallback = match map.get(&JavaString::from("fallback")) {
                    Some(Tag::String(fb)) => Some(fb.to_string_lossy()),
                    None => None,
                    _ => return None,
                };
                let arguments = match map.get(&JavaString::from("with")) {
                    Some(Tag::List(args)) => args
                        .iter()
                        .map(decode_text_tag)
                        .collect::<Option<Vec<_>>>()?,
                    None => Vec::new(),
                    _ => return None,
                };
                TextContent::Translatable {
                    key: key.to_string_lossy(),
                    fallback,
                    arguments,
                }
            } else if let Some(Tag::String(text)) = map.get(&JavaString::from("text")) {
                TextContent::Literal(text.to_string_lossy())
            } else if let Some(Tag::String(kb)) = map.get(&JavaString::from("keybind")) {
                TextContent::Keybind(kb.to_string_lossy())
            } else if let Some(Tag::String(pattern)) = map.get(&JavaString::from("selector")) {
                let separator = match map.get(&JavaString::from("separator")) {
                    Some(sep) => Some(Box::new(decode_text_tag(sep)?)),
                    None => None,
                };
                TextContent::Selector {
                    pattern: pattern.to_string_lossy(),
                    separator,
                }
            } else if let Some(Tag::Compound(score)) = map.get(&JavaString::from("score")) {
                let Some(Tag::String(name)) = score.get(&JavaString::from("name")) else {
                    return None;
                };
                let Some(Tag::String(objective)) = score.get(&JavaString::from("objective")) else {
                    return None;
                };
                TextContent::Score {
                    name: name.to_string_lossy(),
                    objective: objective.to_string_lossy(),
                }
            } else {
                TextContent::Literal(String::new())
            };

            let mut text = Text::new(content);
            if let Some(Tag::String(color_str)) = map.get(&JavaString::from("color")) {
                let raw = color_str.to_string_lossy();
                // Reject colours vanilla cannot parse, keeping the original spelling otherwise.
                TextColor::parse(&raw)?;
                text.style.color = Some(raw);
            }
            if let Some(v) = map.get(&JavaString::from("bold")) {
                text.style.bold = Some(tag_as_bool(v)?);
            }
            if let Some(v) = map.get(&JavaString::from("italic")) {
                text.style.italic = Some(tag_as_bool(v)?);
            }
            if let Some(v) = map.get(&JavaString::from("underlined")) {
                text.style.underlined = Some(tag_as_bool(v)?);
            }
            if let Some(v) = map.get(&JavaString::from("strikethrough")) {
                text.style.strikethrough = Some(tag_as_bool(v)?);
            }
            if let Some(v) = map.get(&JavaString::from("obfuscated")) {
                text.style.obfuscated = Some(tag_as_bool(v)?);
            }
            if let Some(Tag::List(extra)) = map.get(&JavaString::from("extra")) {
                for child in extra {
                    text.children.push(decode_text_tag(child)?);
                }
            }
            Some(text)
        }
        _ => None,
    }
}

/// Converts a JSON [`serde_json::Value`] into an equivalent NBT [`Tag`] following Mojang's
/// `JsonOps` → `NbtOps` mapping.
pub fn json_to_nbt(value: &Value) -> Tag {
    match value {
        Value::Null => Tag::Compound(Compound::new()),
        Value::Bool(b) => bool_tag(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if let Ok(i32_val) = i32::try_from(i) {
                    Tag::Int(i32_val)
                } else {
                    Tag::Long(i)
                }
            } else if let Some(u) = n.as_u64() {
                if let Ok(i) = i64::try_from(u) {
                    Tag::Long(i)
                } else {
                    Tag::Double((u as f64).to_bits())
                }
            } else {
                Tag::Double(n.as_f64().unwrap_or(0.0).to_bits())
            }
        }
        Value::String(s) => Tag::String(JavaString::from(s.as_str())),
        Value::Array(items) => Tag::List(items.iter().map(json_to_nbt).collect()),
        Value::Object(obj) => {
            let mut map = Compound::new();
            for (k, v) in obj {
                map.insert(JavaString::from(k.as_str()), json_to_nbt(v));
            }
            Tag::Compound(map)
        }
    }
}

/// Converts an NBT [`Tag`] into a [`serde_json::Value`] following Mojang's `NbtOps` → `JsonOps`
/// mapping.
pub fn nbt_to_json(tag: &Tag) -> Result<Value, ComponentCodecError> {
    let number = |value: f64| {
        Number::from_f64(value).map(Value::Number).ok_or_else(|| {
            ComponentCodecError::InvalidValue(format!(
                "Non-finite NBT number {value} cannot be represented in JSON"
            ))
        })
    };
    Ok(match tag {
        // The NBT end tag carries no value; `NbtOps` has no JSON counterpart.
        Tag::End => Value::Null,
        Tag::Byte(v) => Value::Number(Number::from(*v)),
        Tag::Short(v) => Value::Number(Number::from(*v)),
        Tag::Int(v) => Value::Number(Number::from(*v)),
        Tag::Long(v) => Value::Number(Number::from(*v)),
        Tag::Float(bits) => number(f64::from(f32::from_bits(*bits)))?,
        Tag::Double(bits) => number(f64::from_bits(*bits))?,
        Tag::ByteArray(arr) => Value::Array(
            arr.iter()
                .map(|b| Value::Number(Number::from(*b)))
                .collect(),
        ),
        Tag::IntArray(arr) => Value::Array(
            arr.iter()
                .map(|i| Value::Number(Number::from(*i)))
                .collect(),
        ),
        Tag::LongArray(arr) => Value::Array(
            arr.iter()
                .map(|l| Value::Number(Number::from(*l)))
                .collect(),
        ),
        Tag::String(s) => Value::String(s.to_string_lossy()),
        Tag::List(items) => Value::Array(items.iter().map(nbt_to_json).collect::<Result<_, _>>()?),
        Tag::Compound(map) => {
            let mut obj = Map::new();
            for (k, v) in map.iter() {
                obj.insert(k.to_string_lossy(), nbt_to_json(v)?);
            }
            Value::Object(obj)
        }
    })
}

#[cfg(test)]
mod number_tests {
    use super::*;

    #[test]
    fn nested_nonfinite_number_is_a_conversion_error() {
        let tag = Tag::List(vec![Tag::Double(f64::INFINITY.to_bits())]);
        assert!(matches!(
            nbt_to_json(&tag),
            Err(ComponentCodecError::InvalidValue(_))
        ));
    }
}
