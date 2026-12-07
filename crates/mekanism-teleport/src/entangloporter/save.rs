// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The frequency store is JSON. Keep the registry name and amount readable and store the
//! component patch as NBT bytes so byte/short/array tags survive the JSON round trip.

use mekanism_api::resource::{ResourceContainer, ResourceTagCodec};
use mekanism_components::nbt_codec::{json_to_nbt, nbt_to_json};
use mod_api::{Host, Tag};
use serde::de::Error as _;
use serde_json::{Error, Value, json};

pub(super) fn encode<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &dyn Host,
    codec: &dyn ResourceTagCodec<R>,
    container: &dyn ResourceContainer<R>,
) -> Result<Value, Error> {
    let stack = container.as_stack();
    let Some(resource) = stack.resource() else {
        return Ok(json!({}));
    };
    let mut tag = codec
        .encode_resource(host, resource)
        .ok_or_else(|| Error::custom("unresolved inventory frequency resource"))?;
    let patch = if let Tag::Compound(fields) = &mut tag {
        fields.remove(&"components".into())
    } else {
        None
    };
    let mut value =
        json!({"type":nbt_to_json(&tag).map_err(Error::custom)?, "amount":stack.amount()});
    if let Some(patch) = patch {
        value["components_nbt"] = json!(patch.to_network_bytes().map_err(Error::custom)?);
    }
    Ok(value)
}

pub(super) fn restore<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &dyn Host,
    codec: &dyn ResourceTagCodec<R>,
    container: &dyn ResourceContainer<R>,
    value: Option<&Value>,
) -> Result<(), Error> {
    // The earlier port saved only the scalar buffers.
    let Some(value) = value else {
        return Ok(());
    };
    if value.as_object().is_some_and(|fields| fields.is_empty()) {
        return Ok(());
    }
    let amount = value["amount"]
        .as_i64()
        .filter(|a| *a > 0)
        .ok_or_else(|| Error::custom("invalid inventory frequency amount"))?;
    let mut tag = json_to_nbt(&value["type"]);
    if let Some(patch) = value.get("components_nbt") {
        let bytes: Vec<u8> = serde_json::from_value(patch.clone())?;
        let (patch, used) = Tag::from_network_bytes(&bytes, None).map_err(Error::custom)?;
        let Tag::Compound(fields) = &mut tag else {
            return Err(Error::custom("unexpected resource patch"));
        };
        if used != bytes.len() || !matches!(patch, Tag::Compound(_)) {
            return Err(Error::custom("invalid resource patch"));
        }
        fields.insert("components".into(), patch);
    }
    let resource = codec
        .decode_resource(host, &tag)
        .ok_or_else(|| Error::custom("invalid inventory frequency resource"))?;
    container
        .set_contents_parts(Some(resource), amount, None)
        .map_err(Error::custom)
}
