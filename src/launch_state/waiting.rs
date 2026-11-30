//! A Play that waits for something to finish before it goes on: a game download, or the list of
//! builds. What it waits for decides when it continues.
use super::*;

/// Takes the Play waiting for `tag`'s install, when `tag` is what finished. Another install
/// finishing first leaves it where it is, still waiting for its own.
pub(crate) fn take_waiting_for<T>(slot: &mut Option<(T, String)>, tag: &str) -> Option<T> {
    if slot.as_ref().is_some_and(|(_, wanted)| wanted == tag) {
        slot.take().map(|(waiting, _)| waiting)
    } else {
        None
    }
}

/// Whether the build `target` names is installed.
pub(crate) fn on_disk(target: Option<&str>) -> bool {
    target.is_some_and(|tag| backend::installed().iter().any(|found| found == tag))
}

impl Launcher {
    /// The release list has just arrived: a Play that was pressed while it loaded goes on by
    /// itself, or says why the list is missing.
    pub(crate) fn resume_after_release_list(&mut self) {
        let Some(intent) = self.ui.after_list.take() else {
            return;
        };
        match &self.releases {
            Load::Failed(error) => self.client_error = Some(error.clone()),
            _ => self.resume_play(intent),
        }
    }

    /// Whether a pressed Play has to wait for the release list: no build to play is on disk
    /// and none can be picked from a list that is still loading.
    pub(crate) fn waits_for_release_list(&self, target: Option<&str>) -> bool {
        !on_disk(target) && matches!(self.releases, Load::Loading)
    }
}

#[cfg(test)]
mod tests {
    use super::take_waiting_for;

    #[test]
    fn another_install_finishing_leaves_the_waiting_play_alone() {
        let mut slot = Some(("play", "nightly-2".to_string()));
        assert_eq!(take_waiting_for(&mut slot, "nightly-1"), None);
        assert!(slot.is_some());
        assert_eq!(take_waiting_for(&mut slot, "nightly-2"), Some("play"));
        assert!(slot.is_none());
        assert_eq!(take_waiting_for(&mut slot, "nightly-2"), None);
    }
}
