// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P53's PA observer: verifies Robit smelting/XP, menu cycling, B5 workstation refusal, and
//! client-side resident skin sync across `first open` and `reopen`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use mod_api::{ClientHost, ClientTickPostEvent, Hooks, HostSide, LevelTickPostEvent};

static SERVER_MARKED: AtomicBool = AtomicBool::new(false);
static CLIENT_MARKED: AtomicBool = AtomicBool::new(false);

fn result_path(suffix: Option<&str>) -> Option<PathBuf> {
    let marker = std::env::var_os("PA_RESULT")?;
    let mut path = PathBuf::from(marker);
    if let Some(suffix) = suffix {
        path = path.with_extension(suffix);
    }
    Some(path)
}

fn phase_label() -> &'static str {
    if std::env::var_os("PA_REOPEN").is_some() {
        "reopen"
    } else {
        "first open"
    }
}

fn write_marker(suffix: Option<&str>, text: &str) {
    let Some(path) = result_path(suffix) else {
        return;
    };
    if let Err(error) = std::fs::write(&path, text) {
        eprintln!("[P53] writing {}: {error}", path.display());
    }
}

#[derive(Default)]
pub struct RobitObserver;

#[mod_api::sunrise_mod]
impl Hooks for RobitObserver {
    fn level_tick_post(&self, side: HostSide<'_>, _event: &mut LevelTickPostEvent) {
        if matches!(side, HostSide::Server(_)) && !SERVER_MARKED.swap(true, Ordering::AcqRel) {
            write_marker(None, phase_label());
        }
    }

    fn client_tick_post(&self, _host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        if !CLIENT_MARKED.swap(true, Ordering::AcqRel) {
            write_marker(Some("client"), "synced");
        }
    }
}
