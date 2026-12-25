// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Item-stack placement state and armor renderability helpers (`mekanism.common.util.StackUtils`).

use mod_api::{
    BlockPos, BlockState, ComponentId, Direction, Host, ItemResource, ItemStack, JavaString,
    LevelRef, PlacementContext, PlacementSource, PlayerRef, Tag,
};

/// Resolves the [`BlockState`] that `stack` would place at `pos` as `player`, replacing whatever
/// occupies `pos` (`StackUtils.getStateForPlacement`).
pub fn get_state_for_placement(
    host: &dyn Host,
    level: LevelRef,
    stack: &ItemStack,
    pos: BlockPos,
    player: PlayerRef,
) -> Result<Option<BlockState>, mod_api::PlacementStateError> {
    let Some(block) = host.item_block(stack.item()) else {
        return Ok(None);
    };
    let entity = player
        .body(host)
        .ok_or(mod_api::PlacementStateError::Stale)?
        .entity();
    let [yaw, pitch] = entity
        .rotation(host)
        .ok_or(mod_api::PlacementStateError::Stale)?;
    let sneaking = player
        .is_secondary_use_active(host)
        .ok_or(mod_api::PlacementStateError::Stale)?;
    let mut context = PlacementContext::new(pos, Direction::Up, Some(stack.item()));
    context.hit = [
        f64::from(pos.x) + 0.5,
        f64::from(pos.y) + 0.5,
        f64::from(pos.z) + 0.5,
    ];
    context.inside = true;
    context.source = PlacementSource::Player {
        yaw,
        pitch,
        rotation: None,
        sneaking,
    };
    context.replace_clicked = true;
    level.state_for_placement(host, block, &context)
}

/// Checks whether an `Equippable` NBT component represents renderable humanoid armor
/// (`asset_id` present and `slot` is `"head"`, `"chest"`, `"legs"`, or `"feet"`)
/// (`StackUtils.isRenderableArmor`).
pub fn is_renderable_armor_tag(equippable: &Tag) -> bool {
    let Tag::Compound(map) = equippable else {
        return false;
    };
    let has_asset_id = matches!(
        map.get(&JavaString::from("asset_id")),
        Some(Tag::String(s)) if !s.0.is_empty()
    );
    if !has_asset_id {
        return false;
    }
    matches!(
        map.get(&JavaString::from("slot")),
        Some(Tag::String(slot))
            if matches!(
                slot.to_string_lossy().as_str(),
                "head" | "chest" | "legs" | "feet"
            )
    )
}

/// Checks whether `resource`'s effective `minecraft:equippable` component represents renderable
/// humanoid armor (`StackUtils.isRenderableArmor`).
pub fn is_renderable_armor(host: &dyn Host, resource: &ItemResource) -> bool {
    let id = ComponentId::new("minecraft:equippable").expect("valid component id");
    resource
        .value(host, &id)
        .is_some_and(|tag| is_renderable_armor_tag(&tag))
}

fn quoted_snbt(value: &JavaString) -> String {
    use std::fmt::Write;
    let quote = match value.0.iter().find(|&&u| u == 34 || u == 39) {
        Some(34) => '\'',
        _ => '"',
    };
    let mut out = String::from(quote);
    for unit in char::decode_utf16(value.0.iter().copied()) {
        match unit {
            Ok(c) if c == quote || c == '\\' => {
                out.push('\\');
                out.push(c);
            }
            Ok('\x08') => out.push_str("\\b"),
            Ok('\t') => out.push_str("\\t"),
            Ok('\n') => out.push_str("\\n"),
            Ok('\x0C') => out.push_str("\\f"),
            Ok('\r') => out.push_str("\\r"),
            Ok(c) if c < ' ' => write!(out, "\\x{:02X}", c as u32).expect("string write"),
            Ok(c) => out.push(c),
            Err(e) => write!(out, "\\u{:04X}", e.unpaired_surrogate()).expect("string write"),
        }
    }
    out.push(quote);
    out
}

fn snbt_key(key: &JavaString) -> String {
    if let Ok(s) = key.to_string()
        && s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_+".contains(&b))
        && !s.eq_ignore_ascii_case("true")
        && !s.eq_ignore_ascii_case("false")
    {
        s
    } else {
        quoted_snbt(key)
    }
}

/// Compact SNBT for the saved-stack codec and the recipe panel's item command syntax.
/// Refuse values with no lossless TagParser spelling.
pub fn stack_snbt(tag: &Tag) -> Result<String, &'static str> {
    let mut out = String::new();
    write_snbt(tag, &mut out, 0)?;
    Ok(out)
}

fn write_array(
    out: &mut String,
    prefix: &str,
    values: impl Iterator<Item = impl std::fmt::Display>,
    suffix: &str,
) {
    use std::fmt::Write;
    out.push_str(prefix);
    for (index, value) in values.enumerate() {
        if index != 0 {
            out.push(',');
        }
        write!(out, "{value}{suffix}").expect("string write");
    }
    out.push(']');
}

fn write_snbt(tag: &Tag, out: &mut String, depth: usize) -> Result<(), &'static str> {
    use std::fmt::Write;
    if depth >= 512
        && matches!(
            tag,
            Tag::Compound(_)
                | Tag::List(_)
                | Tag::ByteArray(_)
                | Tag::LongArray(_)
                | Tag::IntArray(_)
        )
    {
        return Err("SNBT nesting exceeds TagParser's limit");
    }
    match tag {
        Tag::Byte(n) => write!(out, "{n}b").expect("string write"),
        Tag::Short(n) => write!(out, "{n}s").expect("string write"),
        Tag::Int(n) => write!(out, "{n}").expect("string write"),
        Tag::Long(n) => write!(out, "{n}L").expect("string write"),
        Tag::Float(bits) if f32::from_bits(*bits).is_finite() => {
            write!(out, "{:?}f", f32::from_bits(*bits)).expect("string write")
        }
        Tag::Double(bits) if f64::from_bits(*bits).is_finite() => {
            write!(out, "{:?}d", f64::from_bits(*bits)).expect("string write")
        }
        Tag::String(s) => out.push_str(&quoted_snbt(s)),
        Tag::ByteArray(a) => write_array(out, "[B;", a.iter().map(|&n| n as i8), "B"),
        Tag::IntArray(a) => write_array(out, "[I;", a.iter(), ""),
        Tag::LongArray(a) => write_array(out, "[L;", a.iter(), "L"),
        Tag::List(entries) => {
            out.push('[');
            for (index, value) in entries.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                write_snbt(value, out, depth + 1)?;
            }
            out.push(']');
        }
        Tag::Compound(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_unstable_by(|(a, _), (b, _)| a.0.cmp(&b.0));
            out.push('{');
            for (index, (key, value)) in fields.into_iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                out.push_str(&snbt_key(key));
                out.push(':');
                write_snbt(value, out, depth + 1)?;
            }
            out.push('}');
        }
        _ => return Err("end tags and non-finite numbers cannot round-trip through SNBT"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::Compound;

    /// StringTag quoting and typed arrays as read by vanilla's TagParser.
    #[test]
    fn saved_stack_snbt_round_trips_tag_types_and_utf16() {
        use sunrise_core::nbt::parse_snbt;
        for literal in [
            r#"{a:1b,b:-2s,c:3,d:4L,e:1.25f,f:0.0d}"#,
            r#"{a:[B;-1B,2B],b:[I;3,4],c:[L;5L,6L],d:[{i:2}]}"#,
            r#"{"minecraft:custom_name":'a"b\'c\\d\n\x00\uD800',"true":"1b"}"#,
        ] {
            let (tag, used) = parse_snbt(literal).unwrap();
            assert_eq!(used, literal.len());
            let text = stack_snbt(&tag).unwrap();
            assert_eq!(text, literal);
            assert_eq!(parse_snbt(&text).unwrap(), (tag, text.len()));
        }
        // `FloatTag.valueOf`/`DoubleTag.valueOf` return their cached `ZERO` for any value `== 0.0`,
        // so a parsed negative zero is stored, and written back, as positive zero.
        for (literal, written) in [("-0.0d", "0.0d"), ("-0.0f", "0.0f")] {
            let (tag, _) = parse_snbt(literal).unwrap();
            assert_eq!(stack_snbt(&tag).unwrap(), written);
        }
        assert!(stack_snbt(&Tag::End).is_err());
        assert!(stack_snbt(&Tag::Double(f64::NAN.to_bits())).is_err());
    }

    fn equippable_tag(slot: &str, asset_id: Option<&str>) -> Tag {
        let mut map = Compound::new();
        map.insert(
            JavaString::from("slot"),
            Tag::String(JavaString::from(slot)),
        );
        if let Some(asset) = asset_id {
            map.insert(
                JavaString::from("asset_id"),
                Tag::String(JavaString::from(asset)),
            );
        }
        Tag::Compound(map)
    }

    #[test]
    fn renderable_armor_requires_asset_id_and_humanoid_slot() {
        assert!(is_renderable_armor_tag(&equippable_tag(
            "chest",
            Some("mekanism:mekasuit")
        )));
        assert!(is_renderable_armor_tag(&equippable_tag(
            "head",
            Some("minecraft:diamond")
        )));
        // Missing asset_id (e.g. carved pumpkin) is not renderable armor
        assert!(!is_renderable_armor_tag(&equippable_tag("head", None)));
        // Body/saddle/hand slots are not HUMANOID_ARMOR
        assert!(!is_renderable_armor_tag(&equippable_tag(
            "body",
            Some("minecraft:wolf_armor")
        )));
        assert!(!is_renderable_armor_tag(&equippable_tag(
            "mainhand",
            Some("minecraft:diamond")
        )));
    }
}
