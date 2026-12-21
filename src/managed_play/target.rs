//! What a mod-browser install or switch acts on.
//!
//! The browser plans, stages and publishes inside a profile, but it does not read the
//! launcher's instance list or its profile transaction bookkeeping. The UI captures one
//! [`Target`] when the player asks for work and passes it down; the target carries the exact
//! filesystem identity that was admitted, so every later step can prove it is still acting on
//! the same folder. Choices the player made about an instance (its channel, its build) are
//! written back through the target instead of the browser editing `instances.json` itself.
use super::CommittedBuildChoice;
use crate::{
    i18n::trf,
    instances::{self, Channel, GameLine, Instance},
    native_mods,
    profile_txn::Identity,
};
use std::path::{Path, PathBuf};

/// Why the profile a browser operation was queued for can no longer be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetError(String);

impl std::fmt::Display for TargetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TargetError {}

impl From<String> for TargetError {
    fn from(detail: String) -> Self {
        Self(detail)
    }
}

impl From<TargetError> for String {
    fn from(error: TargetError) -> Self {
        error.0
    }
}

/// One exact, admitted profile, as captured before a queued operation started.
#[derive(Clone, Debug)]
pub struct Target {
    id: String,
    home: PathBuf,
    identity: Identity,
    native_profile: native_mods::Profile,
    is_pack: bool,
    channel: Channel,
    version: Option<String>,
    game_line: GameLine,
}

impl Target {
    /// Capture the exact profile an operation is for. The initial default profile may not have a
    /// game directory until its first operation; never recreate a named profile here.
    pub fn of(instance: &Instance) -> Result<Self, TargetError> {
        Ok(Self::with_identity(instance, instance.admit()?))
    }

    fn with_identity(instance: &Instance, identity: Identity) -> Self {
        Self {
            id: instance.id.clone(),
            home: instance.home.clone(),
            identity,
            native_profile: instance.native_profile,
            is_pack: instance.kind == instances::Kind::Pack,
            channel: instance.channel,
            version: instance.version.clone(),
            game_line: instance.game_line.clone(),
        }
    }

    /// A target for a profile whose exact identity was admitted earlier, when the request was
    /// queued; no new admission happens here.
    pub fn resumed(instance: &Instance, identity: Identity) -> Self {
        Self::with_identity(instance, identity)
    }

    /// `sunrise`, an own instance's folder name, `port:<pack>` or `pack:<id>`.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The game folder the profile plays in: saves, options.txt and packs.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// The filesystem identity the profile was admitted at.
    pub fn identity(&self) -> Identity {
        self.identity
    }

    /// Its saved native build choice, or Optimized before the player chooses one.
    pub fn native_profile(&self) -> native_mods::Profile {
        self.native_profile
    }

    /// A pack controls which mods it installs; the browser never edits one directly.
    pub fn is_pack(&self) -> bool {
        self.is_pack
    }

    /// Whether the profile follows stable releases, which fit checks treat as the safest.
    pub fn is_stable(&self) -> bool {
        self.channel == Channel::Stable
    }

    /// The channel this profile follows when not pinned to an exact build.
    pub fn channel(&self) -> Channel {
        self.channel
    }

    /// The exact build pin saved for this profile, if any.
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    /// The admitted Minecraft game line for this profile.
    pub fn game_line(&self) -> &GameLine {
        &self.game_line
    }

    /// Shared choice writer for `instances.json`: saves channel/pin and refreshes `game_line`.
    pub(crate) fn save_build_choice_for(
        instance_id: &str,
        tag: &str,
        choice: BuildChoice,
    ) -> Result<(), TargetError> {
        instances::edit(instance_id, |meta| {
            match choice {
                BuildChoice::Follow(channel) => {
                    meta.version = None;
                    meta.channel = Some(channel);
                }
                BuildChoice::Keep => {
                    meta.version = Some(tag.into());
                    if let Some(channel) = Channel::of_build(tag) {
                        meta.channel = Some(channel);
                    }
                }
            }
            if let Some(line) = installed_game_line(tag) {
                meta.game_line = Some(line);
            }
        })
        .map(|_| ())
        .map_err(TargetError::from)
    }

    /// Persist the picker's channel/pin choice to `instances.json` when the active build itself
    /// does not need to change.
    pub fn save_build_choice(&self, tag: &str, choice: BuildChoice) -> Result<(), TargetError> {
        Self::save_build_choice_for(&self.id, tag, choice).map_err(|error| {
            TargetError(trf(
                "The build is ready, but the profile choice could not be saved: {error}",
                &[("error", &error.0)],
            ))
        })
    }

    /// Write a switch's already-committed channel or pin choice back to `instances.json`.
    pub fn sync_build_choice(&self, committed: &CommittedBuildChoice) {
        if let Err(error) = instances::sync_build_choice(&self.id, &self.home, committed) {
            // The choice is already durable in active-build.json; listing or editing the
            // profile recovers instances.json on the next write.
            eprintln!("Sunrise: instances.json is not saved: {error}");
        }
    }
}

/// What the picker is asking the profile to follow after the switch.
#[derive(Clone, Copy)]
pub enum BuildChoice {
    Follow(Channel),
    Keep,
}

impl BuildChoice {
    /// The durable channel or pin this choice records once the switch publishes `tag`.
    pub fn commit(self, tag: &str) -> Result<CommittedBuildChoice, TargetError> {
        let (channel, version) = match self {
            Self::Follow(channel) => (Some(channel), None),
            Self::Keep => (Channel::of_build(tag), Some(tag.into())),
        };
        CommittedBuildChoice::new(channel, version).map_err(TargetError::from)
    }
}

/// Resolves an installed build's Minecraft game line from its metadata under the launcher data dir.
pub fn installed_game_line(tag: &str) -> Option<GameLine> {
    super::first::installed_base_game_line(tag)
}

/// Resolves an installed build's Minecraft game line from its metadata under `data`.
pub fn installed_game_line_at(data: &Path, tag: &str) -> Option<GameLine> {
    let versions = data.join("versions");
    if native_mods::is_derived(tag) {
        let base = derived_base_in(&versions, tag)?;
        let base_dir = versions.join(&base);
        let dir = if base_dir.is_dir() {
            base_dir
        } else {
            versions.join(tag)
        };
        return super::first::installed_base_game_line_in(&dir, &base);
    }
    super::first::installed_base_game_line_in(&versions.join(tag), tag)
}

fn derived_base_in(versions: &Path, tag: &str) -> Option<String> {
    if native_mods::is_native(tag) {
        let base = native_mods::about_in(&versions.join(tag))?.base;
        if crate::build_import::is_imported(&base) {
            return imported_base_in(&versions.join(&base));
        }
        return Some(base);
    }
    if crate::build_import::is_imported(tag) {
        return imported_base_in(&versions.join(tag));
    }
    None
}

fn imported_base_in(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(crate::build_import::RECORD)).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    json["file"].as_str()?;
    crate::browser::safe_name(json["base"].as_str()?).map(str::to_owned)
}
