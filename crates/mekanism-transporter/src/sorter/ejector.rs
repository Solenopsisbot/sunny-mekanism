// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::*;
use mekanism_api::transaction::simulate;
use mod_api::TransactionContext;
use std::sync::Mutex;

/// The pathfinder may advance its selection while predicting a route. This attempt's cursor
/// becomes the resident cursor only when the source and destination have both committed.
pub struct Ejector {
    home: BlockSide,
    selection: Mutex<(bool, Option<SidedBlockPos>)>,
}

impl Ejector {
    pub fn new(home: BlockSide, rotate: bool, next: Option<SidedBlockPos>) -> Self {
        Self {
            home,
            selection: Mutex::new((rotate, next)),
        }
    }
}

impl AdvancedTransportEjector for Ejector {
    fn round_robin_target(&self) -> Option<SidedBlockPos> {
        self.selection.lock().expect("sorter cursor poisoned").1
    }
    fn set_round_robin_target(&self, target: Option<SidedBlockPos>) {
        self.selection.lock().expect("sorter cursor poisoned").1 = target;
    }
    fn round_robin(&self) -> bool {
        self.selection.lock().expect("sorter cursor poisoned").0
    }
    fn toggle_round_robin(&self) {
        let mut selection = self.selection.lock().expect("sorter cursor poisoned");
        *selection = (!selection.0, None);
    }
    fn can_send_home(&self, host: &mut dyn ServerHost, item: &ItemResource, amount: i32) -> bool {
        if amount == 0 {
            return true;
        }
        let Ok(amount) = u32::try_from(amount) else {
            return false;
        };
        let Some(back) = self
            .home
            .level
            .capability(host, &ITEMS, self.home.pos, self.home.side)
        else {
            return false;
        };
        match simulate(host, |host, tx| back.insert(host, tx, item, amount)) {
            Ok(inserted) => inserted > 0,
            Err(error) => {
                log::error!("Sorter return probe failed: {error:?}");
                false
            }
        }
    }
    fn send_home(
        &self,
        host: &mut dyn ServerHost,
        request: &TransitRequest,
        tx: &TransactionContext,
    ) -> TransitResponse {
        if !host.transaction_matches(Some(tx)) {
            log::error!("Sorter return received a stale transaction");
            return TransitResponse::empty();
        }
        let back = self
            .home
            .level
            .capability(host, &ITEMS, self.home.pos, self.home.side);
        request.add_to_inventory(host, back.as_ref().map(|handler| handler as &Items), 0)
    }
}
