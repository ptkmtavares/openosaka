//! Where the player was in the menu, kept while it is closed so that opening it again shows the same page.

use super::{Action, ModFilter, SaveSort, SettingsView, State, Tab, reduce};
use crate::{catalog::Group, host::Request};
use openosaka_config::SaveName;

/// The page, selections, searches and ordering the player left the menu on.
#[derive(Debug, Clone)]
pub(crate) struct Position {
    tab: Tab,
    view: SettingsView,
    group: Option<Group>,
    selected_setting: &'static str,
    selected_preset: String,
    selected_save: Option<SaveName>,
    selected_mod: Option<String>,
    settings_search: String,
    saves_search: String,
    mods_search: String,
    save_sort: SaveSort,
    mod_filter: ModFilter,
}

impl State {
    /// Where the player is now.
    pub(crate) fn position(&self) -> Position {
        Position {
            tab: self.tab,
            view: self.view,
            group: self.group,
            selected_setting: self.selected_setting,
            selected_preset: self.selected_preset.clone(),
            selected_save: self.selected_save.clone(),
            selected_mod: self.selected_mod.clone(),
            settings_search: self.settings_search.clone(),
            saves_search: self.saves_search.clone(),
            mods_search: self.mods_search.clone(),
            save_sort: self.save_sort,
            mod_filter: self.mod_filter,
        }
    }

    /// Goes back to `position` in a state that was just opened. A save or a mod that is gone is handled by the pages:
    /// they fall back to the save that plays and to the first mod.
    pub(crate) fn restore(&mut self, position: &Position, out: &mut Vec<Request>) {
        self.tab = position.tab;
        // The tab is already the right one, so this only asks the host for the lists the tab shows.
        reduce(self, Action::Tab(position.tab), out);
        self.view = position.view;
        self.group = position.group;
        self.selected_setting = position.selected_setting;
        self.selected_preset.clone_from(&position.selected_preset);
        if position.selected_save.is_some() {
            self.selected_save.clone_from(&position.selected_save);
        }
        self.selected_mod.clone_from(&position.selected_mod);
        self.settings_search.clone_from(&position.settings_search);
        self.saves_search.clone_from(&position.saves_search);
        self.mods_search.clone_from(&position.mods_search);
        self.save_sort = position.save_sort;
        self.mod_filter = position.mod_filter;
    }
}
