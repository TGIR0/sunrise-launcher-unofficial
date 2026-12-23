//! `instance …` and `modpack …`: making, changing, sharing and importing profiles, and Sunrise modpacks.
use super::*;
use sunrise_launcher::launch;

#[derive(Subcommand)]
pub(super) enum InstanceCmd {
    /// The profiles, each with its game folder (* = the one Play starts)
    List,
    /// Show a profile's committed game build (defaults to the selected profile)
    Show { profile: Option<String> },
    /// Make a profile: empty but for your options and name, or a copy of another one's
    /// worlds, options and packs
    Create {
        name: String,
        /// The profile to copy (its name or id)
        #[arg(long)]
        copy: Option<String>,
        /// Minecraft version line (e.g. 26.3, 26.4, 26.4.1)
        #[arg(long)]
        game: Option<String>,
        /// Release channel to follow (stable, nightly, or dev)
        #[arg(long)]
        channel: Option<String>,
        /// Pin a specific Sunrise build tag (e.g. 26.4-0.1.0, nightly-26.4-2026-12-20-1a2b3c4)
        #[arg(long)]
        version: Option<String>,
    },
    /// Rename a profile (its folder stays)
    Rename { instance: String, name: String },
    /// Delete a profile: its folder (worlds, options, packs) goes to the Trash, where you can
    /// get it back. Sunrise's own profile stays
    Delete { instance: String },
    /// Set a profile's icon: a block or item name from your prepared files (grass_block),
    /// a colour (#3fa7d6), or none
    Icon { instance: String, icon: String },
    /// Put a profile in a sidebar group, or take it out with no group
    Group {
        instance: String,
        group: Option<String>,
    },
    /// Make Play start this profile
    Select { instance: String },
    /// Export a profile to share as a zip: its settings, packs, Sunrise mods and the worlds
    /// named. Never logs, screenshots or account data; worlds go without their per-player files
    Export {
        /// The profile (default: the selected one)
        instance: Option<String>,
        /// A world to put in it (its name or folder); repeat for more
        #[arg(long)]
        world: Vec<String>,
        /// Where to write it (default: "<name>.zip" in the current folder)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Show or set what runs around a profile's game: a shell command before it (the game
    /// starts only if it succeeds), a wrapper it runs through (`nice -n 5`), environment
    /// variables ("NAME=value NAME2=value") and a shell command after it exits. An empty value
    /// clears one. The game and the commands also get INST_NAME, INST_ID, INST_DIR,
    /// INST_MC_DIR. On Linux, also GameMode, MangoHud and
    /// the dedicated graphics card, when the computer has them
    Launch(LaunchArgs),
    /// Put a shortcut on the desktop that plays a profile (`play --instance`): a .desktop
    /// file (also in the applications menu) on Linux, an app on macOS, a .lnk on Windows
    Shortcut {
        /// The profile (default: the selected one)
        instance: Option<String>,
        /// Move the profile's shortcuts to the trash instead
        #[arg(long)]
        remove: bool,
    },
    /// Import what a file is: a shared profile (a game folder zip, such as `instance export`
    /// writes) becomes a new profile; a resource or shader pack goes into the profile
    /// (default: the selected one)
    Import {
        file: PathBuf,
        /// The profile a pack goes into
        #[arg(long)]
        instance: Option<String>,
    },
}

/// Runs the profile's post-exit command in this terminal, if it has one, and waits for it.
pub(super) fn after_exit(
    instance: &instances::Instance,
    vars: &[(&'static str, std::ffi::OsString)],
) {
    let Some(mut cmd) =
        sunrise_launcher::launch::after_exit(&instance.launch, &instance.home, vars)
    else {
        return;
    };
    match cmd.status() {
        Ok(s) if s.success() => {}
        Ok(s) => eprintln!("The post-exit command failed ({s})."),
        Err(e) => eprintln!("The post-exit command didn't run: {e}"),
    }
}

pub(super) fn instance(action: InstanceCmd, as_json: bool) -> Result<(), Error> {
    use instances::Icon;
    let changed = |i: instances::Instance| {
        let selected = i.id == instances::selected().id;
        match as_json {
            true => json(value(&i, selected)),
            false => line(&i, selected),
        }
    };
    match action {
        InstanceCmd::List => list(as_json)?,
        InstanceCmd::Show { profile } => show(profile, as_json)?,
        InstanceCmd::Create {
            name,
            copy,
            game,
            channel,
            version,
        } => changed(create_instance(name, copy, game, channel, version)?),
        InstanceCmd::Delete { instance } => {
            let gone = instances::delete(&instance)?;
            match as_json {
                true => json(serde_json::json!({"deleted": gone.id, "trashed": gone.work})),
                false => println!("{} is in the Trash.", gone.name),
            }
        }
        InstanceCmd::Rename { instance, name } => {
            changed(instances::edit(&instance, |m| m.name = Some(name))?)
        }
        InstanceCmd::Icon { instance, icon } => {
            let icon = (icon != "none").then(|| Icon::parse(&icon)).transpose()?;
            changed(instances::edit(&instance, |m| m.icon = icon)?)
        }
        InstanceCmd::Group { instance, group } => {
            changed(instances::edit(&instance, |m| m.group = group)?)
        }
        InstanceCmd::Select { instance } => changed(instances::select(&instance)?),
        InstanceCmd::Launch(args) => launch(args, as_json)?,
        InstanceCmd::Shortcut { instance, remove } => shortcut(instance, remove, as_json)?,
        InstanceCmd::Import { file, instance } => import_file(file, instance, as_json)?,
        InstanceCmd::Export {
            instance,
            world,
            out,
        } => export_profile(instance, world, out, as_json)?,
    }
    Ok(())
}

#[derive(Subcommand)]
pub(super) enum ModpackCmd {
    /// The installed Sunrise modpacks (the default)
    List,
    /// Playing Sunrise modpacks is temporarily unavailable
    Play {
        pack: String,
        /// Allow missing original Java asset/data jars to be downloaded from Modrinth
        #[arg(long)]
        allow_jar_downloads: bool,
    },
    /// Removing Sunrise modpacks is temporarily unavailable
    Remove { pack: String },
}

pub(super) fn modpack(action: ModpackCmd, as_json: bool) -> Result<i32, Error> {
    use sunrise_launcher::browser::sunrise;
    match action {
        ModpackCmd::List => {
            let registry = sunrise::pack::list();
            if registry.is_empty() && !as_json {
                println!("{}", tr("No Sunrise modpacks are installed."));
            }
            for p in &registry {
                if as_json {
                    json(
                        serde_json::json!({"pack": p.id, "name": p.name, "version": p.version, "source": "sunrise", "mods": p.mods}),
                    );
                } else {
                    println!(
                        "{} {}  ({})\n  {}",
                        p.name,
                        p.version,
                        p.id,
                        p.mods.join(", ")
                    );
                }
            }
        }
        ModpackCmd::Play { .. } => return Err(sunrise::pack::play_unavailable().into()),
        ModpackCmd::Remove { .. } => return Err(sunrise::pack::remove_unavailable().into()),
    }
    Ok(0)
}

// `instance launch`'s options, read by clap as they were from the variant's own fields.
#[derive(clap::Args)]
pub(super) struct LaunchArgs {
    instance: String,
    #[arg(long)]
    pre_launch: Option<String>,
    #[arg(long)]
    wrapper: Option<String>,
    #[arg(long)]
    post_exit: Option<String>,
    #[arg(long)]
    env: Option<String>,
    /// Linux: run it through GameMode (gamemoderun), on or off
    #[arg(long)]
    gamemode: Option<String>,
    /// Linux: MangoHud's overlay, on or off
    #[arg(long)]
    mangohud: Option<String>,
    /// Linux: the dedicated graphics card (DRI_PRIME, or NVIDIA's offload), on or off
    #[arg(long)]
    dedicated_gpu: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct CreateChoice {
    pub(super) game_line: Option<instances::GameLine>,
    pub(super) channel: Option<instances::Channel>,
    pub(super) version: Option<String>,
}

fn parse_channel(value: &str) -> Result<instances::Channel, Error> {
    match value.trim().to_ascii_lowercase().as_str() {
        "stable" => Ok(instances::Channel::Stable),
        "nightly" => Ok(instances::Channel::Nightly),
        "dev" => Ok(instances::Channel::Dev),
        _ => Err(trf(
            "Invalid channel {channel}. Use stable, nightly or dev.",
            &[("channel", value.trim())],
        )
        .into()),
    }
}

pub(super) fn is_valid_version_pin(ver: &str) -> bool {
    if sunrise_launcher::browser::safe_name(ver).is_none() {
        return false;
    }
    backend::is_game_tag(ver)
        || sunrise_launcher::nightly::date_of(ver).is_some()
        || backend::dev_date(ver).is_some()
        || sunrise_launcher::developer_install::is_developer(ver)
        || sunrise_launcher::build_import::is_imported(ver)
        || sunrise_launcher::native_mods::is_native(ver)
        || ver.strip_prefix('v').is_some_and(|rest| {
            rest.starts_with(|c: char| c.is_ascii_digit())
                && rest
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        })
}

pub(super) fn parse_create_choice(
    game: Option<&str>,
    channel: Option<&str>,
    version: Option<&str>,
) -> Result<CreateChoice, Error> {
    let parsed_game = game.map(parse_game_line).transpose()?;
    let parsed_channel = channel.map(parse_channel).transpose()?;
    let version = version
        .map(str::trim)
        .map(|value| {
            if value.is_empty() {
                Err(Error::from(tr("Build version cannot be empty.")))
            } else if !is_valid_version_pin(value) {
                Err(Error::from(trf(
                    "Invalid build version {version}.",
                    &[("version", value)],
                )))
            } else {
                Ok(value.to_owned())
            }
        })
        .transpose()?;
    let (game_line, channel) = if let Some(ref ver) = version {
        let tag_line = instances::GameLine::of_tag(ver);
        let tag_channel = instances::Channel::of_build(ver);
        if let Some(ref want) = parsed_game {
            if tag_line.as_ref() != Some(want) {
                return Err(match tag_line {
                    Some(actual) => trf(
                        "Build {version} is for Minecraft {actual}, not {requested}.",
                        &[
                            ("version", ver),
                            ("actual", actual.as_str()),
                            ("requested", want.as_str()),
                        ],
                    ),
                    None => trf(
                        "Build {version} does not match Minecraft {requested}.",
                        &[("version", ver), ("requested", want.as_str())],
                    ),
                }
                .into());
            }
        }
        if let (Some(want), Some(actual)) = (parsed_channel, tag_channel) {
            if want != actual {
                return Err(trf(
                    "Build {version} is on the {actual} channel, not {requested}.",
                    &[
                        ("version", ver),
                        ("actual", channel_name(actual)),
                        ("requested", channel_name(want)),
                    ],
                )
                .into());
            }
        }
        (parsed_game.or(tag_line), parsed_channel.or(tag_channel))
    } else {
        (parsed_game, parsed_channel)
    };
    Ok(CreateChoice {
        game_line,
        channel,
        version,
    })
}

pub(super) fn validate_copy_choice(
    source: &instances::Instance,
    base: Option<&str>,
    choice: &CreateChoice,
) -> Result<(), Error> {
    let effective_version = base.or(source.version.as_deref());
    if let Some(ref version) = choice.version {
        if effective_version != Some(version.as_str()) {
            let msg = match effective_version {
                Some(build) => trf(
                    "Cannot set --version {version} when copying {profile}: it is already on {build}. Switch builds after creating the copy.",
                    &[("version", version), ("profile", &source.name), ("build", build)],
                ),
                None => trf(
                    "Cannot set --version {version} when copying {profile}. Switch builds after creating the copy.",
                    &[("version", version), ("profile", &source.name)],
                ),
            };
            return Err(msg.into());
        }
    }
    let effective_line = base
        .and_then(instances::GameLine::of_tag)
        .unwrap_or_else(|| source.game_line.clone());
    if let Some(ref game) = choice.game_line {
        if *game != effective_line {
            let msg = match base {
                Some(build) => trf(
                    "Cannot set --game {game} when copying {profile}: it is already on {build} (Minecraft {actual}). Switch builds after creating the copy.",
                    &[
                        ("game", game.as_str()),
                        ("profile", &source.name),
                        ("build", build),
                        ("actual", effective_line.as_str()),
                    ],
                ),
                None => trf(
                    "Cannot set --game {game} when copying {profile}: it uses Minecraft {actual}. Switch builds after creating the copy.",
                    &[
                        ("game", game.as_str()),
                        ("profile", &source.name),
                        ("actual", effective_line.as_str()),
                    ],
                ),
            };
            return Err(msg.into());
        }
    }
    if let Some(channel) = choice.channel {
        let mismatch = match base {
            Some(build) => instances::Channel::of_build(build) != Some(channel),
            None => channel != source.channel,
        };
        if mismatch {
            let msg = match base {
                Some(build) => trf(
                    "Cannot set --channel {channel} when copying {profile}: it is already on {build}. Switch builds after creating the copy.",
                    &[("channel", channel_name(channel)), ("profile", &source.name), ("build", build)],
                ),
                None => trf(
                    "Cannot set --channel {channel} when copying {profile}: it follows {actual}. Switch builds after creating the copy.",
                    &[
                        ("channel", channel_name(channel)),
                        ("profile", &source.name),
                        ("actual", channel_name(source.channel)),
                    ],
                ),
            };
            return Err(msg.into());
        }
    }
    Ok(())
}

fn create_instance(
    name: String,
    copy: Option<String>,
    game: Option<String>,
    channel: Option<String>,
    version: Option<String>,
) -> Result<instances::Instance, Error> {
    let choice = parse_create_choice(game.as_deref(), channel.as_deref(), version.as_deref())?;
    let preview = match copy {
        Some(from) => {
            let source = instances::read_profile(Some(&from))?;
            let preview = instances::CopyPreview::read(&source)?;
            validate_copy_choice(&source, preview.base(), &choice)?;
            Some(preview)
        }
        None => None,
    };
    let created = instances::create_with(&name, preview.as_ref(), None, |m| {
        if preview.is_none() {
            if let Some(line) = choice.game_line {
                m.game_line = Some(line);
            }
            if let Some(ch) = choice.channel {
                m.channel = Some(ch);
            }
            m.version = choice.version;
        }
    })?;
    Ok(created)
}

fn value(i: &instances::Instance, selected: bool) -> serde_json::Value {
    serde_json::json!({
        "id": i.id, "name": i.name, "kind": format!("{:?}", i.kind).to_lowercase(),
        "home": i.home, "icon": i.icon, "group": i.group, "selected": selected,
        "game_line": i.game_line.as_str(), "channel": channel_name(i.channel),
        "version": i.version, "version_label": i.version.as_deref().and_then(sunrise_launcher::developer_install::label), "played_secs": i.played.as_secs(),
        "last_played_ms": i.last_played.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64),
    })
}

fn line(i: &instances::Instance, selected: bool) {
    let mark = if selected { "*" } else { " " };
    let target = format!("  {} {}", i.game_line, channel_name(i.channel));
    let group = i
        .group
        .as_ref()
        .map(|g| format!("  [{g}]"))
        .unwrap_or_default();
    let pinned = match &i.version {
        Some(v) => format!(
            "  {}",
            sunrise_launcher::developer_install::label(v).unwrap_or_else(|| v.clone())
        ),
        None => String::new(),
    };
    let played = match i.last_played {
        Some(_) => format!("  {} played", instances::play_time(i.played)),
        None => String::new(),
    };
    println!(
        "{mark} {} ({}){target}{pinned}{group}{played}\n    {}",
        i.name,
        i.id,
        i.home.display()
    );
}

fn list(as_json: bool) -> Result<(), Error> {
    let selected = instances::selected().id;
    let all = instances::list();
    if as_json {
        json(all.iter().map(|i| value(i, i.id == selected)).collect());
    } else {
        all.iter().for_each(|i| line(i, i.id == selected));
    }
    Ok(())
}

fn show(profile: Option<String>, as_json: bool) -> Result<(), Error> {
    use sunrise_launcher::managed_play::Profile;
    let instance = instances::read_profile(profile.as_deref())?;
    let active = match instance.home.try_exists().map_err(|e| e.to_string())? {
        true => Profile::open(&instance.home, None)?.active()?,
        false => None,
    };
    let channel = channel_name(instance.channel);
    let channel_label = match instance.channel {
        instances::Channel::Stable => tr("Stable"),
        instances::Channel::Nightly => tr("Nightly"),
        instances::Channel::Dev => tr("Dev"),
    };
    if as_json {
        json(serde_json::json!({
            "profile": instance.id,
            "build": active.as_ref().map(|a| a.base()),
            "image": active.as_ref().map(|a| a.executable()),
            "generation": active.as_ref().map(|a| a.generation()),
            "game_line": instance.game_line.as_str(),
            "channel": channel,
            "pinned": instance.version,
        }));
    } else {
        let line = match (&active, &instance.version) {
            (Some(active), _) => trf("Profile game build: {build}", &[("build", active.base())]),
            (None, Some(pin)) => trf(
                "Profile game build: not played yet; it stays on {build}",
                &[("build", pin)],
            ),
            (None, None) => trf(
                "Profile game build: not played yet; it follows the newest {channel} build",
                &[("channel", channel_label)],
            ),
        };
        println!("{line}");
        println!(
            "{}",
            trf(
                "Minecraft version: {game} ({channel})",
                &[
                    ("game", instance.game_line.as_str()),
                    ("channel", channel_label),
                ],
            )
        );
    }
    Ok(())
}

fn launch(args: LaunchArgs, as_json: bool) -> Result<(), Error> {
    let LaunchArgs {
        instance,
        pre_launch,
        wrapper,
        post_exit,
        env,
        gamemode,
        mangohud,
        dedicated_gpu,
    } = args;
    let env = env.as_deref().map(launch::parse_env).transpose()?;
    let [gamemode, mangohud, dedicated_gpu] =
        [gamemode, mangohud, dedicated_gpu].map(|v| v.as_deref().map(on_off));
    let [gamemode, mangohud, dedicated_gpu] = [
        gamemode.transpose()?,
        mangohud.transpose()?,
        dedicated_gpu.transpose()?,
    ];
    let found = launch::Found::here();
    for (on, has, name) in [
        (gamemode, found.gamemode, "GameMode (gamemoderun)"),
        (mangohud, found.mangohud, "MangoHud"),
        (dedicated_gpu, found.two_gpus, "A second graphics card"),
    ] {
        if on == Some(true) && !has {
            eprintln!("{name} isn't on this computer: the switch does nothing until it is.");
        }
    }
    let changing = pre_launch.is_some()
        || wrapper.is_some()
        || post_exit.is_some()
        || env.is_some()
        || gamemode.is_some()
        || mangohud.is_some()
        || dedicated_gpu.is_some();
    let i = match changing {
        false => instances::find(&instance)?,
        true => instances::edit(&instance, |m| {
            if let Some(p) = pre_launch {
                m.launch.pre_launch = p.trim().to_string();
            }
            if let Some(w) = wrapper {
                m.launch.wrapper = w.trim().to_string();
            }
            if let Some(p) = post_exit {
                m.launch.post_exit = p.trim().to_string();
            }
            if let Some(e) = env {
                m.launch.env = e;
            }
            if let Some(on) = gamemode {
                m.launch.gamemode = on;
            }
            if let Some(on) = mangohud {
                m.launch.mangohud = on;
            }
            if let Some(on) = dedicated_gpu {
                m.launch.dedicated_gpu = on;
            }
        })?,
    };
    print_launch(&i, &found, as_json);
    Ok(())
}

fn shortcut(instance: Option<String>, remove: bool, as_json: bool) -> Result<(), Error> {
    use sunrise_launcher::shortcut;
    let i = match instance {
        Some(name) => instances::find(&name)?,
        None => instances::selection()?,
    };
    let paths = match remove {
        false => shortcut::make(&backend::update_target(), &i.id, &i.name)?,
        true => shortcut::remove(&i.id)?,
    };
    if as_json {
        json(serde_json::json!({ "instance": i.id, "paths": paths }));
    } else if remove && paths.is_empty() {
        println!("{} has no shortcut.", i.name);
    } else {
        let did = if remove { "Moved to the trash" } else { "Made" };
        for path in paths {
            println!("{did}: {}", path.display());
        }
    }
    Ok(())
}

fn import_file(file: PathBuf, instance: Option<String>, as_json: bool) -> Result<(), Error> {
    use sunrise_launcher::import::{self, Dropped};
    match import::what(&file)? {
        Dropped::Instance => {
            let i = import::import_instance(&file, &|line, _| eprintln!("{line}"))?;
            if as_json {
                json(value(&i, false));
            } else {
                println!(
                    "Made the profile {} in {}: sunrise-launcher instance select \"{}\"",
                    i.name,
                    i.home.display(),
                    i.name
                );
            }
        }
        // A game build is its own command: it installs a version
        // rather than touching an instance, and takes a `--version` to
        // say which release's game files it plays with.
        Dropped::Build => {
            let tag = sunrise_launcher::build_import::import(&file, None)?;
            if as_json {
                json(serde_json::json!({ "version": tag }));
            } else {
                println!("Imported the build as {tag}, and selected it.");
            }
        }
        Dropped::Pack(_) => {
            let i = match instance {
                Some(name) => instances::find(&name)?,
                None => instances::selection()?,
            };
            let p = sunrise_launcher::packs::add(&i.home, &file)?;
            println!(
                "Added {} to {}: turn it on with sunrise-launcher packs on",
                p.title, i.name
            );
        }
        Dropped::DataPack => {
            return Err(format!(
                "{} is a data pack: put it into a world with sunrise-launcher worlds \
                         datapack-add <world> <file>",
                file.display()
            )
            .into());
        }
    }
    Ok(())
}

fn export_profile(
    instance: Option<String>,
    world: Vec<String>,
    out: Option<PathBuf>,
    as_json: bool,
) -> Result<(), Error> {
    use sunrise_launcher::export;
    let i = match instance {
        Some(name) => instances::find(&name)?,
        None => instances::selection()?,
    };
    let worlds = world
        .iter()
        .map(|w| sunrise_launcher::worlds::find(&i.home, w).map(|w| w.folder))
        .collect::<Result<Vec<_>, _>>()?;
    let out = match out {
        Some(out) => out,
        None => export::free_path(
            &std::env::current_dir().map_err(|e| e.to_string())?,
            &i.name,
        ),
    };
    let done = export::export(&i.home, &i.name, &worlds, &out)?;
    if as_json {
        json(serde_json::json!({
            "path": done.path, "copied": done.copied,
            "worlds": done.worlds,
        }));
    } else {
        println!(
            "Exported {} to {}: {} files{}.",
            i.name,
            done.path.display(),
            done.copied,
            match done.worlds.is_empty() {
                true => String::new(),
                false => format!(", worlds: {}", done.worlds.join(", ")),
            }
        );
    }
    Ok(())
}

fn print_launch(i: &instances::Instance, found: &launch::Found, as_json: bool) {
    let l = &i.launch;
    if as_json {
        json(serde_json::json!({
            "instance": i.id, "pre_launch": l.pre_launch, "wrapper": l.wrapper, "env": l.env,
            "post_exit": l.post_exit,
            "gamemode": l.gamemode, "mangohud": l.mangohud, "dedicated_gpu": l.dedicated_gpu,
            "found": {
                "gamemode": found.gamemode, "mangohud": found.mangohud,
                "two_gpus": found.two_gpus, "nvidia": found.nvidia,
            },
        }));
    } else {
        println!(
            "{}: {}",
            i.name,
            launch::summary(l).unwrap_or("nothing around the game".into())
        );
        println!("  pre-launch: {}", l.pre_launch);
        println!("  wrapper:    {}", l.wrapper);
        println!("  env:        {}", launch::env_line(&l.env));
        println!("  post-exit:  {}", l.post_exit);
        let yes = |b: bool| if b { "on" } else { "off" };
        for (name, on, has) in [
            ("gamemode:", l.gamemode, found.gamemode),
            ("mangohud:", l.mangohud, found.mangohud),
            ("gpu:", l.dedicated_gpu, found.two_gpus),
        ] {
            let note = if has { "" } else { " (not on this computer)" };
            println!("  {name:<11} {}{note}", yes(on));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(
        line: &str,
        channel: instances::Channel,
        version: Option<&str>,
    ) -> instances::Instance {
        instances::Instance {
            id: "source".into(),
            name: "Unplayed 26.3".into(),
            kind: instances::Kind::Own,
            work: PathBuf::from("/tmp/source"),
            home: PathBuf::from("/tmp/source"),
            incarnation: None,
            icon: None,
            group: None,
            version: version.map(str::to_owned),
            channel,
            game_line: instances::GameLine::parse(line).unwrap(),
            native_profile: native_mods::Profile::Optimized,
            played: std::time::Duration::ZERO,
            last_played: None,
            launch: Default::default(),
        }
    }

    #[test]
    fn copy_of_unplayed_profile_rejects_cross_line_and_build_overrides() {
        let unplayed = profile("26.3", instances::Channel::Stable, None);

        let to_264 = parse_create_choice(Some("26.4"), None, None).unwrap();
        assert!(validate_copy_choice(&unplayed, None, &to_264).is_err());

        let to_nightly = parse_create_choice(None, Some("nightly"), None).unwrap();
        assert!(validate_copy_choice(&unplayed, None, &to_nightly).is_err());

        let to_pin = parse_create_choice(None, None, Some("26.3-0.1.0")).unwrap();
        assert!(validate_copy_choice(&unplayed, None, &to_pin).is_err());

        let matching = parse_create_choice(Some("26.3"), Some("stable"), None).unwrap();
        assert!(validate_copy_choice(&unplayed, None, &matching).is_ok());

        let unplayed_pinned = profile("26.3", instances::Channel::Stable, Some("26.3-0.1.0"));
        let diff_pin = parse_create_choice(None, None, Some("26.3-0.2.0")).unwrap();
        assert!(validate_copy_choice(&unplayed_pinned, None, &diff_pin).is_err());
        assert!(validate_copy_choice(&unplayed_pinned, None, &to_pin).is_ok());
    }

    #[test]
    fn parse_create_choice_validates_version_pin_grammar_without_game_flag() {
        for bad in [
            "026.4-0.1.0",
            "dev-26.4.1.2-2026-12-20-abcdef0",
            "nightly-026.4-2026-12-20-abcdef0",
            "../26.4",
            "not-a-build",
            "",
        ] {
            assert!(
                parse_create_choice(None, None, Some(bad)).is_err(),
                "{bad:?}"
            );
        }

        for good in [
            "26.4-0.1.0",
            "dev-26.4.1-2026-12-20-2b3c4d5",
            "nightly-26.4-2026-12-20-1a2b3c4",
            "developer-local",
            "imported-2026-12-20-1a2b3c4",
            "native-2b03c1",
            "v1.0.0",
        ] {
            let parsed = parse_create_choice(None, None, Some(good)).unwrap();
            assert_eq!(parsed.version.as_deref(), Some(good), "{good:?}");
        }
    }
}
