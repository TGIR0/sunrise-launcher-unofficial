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

/// Copy preview plus the source profile's snapshot so unplayed copies keep their line, channel, and pin.
#[derive(Clone)]
pub(super) struct CopySource {
    pub(super) preview: instances::CopyPreview,
    pub(super) instance: Instance,
}

impl CopySource {
    pub(super) fn base(&self) -> Option<&str> {
        self.preview.base()
    }
}

/// The dialog: a new instance (`editing` None) or one being changed. Its name and group are the
/// text fields `Field::InstanceName` and `Field::InstanceGroup`.
pub(super) struct InstanceDialog {
    pub(super) editing: Option<String>,
    /// The selected source and build shown when copying its worlds, options and packs.
    pub(super) copy: Option<CopySource>,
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
        let target = self
            .profile_target(instance)
            .or_else(|| self.version_of(instance).cloned());
        resolved_profile_game_version(instance, target.as_deref())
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
        let copy_meta = copy
            .as_ref()
            .map(|c| (c.instance.clone(), c.base().map(str::to_owned)));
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
                apply_profile_build(
                    m,
                    game_line,
                    channel,
                    pin,
                    copy_meta
                        .as_ref()
                        .map(|(source, base)| (source, base.as_deref())),
                    edited,
                );
            };
            let Some(id) = editing else {
                // Carry the selected folder's identity into the worker rather than looking it
                // up again by slug after another launcher might have replaced it.
                return instances::create_with(
                    &called,
                    copy.as_ref().map(|c| &c.preview),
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

fn resolved_profile_game_version(instance: &Instance, target: Option<&str>) -> String {
    let tag = target.or(instance.version.as_deref());
    backend::played_version_id_for_line(tag, &instance.game_line)
}

fn apply_profile_build(
    meta: &mut instances::Meta,
    game_line: instances::GameLine,
    channel: instances::Channel,
    pin: Option<String>,
    copy: Option<(&Instance, Option<&str>)>,
    editing: bool,
) {
    if editing {
        meta.version = pin;
        meta.channel = Some(channel);
        return;
    }
    if let Some((source, copy_base)) = copy {
        meta.channel = Some(source.channel);
        meta.version = copy_base
            .map(str::to_owned)
            .or_else(|| source.version.clone());
        meta.game_line = Some(
            resolve_new_game_line(copy_base, Some(source.game_line.clone()))
                .unwrap_or_else(instances::GameLine::legacy),
        );
    } else {
        meta.version = pin;
        meta.channel = Some(channel);
        meta.game_line = Some(game_line);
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
    use super::{apply_profile_build, resolve_new_game_line, resolved_profile_game_version};
    use sunrise_launcher::{
        backend,
        instances::{Channel, GameLine, Instance, Kind, Meta},
    };

    fn line(raw: &str) -> GameLine {
        GameLine::parse(raw).unwrap()
    }

    fn profile(
        id: &str,
        home: std::path::PathBuf,
        game_line: GameLine,
        channel: Channel,
        version: Option<&str>,
    ) -> Instance {
        Instance {
            id: id.into(),
            name: id.into(),
            kind: Kind::Own,
            work: home.clone(),
            home,
            incarnation: None,
            icon: None,
            group: None,
            version: version.map(str::to_owned),
            channel,
            game_line,
            native_profile: Default::default(),
            played: std::time::Duration::ZERO,
            last_played: None,
            launch: Default::default(),
        }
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
    fn new_profile_and_copy_preserve_unplayed_source_line_channel_and_pin() {
        let mut created = Meta::default();
        apply_profile_build(
            &mut created,
            line("26.4"),
            Channel::Stable,
            None,
            None,
            false,
        );
        assert_eq!(created.game_line, Some(line("26.4")));
        assert_eq!(created.channel, Some(Channel::Stable));
        assert_eq!(created.version, None);

        let source_263 = profile(
            "source-263",
            "source-263".into(),
            line("26.3"),
            Channel::Nightly,
            Some("nightly-2026-12-19-aaaaaaa"),
        );
        let mut copied_unplayed = Meta::default();
        apply_profile_build(
            &mut copied_unplayed,
            line("26.4"),
            Channel::Stable,
            None,
            Some((&source_263, None)),
            false,
        );
        assert_eq!(copied_unplayed.game_line, Some(line("26.3")));
        assert_eq!(copied_unplayed.channel, Some(Channel::Nightly));
        assert_eq!(
            copied_unplayed.version.as_deref(),
            Some("nightly-2026-12-19-aaaaaaa")
        );

        let mut copied_with_base = Meta::default();
        apply_profile_build(
            &mut copied_with_base,
            line("26.3"),
            Channel::Stable,
            None,
            Some((&source_263, Some("26.4.1-0.1.0"))),
            false,
        );
        assert_eq!(copied_with_base.game_line, Some(line("26.4.1")));
        assert_eq!(copied_with_base.channel, Some(Channel::Nightly));
        assert_eq!(copied_with_base.version.as_deref(), Some("26.4.1-0.1.0"));

        let source_264 = profile(
            "source-264",
            "source-264".into(),
            line("26.4"),
            Channel::Stable,
            None,
        );
        let mut copied_with_legacy_base = Meta::default();
        apply_profile_build(
            &mut copied_with_legacy_base,
            line("26.3"),
            Channel::Nightly,
            None,
            Some((&source_264, Some("v2026.10.19"))),
            false,
        );
        assert_eq!(copied_with_legacy_base.game_line, Some(line("26.4")));

        let mut edited = Meta::default();
        edited.game_line = Some(line("26.4"));
        apply_profile_build(
            &mut edited,
            line("26.3"),
            Channel::Dev,
            Some("26.4-0.1.0".into()),
            Some((&source_263, Some("26.4.1-0.1.0"))),
            true,
        );
        assert_eq!(edited.game_line, Some(line("26.4")));
        assert_eq!(edited.channel, Some(Channel::Dev));
        assert_eq!(edited.version.as_deref(), Some("26.4-0.1.0"));

        let mut edited_unset = Meta::default();
        apply_profile_build(
            &mut edited_unset,
            line("26.4.1"),
            Channel::Stable,
            None,
            None,
            true,
        );
        assert_eq!(edited_unset.game_line, None);
    }

    #[test]
    fn game_of_resolves_committed_active_base_when_executable_is_absent() {
        let root = tempfile::tempdir().unwrap();
        let active_home = root.path().join("played-264");
        std::fs::create_dir_all(active_home.join("mod-browser")).unwrap();
        let digest = [0_u8; 32];
        let profile_id = [1_u8; 16];
        let artifact =
            |tag: &str| serde_json::json!({ "tag": tag, "executable": digest, "runtime": digest });
        let pointer = serde_json::json!({
            "version": 1,
            "profile": profile_id,
            "generation": 1,
            "base": artifact("26.4-0.1.0"),
            "executable": artifact("26.4-0.1.0"),
            "resources": { "primary": digest },
            "inputs": digest,
            "receipts": [],
        });
        std::fs::write(
            active_home.join("mod-browser/active-build.json"),
            serde_json::to_vec(&pointer).unwrap(),
        )
        .unwrap();

        let instance = profile(
            "played-264",
            active_home,
            GameLine::legacy(),
            Channel::Stable,
            None,
        );
        let committed = sunrise_launcher::managed_play::display_active(&instance.home)
            .unwrap()
            .map(|active| active.base().to_owned());
        assert_eq!(committed.as_deref(), Some("26.4-0.1.0"));
        assert_eq!(
            resolved_profile_game_version(&instance, committed.as_deref()),
            "26.4"
        );
        assert_eq!(
            backend::played_version_id_for_line(Some("26.4.1-0.1.0"), &GameLine::legacy()),
            "26.4.1"
        );
    }
}
