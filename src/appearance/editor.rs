//! The colour editor's work on the settings: the colours it starts from, painting a saved theme
//! as the chosen one, and the start-up passes that tidy what an earlier editor left behind (a
//! copy made for an Edit dialog that never closed, the old hidden working copy).
//!
//! The themes folder itself is `themes::library`'s; what lives here is what also changes the
//! settings, so the theme library never has to know about them.
use crate::backend::Settings;
use crate::theme_files::{self, Local, Reason, Roles};
use crate::themes::library::{
    find, linked, picture_file, roles_of, said, slug_for, write, UNSAVED,
};
use crate::themes::{self, Resolved, ThemeError};
use std::path::Path;
use sunrise_launcher_theme::night::NIGHT;

/// The colours being painted now, whichever theme they come from: the editor starts from them.
pub fn current(settings: &Settings) -> Roles {
    let id = settings.theme.as_deref();
    let mut roles = match themes::resolve(id) {
        Resolved::Local(local) => local.roles,
        Resolved::Builtin(theme) => {
            roles_of(theme.palette_in(!themes::is_light(id)).unwrap_or(&NIGHT))
        }
        Resolved::Twilight => roles_of(&NIGHT),
        Resolved::Missing => roles_of(&themes::DAWN_DARK),
    };
    // An accent picked on its own (`settings accent`) is the one painted.
    roles.accent = super::accent(settings).rgb();
    roles
}

/// Paints `roles` as the colours of the saved theme `slug`: they are written to its folder
/// (its name and picture kept) and it becomes the chosen theme. The accent picked under it
/// before is forgotten, since the theme's own is the one meant.
pub fn paint(settings: &mut Settings, slug: &str, roles: &Roles) -> Result<(), ThemeError> {
    let id = format!("{}{slug}", theme_files::PREFIX);
    let local = theme_files::find(&id).ok_or_else(|| Reason::NoFile.text())?;
    write(
        &theme_files::dir(),
        slug,
        &local.name,
        roles,
        picture_file(&local),
    )?;
    theme_files::reload();
    settings.theme_accents.remove(&id);
    super::select_theme(settings, &id).map_err(ThemeError::from)
}

/// [`paint`] in memory only: the editor's colours are shown while they are dragged, and
/// written by [`paint`] once the drag ends.
pub fn preview(settings: &mut Settings, slug: &str, roles: &Roles) -> Result<(), ThemeError> {
    let id = format!("{}{slug}", theme_files::PREFIX);
    let local = theme_files::find(&id).ok_or_else(|| Reason::NoFile.text())?;
    theme_files::preview(Local {
        roles: *roles,
        ..local
    });
    settings.theme_accents.remove(&id);
    super::select_theme(settings, &id).map_err(ThemeError::from)
}

/// Deletes every theme folder under `root` still holding the provisional marker, and points
/// the chosen theme back at the default when it was one of them (`save` writes the settings).
/// Returns how many were deleted.
pub fn drop_unsaved(
    root: &Path,
    settings: &mut Settings,
    save: impl FnOnce(&Settings) -> Result<(), ThemeError>,
) -> Result<usize, ThemeError> {
    if theme_files::root_linked(root) {
        return Ok(0);
    }
    let folders = std::fs::read_dir(root).into_iter().flatten().flatten();
    let provisional: Vec<(String, std::path::PathBuf)> = folders
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(_, path)| {
            let real = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
            real && std::fs::symlink_metadata(path.join(UNSAVED)).is_ok()
        })
        .collect();
    let mut dropped = 0;
    let mut chosen_gone = false;
    for (slug, path) in provisional {
        std::fs::remove_dir_all(&path).map_err(|e| said(&path, e))?;
        dropped += 1;
        let id = format!("{}{slug}", theme_files::PREFIX);
        settings.theme_accents.remove(&id);
        chosen_gone |= settings.theme.as_deref() == Some(id.as_str());
    }
    if chosen_gone {
        super::select_theme(settings, "default")?;
        save(settings)?;
    }
    Ok(dropped)
}

/// Saves the player's settings, for the start-up passes below.
fn save_settings(settings: &Settings) -> Result<(), ThemeError> {
    settings.save().map_err(ThemeError::from)
}

/// [`drop_unsaved`] on the player's own themes folder and settings, at startup.
pub fn drop_unsaved_at_start() {
    let mut settings = Settings::load();
    if let Err(why) = drop_unsaved(&theme_files::dir(), &mut settings, save_settings) {
        eprintln!("{why}");
    }
}

/// The folder the colour editor used to paint, before it worked on saved themes.
const OLD_WORKING: &str = "my-colours";

/// Turns the old hidden working copy into a theme of the library, once. When the chosen theme
/// is `local:my-colours` and its folder is there, the folder becomes "Custom" (`custom`, or
/// `custom-2`… when that is taken) and the setting follows it. `save` writes the settings; if
/// it fails the folder goes back, so the setting never points at a folder that isn't there.
/// Returns whether anything moved. Run again, it finds nothing to do.
pub fn migrate_working_copy(
    root: &Path,
    settings: &mut Settings,
    save: impl FnOnce(&Settings) -> Result<(), ThemeError>,
) -> Result<bool, ThemeError> {
    let old_id = format!("{}{OLD_WORKING}", theme_files::PREFIX);
    let old = root.join(OLD_WORKING);
    let is_there = std::fs::symlink_metadata(&old).is_ok_and(|m| m.is_dir());
    if settings.theme.as_deref() != Some(old_id.as_str()) || !is_there {
        return Ok(false);
    }
    if theme_files::root_linked(root) {
        return Err(linked());
    }
    let slug = slug_for(root, "Custom");
    let new = root.join(&slug);
    std::fs::rename(&old, &new).map_err(|e| said(&new, e))?;
    let new_id = format!("{}{slug}", theme_files::PREFIX);
    let accent = settings.theme_accents.remove(&old_id);
    settings.theme = Some(new_id.clone());
    if let Some(accent) = accent {
        settings.theme_accents.insert(new_id.clone(), accent);
    }
    // The file already says "Custom" when the editor wrote it; a hand-edited one is named.
    let named = find(root, &slug).and_then(|local| {
        if local.name == "Custom" {
            return Ok(());
        }
        write(root, &slug, "Custom", &local.roles, picture_file(&local))
    });
    let done = named.and_then(|()| save(settings));
    if let Err(why) = done {
        let _ = std::fs::rename(&new, &old);
        settings.theme = Some(old_id.clone());
        if let Some(accent) = settings.theme_accents.remove(&new_id) {
            settings.theme_accents.insert(old_id, accent);
        }
        return Err(why);
    }
    Ok(true)
}

/// [`migrate_working_copy`] on the player's own themes folder and settings, at startup.
pub fn migrate_working_copy_at_start() {
    let mut settings = Settings::load();
    let moved = migrate_working_copy(&theme_files::dir(), &mut settings, save_settings);
    if let Err(why) = moved {
        eprintln!("{why}");
    }
}
