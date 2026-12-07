// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Simple `major.minor.build` version record (`mekanism.common.lib.Version`).

use std::fmt;
use std::str::FromStr;

/// Mekanism's 3-part version (`major.minor.build`) (`mekanism.common.lib.Version`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, mod_api::Wire)]
pub struct Version {
    pub major: i32,
    pub minor: i32,
    pub build: i32,
}

impl Version {
    pub const fn new(major: i32, minor: i32, build: i32) -> Self {
        Self {
            major,
            minor,
            build,
        }
    }

    /// The artifact's numeric components, as in Version.java:17-23.
    /// Evaluate in a const block so an unrepresentable build cannot ship.
    pub const fn from_cargo(major: &str, minor: &str, patch: &str) -> Self {
        const fn component(text: &str) -> i32 {
            match i32::from_str_radix(text, 10) {
                Ok(number) => number,
                Err(_) => panic!("package version component exceeds Mekanism's integer range"),
            }
        }
        Self::new(component(major), component(minor), component(patch))
    }

    /// Parses a version formatted with `.` or `:` separators (`Version.get(String)`).
    ///
    /// Matches Java's `s.replace('.', ':').split(":")` (which trims trailing empty segments) and
    /// requires exactly 3 `i32` components.
    pub fn parse(s: &str) -> Option<Self> {
        let mut parts: Vec<&str> = s.split(['.', ':']).collect();
        while parts.last() == Some(&"") {
            parts.pop();
        }
        if parts.len() != 3 {
            return None;
        }
        let major = parts[0].parse::<i32>().ok()?;
        let minor = parts[1].parse::<i32>().ok()?;
        let build = parts[2].parse::<i32>().ok()?;
        Some(Self::new(major, minor, build))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.build)
    }
}

impl FromStr for Version {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s).ok_or("invalid Mekanism version string; expected major.minor.build")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_format_and_compare() {
        let v = Version::parse("10.8.0").unwrap();
        assert_eq!(v, Version::new(10, 8, 0));
        assert_eq!(v.to_string(), "10.8.0");
        assert_eq!(Version::parse("10:8:0"), Some(v));
        assert_eq!(Version::parse("10.8:0"), Some(v));
        assert_eq!(Version::parse("10.8"), None);
        assert_eq!(Version::parse("10.8.0.1"), None);
        assert_eq!(Version::parse("10.x.0"), None);
        assert_eq!(Version::parse(""), None);

        assert!(Version::new(9, 9, 9) < Version::new(10, 0, 0));
        assert!(Version::new(10, 7, 9) < Version::new(10, 8, 0));
        assert!(Version::new(10, 8, 0) < Version::new(10, 8, 1));
    }
}
