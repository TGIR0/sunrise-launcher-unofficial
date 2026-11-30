//! The Undo on a toast that says something went to the Trash. The button's press is kept here
//! until the launcher's drain takes it ([`Launcher::toast_tick`]): a toast is drawn in its own
//! view, with only `&mut App`, while putting things back needs the launcher's lists. The files
//! come back off the window's thread, then the list they belong to is read again.
//!
//! On macOS the Trash can't give things back to an app, so the button opens it instead.
use super::*;
use std::path::PathBuf;
use sunrise_launcher::desktop_seams::restore::{self, RestoreError, Trashed};
use sunrise_launcher::skin_library::{self, Saved};

/// What a toast's button does.
pub(crate) enum ToastAction {
    /// Puts back what the toast says went to the Trash; on macOS, opens the Trash.
    Restore(Undo),
}

impl ToastAction {
    /// What the button says.
    pub(super) fn label(&self) -> SharedString {
        let label = match self {
            ToastAction::Restore(_) if restore::can_restore() => tr("Undo"),
            ToastAction::Restore(_) => tr("Open Trash"),
        };
        SharedString::from(label.to_string())
    }
}

/// What a toast's Undo puts back: the `items` that went to the Trash, `name` (what the toast
/// called them, for "Restored {name}"), and the list that shows them again.
pub(crate) struct Undo {
    pub(crate) items: Vec<Trashed>,
    pub(crate) name: String,
    pub(crate) then: Then,
}

/// The list a restored item belongs to, read again once it is back, and anything that has to be
/// written again for it to show (a deleted skin or server was forgotten as well as trashed).
#[derive(Clone, Debug)]
pub(crate) enum Then {
    Worlds,
    /// Resource and shader packs.
    Packs,
    DataPacks,
    Profiles,
    Themes,
    /// The saved skin `saved` of the account `uuid`, listed again.
    Skin {
        uuid: String,
        saved: Saved,
    },
    /// The server `name` in `dir`, added to the list again.
    Server {
        name: String,
        dir: PathBuf,
    },
}

impl Then {
    /// What has to be written again once the files are back, off the window's thread.
    fn finish(&self) -> Result<(), String> {
        match self {
            Then::Skin { uuid, saved } => skin_library::folder(uuid)
                .and_then(|dir| skin_library::put_back(&dir, saved))
                .map_err(String::from),
            Then::Server { name, dir } => {
                sunrise_launcher::servers::add(sunrise_launcher::servers::Entry {
                    name: name.clone(),
                    dir: dir.clone(),
                    host: None,
                })
                .map_err(String::from)
            }
            Then::Worlds | Then::Packs | Then::DataPacks | Then::Profiles | Then::Themes => Ok(()),
        }
    }
}

/// Why an Undo didn't finish: the files didn't come back, or what lists them couldn't be saved.
enum Failed {
    Restore(RestoreError),
    After(String),
}

/// Presses waiting for the drain.
static PRESSED: Mutex<Vec<ToastAction>> = Mutex::new(Vec::new());

/// A toast's button was pressed: `action` runs on the drain's next turn.
pub(super) fn pressed(action: ToastAction) {
    PRESSED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(action);
}

/// The presses since the last drain, oldest first.
pub(super) fn take_pressed() -> Vec<ToastAction> {
    std::mem::take(&mut *PRESSED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Says `text` (that something went to the Trash, in the site's own words), with an Undo that
/// puts `undo`'s items back. It stays as long as an error, for the time to change one's mind.
pub(crate) fn say_trashed(text: impl Into<String>, undo: Undo) {
    let action = (!undo.items.is_empty()).then_some(ToastAction::Restore(undo));
    say_line(Tone::Info, vec![(text.into(), false)], None, action);
}

impl Launcher {
    /// Runs what a toast's button asked for.
    pub(super) fn run_toast_action(&mut self, action: ToastAction, cx: &mut Context<Self>) {
        match action {
            ToastAction::Restore(undo) if restore::can_restore() => self.restore_trashed(undo, cx),
            ToastAction::Restore(_) => open_trash(cx),
        }
    }

    /// Puts `undo`'s items back off the window's thread, then reads their list again and says
    /// how it went.
    fn restore_trashed(&mut self, undo: Undo, cx: &mut Context<Self>) {
        let Undo { items, name, then } = undo;
        let task = cx.background_executor().spawn(async move {
            let done = restore::restore(&items)
                .map_err(Failed::Restore)
                .and_then(|()| then.finish().map_err(Failed::After));
            (then, done)
        });
        cx.spawn(async move |this, cx| {
            let (then, done) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.read_restored(then);
                match done {
                    Ok(()) => say(trf("Restored {name}", &[("name", &name)])),
                    Err(why) => match failed_line(&name, why) {
                        Some(line) => fail(line),
                        None => open_trash(cx),
                    },
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the list `then` names again, so what came back shows.
    fn read_restored(&mut self, then: Then) {
        match then {
            Then::Worlds => self.worlds.stale(),
            Then::Packs => {
                self.game_packs.stale();
                self.home_inventory_changed();
            }
            Then::DataPacks => self.data_packs_restored(),
            Then::Profiles => self.reload_profiles(),
            Then::Themes => {
                sunrise_launcher::theme_files::reload();
            }
            Then::Skin { uuid, .. } => self.skins_restored(&uuid),
            Then::Server { .. } => self.servers_restored(),
        }
    }
}

/// What the error toast says when `name` couldn't be put back; None when this system's Trash
/// can't give things back, and the Trash is opened instead.
fn failed_line(name: &str, why: Failed) -> Option<String> {
    Some(match why {
        Failed::Restore(RestoreError::Occupied(path)) => trf(
            "Couldn't restore {name}: something is already at {path}",
            &[("name", name), ("path", &tilde(&path))],
        ),
        Failed::Restore(RestoreError::Missing(_)) => trf(
            "Couldn't restore {name}: it's no longer in the Trash",
            &[("name", name)],
        ),
        Failed::Restore(RestoreError::Unsupported) => return None,
        Failed::Restore(RestoreError::Failed(error)) | Failed::After(error) => trf(
            "Couldn't restore {name}: {error}",
            &[("name", name), ("error", &error)],
        ),
    })
}

/// Opens the player's Trash in the system's file manager: macOS's Undo.
fn open_trash(cx: &mut App) {
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        cx.open_with_system(&PathBuf::from(home).join(".Trash"));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}
