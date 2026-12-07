// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's packets (`mekanism.common.network`, package C5) ported to Sunrise's native mod
//! API payloads.
//!
//! Mekanism registers one NeoForge `CustomPacketPayload` per message on `mekanism:<name>`, each
//! with a `StreamCodec` over its fields. Sunrise registers payloads on the same channel
//! identifiers, and a typed payload's body is its value's [`Wire`](mod_api::Wire) encoding
//! (`docs/modding/src/concepts/wire-types.md`): little-endian fixed-width numbers, a length
//! before every string and collection, and no envelope. So the port keeps Mekanism's **field
//! order and widths** — a `VAR_INT` is a 32-bit integer, a `STRING_UTF8` an owned `String`, a
//! `BYTE` an `i8` — and the byte length of each field follows Wire's rules instead of
//! `FriendlyByteBuf`'s. [`mapping`] states every width used and what each NeoForge codec became.
//!
//! # What is here
//!
//! | Mekanism | This crate |
//! |---|---|
//! | `to_server/…` (38 payloads) | [`to_server`], one module per Mekanism sub-package |
//! | `to_client/…` (18 payloads) | [`to_client`], one module per Mekanism sub-package |
//! | `PacketUtils` | [`utils`] |
//! | `MekClickType`, `to_client/container/property/PropertyType` | [`codec`], [`property`] |
//! | `BulkQIOData` | [`qio`] |
//! | `TransporterStack.STREAM_CODEC` | [`transporter`] |
//! | `BaseFilter.GENERIC_STREAM_CODEC`'s dispatch | [`filter`] |
//!
//! [`channel`] holds every registered identifier in one table, which is what
//! [`register`] walks and what the tests check against Mekanism's own list.
//!
//! # Handlers
//!
//! This package owns the wire, not the machinery behind it: a handler that needs package C4's
//! side configuration, E3b's digital miner, E6's filters, E16's QIO, E19's robit or a menu window
//! is a documented `LATER(<package>)` at the point where the work would start, and returns
//! `Ok(())` after opening it. `PORTING.md` lists them per payload and `docs/gaps/port-c5.md`
//! the API surface that is missing rather than merely unported.

/// Declares the storage one value registration installs once, and its accessor.
///
/// # One value per process, one per test thread
///
/// A native mod registers once per process, so outside tests the storage is a `OnceLock`: the first
/// installation wins and a second is a mistake worth logging.
///
/// Under `#[cfg(test)]` it is a `thread_local!` instead, because a test is not a process load.
/// `mod_api::testing::with_mods` gives each test its own payload table with its own load id
/// (`sunrise-mod-api/src/parts/payloads.rs`), and a token is refused as
/// `PayloadSendError::StaleToken` by any other load's table. Two tests in one binary therefore
/// cannot share a process-wide token: whichever registered first would own it and every later test
/// would send with a token of a load that no longer answers. Per-thread storage matches the
/// fixture's own thread-local Parts, so a test's token is always the one its own registration
/// handed out, whatever order the tests run in. The accessor still answers `&'static`, so each
/// install leaks one value (a test-only, bounded leak, one per registration per slot).
///
/// The slot is not only for tokens: a function pointer a registration installs once
/// (`to_server/robit.rs`'s handler) has the same lifetime and the same split, so it declares its
/// storage here too.
macro_rules! installed_once {
    ($cell:ident, $ty:ty, $accessor:ident, $doc:literal) => {
        #[cfg(not(test))]
        static $cell: std::sync::OnceLock<$ty> = std::sync::OnceLock::new();
        #[cfg(test)]
        thread_local! {
            static $cell: std::cell::RefCell<Option<&'static $ty>> =
                const { std::cell::RefCell::new(None) };
        }

        #[doc = $doc]
        pub fn $accessor() -> Option<&'static $ty> {
            #[cfg(not(test))]
            {
                $cell.get()
            }
            #[cfg(test)]
            {
                $cell.with_borrow(|value| *value)
            }
        }
    };
}

/// Declares one payload's sending token, the handle registration fills and other packages send
/// through.
///
/// Each payload module keeps its own token: registration returns it, `Hooks::register` hands the
/// registrar in, and a sender outside this package (a GUI, a transmitter's tick) reaches it
/// through the module's `channel()`. The storage itself is [`installed_once!`]'s, so a token has
/// exactly the process/test split described there.
macro_rules! payload_token {
    ($token:ident, $accessor:ident, $ty:ty, $direction:ident) => {
        installed_once!(
            $token,
            mod_api::$direction<$ty>,
            $accessor,
            "The sending token, once this payload's registration ran."
        );
    };
}

/// Installs a value into a slot [`payload_token!`] or [`installed_once!`] declared: the payload
/// token registration handed back, or the function pointer a package installs once.
macro_rules! install_once {
    ($cell:ident, $value:expr) => {
        #[cfg(not(test))]
        {
            if $cell.set($value).is_err() {
                log::error!("mekanism: {} was already registered", stringify!($cell));
            }
        }
        // A test may install into the same slot again in a later `with_mods` scope, which is a new
        // load with its own token; the previous one stays reachable only through its own load.
        #[cfg(test)]
        $cell.with_borrow_mut(|value| {
            if value.replace(Box::leak(Box::new($value))).is_some() {
                log::error!("mekanism: {} was installed twice", stringify!($cell));
            }
        });
    };
}

pub mod channel;
pub mod codec;
pub mod filter;
pub mod mapping;
pub mod property;
pub mod qio;
pub mod to_client;
pub mod to_server;
pub mod transporter;
pub mod utils;

#[cfg(test)]
mod tests;

pub use channel::{Direction, Payload, register, register_into};
