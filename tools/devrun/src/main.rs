//! The game with `crates/mekanism` and any enabled Mekanism addon modules compiled in for local
//! development and headless verification.
//!
//! The shape is `sunrise-hot-paths-game`'s in the game repository: the game's fixed entry
//! (`sunrise_mod_host::main_with`) handed each selected mod's `ModEntry` and the build record of
//! its adjacent package (`<exe dir>/sunrise-native-mods/<id>/`, read by
//! `Runtime::load_with_builtins`). The code is linked in, so there is no SDK, no dylib and no game
//! rebuild per edit: after the first build, an edit recompiles only the touched mod crate(s) and
//! relinks this executable.
//!
//! Supported Cargo feature combinations:
//! - default (no features): core alone (`mekanism`)
//! - `--features generators`: core + Generators (`mekanism`, `mekanismgenerators`)
//! - `--features tools`: core + Tools (`mekanism`, `mekanismtools`)
//! - `--features additions`: core + Additions (`mekanism`, `mekanismadditions`)
//! - `--features all`: all four modules together
//!
//! Every `*_VERSION` must equal the `version` in the corresponding `crates/<crate>/sunrise-mod.toml`:
//! the game compares the two before it loads each package's assets and data.
use mod_api::__private::native::BuiltMod;
use mod_api::{ModEntry, Side};

const CORE_ID: &str = "mekanism";
const CORE_VERSION: &str = "10.8.0";

#[cfg(feature = "generators")]
const GENERATORS_ID: &str = "mekanismgenerators";
#[cfg(feature = "generators")]
const GENERATORS_VERSION: &str = "10.8.0";

#[cfg(feature = "tools")]
const TOOLS_ID: &str = "mekanismtools";
#[cfg(feature = "tools")]
const TOOLS_VERSION: &str = "10.8.0";

#[cfg(feature = "additions")]
const ADDITIONS_ID: &str = "mekanismadditions";
#[cfg(feature = "additions")]
const ADDITIONS_VERSION: &str = "10.8.0";

static BUILT: &[BuiltMod] = &[
    BuiltMod {
        id: CORE_ID,
        version: CORE_VERSION,
        side: Side::Both,
    },
    #[cfg(feature = "generators")]
    BuiltMod {
        id: GENERATORS_ID,
        version: GENERATORS_VERSION,
        side: Side::Both,
    },
    #[cfg(feature = "tools")]
    BuiltMod {
        id: TOOLS_ID,
        version: TOOLS_VERSION,
        side: Side::Both,
    },
    #[cfg(feature = "additions")]
    BuiltMod {
        id: ADDITIONS_ID,
        version: ADDITIONS_VERSION,
        side: Side::Both,
    },
];

fn entries() -> Vec<ModEntry> {
    #[allow(unused_mut)]
    let mut mods = vec![ModEntry::new(CORE_ID, mekanism::hooks())];
    #[cfg(feature = "generators")]
    mods.push(ModEntry::new(GENERATORS_ID, devrun_generators::hooks()));
    #[cfg(feature = "tools")]
    mods.push(ModEntry::new(TOOLS_ID, devrun_tools::hooks()));
    #[cfg(feature = "additions")]
    mods.push(ModEntry::new(ADDITIONS_ID, devrun_additions::hooks()));
    mods
}

fn main() {
    let startup = sunrise_client::entry::prepare();
    std::hint::black_box(&sunrise_mod_package::holder::CAPABILITY);
    sunrise_mod_host::main_with(entries(), BUILT, &[], startup);
}
