// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Horizontal chunk/block XZ range scoped to a dimension (`mekanism.common.lib.math.Range3D`).

use mod_api::Identifier;
use std::fmt;
use std::hash::{Hash, Hasher};

/// Horizontal `(x_min..=x_max, z_min..=z_max)` range in a dimension (`mekanism.common.lib.math.Range3D`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct Range3D {
    pub x_min: i32,
    pub z_min: i32,
    pub x_max: i32,
    pub z_max: i32,
    pub dimension: Identifier,
}

impl Range3D {
    pub const fn new(
        x_min: i32,
        z_min: i32,
        x_max: i32,
        z_max: i32,
        dimension: Identifier,
    ) -> Self {
        Self {
            x_min,
            z_min,
            x_max,
            z_max,
            dimension,
        }
    }
}

impl Hash for Range3D {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.x_min.hash(state);
        self.z_min.hash(state);
        self.x_max.hash(state);
        self.z_max.hash(state);
        self.dimension.namespace().hash(state);
        self.dimension.path().hash(state);
    }
}

impl fmt::Display for Range3D {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[Range3D: {}, {}, {}, {}, dim={}]",
            self.x_min,
            self.z_min,
            self.x_max,
            self.z_max,
            self.dimension.as_str()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_matches_mekanism() {
        let dim = Identifier::parse("minecraft:overworld").unwrap();
        let range = Range3D::new(-10, -20, 30, 40, dim);
        assert_eq!(
            range.to_string(),
            "[Range3D: -10, -20, 30, 40, dim=minecraft:overworld]"
        );
    }
}
