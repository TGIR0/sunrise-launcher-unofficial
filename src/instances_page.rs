//! Instances in the window (`sunrise_launcher::instances`): the sidebar's list, by group, and the
//! dialog that makes one (empty, or a copy of the selected one) or changes its name, group and
//! icon.
use super::*;
use gpui::RenderImage;
use servers_page::Field;
use std::collections::HashMap;
use std::sync::Arc;
use sunrise_launcher::instances::{self, Icon, Instance, Kind as InstanceKind};

mod unsaved_edits;

/// The dialog: a new instance (`editing` None) or one being changed. Its name and group are the
/// text fields `Field::InstanceName` and `Field::InstanceGroup`.
pub(super) struct InstanceDialog {
    pub(super) editing: Option<String>,
    /// The selected source and build shown when copying its worlds, options and packs.
    pub(super) copy: Option<instances::CopyPreview>,
    pub(super) icon: Option<Icon>,
    /// A picture chosen since it opened (None in it: the instance's is removed on Save).
    pub(super) picture: Option<Option<instance_icons::Chosen>>,
    pub(super) picture_focus: FocusHandle,
    pub(super) error: Option<String>,
    pub(super) busy: bool,
    /// The Sunrise version it keeps (`Instance::version`); None follows the launcher's.
    pub(super) pin: Option<String>,
    /// The builds "latest" follows (`Instance::channel`).
    pub(super) channel: instances::Channel,
    /// The Minecraft game line chosen for a new profile (`Instance::game_line`).
    pub(crate) game_line: instances::GameLine,
    /// The sheet was closed with edits not saved: asking whether to drop them.
    pub(super) discarding: bool,
}

/// The instances and their icons as images, kept between frames.
#[derive(Default)]
pub(super) struct Instances {
    pub(super) list: Vec<Instance>,
    pub(super) dialog: Option<InstanceDialog>,
    /// Textures, pictures and marks as images, by name and size in device pixels.
    pub(super) icons: HashMap<(String, u32), Option<Arc<RenderImage>>>,
}

impl Instances {
    pub(super) fn selected(&self, id: Option<&str>) -> Option<&Instance> {
        let id = id.unwrap_or(instances::DEFAULT);
        self.list.iter().find(|i| i.id == id).or(self.list.first())
    }
}

impl Launcher {
    pub(super) fn reload_instances(&mut self) {
        self.refresh_instances_list();
        // A saved selection an earlier launcher made (a ported pack) can't be used: it is
        // cleared once, with a line saying so, and Sunrise shows.
        if let Some(id) =
            instances::retired_selection(&self.instances.list, self.settings.instance.as_deref())
        {
            self.settings.instance = None;
            self.save_settings();
            if !matches!(
                &self.ui.sheets.profile_action,
                Some(crate::profile_delete::Action::Interrupted(notices))
                    if notices.iter().any(|notice| notice.id() == id)
            ) {
                crate::toast::say(instances::retired_selection_message(&id));
            }
        }
        let _ = self.skins_offline();
    }

    pub(super) fn refresh_instances_list(&mut self) {
        self.instances.list = instances::list();
        // A picture may have come or gone with the change.
        self.instances
            .icons
            .retain(|(key, _), _| !key.starts_with("picture:"));
        self.refresh_open_storage_builds();
    }

    /// The instance Play starts.
    pub(super) fn selected_instance(&self) -> Option<&Instance> {
        self.instances.selected(self.settings.instance.as_deref())
    }

    /// The profile's Play target, including a build Play will have to install first.
    pub(super) fn profile_target(&self, instance: &Instance) -> Option<String> {
        if instance.kind != instances::Kind::Pack {
            match sunrise_launcher::managed_play::display_active(&instance.home) {
                Ok(Some(active)) => return Some(active.base().to_owned()),
                // Our install or switch may hold this profile's admission. Keep the base it
                // captured visible, rather than treating the profile as uninstalled: Discover and
                // the build chooser would otherwise read "No game build selected" until it ends.
                Err(_) => {
                    return self
                        .install_base(instance)
                        .or_else(|| self.switch_base(&instance.home))
                        .map(str::to_owned)
                }
                Ok(None) => (),
            }
        }
        self.target_version_for_line(
            &instance.game_line,
            instance.version.as_ref(),
            instance.channel,
        )
        .cloned()
    }

    /// The installed executable Play starts; Home's picker separately shows its base.
    pub(super) fn version_of(&self, instance: &Instance) -> Option<&String> {
        let target = if instance.kind != instances::Kind::Pack {
            match sunrise_launcher::managed_play::display_active(&instance.home).ok()? {
                Some(active) => {
                    return self
                        .installed
                        .iter()
                        .find(|tag| tag.as_str() == active.executable())
                }
                None => self.target_version_for_line(
                    &instance.game_line,
                    instance.version.as_ref(),
                    instance.channel,
                )?,
            }
        } else {
            self.target_version_for_line(
                &instance.game_line,
                instance.version.as_ref(),
                instance.channel,
            )?
        };
        self.installed.iter().find(|tag| *tag == target)
    }

    /// The Minecraft version `instance`'s own build plays: what its mods and packs are for.
    pub(super) fn game_of(&self, instance: &Instance) -> String {
        backend::played_version_id_for_line(
            self.version_of(instance).map(String::as_str),
            &instance.game_line,
        )
    }

    /// The Minecraft version the Mods page installs and updates for: the selected instance's build, else the launcher's.
    pub(super) fn mods_game(&self) -> String {
        self.selected_instance()
            .map_or_else(sunrise_launcher::browser::game, |i| self.game_of(i))
    }

    pub(super) fn select_instance(&mut self, instance: &Instance) {
        self.settings.instance =
            (instance.kind != InstanceKind::Default).then(|| instance.id.clone());
        self.save_settings();
        let _ = self.skins_offline();
    }

    /// Closes the dialog; a sheet holding edits not saved asks first. A dialog that is saving
    /// stays.
    pub(super) fn close_instance_dialog(&mut self) {
        // A new profile has nothing saved to compare with: what was typed or picked in it is
        // the edit.
        let typed = !self.servers.value(Field::InstanceName).trim().is_empty()
            || !self.servers.value(Field::InstanceGroup).trim().is_empty();
        let changed = self.sheet_changed()
            || self.instances.dialog.as_ref().is_some_and(|d| {
                d.editing.is_none() && (typed || d.icon.is_some() || d.picture.is_some())
            });
        if let Some(d) = self.instances.dialog.as_mut().filter(|d| !d.busy) {
            if changed {
                d.discarding = true;
            } else {
                self.instances.dialog = None;
            }
        }
    }

    /// Escape closes the dialog, or answers the question about the edits with "Keep editing".
    /// Whether it did anything.
    pub(super) fn instance_escape(&mut self) -> bool {
        match self.instances.dialog.as_mut() {
            Some(d) if d.busy => false,
            Some(d) if d.discarding => {
                d.discarding = false;
                true
            }
            Some(_) => {
                self.close_instance_dialog();
                true
            }
            None => false,
        }
    }

    pub(super) fn profile_copy_lock(&self) -> Option<&'static str> {
        let selected = self.selected_instance()?;
        (self.client_home.as_ref() == Some(&selected.home) && self.client.is_some())
            .then(|| tr("Stop the game before copying the profile it is using."))
    }

    /// Creates or changes the instance as the dialog says. A copy can be gigabytes of worlds, so
    /// the work runs in the background.
    pub(super) fn save_instance(&mut self, cx: &mut Context<Self>) {
        let edited_id = self
            .instances
            .dialog
            .as_ref()
            .filter(|d| !d.busy)
            .and_then(|d| d.editing.clone());
        if edited_id.is_some() {
            // Nothing to save, as the footer's Save says.
            if !self.sheet_changed() {
                return;
            }
        }
        let launch = match edited_id
            .as_deref()
            .and_then(|id| self.parsed_launch(id))
            .transpose()
        {
            Ok(launch) => launch,
            Err(e) => {
                if let Some(d) = &mut self.instances.dialog {
                    d.error = Some(e);
                }
                return;
            }
        };
        if let Some(why) = self.profile_copy_lock() {
            if let Some(d) = self.instances.dialog.as_mut().filter(|d| d.copy.is_some()) {
                d.error = Some(why.into());
                return;
            }
        }
        let name = self.servers.value(Field::InstanceName).trim().to_string();
        // An empty field is no group, so the sidebar has no blank heading for it.
        let group = Some(self.servers.value(Field::InstanceGroup).trim().to_string())
            .filter(|g| !g.is_empty());
        let Some(d) = self.instances.dialog.as_mut().filter(|d| !d.busy) else {
            return;
        };
        let icon = d.icon.clone();
        let (pin, channel) = (d.pin.clone(), d.channel);
        let game_line = d.game_line.clone();
        let picture = d
            .picture
            .as_ref()
            .map(|p| p.as_ref().map(|c| c.png.clone()));
        let editing = d.editing.clone();
        let edited = editing.is_some();
        let copy = d.copy.clone();
        let copy_base = copy
            .as_ref()
            .and_then(instances::CopyPreview::base)
            .map(str::to_owned);
        // The picture choice this save keeps: once kept, it is no longer an unsaved edit.
        let sent_picture = picture.clone();
        let Some(d) = self.instances.dialog.as_mut() else {
            return;
        };
        d.busy = true;
        d.error = None;
        let task = cx.background_executor().spawn(async move {
            let called = name.clone();
            let choose = |m: &mut instances::Meta| {
                m.name = Some(name);
                m.group = group;
                m.icon = icon;
                if let Some(launch) = launch {
                    m.launch = launch;
                }
                m.version = pin;
                m.channel = Some(channel);
                apply_new_game_line(m, game_line, copy_base.as_deref(), edited);
            };
            let Some(id) = editing else {
                // Carry the selected folder's identity into the worker rather than looking it
                // up again by slug after another launcher might have replaced it.
                return instances::create_with(
                    &called,
                    copy.as_ref(),
                    picture.as_ref().map(Option::as_deref),
                    choose,
                );
            };
            // Finish fallible picture work before committing the edited metadata and commands.
            if let Some(png) = picture {
                let instance = instances::find(&id)?;
                instances::set_picture(
                    &instance.home,
                    png.as_deref(),
                    &sunrise_launcher::desktop_seams::to_trash,
                )?;
            }
            let instance = instances::edit(&id, choose)?;
            Ok(instance)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(instance) => {
                        let name = [("name", instance.name.as_str())];
                        crate::toast::say(if edited {
                            trf("Saved {name}", &name)
                        } else {
                            trf("Created {name}", &name)
                        });
                        this.select_instance(&instance);
                        this.reload_instances();
                        if let Some(d) = &mut this.instances.dialog {
                            let now = d.picture.as_ref().map(|p| p.as_ref().map(|c| &c.png));
                            if now == sent_picture.as_ref().map(Option::as_ref) {
                                d.picture = None;
                            }
                        }
                        // Edits typed while it saved are still open: the sheet stays for them.
                        let typed_meanwhile = edited && this.sheet_changed();
                        match (typed_meanwhile, &mut this.instances.dialog) {
                            (true, Some(d)) => d.busy = false,
                            _ => this.instances.dialog = None,
                        }
                        // Download the saved target, not a draft choice a bound copy replaced.
                        this.refresh_installed();
                        if let Some(release) = this.profile_creation_download(&instance) {
                            this.install_for_instance(release);
                        }
                        if matches!(instance.kind, InstanceKind::Default | InstanceKind::Own) {
                            this.navigate(crate::frame::Page::Home);
                        }
                    }
                    Err(e) => {
                        if let Some(d) = &mut this.instances.dialog {
                            d.busy = false;
                            d.error = Some(e);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn apply_new_game_line(
    meta: &mut instances::Meta,
    game_line: instances::GameLine,
    copy_base: Option<&str>,
    editing: bool,
) {
    if !editing {
        meta.game_line = Some(
            resolve_new_game_line(copy_base, Some(game_line))
                .unwrap_or_else(instances::GameLine::legacy),
        );
    }
}

pub(crate) fn resolve_new_game_line(
    copy_base: Option<&str>,
    fallback_line: Option<instances::GameLine>,
) -> Option<instances::GameLine> {
    copy_base
        .and_then(instances::GameLine::of_tag)
        .or(fallback_line)
}

#[cfg(test)]
mod tests {
    use super::{apply_new_game_line, resolve_new_game_line};
    use sunrise_launcher::instances::{GameLine, Meta};

    fn line(raw: &str) -> GameLine {
        GameLine::parse(raw).unwrap()
    }

    #[test]
    fn resolve_new_game_line_prefers_active_base_over_fallback() {
        assert_eq!(
            resolve_new_game_line(Some("26.4.1-0.1.0"), Some(line("26.3"))),
            Some(line("26.4.1"))
        );
        assert_eq!(
            resolve_new_game_line(Some("v2026.10.19"), Some(line("26.4"))),
            Some(line("26.4"))
        );
        assert_eq!(
            resolve_new_game_line(None, Some(line("26.4"))),
            Some(line("26.4"))
        );
        assert_eq!(resolve_new_game_line(None, None), None);
    }

    #[test]
    fn new_profile_persists_selected_or_copied_game_line_and_edit_preserves_existing() {
        let mut created = Meta::default();
        apply_new_game_line(&mut created, line("26.4"), None, false);
        assert_eq!(created.game_line, Some(line("26.4")));

        let mut copied_with_base = Meta::default();
        apply_new_game_line(
            &mut copied_with_base,
            line("26.3"),
            Some("26.4.1-0.1.0"),
            false,
        );
        assert_eq!(copied_with_base.game_line, Some(line("26.4.1")));

        let mut copied_with_legacy_base = Meta::default();
        apply_new_game_line(
            &mut copied_with_legacy_base,
            line("26.4"),
            Some("v2026.10.19"),
            false,
        );
        assert_eq!(copied_with_legacy_base.game_line, Some(line("26.4")));

        let mut copied_unplayed = Meta::default();
        apply_new_game_line(&mut copied_unplayed, line("26.4.1"), None, false);
        assert_eq!(copied_unplayed.game_line, Some(line("26.4.1")));

        let mut edited = Meta::default();
        edited.game_line = Some(line("26.4"));
        apply_new_game_line(&mut edited, line("26.3"), Some("26.4.1-0.1.0"), true);
        assert_eq!(edited.game_line, Some(line("26.4")));

        let mut edited_unset = Meta::default();
        apply_new_game_line(&mut edited_unset, line("26.4.1"), None, true);
        assert_eq!(edited_unset.game_line, None);
    }
}
