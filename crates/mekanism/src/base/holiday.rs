// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Holiday greetings, sound swaps, custom mod icon, and Pride Robit skins
//! (`mekanism.common.base.holiday`).

use crate::lang::MekanismLang;
use mekanism_api::text::{EnumColor, LangEntry, TextArg, build, color};
use mekanism_config::MekanismConfig;
use mod_api::{Identifier, Text};
use serde::{Deserialize, Serialize};
use std::sync::{LazyLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Base Robit skin ID (`MekanismRobitSkins.BASE`).
pub const BASE_ROBIT_SKIN_ID: &str = "mekanism:robit";

/// Pride month custom mod icon (`Holiday.Pride.MOD_ICON`).
pub const PRIDE_MOD_ICON_ID: &str = "mekanism:pride_icon.png";

/// Pride flag bar RGB colors (`RobitPrideSkinData.PRIDE.getColor()`).
pub const PRIDE_FLAG_COLORS: [u32; 6] = [
    0xFFD1_2229,
    0xFFF6_8A1E,
    0xFFFD_E01A,
    0xFF00_7940,
    0xFF24_408E,
    0xFF73_2982,
];

/// All 11 Pride Robit skin IDs in `RobitPrideSkinData` declaration order.
pub const PRIDE_ROBIT_SKIN_IDS: [&str; 11] = [
    "mekanism:pride",
    "mekanism:lesbian",
    "mekanism:trans",
    "mekanism:aro",
    "mekanism:ace",
    "mekanism:bi",
    "mekanism:enby",
    "mekanism:pan",
    "mekanism:gay",
    "mekanism:agender",
    "mekanism:genderfluid",
];

/// Christmas machine sound replacements (`Holiday.XMAS_FILTERABLE_SOUNDS`).
pub const XMAS_FILTERABLE_SOUNDS: [(&str, &str); 5] = [
    (
        "mekanism:tile.machine.enrichment_chamber",
        "mekanism:tile.christmas.1",
    ),
    (
        "mekanism:tile.machine.metallurgic_infuser",
        "mekanism:tile.christmas.2",
    ),
    (
        "mekanism:tile.machine.purification_chamber",
        "mekanism:tile.christmas.3",
    ),
    (
        "mekanism:tile.machine.energized_smelter",
        "mekanism:tile.christmas.4",
    ),
    ("mekanism:tile.machine.crusher", "mekanism:tile.christmas.5"),
];

/// Calendar month (1 = January .. 12 = December) matching `java.time.Month`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Month {
    January = 1,
    February = 2,
    March = 3,
    April = 4,
    May = 5,
    June = 6,
    July = 7,
    August = 8,
    September = 9,
    October = 10,
    November = 11,
    December = 12,
}

impl Month {
    pub const fn from_number(month: u8) -> Option<Self> {
        match month {
            1 => Some(Self::January),
            2 => Some(Self::February),
            3 => Some(Self::March),
            4 => Some(Self::April),
            5 => Some(Self::May),
            6 => Some(Self::June),
            7 => Some(Self::July),
            8 => Some(Self::August),
            9 => Some(Self::September),
            10 => Some(Self::October),
            11 => Some(Self::November),
            12 => Some(Self::December),
            _ => None,
        }
    }
}

/// Date predicate (`mekanism.common.base.holiday.KnownDate`).
pub trait KnownDate {
    fn is_today(&self, today: YearlyDate) -> bool;
}

/// Specific month + day (`mekanism.common.base.holiday.YearlyDate`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct YearlyDate {
    pub month: Month,
    pub day: u8,
}

impl YearlyDate {
    pub const fn new(month: Month, day: u8) -> Self {
        Self { month, day }
    }

    /// Returns today's UTC `(year, YearlyDate)` computed from `SystemTime::now()` using Howard
    /// Hinnant's civil-from-days algorithm (zero external crate dependencies).
    pub fn today_utc() -> (i32, Self) {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        civil_from_unix_days(secs.div_euclid(86_400))
    }
}

impl KnownDate for YearlyDate {
    fn is_today(&self, today: YearlyDate) -> bool {
        *self == today
    }
}

/// Whole calendar month (`mekanism.common.base.holiday.MonthlyDate`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MonthlyDate {
    pub month: Month,
}

impl MonthlyDate {
    pub const fn new(month: Month) -> Self {
        Self { month }
    }
}

impl KnownDate for MonthlyDate {
    fn is_today(&self, today: YearlyDate) -> bool {
        self.month == today.month
    }
}

/// Converts days since 1970-01-01 into `(year, YearlyDate)`.
fn civil_from_unix_days(days_since_epoch: i64) -> (i32, YearlyDate) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = (y + i64::from(m <= 2)) as i32;
    let month = Month::from_number(m).expect("valid calendar month");
    (year, YearlyDate::new(month, d))
}

/// Formatted holiday chat greeting (`mekanism.common.base.holiday.HolidayMessage`).
#[derive(Clone, Debug, PartialEq)]
pub struct HolidayMessage {
    pub themed_lines: Text,
    pub lines: Vec<Text>,
}

impl HolidayMessage {
    pub fn new(themed_lines: Text, lines: Vec<Text>) -> Self {
        Self {
            themed_lines,
            lines,
        }
    }

    /// Expands this greeting into the exact chat lines sent to the player: top border, body lines,
    /// and closing border (`Holiday#notify`).
    pub fn to_chat_lines(&self) -> Vec<Text> {
        let mut out = Vec::with_capacity(self.lines.len() + 2);
        out.push(
            MekanismLang::HolidayBorder.translate_args(&[
                TextArg::from(self.themed_lines.clone()),
                TextArg::EnumColor(EnumColor::DarkBlue),
                TextArg::from(
                    MekanismLang::GenericSquareBracket
                        .translate_args(&[TextArg::from(MekanismLang::Mekanism)]),
                ),
            ]),
        );
        out.extend(self.lines.iter().cloned());
        out.push(MekanismLang::HolidayBorder.translate_args(&[
            TextArg::from(self.themed_lines.clone()),
            TextArg::EnumColor(EnumColor::DarkBlue),
            TextArg::from("[=======]"),
        ]));
        out
    }
}

/// Mekanism's five seasonal holidays (`mekanism.common.base.holiday.Holiday`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Holiday {
    AprilFools,
    Christmas,
    May4,
    NewYear,
    Pride,
}

impl Holiday {
    /// All five holidays in upstream declaration order (`Holiday.VALUES`).
    pub const ALL: [Self; 5] = [
        Self::AprilFools,
        Self::Christmas,
        Self::May4,
        Self::NewYear,
        Self::Pride,
    ];

    /// Serialized name matching Java `Holiday#getSerializedName()` (`Enum#name()`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::AprilFools => "AprilFools",
            Self::Christmas => "Christmas",
            Self::May4 => "May4",
            Self::NewYear => "NewYear",
            Self::Pride => "Pride",
        }
    }

    /// Returns whether `today` falls on this holiday.
    pub fn matches_date(self, today: YearlyDate) -> bool {
        match self {
            Self::AprilFools => YearlyDate::new(Month::April, 1).is_today(today),
            Self::Christmas => YearlyDate::new(Month::December, 25).is_today(today),
            Self::May4 => YearlyDate::new(Month::May, 4).is_today(today),
            Self::NewYear => YearlyDate::new(Month::January, 1).is_today(today),
            Self::Pride => MonthlyDate::new(Month::June).is_today(today),
        }
    }

    /// Returns `true` if this holiday randomizes the base Robit skin (`Holiday#isRobitSkinRandomizer`).
    pub const fn is_robit_skin_randomizer(self) -> bool {
        matches!(self, Self::Pride)
    }

    /// Returns the custom mod icon identifier, if any (`Holiday#customModIcon`).
    pub fn custom_mod_icon(self) -> Option<Identifier> {
        match self {
            Self::Pride => Some(Identifier::parse(PRIDE_MOD_ICON_ID).expect("valid icon id")),
            _ => None,
        }
    }

    /// Returns sound remappings for this holiday (`Holiday#getFilterableSounds`).
    pub const fn filterable_sounds(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Christmas => &XMAS_FILTERABLE_SOUNDS,
            _ => &[],
        }
    }

    /// Picks a base Robit skin ID using `next_index(len) -> 0..len` (`Holiday#randomBaseSkin`).
    pub fn random_base_skin(self, next_index: impl FnOnce(usize) -> usize) -> &'static str {
        match self {
            Self::Pride => {
                let idx = next_index(PRIDE_ROBIT_SKIN_IDS.len()) % PRIDE_ROBIT_SKIN_IDS.len();
                PRIDE_ROBIT_SKIN_IDS[idx]
            }
            _ => BASE_ROBIT_SKIN_ID,
        }
    }

    /// Builds this holiday's greeting message for `player_name` and `year`, or `None` for
    /// April Fools (`Holiday#getMessage`).
    pub fn message(self, player_name: Text, year: i32) -> Option<HolidayMessage> {
        match self {
            Self::AprilFools => None,
            Self::Christmas => Some(HolidayMessage::new(
                themed_lines_enum(13, &[EnumColor::DarkGreen, EnumColor::DarkRed]),
                vec![
                    MekanismLang::ChristmasLineOne.translate_colored_args(
                        EnumColor::Red,
                        &[
                            TextArg::EnumColor(EnumColor::DarkBlue),
                            TextArg::from(player_name),
                        ],
                    ),
                    MekanismLang::ChristmasLineTwo.translate_colored(EnumColor::Red),
                    MekanismLang::ChristmasLineThree.translate_colored(EnumColor::Red),
                    MekanismLang::ChristmasLineFour.translate_colored(EnumColor::Red),
                    MekanismLang::HolidaySignature.translate_colored(EnumColor::DarkGray),
                ],
            )),
            Self::May4 => Some(HolidayMessage::new(
                themed_lines_enum(
                    15,
                    &[
                        EnumColor::Black,
                        EnumColor::Gray,
                        EnumColor::Black,
                        EnumColor::Yellow,
                        EnumColor::Black,
                    ],
                ),
                vec![MekanismLang::May4LineOne.translate_colored_args(
                    EnumColor::Gray,
                    &[
                        TextArg::EnumColor(EnumColor::DarkBlue),
                        TextArg::from(player_name),
                    ],
                )],
            )),
            Self::NewYear => Some(HolidayMessage::new(
                themed_lines_enum(13, &[EnumColor::White, EnumColor::Yellow]),
                vec![
                    MekanismLang::NewYearLineOne.translate_colored_args(
                        EnumColor::Aqua,
                        &[
                            TextArg::EnumColor(EnumColor::DarkBlue),
                            TextArg::from(player_name),
                        ],
                    ),
                    MekanismLang::NewYearLineTwo.translate_colored(EnumColor::Aqua),
                    MekanismLang::NewYearLineThree
                        .translate_colored_args(EnumColor::Aqua, &[TextArg::from(year)]),
                    MekanismLang::HolidaySignature.translate_colored(EnumColor::DarkGray),
                ],
            )),
            Self::Pride => Some(HolidayMessage::new(
                themed_lines_rgb(12, &PRIDE_FLAG_COLORS),
                vec![
                    MekanismLang::PrideLineOne.translate_colored_args(
                        EnumColor::Pink,
                        &[
                            TextArg::EnumColor(EnumColor::DarkBlue),
                            TextArg::from(player_name),
                        ],
                    ),
                    MekanismLang::PrideLineTwo.translate_colored(EnumColor::Pink),
                    MekanismLang::PrideLineThree.translate_colored(EnumColor::Pink),
                    MekanismLang::HolidaySignature.translate_colored(EnumColor::DarkGray),
                ],
            )),
        }
    }
}

/// Builds a dashed divider line cycling through `colors` (`Holiday.getThemedLines(int, EnumColor...)`).
pub fn themed_lines_enum(amount: usize, colors: &[EnumColor]) -> Text {
    let mut component = Text::literal("");
    for i in 0..amount {
        component = component.append(build(&[
            TextArg::EnumColor(colors[i % colors.len()]),
            TextArg::from("-"),
        ]));
    }
    component
}

/// Builds a dashed divider line cycling through RGB/ARGB colors (`Holiday.getThemedLines(int, int...)`).
pub fn themed_lines_rgb(amount: usize, colors: &[u32]) -> Text {
    let mut component = Text::literal("");
    for i in 0..amount {
        component = component.append(color(Text::literal("-"), colors[i % colors.len()]));
    }
    component
}

#[derive(Default)]
struct HolidayState {
    initialized: bool,
    last_date: Option<YearlyDate>,
    is_today: [bool; 5],
    has_notified: [bool; 5],
    holidays_notified: bool,
    mod_icon_holiday: Option<Holiday>,
    robit_skin_holiday: Option<Holiday>,
    sound_holiday: Option<Holiday>,
}

/// Tracks today's active holidays, notification state, sound overrides, and Robit skins
/// (`mekanism.common.base.holiday.HolidayManager`).
#[derive(Default)]
pub struct HolidayManager {
    state: RwLock<HolidayState>,
}

static GLOBAL_HOLIDAY_MANAGER: LazyLock<HolidayManager> = LazyLock::new(HolidayManager::new);

impl HolidayManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Process-wide singleton matching `HolidayManager`.
    pub fn global() -> &'static Self {
        &GLOBAL_HOLIDAY_MANAGER
    }

    /// Returns whether holiday features are enabled in `Mekanism/local.toml`.
    pub fn are_holidays_enabled() -> bool {
        MekanismConfig::local().holidays.get()
    }

    /// Initializes the manager for the current date (`HolidayManager.init`).
    pub fn init(&self) {
        let (_, today) = YearlyDate::today_utc();
        self.update_for_date(today);
        self.state
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .initialized = true;
        log::info!("Initialized HolidayManager.");
    }

    /// Refreshes active holidays for `date` (`HolidayManager.updateToday`).
    pub fn update_for_date(&self, date: YearlyDate) {
        let mut guard = self.state.write().unwrap_or_else(|e| e.into_inner());
        guard.last_date = Some(date);
        guard.holidays_notified = false;
        guard.mod_icon_holiday = None;
        guard.robit_skin_holiday = None;
        guard.sound_holiday = None;

        for (idx, holiday) in Holiday::ALL.iter().copied().enumerate() {
            let active = holiday.matches_date(date);
            guard.is_today[idx] = active;
            if !active {
                guard.has_notified[idx] = false;
            } else {
                if guard.mod_icon_holiday.is_none() && holiday.custom_mod_icon().is_some() {
                    guard.mod_icon_holiday = Some(holiday);
                }
                if guard.robit_skin_holiday.is_none() && holiday.is_robit_skin_randomizer() {
                    guard.robit_skin_holiday = Some(holiday);
                }
                if guard.sound_holiday.is_none() && !holiday.filterable_sounds().is_empty() {
                    guard.sound_holiday = Some(holiday);
                }
            }
        }
    }

    /// Ensures the cached date matches today (lazy rollover check replacing Java's midnight timer).
    fn ensure_current_date(&self) {
        let (_, today) = YearlyDate::today_utc();
        let needs_update = self
            .state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .last_date
            != Some(today);
        if needs_update {
            self.update_for_date(today);
        }
    }

    /// Returns whether `holiday` is active on the currently tracked date.
    pub fn is_today(&self, holiday: Holiday) -> bool {
        let guard = self.state.read().unwrap_or_else(|e| e.into_inner());
        guard.is_today[holiday as usize]
    }

    /// Collects pending holiday chat lines for the current date (marking today as notified)
    /// (`HolidayManager.notify`).
    pub fn collect_notifications(&self, player_name: Text, year: i32, enabled: bool) -> Vec<Text> {
        let mut guard = self.state.write().unwrap_or_else(|e| e.into_inner());
        if guard.holidays_notified {
            return Vec::new();
        }
        guard.holidays_notified = true;
        if !enabled {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (idx, holiday) in Holiday::ALL.iter().copied().enumerate() {
            if guard.is_today[idx] && !guard.has_notified[idx] {
                if let Some(msg) = holiday.message(player_name.clone(), year) {
                    out.extend(msg.to_chat_lines());
                }
                guard.has_notified[idx] = true;
            }
        }
        out
    }

    /// Returns the holiday-filtered sound ID if a sound holiday is active and enabled, otherwise
    /// returns `sound_id` unchanged (`HolidayManager.filterSound`).
    pub fn filter_sound<'a>(&self, sound_id: &'a str, enabled: bool) -> &'a str {
        if !enabled {
            return sound_id;
        }
        let guard = self.state.read().unwrap_or_else(|e| e.into_inner());
        if let Some(holiday) = guard.sound_holiday {
            for &(from, to) in holiday.filterable_sounds() {
                if from == sound_id {
                    return to;
                }
            }
        }
        sound_id
    }

    /// Returns the holiday-filtered sound ID using today's date and `MekanismConfig::local().holidays`.
    pub fn filter_sound_today<'a>(&self, sound_id: &'a str) -> &'a str {
        self.ensure_current_date();
        self.filter_sound(sound_id, Self::are_holidays_enabled())
    }

    /// Picks a base Robit skin ID for the tracked date (`HolidayManager.getRandomBaseSkin`).
    pub fn random_base_skin(
        &self,
        enabled: bool,
        next_index: impl FnOnce(usize) -> usize,
    ) -> &'static str {
        if !enabled {
            return BASE_ROBIT_SKIN_ID;
        }
        let guard = self.state.read().unwrap_or_else(|e| e.into_inner());
        match guard.robit_skin_holiday {
            Some(holiday) => holiday.random_base_skin(next_index),
            None => BASE_ROBIT_SKIN_ID,
        }
    }

    /// Returns whether a Robit-skin holiday is active on the tracked date (`HolidayManager.hasRobitSkinsToday`).
    pub fn has_robit_skins_today(&self, enabled: bool) -> bool {
        enabled
            && self
                .state
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .robit_skin_holiday
                .is_some()
    }

    /// Returns today's custom mod icon identifier, if any (`HolidayManager.getCustomModIconToday`).
    pub fn custom_mod_icon_today(&self, enabled: bool) -> Option<Identifier> {
        if !enabled {
            return None;
        }
        self.state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .mod_icon_holiday
            .and_then(Holiday::custom_mod_icon)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::text::TextContent;

    #[test]
    fn civil_date_conversion_matches_known_dates() {
        // 1970-01-01
        assert_eq!(
            civil_from_unix_days(0),
            (1970, YearlyDate::new(Month::January, 1))
        );
        // 2025-12-25 = 20447 days since epoch
        assert_eq!(
            civil_from_unix_days(20_447),
            (2025, YearlyDate::new(Month::December, 25))
        );
        // 2024-02-29 (leap day) = 19782 days since epoch
        assert_eq!(
            civil_from_unix_days(19_782),
            (2024, YearlyDate::new(Month::February, 29))
        );
    }

    #[test]
    fn christmas_filters_machine_sounds_and_notifies_once() {
        let mgr = HolidayManager::new();
        mgr.update_for_date(YearlyDate::new(Month::December, 25));

        assert!(mgr.is_today(Holiday::Christmas));
        assert!(!mgr.is_today(Holiday::Pride));
        assert_eq!(
            mgr.filter_sound("mekanism:tile.machine.enrichment_chamber", true),
            "mekanism:tile.christmas.1"
        );
        assert_eq!(
            mgr.filter_sound("mekanism:tile.machine.crusher", true),
            "mekanism:tile.christmas.5"
        );
        assert_eq!(
            mgr.filter_sound("mekanism:tile.machine.enrichment_chamber", false),
            "mekanism:tile.machine.enrichment_chamber"
        );
        assert_eq!(
            mgr.filter_sound("mekanism:tile.machine.laser", true),
            "mekanism:tile.machine.laser"
        );

        let lines = mgr.collect_notifications(Text::literal("Steve"), 2026, true);
        // Border + 4 christmas lines + signature + closing border = 7 lines
        assert_eq!(lines.len(), 7);
        assert!(matches!(
            &lines[0].content,
            TextContent::Translatable { key, .. } if key == MekanismLang::HolidayBorder.key()
        ));
        // Second call same day does not re-notify
        assert!(
            mgr.collect_notifications(Text::literal("Steve"), 2026, true)
                .is_empty()
        );
    }

    #[test]
    fn pride_month_sets_icon_and_randomizes_robit_skin() {
        let mgr = HolidayManager::new();
        mgr.update_for_date(YearlyDate::new(Month::June, 15));

        assert!(mgr.is_today(Holiday::Pride));
        assert!(mgr.has_robit_skins_today(true));
        assert!(!mgr.has_robit_skins_today(false));
        assert_eq!(
            mgr.custom_mod_icon_today(true)
                .as_ref()
                .map(Identifier::as_str),
            Some("mekanism:pride_icon.png")
        );
        assert_eq!(mgr.custom_mod_icon_today(false), None);
        assert_eq!(mgr.random_base_skin(true, |_| 2), "mekanism:trans");
        assert_eq!(mgr.random_base_skin(false, |_| 2), BASE_ROBIT_SKIN_ID);

        // Moving out of June clears Pride and resets notification state
        mgr.update_for_date(YearlyDate::new(Month::July, 1));
        assert!(!mgr.is_today(Holiday::Pride));
        assert!(!mgr.has_robit_skins_today(true));
        assert_eq!(mgr.custom_mod_icon_today(true), None);
    }

    #[test]
    fn new_year_may4_and_april_fools_match_upstream() {
        let mgr = HolidayManager::new();

        mgr.update_for_date(YearlyDate::new(Month::April, 1));
        assert!(mgr.is_today(Holiday::AprilFools));
        // April Fools has no chat message
        assert!(
            mgr.collect_notifications(Text::literal("Alex"), 2026, true)
                .is_empty()
        );

        mgr.update_for_date(YearlyDate::new(Month::May, 4));
        let may4 = mgr.collect_notifications(Text::literal("Luke"), 2026, true);
        assert_eq!(may4.len(), 3); // top border + 1 line + bottom border

        mgr.update_for_date(YearlyDate::new(Month::January, 1));
        let ny = mgr.collect_notifications(Text::literal("Alex"), 2027, true);
        assert_eq!(ny.len(), 6); // top border + 3 lines + signature + bottom border
    }
}
