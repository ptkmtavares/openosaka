//! The inputs of a session: [`Command`] and the names and limits it accepts (registry actions, item receivers, speed and
//! time ratio).

use openosaka_sim::{
    items::RECEIVERS,
    registry::{ENTRIES, Kind},
};

use super::error::CommandError;

