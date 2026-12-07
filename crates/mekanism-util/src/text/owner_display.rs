// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Security owner display formatting (`mekanism.common.util.text.OwnerDisplay`).

use crate::mekanism;
use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg, build};
use mod_api::{ClientHost, PlayerRef, ServerHost, Text};

/// Formatted `"Owner: <name>"` or `"No Owner"` text display
/// (`mekanism.common.util.text.OwnerDisplay`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerDisplay {
    viewer_uuid: Option<u128>,
    owner_uuid: Option<u128>,
    owner_name: Option<String>,
    color_base: bool,
}

impl OwnerDisplay {
    /// Displays an owner without viewer-relative coloring (`OwnerDisplay.of(UUID)`).
    pub fn of(owner_uuid: Option<u128>) -> Self {
        Self::new(None, owner_uuid, None, true)
    }

    /// Displays an owner with an explicit resolved name (`OwnerDisplay.of(UUID, String)`).
    pub fn of_named(owner_uuid: Option<u128>, owner_name: Option<String>) -> Self {
        Self::new(None, owner_uuid, owner_name, true)
    }

    /// Full constructor (`OwnerDisplay.of(Player, UUID, String, boolean)`).
    pub fn new(
        viewer_uuid: Option<u128>,
        owner_uuid: Option<u128>,
        owner_name: Option<String>,
        color_base: bool,
    ) -> Self {
        Self {
            viewer_uuid,
            owner_uuid,
            owner_name,
            color_base,
        }
    }

    /// Resolves the owner name on the server via [`ServerHost`] (`OwnerDisplay.getOwnerName` server path).
    pub fn resolve_server(
        host: &dyn ServerHost,
        viewer: Option<PlayerRef>,
        owner_uuid: Option<u128>,
        owner_name: Option<String>,
        color_base: bool,
    ) -> Self {
        let resolved_name = owner_name
            .or_else(|| owner_uuid.map(|uuid| mekanism::get_last_known_username(host, Some(uuid))));
        Self {
            viewer_uuid: viewer.map(PlayerRef::uuid),
            owner_uuid,
            owner_name: resolved_name,
            color_base,
        }
    }

    /// Resolves the owner name on the client via [`ClientHost`] and an optional client UUID name cache
    /// (`OwnerDisplay.getOwnerName` client path).
    pub fn resolve_client(
        host: &dyn ClientHost,
        viewer: Option<PlayerRef>,
        owner_uuid: Option<u128>,
        owner_name: Option<String>,
        cached_name: Option<String>,
        color_base: bool,
    ) -> Self {
        let resolved_name = owner_name.or(cached_name).or_else(|| {
            owner_uuid.map(|uuid| {
                if let Some(v) = viewer
                    && v.uuid() == uuid
                    && let Some(name) = v.name(host)
                {
                    return name.to_owned();
                }
                if let Some(p) = host.player(uuid)
                    && let Some(name) = p.name(host)
                {
                    return name.to_owned();
                }
                format!("<{}>", mekanism::format_uuid(uuid))
            })
        });
        Self {
            viewer_uuid: viewer.map(PlayerRef::uuid),
            owner_uuid,
            owner_name: resolved_name,
            color_base,
        }
    }
}

impl HasTextComponent for OwnerDisplay {
    fn text_component(&self) -> Text {
        let Some(owner_uuid) = self.owner_uuid else {
            return MekanismLang::NoOwner.translate_colored(EnumColor::Red);
        };
        let display_name = self
            .owner_name
            .clone()
            .unwrap_or_else(|| format!("<{}>", mekanism::format_uuid(owner_uuid)));

        let component = match self.viewer_uuid {
            None => MekanismLang::Owner.translate_args(&[TextArg::from(display_name)]),
            Some(viewer) => {
                let color = if viewer == owner_uuid {
                    EnumColor::BrightGreen
                } else {
                    EnumColor::Red
                };
                MekanismLang::Owner
                    .translate_args(&[TextArg::EnumColor(color), TextArg::from(display_name)])
            }
        };

        if self.color_base {
            build(&[
                TextArg::EnumColor(EnumColor::DarkGray),
                TextArg::from(component),
            ])
        } else {
            component
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::text::TextContent;

    #[test]
    fn owner_display_colors_self_vs_other_and_no_owner() {
        let none = OwnerDisplay::of(None).text_component();
        assert_eq!(none.style.color.as_deref(), Some("#FF383C"));
        assert!(matches!(
            &none.content,
            TextContent::Translatable { key, .. } if key == "owner.mekanism.none"
        ));

        let self_owner =
            OwnerDisplay::new(Some(42), Some(42), Some("Alex".into()), true).text_component();
        assert_eq!(self_owner.style.color.as_deref(), Some("#7A7A7A")); // DARK_GRAY base
        match &self_owner.content {
            TextContent::Translatable { key, arguments, .. } => {
                assert_eq!(key, "owner.mekanism.format");
                assert_eq!(arguments.len(), 1);
                assert_eq!(arguments[0].style.color.as_deref(), Some("#75FF89")); // BRIGHT_GREEN
                assert_eq!(arguments[0].content, TextContent::Literal("Alex".into()));
            }
            other => panic!("expected Translatable, got {other:?}"),
        }

        let other_owner =
            OwnerDisplay::new(Some(1), Some(42), Some("Alex".into()), false).text_component();
        assert_eq!(other_owner.style.color, None);
        match &other_owner.content {
            TextContent::Translatable { arguments, .. } => {
                assert_eq!(arguments[0].style.color.as_deref(), Some("#FF383C")); // RED
            }
            other => panic!("expected Translatable, got {other:?}"),
        }
    }
}
