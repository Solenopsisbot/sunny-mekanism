// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's operator commands, advancement table and criteria triggers, tag keys and the
//! API service access (`mekanism.common.command`, `mekanism.common.advancements`,
//! `mekanism.common.tags`, `mekanism.common.service`).
//!
//! Package E22 of the Mekanism → Sunrise port. The pieces:
//!
//! - [`command`]: `/mek` and its subcommands, registered as typed usages through
//!   `Hooks::register_commands` (see the crate's [`register`]).
//! - [`advancements`]: [`advancements::MekanismAdvancements`], the id/parent table, and
//!   [`advancements::triggers`], the twelve triggers, fired with
//!   `PlayerRef::trigger_criterion`.
//! - [`tags`]: every tag key `MekanismTags` names, per registry.
//! - [`service`]: [`service::MekanismAccess`], what `Mekanism.common.service` hands the API.

pub mod advancements;
pub mod command;
pub mod lang;
pub mod service;
pub mod tags;

pub use command::{CommandServices, register};
pub use lang::CmdLang;
