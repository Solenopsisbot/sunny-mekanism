// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Fluid registration, render specs, and closest-MapColor matching (`FluidDeferredRegister` and
//! `FluidRegistryObject`).
//!
//! Wraps Sunrise's [`Registrar::declare_world_fluid`], [`Registrar::declare_fluid`],
//! [`Registrar::fluid_part`], and [`Registrar::fluid_interaction`], and ports
//! `FluidDeferredRegister.getClosestColor` bit-for-bit against vanilla's 62 `MapColor` entries.

use crate::block::BlockEntry;
use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId};
use crate::item::ItemEntry;
use mod_api::{
    BlockKey, FluidKey, FluidPart, FluidResource, FluidStack, Host, ItemKey, Registrar, Text,
    WorldFluid,
};

/// Default Mekanism still-fluid texture (`FluidDeferredRegister.LIQUID`).
pub const DEFAULT_STILL_TEXTURE: &str = "mekanism:mek_liquid/liquid";
/// Default Mekanism flowing-fluid texture (`FluidDeferredRegister.LIQUID_FLOW`).
pub const DEFAULT_FLOWING_TEXTURE: &str = "mekanism:mek_liquid/liquid_flow";
/// Default glass-adjacent overlay texture (`FluidDeferredRegister.OVERLAY`).
pub const DEFAULT_OVERLAY_TEXTURE: &str = "minecraft:block/water_overlay";
/// Default underwater screen overlay (`FluidDeferredRegister.RENDER_OVERLAY`).
pub const DEFAULT_RENDER_OVERLAY_TEXTURE: &str = "minecraft:textures/misc/underwater.png";

/// Vanilla 26.3 `MapColor.MATERIAL_COLORS[id].col` palette (`0` = `MapColor.NONE`).
const VANILLA_MAP_COLORS: [u32; 62] = [
    0, 8368696, 16247203, 13092807, 16711680, 10526975, 10987431, 31744, 16777215, 10791096,
    9923917, 7368816, 4210943, 9402184, 16776437, 14188339, 11685080, 6724056, 15066419, 8375321,
    15892389, 5000268, 10066329, 5013401, 8339378, 3361970, 6704179, 6717235, 10040115, 1644825,
    16445005, 6085589, 4882687, 55610, 8476209, 7340544, 13742497, 10441252, 9787244, 7367818,
    12223780, 6780213, 10505550, 3746083, 8874850, 5725276, 8014168, 4996700, 4993571, 5001770,
    9321518, 2430480, 12398641, 9715553, 6035741, 1474182, 3837580, 5647422, 1356933, 6579300,
    14200723, 8365974,
];

/// Computes the closest vanilla `MapColor` ID (`0..=61`) to an ARGB `tint` using Mekanism's exact
/// perceptual color metric (`FluidDeferredRegister.getClosestColor`, lines 163-196).
///
/// Returns `0` (`MapColor.NONE`) for opaque white (`0xFFFF_FFFF`), matching `CommonColors.WHITE`.
pub fn closest_map_color(tint: u32) -> u8 {
    if tint == 0xFFFF_FFFF {
        return 0;
    }
    let red = ((tint >> 16) & 0xFF) as i32;
    let green = ((tint >> 8) & 0xFF) as i32;
    let blue = (tint & 0xFF) as i32;
    let mut best_id: u8 = 0;
    let mut min_distance = f64::MAX;
    for (id, &col) in VANILLA_MAP_COLORS.iter().enumerate().skip(1) {
        let test_red = ((col >> 16) & 0xFF) as i32;
        let test_green = ((col >> 8) & 0xFF) as i32;
        let test_blue = (col & 0xFF) as i32;
        let dist =
            perceptual_color_distance_squared(red, green, blue, test_red, test_green, test_blue);
        if dist < min_distance {
            min_distance = dist;
            best_id = id as u8;
        }
    }
    best_id
}

/// CompuPhase perceptual RGB color distance squared (`FluidDeferredRegister.perceptualColorDistanceSquared`).
fn perceptual_color_distance_squared(
    red1: i32,
    green1: i32,
    blue1: i32,
    red2: i32,
    green2: i32,
    blue2: i32,
) -> f64 {
    let red_mean = (red1 + red2) >> 1;
    let r = red1 - red2;
    let g = green1 - green2;
    let b = blue1 - blue2;
    ((((512 + red_mean) * r * r) >> 8) + 4 * g * g + (((767 - red_mean) * b * b) >> 8)) as f64
}

/// Client rendering metadata mirroring `FluidDeferredRegister.FluidTypeRenderProperties`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FluidRenderSpec {
    /// Still fluid sprite ID (`stillTexture`).
    pub still_texture: String,
    /// Flowing fluid sprite ID (`flowingTexture`).
    pub flowing_texture: String,
    /// Glass-adjacent overlay sprite ID (`overlayTexture`).
    pub overlay_texture: String,
    /// Underwater screen overlay texture (`renderOverlayTexture`).
    pub render_overlay_texture: String,
    /// ARGB tint (`0xAARRGGBB`, default `0xFFFF_FFFF` white).
    pub tint: u32,
}

impl Default for FluidRenderSpec {
    fn default() -> Self {
        Self {
            still_texture: DEFAULT_STILL_TEXTURE.to_owned(),
            flowing_texture: DEFAULT_FLOWING_TEXTURE.to_owned(),
            overlay_texture: DEFAULT_OVERLAY_TEXTURE.to_owned(),
            render_overlay_texture: DEFAULT_RENDER_OVERLAY_TEXTURE.to_owned(),
            tint: 0xFFFF_FFFF,
        }
    }
}

impl FluidRenderSpec {
    /// Starts a render spec with Mekanism's default liquid textures and white tint.
    pub fn builder() -> Self {
        Self::default()
    }

    /// Sets still and flowing sprite IDs.
    pub fn texture(mut self, still: impl Into<String>, flowing: impl Into<String>) -> Self {
        self.still_texture = still.into();
        self.flowing_texture = flowing.into();
        self
    }

    /// Sets still, flowing, and overlay sprite IDs.
    pub fn texture_with_overlay(
        mut self,
        still: impl Into<String>,
        flowing: impl Into<String>,
        overlay: impl Into<String>,
    ) -> Self {
        self.still_texture = still.into();
        self.flowing_texture = flowing.into();
        self.overlay_texture = overlay.into();
        self
    }

    /// Sets the underwater screen overlay texture.
    pub fn render_overlay(mut self, render_overlay: impl Into<String>) -> Self {
        self.render_overlay_texture = render_overlay.into();
        self
    }

    /// Sets the ARGB tint (`0xAARRGGBB`).
    pub fn tint(mut self, color: u32) -> Self {
        self.tint = color;
        self
    }

    /// Returns the closest vanilla `MapColor` ID for [`Self::tint`].
    pub fn closest_map_color(&self) -> u8 {
        closest_map_color(self.tint)
    }
}

/// Physical and simulation properties of a Mekanism fluid (`FluidType.Properties` +
/// [`mod_api::WorldFluid`]).
///
/// Sunrise reads `temperature`, `density`, `viscosity`, `light_level`, `sprite`, and `tint` from
/// `data/<ns>/sunrise/fluid/<path>.json`; [`Self::to_sunrise_fluid_json`] emits that exact JSON
/// alongside [`Self::world_fluid`] for code registration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FluidPropertiesSpec {
    /// Fluid temperature in Kelvin (vanilla default 300).
    pub temperature: i32,
    /// Fluid density in kg/m³ (vanilla default 1000).
    pub density: i32,
    /// Fluid viscosity (vanilla default 1000).
    pub viscosity: u32,
    /// Light level emitted by the fluid (`0..=15`, default 0).
    pub light_level: u8,
    /// Simulation and generated-bucket/block settings submitted to `Registrar::declare_world_fluid`.
    pub world_fluid: WorldFluid,
}

impl Default for FluidPropertiesSpec {
    fn default() -> Self {
        Self {
            temperature: 300,
            density: 1000,
            viscosity: 1000,
            light_level: 0,
            world_fluid: WorldFluid::default(),
        }
    }
}

impl FluidPropertiesSpec {
    /// Creates default Mekanism fluid properties (water-like temperature/density/viscosity,
    /// generated bucket enabled).
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets temperature in Kelvin.
    pub fn temperature(mut self, temperature: i32) -> Self {
        self.temperature = temperature;
        self
    }

    /// Sets density in kg/m³.
    pub fn density(mut self, density: i32) -> Self {
        self.density = density;
        self
    }

    /// Sets viscosity.
    pub fn viscosity(mut self, viscosity: u32) -> Self {
        self.viscosity = viscosity;
        self
    }

    /// Sets emitted light level (clamped to `0..=15`).
    pub fn light_level(mut self, light_level: u8) -> Self {
        self.light_level = light_level.min(15);
        self
    }

    /// Disables automatic bucket generation and points the fluid at a custom bucket item ID
    /// (for fluids like `nutritional_paste` that use a custom bucket item).
    pub fn custom_bucket(mut self, bucket_item_id: impl Into<String>) -> Self {
        self.world_fluid.bucket = false;
        self.world_fluid.bucket_item = Some(bucket_item_id.into());
        self
    }

    /// Renders the companion `data/<ns>/sunrise/fluid/<path>.json` object carrying the
    /// `FluidType` numbers and client sprite/tint.
    pub fn to_sunrise_fluid_json(&self, render: &FluidRenderSpec) -> serde_json::Value {
        serde_json::json!({
            "sprite": render.still_texture,
            "tint": render.tint,
            "temperature": self.temperature,
            "density": self.density,
            "viscosity": self.viscosity,
            "light_level": self.light_level,
        })
    }
}

/// Compile-time typed handle for a Mekanism fluid (`FluidRegistryObject`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FluidEntry {
    id: RegistryId,
    is_world_fluid: bool,
}

impl FluidEntry {
    /// Creates a world-fluid handle (still + `flowing_<name>` + `<name>_bucket` + liquid block)
    /// in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
            is_world_fluid: true,
        }
    }

    /// Creates a world-fluid handle in the `"mekanism"` namespace.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Creates a tank-only fluid handle (no flowing form, liquid block, or bucket).
    pub const fn tank_only(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
            is_world_fluid: false,
        }
    }

    /// Returns the underlying [`RegistryId`] of the still fluid.
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Whether this fluid exists in the world (with flowing form, block, and bucket).
    pub const fn is_world_fluid(self) -> bool {
        self.is_world_fluid
    }

    /// Canonical ID of the flowing variant (`<ns>:flowing_<path>`, `FluidDeferredRegister.java:136`).
    pub fn flowing_id(self) -> String {
        format!("{}:flowing_{}", self.namespace(), self.name())
    }

    /// Canonical ID of the bucket item (`<ns>:<path>_bucket`, `FluidDeferredRegister.java:137`).
    pub fn bucket_id(self) -> String {
        format!("{}:{}_bucket", self.namespace(), self.name())
    }

    /// Returns the liquid block's [`BlockEntry`] (same ID as the still fluid, no block item).
    pub const fn block_entry(self) -> BlockEntry {
        BlockEntry::block_only(self.id.namespace_str(), self.id.path_str())
    }

    /// Owned translation key `block.<ns>.<path>` matching `FluidDeferredRegister.java:128`
    /// (`rl.toLanguageKey("block")`).
    pub fn fluid_translation_key(self) -> String {
        self.language_key("block")
    }

    /// Translatable display name (`FluidRegistryObject.getTextComponent`).
    pub fn translated_name(self) -> Text {
        Text::translate(self.fluid_translation_key(), Vec::new())
    }

    /// Requests this fluid's still [`FluidKey`] (and derived keys when `is_world_fluid`) in
    /// `Hooks::register` without declaring it (for referencing a fluid declared elsewhere).
    pub fn request(self, r: &mut dyn Registrar) -> ResolvedFluid {
        let id_str = self.id_string();
        let still = r.fluid_key(&id_str);
        if self.is_world_fluid {
            let flowing = r.fluid_key(&self.flowing_id());
            let bucket = r.item_key(&self.bucket_id());
            let block = r.block_key(&id_str);
            ResolvedFluid {
                id: self.id,
                still,
                flowing: Some(flowing),
                bucket: Some(bucket),
                block: Some(block),
            }
        } else {
            ResolvedFluid {
                id: self.id,
                still,
                flowing: None,
                bucket: None,
                block: None,
            }
        }
    }

    /// Resolves this fluid's still key from a live [`Host`].
    pub fn resolve_still(self, host: &dyn Host) -> Option<FluidKey> {
        host.fluid_key(&self.id_string())
    }
}

impl NamedEntry for FluidEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Startup-resolved fluid handle wrapping Sunrise's [`FluidKey`] and optional world-fluid keys
/// (`FluidRegistryObject`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResolvedFluid {
    id: RegistryId,
    still: FluidKey,
    flowing: Option<FluidKey>,
    bucket: Option<ItemKey>,
    block: Option<BlockKey>,
}

impl ResolvedFluid {
    /// Returns the compile-time [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Returns the resolved still [`FluidKey`].
    pub const fn still_key(self) -> FluidKey {
        self.still
    }

    /// Returns the resolved flowing [`FluidKey`], if this is a world fluid.
    pub const fn flowing_key(self) -> Option<FluidKey> {
        self.flowing
    }

    /// Returns the resolved bucket [`ItemKey`], if this fluid has a bucket.
    pub const fn bucket_key(self) -> Option<ItemKey> {
        self.bucket
    }

    /// Returns the resolved liquid [`BlockKey`], if this is a world fluid.
    pub const fn block_key(self) -> Option<BlockKey> {
        self.block
    }

    /// Creates a [`FluidStack`] of `amount` millibuckets (`FluidRegistryObject.asStack`).
    pub fn as_stack(self, amount: u32) -> FluidStack {
        FluidStack::new(self.still, amount)
    }

    /// Creates a [`FluidResource`] for this still fluid (`FluidRegistryObject.asResource`).
    pub fn as_resource(self) -> FluidResource {
        FluidResource::of(&self.as_stack(1))
    }

    /// Returns `true` if `other` equals this fluid's still key.
    pub fn is_still(self, other: FluidKey) -> bool {
        self.still == other
    }
}

impl NamedEntry for ResolvedFluid {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Fluid declaration helper over [`mod_api::Registrar`] (`FluidDeferredRegister`).
pub struct FluidRegister;

impl FluidRegister {
    /// Declares a world fluid (still + flowing + block + optional generated bucket) during
    /// `Hooks::register`, returning its [`ResolvedFluid`].
    pub fn register_world(
        r: &mut dyn Registrar,
        entry: FluidEntry,
        props: &FluidPropertiesSpec,
    ) -> ResolvedFluid {
        let id_str = entry.id_string();
        let still = r.declare_world_fluid(&id_str, props.world_fluid.clone());
        let flowing_id = props
            .world_fluid
            .flowing
            .clone()
            .unwrap_or_else(|| entry.flowing_id());
        let block_id = props
            .world_fluid
            .block
            .clone()
            .unwrap_or_else(|| id_str.clone());
        let bucket_id = if props.world_fluid.bucket {
            Some(
                props
                    .world_fluid
                    .bucket_item
                    .clone()
                    .unwrap_or_else(|| entry.bucket_id()),
            )
        } else {
            props.world_fluid.bucket_item.clone()
        };
        let flowing = r.fluid_key(&flowing_id);
        let block = r.block_key(&block_id);
        let bucket = bucket_id.as_deref().map(|id| r.item_key(id));
        ResolvedFluid {
            id: entry.id,
            still,
            flowing: Some(flowing),
            bucket,
            block: Some(block),
        }
    }

    /// Declares a tank-only fluid during `Hooks::register` via [`Registrar::declare_fluid`].
    pub fn register_tank_only(r: &mut dyn Registrar, entry: FluidEntry) -> ResolvedFluid {
        let still = r.declare_fluid(&entry.id_string());
        ResolvedFluid {
            id: entry.id,
            still,
            flowing: None,
            bucket: None,
            block: None,
        }
    }

    /// Attaches a [`FluidPart`] to a declared world fluid during `Hooks::register`.
    pub fn attach_part<P: FluidPart>(r: &mut dyn Registrar, entry: FluidEntry, part: P) {
        r.fluid_part(&entry.id_string(), part);
    }

    /// Convenience helper returning the [`ItemEntry`] for a custom bucket item (such as
    /// `nutritional_paste_bucket`).
    pub const fn custom_bucket_entry(namespace: &'static str, path: &'static str) -> ItemEntry {
        ItemEntry::new(namespace, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closest_map_color_matches_mekanism_reference_cases() {
        // CommonColors.WHITE -> MapColor.NONE (0)
        assert_eq!(closest_map_color(0xFFFF_FFFF), 0);
        // Pure red 0xFF_FF0000 -> MapColor.FIRE (id 4, col 16711680 = 0xFF0000)
        assert_eq!(closest_map_color(0xFFFF_0000), 4);
        // Pure black 0xFF_000000: TERRACOTTA_BLACK (id 51, RGB 37,22,16 -> CompuPhase dist 5519)
        // is closer than COLOR_BLACK (id 29, RGB 25,25,25 -> CompuPhase dist 5622).
        assert_eq!(closest_map_color(0xFF00_0000), 51);
        // Exact COLOR_BLACK RGB (0x191919) matches id 29 with distance 0.
        assert_eq!(closest_map_color(0xFF19_1919), 29);
        // Brine tint 0xFFFEEF9C (MekanismFluids.BRINE) -> non-zero valid MapColor id
        let brine = closest_map_color(0xFFFEEF9C);
        assert!(brine > 0 && (brine as usize) < VANILLA_MAP_COLORS.len());
    }

    #[test]
    fn fluid_entry_derives_flowing_bucket_and_translation_keys() {
        const BRINE: FluidEntry = FluidEntry::mekanism("brine");
        assert_eq!(BRINE.id_string(), "mekanism:brine");
        assert_eq!(BRINE.flowing_id(), "mekanism:flowing_brine");
        assert_eq!(BRINE.bucket_id(), "mekanism:brine_bucket");
        assert_eq!(BRINE.block_entry().id_string(), "mekanism:brine");
        assert!(!BRINE.block_entry().has_item());
        assert_eq!(BRINE.fluid_translation_key(), "block.mekanism.brine");
    }
}
