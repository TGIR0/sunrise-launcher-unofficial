//! What the launcher's search (`command_search`) reads of the installed mods and packs and of
//! the Sunrise registry, and how it shows one of them on its page. Reads what is in memory or a few small files; writes
//! nothing.
use super::*;
use std::sync::Arc;
use sunrise_launcher::packs::Kind;

impl Launcher {
    /// The selected profile's installed mods: each one's name and its icon's address.
    pub(crate) fn mods_for_search(&mut self) -> Vec<(String, String, Option<String>)> {
        self.mods_refresh();
        self.rows()
            .into_iter()
            .map(|row| (row.id, row.title, row.icon))
            .collect()
    }

    /// Its resource packs, then its shader packs: each one's kind, name and picture.
    pub(crate) fn packs_for_search(
        &mut self,
    ) -> Vec<(Kind, String, String, Option<Arc<gpui::Image>>)> {
        self.load_packs_list(self.mods_home());
        let packs = &self.game_packs;
        packs
            .resource
            .iter()
            .map(|(pack, icon)| {
                (
                    pack.kind,
                    pack.file.clone(),
                    pack.title.clone(),
                    icon.clone(),
                )
            })
            .chain(
                packs
                    .shader
                    .iter()
                    .map(|pack| (pack.kind, pack.file.clone(), pack.title.clone(), None)),
            )
            .collect()
    }

    /// The page of the installed mod called `title` (or with that id): its own page, as Home's
    /// card opens it. False when the profile has no such mod.
    pub(crate) fn open_mod_named(&mut self, title: &str) -> bool {
        self.mods_refresh();
        let Some(row) = self
            .rows()
            .into_iter()
            .find(|row| row.title == title || row.id == title)
        else {
            return false;
        };
        self.mods_show_installed_project(&row);
        true
    }

    /// The Sunrise registry's mods, once its list is read: each one's project id, name and
    /// icon's path. Asks for the list when it hasn't been read, so a later search finds them.
    pub(crate) fn registry_for_search(&mut self) -> Vec<(String, String, Option<String>)> {
        self.ensure_v2_catalog(false);
        match &self.mods_state.v2_catalog {
            V2Catalog::Ready { cards, .. } => cards
                .iter()
                .map(|card| (card.id.clone(), card.name.clone(), card.icon.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// How many mods the registry list holds once read, without asking for it.
    pub(crate) fn registry_count(&self) -> usize {
        match &self.mods_state.v2_catalog {
            V2Catalog::Ready { cards, .. } => cards.len(),
            _ => 0,
        }
    }

    /// A registry mod's icon, checked against its content address.
    pub(crate) fn registry_icon(&mut self, id: &str, rel: &str) -> Option<std::path::PathBuf> {
        self.v2_mod_image(id, rel, sunrise_launcher::browser::images::ROW)
    }

    /// A registry mod's page, opened from Discover so Back returns there.
    pub(crate) fn open_registry_mod(&mut self, id: String) {
        self.navigate(Page::Discover);
        self.mods_show_v2_project(id);
    }

    /// Discover's Mods tab with `query` in its search field, every category shown.
    pub(crate) fn open_discover_searching(&mut self, query: &str) {
        self.navigate(Page::Discover);
        let m = &mut self.mods_state;
        m.find.set(query.to_owned());
        m.filters.text = query.to_owned();
        m.filters.category = None;
        m.limit = 0;
    }
}
