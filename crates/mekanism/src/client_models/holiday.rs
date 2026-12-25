// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use crate::base::holiday::{Holiday, HolidayManager, YearlyDate};
use mod_api::{Identifier, RegisterBlockStateModelsEvent};

/// ClientRegistration.java:517-522 and HolidayBasedModelSelector.java:33-55.
/// The carried cases retain the default variant's transform. A missing answer
/// selects that default, including when holidays are disabled in local config.
pub fn register_block_state_models(event: &mut RegisterBlockStateModelsEvent<'_>) {
    event.register_model_property(
        Identifier::parse("mekanism:holiday_selector").expect("valid holiday property"),
        move |_| {
            active_holiday(HolidayManager::are_holidays_enabled(), YearlyDate::today())
                .map(str::to_owned)
        },
    );
}

fn active_holiday(enabled: bool, date: YearlyDate) -> Option<&'static str> {
    Holiday::ALL
        .into_iter()
        .find(|holiday| enabled && holiday.matches_date(date))
        .map(Holiday::serialized_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::holiday::Month;

    #[test]
    fn miner_holidays_follow_local_date_and_config() {
        let april = YearlyDate::new(Month::April, 1);
        assert_eq!(active_holiday(true, april), Some("AprilFools"));
        assert_eq!(active_holiday(false, april), None);
        assert_eq!(
            active_holiday(true, YearlyDate::new(Month::May, 4)),
            Some("May4")
        );
        assert_eq!(active_holiday(true, YearlyDate::new(Month::May, 5)), None);
    }
}
