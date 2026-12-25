// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.
// Compile the offline contracts alongside their live observers. Cargo does not discover
// tests in the generated game binary or nested test directories on its own.
#[path = "pa/cases/additions/observer.rs"]
pub mod additions;
#[path = "pa/cases/e16/observer.rs"]
pub mod e16;
#[path = "pa/cases/e2/observer.rs"]
pub mod e2;
#[path = "pa/cases/e3b/observer.rs"]
pub mod e3b;
#[path = "pa/cases/e3c/observer.rs"]
pub mod e3c;
#[path = "pa/cases/e3d/observer.rs"]
pub mod e3d;
#[path = "pa/cases/e4/observer.rs"]
pub mod e4;
#[path = "pa/cases/formed_core/observer.rs"]
pub mod formed_core;
#[path = "pa/cases/gear/observer.rs"]
pub mod gear;
#[path = "pa/cases/models/observer.rs"]
pub mod models;
#[path = "pa/cases/multiplayer/observer.rs"]
pub mod multiplayer;
#[path = "pa/cases/power/observer.rs"]
pub mod power;
#[path = "pa/cases/screens/observer.rs"]
pub mod screens;
#[path = "pa/cases/stations/observer.rs"]
pub mod stations;
#[path = "pa/cases/tools/observer.rs"]
pub mod tools;
#[path = "pa/cases/transport/observer.rs"]
pub mod transport;
#[path = "pa/cases/travel/observer.rs"]
pub mod travel;
#[path = "pa/cases/worldgen/observer.rs"]
pub mod worldgen;

// Installing parts or shutting a fixture down replaces process-wide mod tables.
// A separate mutex per observer lets another family tear down a running test.
static REGISTRY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
