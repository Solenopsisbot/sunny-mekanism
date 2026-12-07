// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.SpecialColors`: the two colour atlases the GUI reads its colours from.
//!
//! A colour atlas is a row of pixels in a 16×16 image; entry `i` is the pixel at `(i % 16, i / 16)`
//! of `textures/colormap/gui_objects.png` or `gui_text.png`. A resource pack can recolour any entry,
//! and a transparent pixel falls back to the default the entry registered with, so the order here
//! *is* the atlas layout: the indices must never shift.
//!
//! The mechanics (the resolver, the pixel mapping and the parser) are package E11's
//! [`ColorAtlas`](mekanism_render::lib_render::ColorAtlas); this module is the list.

use mekanism_api::text::EnumColor;
use mekanism_api::tier::BaseTier;
use mekanism_render::colour::WHITE;
use mekanism_render::lib_render::{ATLAS_SIZE, ColorAtlas};
use mod_api::{ClientReloadContext, Identifier};
use std::fmt;

/// `SpecialColors.GUI_OBJECTS`'s texture (`MekanismRenderer.parseColorAtlas`).
pub const GUI_OBJECTS_TEXTURE: &str = "mekanism:textures/colormap/gui_objects.png";
/// `SpecialColors.GUI_TEXT`'s texture.
pub const GUI_TEXT_TEXTURE: &str = "mekanism:textures/colormap/gui_text.png";
/// `MekanismRenderer.onStitch` (`MekanismRenderer.java:218`): `EnumColor` colormap texture.
pub const PRIMARY_TEXTURE: &str = "mekanism:textures/colormap/primary.png";
/// `MekanismRenderer.onStitch` (`MekanismRenderer.java:219`): `BaseTier` colormap texture.
pub const TIERS_TEXTURE: &str = "mekanism:textures/colormap/tiers.png";

/// Resource ID under `FileToIdConverter::new("textures/colormap", ".png")` for `gui_objects.png`.
pub const GUI_OBJECTS_ID: &str = "mekanism:gui_objects";
/// Resource ID under `FileToIdConverter::new("textures/colormap", ".png")` for `gui_text.png`.
pub const GUI_TEXT_ID: &str = "mekanism:gui_text";
/// Resource ID under `FileToIdConverter::new("textures/colormap", ".png")` for `primary.png`.
pub const PRIMARY_ID: &str = "mekanism:primary";
/// Resource ID under `FileToIdConverter::new("textures/colormap", ".png")` for `tiers.png`.
pub const TIERS_ID: &str = "mekanism:tiers";

/// Typed error returned when decoding or applying a colormap PNG fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColorAtlasError {
    /// Missing PNG signature or truncated/malformed chunk framing.
    InvalidPng(&'static str),
    /// Unsupported PNG header parameters (interlacing, bit depth, or colour type).
    UnsupportedPng(String),
    /// Malformed zlib header, checksum, or DEFLATE stream.
    InvalidZlib(&'static str),
    /// Decoded dimensions are too small for the 16-wide atlas or entry count.
    TooSmall {
        atlas: &'static str,
        width: u32,
        height: u32,
        needed_entries: usize,
    },
}

impl fmt::Display for ColorAtlasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPng(msg) => write!(f, "invalid PNG colormap: {msg}"),
            Self::UnsupportedPng(msg) => write!(f, "unsupported PNG colormap: {msg}"),
            Self::InvalidZlib(msg) => write!(f, "invalid zlib stream in PNG colormap: {msg}"),
            Self::TooSmall {
                atlas,
                width,
                height,
                needed_entries,
            } => write!(
                f,
                "colormap '{atlas}' is {width}x{height}, too small for {needed_entries} entries"
            ),
        }
    }
}

impl std::error::Error for ColorAtlasError {}

/// Decoded RGBA colormap image in row-major packed ARGB (`0xAARRGGBB`) order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedColormap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

impl DecodedColormap {
    /// Extracts the first `count` entries using Java `ColorAtlas.loadColorAtlas`'s exact pixel
    /// lookup `image.getPixel(i % ATLAS_SIZE, i / ATLAS_SIZE)` (`ColorAtlas.java:63-64`).
    pub fn sample_entries(
        &self,
        atlas: &'static str,
        count: usize,
    ) -> Result<Vec<u32>, ColorAtlasError> {
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let x = i % ATLAS_SIZE;
            let y = i / ATLAS_SIZE;
            if x >= self.width as usize || y >= self.height as usize {
                return Err(ColorAtlasError::TooSmall {
                    atlas,
                    width: self.width,
                    height: self.height,
                    needed_entries: count,
                });
            }
            out.push(self.pixels[y * self.width as usize + x]);
        }
        Ok(out)
    }
}

/// Complete client colour-atlas snapshot reloaded from `assets/mekanism/textures/colormap/*.png`
/// (`MekanismRenderer.java:218-222`, `SpecialColors.java:12-52`).
#[derive(Clone, Debug, PartialEq)]
pub struct ColorAtlases {
    /// `SpecialColors.GUI_OBJECTS` and `SpecialColors.GUI_TEXT`.
    pub special: SpecialColors,
    /// `EnumColor.VALUES` (`textures/colormap/primary.png`).
    pub primary: ColorAtlas,
    /// `BaseTier.VALUES` (`textures/colormap/tiers.png`).
    pub tiers: ColorAtlas,
    /// Monotonic client resource reload generation that produced this snapshot.
    pub generation: u64,
}

impl Default for ColorAtlases {
    fn default() -> Self {
        Self::new()
    }
}

impl ColorAtlases {
    /// Builds all four atlases populated with their registered Java defaults (generation 0).
    pub fn new() -> Self {
        let mut primary = ColorAtlas::new();
        for color in EnumColor::ALL {
            primary.register(0xFF00_0000 | color.default_rgb());
        }
        let mut tiers = ColorAtlas::new();
        for tier in BaseTier::ALL {
            tiers.register(0xFF00_0000 | tier.default_rgb());
        }
        Self {
            special: SpecialColors::new(),
            primary,
            tiers,
            generation: 0,
        }
    }

    /// Returns the active ARGB colour for `color` (`EnumColor.getPackedColor`).
    pub fn primary_color(&self, color: EnumColor) -> u32 {
        let index = EnumColor::ALL.iter().position(|c| *c == color).unwrap_or(0);
        self.primary
            .argb(index)
            .unwrap_or(0xFF00_0000 | color.default_rgb())
    }

    /// Returns the active ARGB colour for `tier` (`BaseTier.getPackedColor`).
    pub fn tier_color(&self, tier: BaseTier) -> u32 {
        let index = BaseTier::ALL.iter().position(|t| *t == tier).unwrap_or(0);
        self.tiers
            .argb(index)
            .unwrap_or(0xFF00_0000 | tier.default_rgb())
    }

    /// Builds a fresh [`ColorAtlases`] snapshot by decoding optional PNG overrides for
    /// `gui_objects.png`, `gui_text.png`, `primary.png`, and `tiers.png`.
    ///
    /// Missing PNGs keep Mekanism's registered defaults; transparent pixels (`alpha == 0`) also
    /// fall back to each entry's default (`ColorAtlas.java:65-72`). Malformed PNGs return an
    /// explicit [`ColorAtlasError`] without touching any live snapshot.
    pub fn reload_from_pngs(
        gui_objects_png: Option<&[u8]>,
        gui_text_png: Option<&[u8]>,
        primary_png: Option<&[u8]>,
        tiers_png: Option<&[u8]>,
        generation: u64,
    ) -> Result<Self, ColorAtlasError> {
        let mut next = Self::new();
        next.generation = generation;
        if let Some(bytes) = gui_objects_png {
            let decoded = decode_colormap_png(bytes)?;
            let sampled = decoded.sample_entries("gui_objects", next.special.gui_objects.len())?;
            if !next.special.gui_objects.parse(&sampled) {
                return Err(ColorAtlasError::TooSmall {
                    atlas: "gui_objects",
                    width: decoded.width,
                    height: decoded.height,
                    needed_entries: next.special.gui_objects.len(),
                });
            }
        }
        if let Some(bytes) = gui_text_png {
            let decoded = decode_colormap_png(bytes)?;
            let sampled = decoded.sample_entries("gui_text", next.special.gui_text.len())?;
            if !next.special.gui_text.parse(&sampled) {
                return Err(ColorAtlasError::TooSmall {
                    atlas: "gui_text",
                    width: decoded.width,
                    height: decoded.height,
                    needed_entries: next.special.gui_text.len(),
                });
            }
        }
        if let Some(bytes) = primary_png {
            let decoded = decode_colormap_png(bytes)?;
            let sampled = decoded.sample_entries("primary", next.primary.len())?;
            if !next.primary.parse(&sampled) {
                return Err(ColorAtlasError::TooSmall {
                    atlas: "primary",
                    width: decoded.width,
                    height: decoded.height,
                    needed_entries: next.primary.len(),
                });
            }
        }
        if let Some(bytes) = tiers_png {
            let decoded = decode_colormap_png(bytes)?;
            let sampled = decoded.sample_entries("tiers", next.tiers.len())?;
            if !next.tiers.parse(&sampled) {
                return Err(ColorAtlasError::TooSmall {
                    atlas: "tiers",
                    width: decoded.width,
                    height: decoded.height,
                    needed_entries: next.tiers.len(),
                });
            }
        }
        Ok(next)
    }

    /// Reads Mekanism's four colormap PNGs from a [`ClientReloadContext`] registered with
    /// `FileToIdConverter::new("textures/colormap", ".png")`.
    pub fn reload_from_context(
        context: &ClientReloadContext,
        generation: u64,
    ) -> Result<Self, ColorAtlasError> {
        let gui_objects_id = Identifier::parse(GUI_OBJECTS_ID).expect("valid colormap id");
        let gui_text_id = Identifier::parse(GUI_TEXT_ID).expect("valid colormap id");
        let primary_id = Identifier::parse(PRIMARY_ID).expect("valid colormap id");
        let tiers_id = Identifier::parse(TIERS_ID).expect("valid colormap id");
        Self::reload_from_pngs(
            context.read(&gui_objects_id),
            context.read(&gui_text_id),
            context.read(&primary_id),
            context.read(&tiers_id),
            generation,
        )
    }
}

/// Decodes a non-interlaced PNG image (grayscale, RGB, indexed+PLTE/tRNS, grayscale+alpha, or
/// RGBA, bit depths 1/2/4/8) into row-major ARGB (`0xAARRGGBB`) pixels (`NativeImage.read`).
pub fn decode_colormap_png(bytes: &[u8]) -> Result<DecodedColormap, ColorAtlasError> {
    const SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if bytes.len() < 8 || bytes[..8] != SIG {
        return Err(ColorAtlasError::InvalidPng("missing PNG signature"));
    }
    let mut pos = 8usize;
    let mut header: Option<(u32, u32, u8, u8)> = None;
    let mut palette: Option<&[u8]> = None;
    let mut trns: Option<&[u8]> = None;
    let mut idat = Vec::new();
    let mut saw_iend = false;

    while pos < bytes.len() {
        if pos + 12 > bytes.len() {
            return Err(ColorAtlasError::InvalidPng("truncated chunk header"));
        }
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let chunk_type = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(len)
            .ok_or(ColorAtlasError::InvalidPng("chunk length overflow"))?;
        let crc_end = data_end
            .checked_add(4)
            .ok_or(ColorAtlasError::InvalidPng("chunk crc overflow"))?;
        if crc_end > bytes.len() {
            return Err(ColorAtlasError::InvalidPng("truncated chunk payload"));
        }
        let data = &bytes[data_start..data_end];
        pos = crc_end;

        match chunk_type {
            b"IHDR" => {
                if data.len() != 13 {
                    return Err(ColorAtlasError::InvalidPng("IHDR must be 13 bytes"));
                }
                let width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                let height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                let bit_depth = data[8];
                let color_type = data[9];
                let compression = data[10];
                let filter = data[11];
                let interlace = data[12];
                if width == 0 || height == 0 {
                    return Err(ColorAtlasError::InvalidPng("zero image dimension"));
                }
                if width > 4096 || height > 4096 {
                    return Err(ColorAtlasError::UnsupportedPng(format!(
                        "colormap dimensions {width}x{height} exceed limit"
                    )));
                }
                if compression != 0 || filter != 0 {
                    return Err(ColorAtlasError::UnsupportedPng(format!(
                        "compression={compression} filter={filter}"
                    )));
                }
                if interlace != 0 {
                    return Err(ColorAtlasError::UnsupportedPng(
                        "interlaced PNG colormaps are unsupported".to_owned(),
                    ));
                }
                let valid_combo = matches!(
                    (color_type, bit_depth),
                    (0, 1 | 2 | 4 | 8) | (2, 8) | (3, 1 | 2 | 4 | 8) | (4, 8) | (6, 8)
                );
                if !valid_combo {
                    return Err(ColorAtlasError::UnsupportedPng(format!(
                        "color_type={color_type} bit_depth={bit_depth}"
                    )));
                }
                header = Some((width, height, bit_depth, color_type));
            }
            b"PLTE" => {
                if !data.len().is_multiple_of(3) {
                    return Err(ColorAtlasError::InvalidPng(
                        "PLTE length not a multiple of 3",
                    ));
                }
                palette = Some(data);
            }
            b"tRNS" => {
                trns = Some(data);
            }
            b"IDAT" => {
                idat.extend_from_slice(data);
            }
            b"IEND" => {
                saw_iend = true;
                break;
            }
            _ => {}
        }
    }

    if !saw_iend {
        return Err(ColorAtlasError::InvalidPng("missing IEND chunk"));
    }
    let (width, height, bit_depth, color_type) =
        header.ok_or(ColorAtlasError::InvalidPng("missing IHDR chunk"))?;
    let inflated = inflate_zlib(&idat)?;

    let channels: usize = match color_type {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => unreachable!("validated above"),
    };
    let bits_per_pixel = channels * usize::from(bit_depth);
    let stride = (width as usize * bits_per_pixel).div_ceil(8);
    let bpp = bits_per_pixel.div_ceil(8);
    let expected_raw = height as usize * (stride + 1);
    if inflated.len() != expected_raw {
        return Err(ColorAtlasError::InvalidPng(
            "inflated scanline length does not match IHDR",
        ));
    }

    let mut recon = vec![0u8; height as usize * stride];
    for y in 0..height as usize {
        let row_in = &inflated[y * (stride + 1)..(y + 1) * (stride + 1)];
        let filter = row_in[0];
        let src = &row_in[1..];
        let row_offset = y * stride;
        for x in 0..stride {
            let a = if x >= bpp {
                recon[row_offset + x - bpp]
            } else {
                0
            };
            let b = if y > 0 {
                recon[row_offset - stride + x]
            } else {
                0
            };
            let c = if x >= bpp && y > 0 {
                recon[row_offset - stride + x - bpp]
            } else {
                0
            };
            let v = src[x];
            recon[row_offset + x] = match filter {
                0 => v,
                1 => v.wrapping_add(a),
                2 => v.wrapping_add(b),
                3 => v.wrapping_add(((u16::from(a) + u16::from(b)) >> 1) as u8),
                4 => v.wrapping_add(paeth_predictor(a, b, c)),
                _ => return Err(ColorAtlasError::InvalidPng("unknown PNG scanline filter")),
            };
        }
    }

    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height as usize {
        let row = &recon[y * stride..(y + 1) * stride];
        match color_type {
            6 => {
                for px in row.as_chunks::<4>().0 {
                    pixels.push(pack_argb(px[3], px[0], px[1], px[2]));
                }
            }
            2 => {
                let transparent_rgb = trns.and_then(|t| {
                    (t.len() >= 6).then_some((
                        u16::from_be_bytes([t[0], t[1]]) as u8,
                        u16::from_be_bytes([t[2], t[3]]) as u8,
                        u16::from_be_bytes([t[4], t[5]]) as u8,
                    ))
                });
                for px in row.as_chunks::<3>().0 {
                    let a = if transparent_rgb == Some((px[0], px[1], px[2])) {
                        0
                    } else {
                        255
                    };
                    pixels.push(pack_argb(a, px[0], px[1], px[2]));
                }
            }
            4 => {
                for px in row.as_chunks::<2>().0 {
                    pixels.push(pack_argb(px[1], px[0], px[0], px[0]));
                }
            }
            0 => {
                let transparent_gray = trns
                    .and_then(|t| (t.len() >= 2).then_some(u16::from_be_bytes([t[0], t[1]]) as u8));
                let max_val = ((1u32 << bit_depth) - 1) as u8;
                for x in 0..width as usize {
                    let sample = extract_subbyte(row, x, bit_depth);
                    let scaled = if bit_depth == 8 {
                        sample
                    } else {
                        ((u16::from(sample) * 255) / u16::from(max_val)) as u8
                    };
                    let a = if transparent_gray == Some(sample) {
                        0
                    } else {
                        255
                    };
                    pixels.push(pack_argb(a, scaled, scaled, scaled));
                }
            }
            3 => {
                let plte = palette.ok_or(ColorAtlasError::InvalidPng(
                    "indexed PNG missing PLTE chunk",
                ))?;
                let entries = plte.len() / 3;
                for x in 0..width as usize {
                    let idx = usize::from(extract_subbyte(row, x, bit_depth));
                    if idx >= entries {
                        return Err(ColorAtlasError::InvalidPng("palette index out of bounds"));
                    }
                    let r = plte[idx * 3];
                    let g = plte[idx * 3 + 1];
                    let b = plte[idx * 3 + 2];
                    let a = trns.and_then(|t| t.get(idx).copied()).unwrap_or(255);
                    pixels.push(pack_argb(a, r, g, b));
                }
            }
            _ => unreachable!("validated above"),
        }
    }

    Ok(DecodedColormap {
        width,
        height,
        pixels,
    })
}

fn pack_argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    (u32::from(a) << 24) | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

fn extract_subbyte(row: &[u8], x: usize, bit_depth: u8) -> u8 {
    match bit_depth {
        8 => row[x],
        4 => {
            let byte = row[x / 2];
            if x.is_multiple_of(2) {
                byte >> 4
            } else {
                byte & 0x0F
            }
        }
        2 => {
            let byte = row[x / 4];
            (byte >> (6 - 2 * (x % 4))) & 0x03
        }
        1 => {
            let byte = row[x / 8];
            (byte >> (7 - (x % 8))) & 0x01
        }
        _ => 0,
    }
}

fn paeth_predictor(a: u8, b: u8, c: u8) -> u8 {
    let a_i = i32::from(a);
    let b_i = i32::from(b);
    let c_i = i32::from(c);
    let p = a_i + b_i - c_i;
    let pa = (p - a_i).abs();
    let pb = (p - b_i).abs();
    let pc = (p - c_i).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for &byte in data {
        s1 = (s1 + u32::from(byte)) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u32,
    bit_count: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    fn read_bits(&mut self, n: u8) -> Result<u32, ColorAtlasError> {
        while self.bit_count < n {
            let byte = *self
                .data
                .get(self.byte_pos)
                .ok_or(ColorAtlasError::InvalidZlib(
                    "unexpected end of DEFLATE stream",
                ))?;
            self.byte_pos += 1;
            self.bit_buf |= u32::from(byte) << self.bit_count;
            self.bit_count += 8;
        }
        let mask = if n == 32 { u32::MAX } else { (1u32 << n) - 1 };
        let val = self.bit_buf & mask;
        self.bit_buf >>= n;
        self.bit_count -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let discard = self.bit_count % 8;
        self.bit_buf >>= discard;
        self.bit_count -= discard;
    }

    fn read_u8_aligned(&mut self) -> Result<u8, ColorAtlasError> {
        if self.bit_count >= 8 {
            let v = (self.bit_buf & 0xFF) as u8;
            self.bit_buf >>= 8;
            self.bit_count -= 8;
            return Ok(v);
        }
        let byte = *self
            .data
            .get(self.byte_pos)
            .ok_or(ColorAtlasError::InvalidZlib(
                "unexpected end of aligned stream",
            ))?;
        self.byte_pos += 1;
        Ok(byte)
    }

    fn read_u16_le_aligned(&mut self) -> Result<u16, ColorAtlasError> {
        let lo = self.read_u8_aligned()?;
        let hi = self.read_u8_aligned()?;
        Ok(u16::from_le_bytes([lo, hi]))
    }
}

struct HuffmanTree {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffmanTree {
    fn from_lengths(lengths: &[u8]) -> Result<Self, ColorAtlasError> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if usize::from(len) >= counts.len() {
                return Err(ColorAtlasError::InvalidZlib("Huffman code length > 15"));
            }
            if len > 0 {
                counts[usize::from(len)] += 1;
            }
        }
        let mut offsets = [0u16; 16];
        let mut total = 0u16;
        for bits in 1..16 {
            offsets[bits] = total;
            total = total
                .checked_add(counts[bits])
                .ok_or(ColorAtlasError::InvalidZlib("Huffman table overflow"))?;
        }
        let mut symbols = vec![0u16; usize::from(total)];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let idx = usize::from(offsets[usize::from(len)]);
                offsets[usize::from(len)] += 1;
                symbols[idx] = sym as u16;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, ColorAtlasError> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for bits in 1..16 {
            code |= reader.read_bits(1)? as i32;
            let count = i32::from(self.counts[bits]);
            if code - count < first {
                return self
                    .symbols
                    .get((index + (code - first)) as usize)
                    .copied()
                    .ok_or(ColorAtlasError::InvalidZlib("invalid Huffman symbol"));
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(ColorAtlasError::InvalidZlib("unmatched Huffman code"))
    }
}

fn fixed_trees() -> Result<(HuffmanTree, HuffmanTree), ColorAtlasError> {
    let mut lit_len = [0u8; 288];
    lit_len[0..144].fill(8);
    lit_len[144..256].fill(9);
    lit_len[256..280].fill(7);
    lit_len[280..288].fill(8);
    let dist = [5u8; 32];
    Ok((
        HuffmanTree::from_lengths(&lit_len)?,
        HuffmanTree::from_lengths(&dist)?,
    ))
}

fn inflate_zlib(data: &[u8]) -> Result<Vec<u8>, ColorAtlasError> {
    if data.len() < 6 {
        return Err(ColorAtlasError::InvalidZlib("zlib stream too short"));
    }
    let cmf = data[0];
    let flg = data[1];
    if (cmf & 0x0F) != 8 || ((u16::from(cmf) << 8 | u16::from(flg)) % 31) != 0 {
        return Err(ColorAtlasError::InvalidZlib("invalid zlib header"));
    }
    if (flg & 0x20) != 0 {
        return Err(ColorAtlasError::InvalidZlib(
            "preset zlib dictionary unsupported",
        ));
    }
    let deflate = &data[2..data.len() - 4];
    let expected_adler = u32::from_be_bytes([
        data[data.len() - 4],
        data[data.len() - 3],
        data[data.len() - 2],
        data[data.len() - 1],
    ]);

    let mut reader = BitReader::new(deflate);
    let mut out = Vec::new();
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    const CODE_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];

    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                reader.align_byte();
                let len = reader.read_u16_le_aligned()?;
                let nlen = reader.read_u16_le_aligned()?;
                if len != !nlen {
                    return Err(ColorAtlasError::InvalidZlib(
                        "stored block LEN/NLEN mismatch",
                    ));
                }
                for _ in 0..len {
                    out.push(reader.read_u8_aligned()?);
                }
            }
            1 | 2 => {
                let (lit_tree, dist_tree) = if btype == 1 {
                    fixed_trees()?
                } else {
                    let hlit = reader.read_bits(5)? as usize + 257;
                    let hdist = reader.read_bits(5)? as usize + 1;
                    let hclen = reader.read_bits(4)? as usize + 4;
                    let mut cl_lengths = [0u8; 19];
                    for i in 0..hclen {
                        cl_lengths[CODE_ORDER[i]] = reader.read_bits(3)? as u8;
                    }
                    let cl_tree = HuffmanTree::from_lengths(&cl_lengths)?;
                    let total = hlit + hdist;
                    let mut lengths = Vec::with_capacity(total);
                    while lengths.len() < total {
                        let sym = cl_tree.decode(&mut reader)?;
                        match sym {
                            0..=15 => lengths.push(sym as u8),
                            16 => {
                                let prev = *lengths.last().ok_or(ColorAtlasError::InvalidZlib(
                                    "repeat code 16 with no previous length",
                                ))?;
                                let repeat = reader.read_bits(2)? as usize + 3;
                                lengths.resize(lengths.len() + repeat, prev);
                            }
                            17 => {
                                let repeat = reader.read_bits(3)? as usize + 3;
                                lengths.resize(lengths.len() + repeat, 0);
                            }
                            18 => {
                                let repeat = reader.read_bits(7)? as usize + 11;
                                lengths.resize(lengths.len() + repeat, 0);
                            }
                            _ => {
                                return Err(ColorAtlasError::InvalidZlib(
                                    "invalid code-length sym",
                                ));
                            }
                        }
                    }
                    if lengths.len() != total {
                        return Err(ColorAtlasError::InvalidZlib("code-length table overrun"));
                    }
                    (
                        HuffmanTree::from_lengths(&lengths[..hlit])?,
                        HuffmanTree::from_lengths(&lengths[hlit..])?,
                    )
                };
                loop {
                    let sym = lit_tree.decode(&mut reader)?;
                    match sym {
                        0..=255 => out.push(sym as u8),
                        256 => break,
                        257..=285 => {
                            let idx = usize::from(sym - 257);
                            let length = usize::from(LEN_BASE[idx])
                                + reader.read_bits(LEN_EXTRA[idx])? as usize;
                            let dist_sym = usize::from(dist_tree.decode(&mut reader)?);
                            if dist_sym >= DIST_BASE.len() {
                                return Err(ColorAtlasError::InvalidZlib(
                                    "invalid distance symbol",
                                ));
                            }
                            let dist = usize::from(DIST_BASE[dist_sym])
                                + reader.read_bits(DIST_EXTRA[dist_sym])? as usize;
                            if dist == 0 || dist > out.len() {
                                return Err(ColorAtlasError::InvalidZlib(
                                    "back-reference out of range",
                                ));
                            }
                            for _ in 0..length {
                                let byte = out[out.len() - dist];
                                out.push(byte);
                            }
                        }
                        _ => {
                            return Err(ColorAtlasError::InvalidZlib("invalid literal/length sym"));
                        }
                    }
                }
            }
            _ => {
                return Err(ColorAtlasError::InvalidZlib(
                    "reserved DEFLATE block type 3",
                ));
            }
        }
        if bfinal != 0 {
            break;
        }
    }

    if adler32(&out) != expected_adler {
        return Err(ColorAtlasError::InvalidZlib("Adler-32 checksum mismatch"));
    }
    Ok(out)
}

/// `SpecialColors`'s two atlases, filled in declaration order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpecialColors {
    /// The tabs, graphs and gauges (`GUI_OBJECTS`).
    pub gui_objects: ColorAtlas,
    /// The GUI's text colours (`GUI_TEXT`).
    pub gui_text: ColorAtlas,
}

impl SpecialColors {
    /// Registers every entry in `SpecialColors`'s order (`SpecialColors`'s static initialisers).
    pub fn new() -> Self {
        let mut colours = Self::default();
        for default in OBJECT_COLOURS.iter().copied() {
            colours.gui_objects.register(default);
        }
        for default in TEXT_COLOURS.iter().copied() {
            colours.gui_text.register(default);
        }
        colours
    }

    /// An object entry's current colour (`ColorRegistryObject.argb()`).
    pub fn object(&self, entry: ObjectColour) -> Option<u32> {
        self.gui_objects.argb(entry.index())
    }

    /// A text entry's current colour (`ColorRegistryObject.argb()`).
    pub fn text(&self, entry: TextColour) -> Option<u32> {
        self.gui_text.argb(entry.index())
    }
}

/// The GUI's object colours, in `SpecialColors`'s order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectColour {
    /// `TAB_ENERGY_CONFIG`.
    TabEnergyConfig,
    /// `TAB_FLUID_CONFIG`.
    TabFluidConfig,
    /// `TAB_CHEMICAL_CONFIG`.
    TabChemicalConfig,
    /// `TAB_ITEM_CONFIG`.
    TabItemConfig,
    /// `TAB_HEAT_CONFIG`.
    TabHeatConfig,
    /// `TAB_REDSTONE_CONTROL`.
    TabRedstoneControl,
    /// `TAB_SECURITY`.
    TabSecurity,
    /// `TAB_CONTAINER_EDIT_MODE`.
    TabContainerEditMode,
    /// `TAB_UPGRADE`.
    TabUpgrade,
    /// `TAB_CONFIGURATION`.
    TabConfiguration,
    /// `TAB_TRANSPORTER`.
    TabTransporter,
    /// `TAB_VISUALS`.
    TabVisuals,
    /// `TAB_ROBIT_MENU`.
    TabRobitMenu,
    /// `TAB_FACTORY_SORT`.
    TabFactorySort,
    /// `TAB_QIO_FREQUENCY`.
    TabQioFrequency,
    /// `TAB_RESIZE_CONTROLS`.
    TabResizeControls,
    /// `TAB_LASER_AMPLIFIER`.
    TabLaserAmplifier,
    /// `TAB_CHEMICAL_WASHER`.
    TabChemicalWasher,
    /// `TAB_MULTIBLOCK_MAIN`.
    TabMultiblockMain,
    /// `TAB_MULTIBLOCK_STATS`.
    TabMultiblockStats,
    /// `TAB_CRAFTING_WINDOW`.
    TabCraftingWindow,
    /// `TAB_ARMOR_SLOTS`.
    TabArmorSlots,
    /// `TAB_TARGET_DIRECTION`.
    TabTargetDirection,
    /// `TAB_JEI_REJECTS_TARGET`.
    TabJeiRejectsTarget,
    /// `GRAPH_GRAPHED_VALUE`.
    GraphGraphedValue,
    /// `GRAPH_HOVERED_VALUE`.
    GraphHoveredValue,
    /// `GRAPH_INTEGRAL`.
    GraphIntegral,
    /// `GRAPH_HOVERED_COLUMN`.
    GraphHoveredColumn,
    /// `TAB_RECIPE_BOOK`.
    TabRecipeBook,
    /// `TAB_XP_CONTAINMENT`.
    TabXpContainment,
}

impl ObjectColour {
    /// The entry's pixel in the atlas (`ColorRegistryObject`'s registration order).
    pub const fn index(self) -> usize {
        match self {
            Self::TabEnergyConfig => 0,
            Self::TabFluidConfig => 1,
            Self::TabChemicalConfig => 2,
            Self::TabItemConfig => 3,
            Self::TabHeatConfig => 4,
            Self::TabRedstoneControl => 5,
            Self::TabSecurity => 6,
            Self::TabContainerEditMode => 7,
            Self::TabUpgrade => 8,
            Self::TabConfiguration => 9,
            Self::TabTransporter => 10,
            Self::TabVisuals => 11,
            Self::TabRobitMenu => 12,
            Self::TabFactorySort => 13,
            Self::TabQioFrequency => 14,
            Self::TabResizeControls => 15,
            Self::TabLaserAmplifier => 16,
            Self::TabChemicalWasher => 17,
            Self::TabMultiblockMain => 18,
            Self::TabMultiblockStats => 19,
            Self::TabCraftingWindow => 20,
            Self::TabArmorSlots => 21,
            Self::TabTargetDirection => 22,
            Self::TabJeiRejectsTarget => 23,
            Self::GraphGraphedValue => 24,
            Self::GraphHoveredValue => 25,
            Self::GraphIntegral => 26,
            Self::GraphHoveredColumn => 27,
            Self::TabRecipeBook => 28,
            Self::TabXpContainment => 29,
        }
    }
}

/// The GUI's text colours, in `SpecialColors`'s order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextColour {
    /// `TEXT_TITLE`.
    Title,
    /// `TEXT_HEADING`.
    Heading,
    /// `TEXT_SUBHEADING`.
    Subheading,
    /// `TEXT_SCREEN`.
    Screen,
    /// `TEXT_ACTIVE_BUTTON`.
    ActiveButton,
    /// `TEXT_INACTIVE_BUTTON`.
    InactiveButton,
}

impl TextColour {
    /// The entry's pixel in the atlas.
    pub const fn index(self) -> usize {
        match self {
            Self::Title => 0,
            Self::Heading => 1,
            Self::Subheading => 2,
            Self::Screen => 3,
            Self::ActiveButton => 4,
            Self::InactiveButton => 5,
        }
    }
}

/// Every object entry's default, in registration order.
pub const OBJECT_COLOURS: [u32; 30] = [
    0xFF59C15F, // TAB_ENERGY_CONFIG
    0xFF366BD0, // TAB_FLUID_CONFIG
    0xFFFFDD4F, // TAB_CHEMICAL_CONFIG
    0xFFCFCFCF, // TAB_ITEM_CONFIG
    0xFFFFA160, // TAB_HEAT_CONFIG
    0xFFC9071F, // TAB_REDSTONE_CONTROL
    0xFFFFA160, // TAB_SECURITY
    0xFF366BD0, // TAB_CONTAINER_EDIT_MODE
    WHITE, WHITE,      // TAB_UPGRADE (register() defaults to white)
    WHITE,      // TAB_CONFIGURATION
    WHITE,      // TAB_TRANSPORTER
    WHITE,      // TAB_VISUALS
    WHITE,      // TAB_ROBIT_MENU
    WHITE,      // TAB_FACTORY_SORT
    WHITE,      // TAB_QIO_FREQUENCY
    WHITE,      // TAB_RESIZE_CONTROLS
    WHITE,      // TAB_LASER_AMPLIFIER
    WHITE,      // TAB_CHEMICAL_WASHER
    WHITE,      // TAB_MULTIBLOCK_MAIN
    WHITE,      // TAB_MULTIBLOCK_STATS
    WHITE,      // TAB_CRAFTING_WINDOW
    WHITE,      // TAB_ARMOR_SLOTS
    WHITE,      // TAB_TARGET_DIRECTION
    0xFF28FF74, // GRAPH_GRAPHED_VALUE
    0xFFADDCFF, // GRAPH_HOVERED_VALUE
    0xFF24AF5A, // GRAPH_INTEGRAL
    0xFF6DB8FB, // GRAPH_HOVERED_COLUMN
    WHITE,      // TAB_RECIPE_BOOK
    0xFF80FF20, // TAB_XP_CONTAINMENT
];

/// Every text entry's default, in registration order.
pub const TEXT_COLOURS: [u32; 6] = [
    0xFF404040, // TEXT_TITLE
    0xFF202020, // TEXT_HEADING
    0xFF787878, // TEXT_SUBHEADING
    0xFF3CFE9A, // TEXT_SCREEN
    WHITE,      // TEXT_ACTIVE_BUTTON
    0xFFA0A0A0, // TEXT_INACTIVE_BUTTON
];

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::color_map::SupportsColorMap;

    #[test]
    fn the_atlases_hold_every_entry_in_declaration_order() {
        let colours = SpecialColors::new();
        assert_eq!(colours.gui_objects.len(), 30);
        assert_eq!(colours.gui_text.len(), 6);
        assert_eq!(
            colours.object(ObjectColour::TabEnergyConfig),
            Some(0xFF59C15F)
        );
        assert_eq!(
            colours.object(ObjectColour::TabXpContainment),
            Some(0xFF80FF20)
        );
        assert_eq!(colours.text(TextColour::Screen), Some(0xFF3CFE9A));
    }

    #[test]
    fn an_entry_with_no_default_is_white() {
        // `ColorAtlas.register()` defaults to `CommonColors.WHITE`.
        let colours = SpecialColors::new();
        for entry in [
            ObjectColour::TabUpgrade,
            ObjectColour::TabConfiguration,
            ObjectColour::TabRecipeBook,
        ] {
            assert_eq!(colours.object(entry), Some(WHITE), "{entry:?}");
        }
        assert_eq!(colours.text(TextColour::ActiveButton), Some(WHITE));
    }

    #[test]
    fn the_indices_are_the_atlas_pixels() {
        // Two entries an atlas apart land on different rows of the 16-pixel-wide image.
        assert_eq!(ColorAtlas::entry_pixel(0), (0, 0));
        assert_eq!(ColorAtlas::entry_pixel(15), (15, 0));
        assert_eq!(ColorAtlas::entry_pixel(16), (0, 1));
        assert_eq!(ObjectColour::TabEnergyConfig.index(), 0);
        assert_eq!(ObjectColour::TabFluidConfig.index(), 1);
        assert_eq!(ObjectColour::TabChemicalConfig.index(), 2);
        assert_eq!(ObjectColour::TabItemConfig.index(), 3);
        assert_eq!(ObjectColour::TabHeatConfig.index(), 4);
        assert_eq!(ObjectColour::TabRedstoneControl.index(), 5);
        assert_eq!(ObjectColour::TabSecurity.index(), 6);
        assert_eq!(ObjectColour::TabContainerEditMode.index(), 7);
        assert_eq!(ObjectColour::TabLaserAmplifier.index(), 16);
        assert_eq!(ObjectColour::GraphGraphedValue.index(), 24);
        assert_eq!(ObjectColour::TabXpContainment.index(), 29);
        assert_eq!(TextColour::Title.index(), 0);
        assert_eq!(TextColour::InactiveButton.index(), 5);
    }

    #[test]
    fn a_resource_pack_can_recolour_an_entry() {
        let mut colours = SpecialColors::new();
        // A pack paints every object pixel 0x12345678 and leaves the rest alone.
        let mut pixels = vec![0x1234_5678u32; 30];
        pixels[1] = 0;
        assert!(colours.gui_objects.parse(&pixels));
        assert_eq!(
            colours.object(ObjectColour::TabEnergyConfig),
            Some(0x1234_5678)
        );
        // A transparent pixel falls back to the entry's default.
        assert_eq!(
            colours.object(ObjectColour::TabFluidConfig),
            Some(0xFF366BD0)
        );
    }

    // Exact bytes from `mekanism-src@ae01d09a:src/main/resources/assets/mekanism/textures/colormap/*.png` (MIT).
    const GUI_OBJECTS_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 16, 0, 0, 0, 16, 8,
        6, 0, 0, 0, 31, 243, 255, 97, 0, 0, 0, 80, 73, 68, 65, 84, 56, 79, 99, 136, 60, 24, 255,
        223, 44, 251, 194, 255, 255, 119, 253, 255, 159, 63, 127, 254, 255, 255, 133, 9, 255, 79,
        178, 203, 255, 255, 191, 48, 1, 34, 78, 0, 48, 160, 11, 160, 3, 141, 255, 37, 255, 215,
        222, 249, 255, 95, 101, 125, 212, 255, 220, 29, 191, 255, 255, 255, 255, 255, 127, 195,
        127, 133, 255, 12, 163, 96, 20, 140, 130, 65, 6, 0, 190, 15, 103, 161, 44, 125, 117, 243,
        0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    const GUI_TEXT_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 16, 0, 0, 0, 16, 8,
        6, 0, 0, 0, 31, 243, 255, 97, 0, 0, 0, 42, 73, 68, 65, 84, 56, 79, 99, 112, 112, 112, 248,
        175, 160, 160, 240, 191, 162, 162, 226, 191, 205, 191, 89, 255, 65, 96, 193, 130, 5, 255,
        25, 70, 193, 40, 24, 5, 35, 11, 48, 48, 0, 0, 232, 72, 15, 52, 231, 75, 102, 191, 0, 0, 0,
        0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    const PRIMARY_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 16, 0, 0, 0, 16, 8,
        3, 0, 0, 0, 40, 45, 15, 83, 0, 0, 0, 60, 80, 76, 84, 69, 255, 255, 255, 0, 0, 0, 64, 64,
        64, 54, 107, 208, 89, 193, 95, 164, 96, 217, 255, 161, 96, 207, 207, 207, 0, 243, 208, 201,
        7, 31, 117, 255, 137, 48, 255, 249, 255, 56, 60, 213, 94, 203, 255, 221, 79, 255, 255, 255,
        161, 118, 73, 255, 188, 196, 122, 122, 122, 85, 158, 255, 240, 89, 239, 253, 0, 0, 0, 2,
        116, 82, 78, 83, 0, 0, 118, 147, 205, 56, 0, 0, 0, 29, 73, 68, 65, 84, 24, 25, 99, 100, 98,
        100, 100, 97, 252, 195, 200, 200, 205, 248, 157, 17, 12, 4, 24, 63, 48, 140, 92, 0, 0, 30,
        246, 3, 19, 155, 33, 193, 83, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    const TIERS_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 16, 0, 0, 0, 16, 8,
        6, 0, 0, 0, 31, 243, 255, 97, 0, 0, 0, 56, 73, 68, 65, 84, 56, 141, 99, 136, 255, 191, 227,
        255, 255, 134, 172, 255, 222, 63, 254, 255, 255, 222, 254, 255, 127, 68, 68, 196, 255, 255,
        255, 255, 51, 16, 139, 25, 255, 255, 255, 207, 64, 9, 96, 162, 72, 247, 168, 1, 163, 6,
        140, 26, 64, 61, 3, 0, 33, 253, 50, 187, 248, 47, 176, 247, 0, 0, 0, 0, 73, 69, 78, 68,
        174, 66, 96, 130,
    ];

    /// Builds a minimal stored-DEFLATE 16×16 RGBA PNG from `pixels` (`0xAARRGGBB` row-major) for
    /// resource-pack override tests.
    fn encode_test_rgba_png(pixels: &[u32; 256]) -> Vec<u8> {
        let mut raw = Vec::with_capacity(16 * (1 + 16 * 4));
        for y in 0..16 {
            raw.push(0); // filter = None
            for x in 0..16 {
                let argb = pixels[y * 16 + x];
                raw.push(((argb >> 16) & 0xFF) as u8);
                raw.push(((argb >> 8) & 0xFF) as u8);
                raw.push((argb & 0xFF) as u8);
                raw.push(((argb >> 24) & 0xFF) as u8);
            }
        }
        let mut zlib = vec![0x78, 0x01]; // CMF/FLG valid zlib header
        let len = raw.len() as u16;
        zlib.push(0x01); // BFINAL=1, BTYPE=00 (stored)
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&raw);
        zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

        let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let push_chunk = |out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]| {
            out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(payload);
            out.extend_from_slice(&0u32.to_be_bytes());
        };
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&16u32.to_be_bytes());
        ihdr.extend_from_slice(&16u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        push_chunk(&mut png, b"IHDR", &ihdr);
        push_chunk(&mut png, b"IDAT", &zlib);
        push_chunk(&mut png, b"IEND", &[]);
        png
    }

    #[test]
    fn upstream_colormap_pngs_decode_to_exact_java_colors() {
        let atlases = ColorAtlases::reload_from_pngs(
            Some(GUI_OBJECTS_PNG),
            Some(GUI_TEXT_PNG),
            Some(PRIMARY_PNG),
            Some(TIERS_PNG),
            1,
        )
        .expect("decode all four upstream Mekanism colormaps");
        assert_eq!(atlases.generation, 1);
        for (idx, expected) in OBJECT_COLOURS.iter().copied().enumerate() {
            assert_eq!(
                atlases.special.gui_objects.argb(idx),
                Some(expected),
                "gui_objects[{idx}]"
            );
        }
        for (idx, expected) in TEXT_COLOURS.iter().copied().enumerate() {
            assert_eq!(
                atlases.special.gui_text.argb(idx),
                Some(expected),
                "gui_text[{idx}]"
            );
        }
        for color in EnumColor::ALL {
            assert_eq!(
                atlases.primary_color(color),
                color.packed_color(),
                "primary[{color:?}]"
            );
        }
        for tier in BaseTier::ALL {
            assert_eq!(
                atlases.tier_color(tier),
                tier.packed_color(),
                "tiers[{tier:?}]"
            );
        }
    }

    #[test]
    fn resource_reload_replaces_and_restores_special_and_tier_colors() {
        let mut custom_objects = [0u32; 256];
        custom_objects[ObjectColour::TabEnergyConfig.index()] = 0xFF11_2233;
        // Transparent pixel at TabFluidConfig keeps the default 0xFF366BD0.
        custom_objects[ObjectColour::TabFluidConfig.index()] = 0x0000_0000;
        let custom_objects_png = encode_test_rgba_png(&custom_objects);

        let mut custom_tiers = [0u32; 256];
        custom_tiers[0] = 0xFFAA_BBCC; // BaseTier::Basic
        let custom_tiers_png = encode_test_rgba_png(&custom_tiers);

        let reloaded = ColorAtlases::reload_from_pngs(
            Some(&custom_objects_png),
            None,
            None,
            Some(&custom_tiers_png),
            2,
        )
        .expect("reload custom pack colormaps");
        assert_eq!(reloaded.generation, 2);
        assert_eq!(
            reloaded.special.object(ObjectColour::TabEnergyConfig),
            Some(0xFF11_2233)
        );
        assert_eq!(
            reloaded.special.object(ObjectColour::TabFluidConfig),
            Some(0xFF36_6BD0)
        );
        assert_eq!(reloaded.tier_color(BaseTier::Basic), 0xFFAA_BBCC);
        assert_eq!(
            reloaded.tier_color(BaseTier::Advanced),
            BaseTier::Advanced.packed_color()
        );

        // Removing the override pack restores Java defaults on the next reload.
        let restored = ColorAtlases::reload_from_pngs(None, None, None, None, 3)
            .expect("restore default colormaps");
        assert_eq!(restored.generation, 3);
        assert_eq!(
            restored.special.object(ObjectColour::TabEnergyConfig),
            Some(0xFF59_C15F)
        );
        assert_eq!(
            restored.tier_color(BaseTier::Basic),
            BaseTier::Basic.packed_color()
        );
    }

    #[test]
    fn malformed_colormap_png_returns_typed_error() {
        assert!(matches!(
            decode_colormap_png(b"not a png"),
            Err(ColorAtlasError::InvalidPng(_))
        ));
    }
}
