//! `update`: the update check for Sunrise and the launcher, and installing what is newer.
use super::*;
use sunrise_launcher::browser::sunrise::BuildChoice;

#[derive(clap::Args)]
pub(super) struct UpdateArgs {
    /// Only report what is available
    #[arg(long)]
    pub(super) check: bool,
    /// Target Minecraft version line (e.g. 26.3, 26.4, 26.4.1)
    #[arg(long)]
    pub(super) game: Option<String>,
    /// The profile to update (name or id; defaults to the selected profile)
    #[arg(long)]
    pub(super) profile: Option<String>,
    /// Allow switching to a newer Minecraft version that could irreversibly upgrade or risk saved worlds
    #[arg(long)]
    pub(super) confirm_world_loss: bool,
}

pub(super) fn update(args: UpdateArgs, as_json: bool) -> Result<(), Error> {
    if args.game.is_none() && args.profile.is_none() {
        return apply_updates(&backend::check_updates(), args.check, as_json);
    }
    let requested_line = args.game.as_deref().map(parse_game_line).transpose()?;
    let instance = instances::read_profile(args.profile.as_deref())?;
    let target_line = requested_line.unwrap_or_else(|| instance.game_line.clone());
    if target_line != instance.game_line {
        return cross_line_update(
            &instance,
            &target_line,
            args.check,
            args.confirm_world_loss,
            as_json,
        );
    }
    let updates = backend::check_updates_for_line(
        &target_line,
        instance.channel,
        instance.version.as_deref(),
    );
    apply_updates(&updates, args.check, as_json)
}

pub(super) fn resolve_cross_line_target(
    line: &instances::GameLine,
    channel: instances::Channel,
    releases: &[Release],
    installed: &[String],
) -> Option<(String, bool)> {
    if let Some(release) = backend::latest_for_line(line, channel, releases) {
        let needs_install = !installed.iter().any(|tag| tag == &release.tag);
        return Some((release.tag.clone(), needs_install));
    }
    installed_target_for_line(line, channel, installed).map(|tag| (tag, false))
}

fn installed_target_for_line(
    line: &instances::GameLine,
    channel: instances::Channel,
    installed: &[String],
) -> Option<String> {
    instances::newest_installed_for_line(line, channel, installed)
        .or_else(|| {
            (channel == instances::Channel::Stable).then(|| {
                instances::newest_installed_for_line(line, instances::Channel::Nightly, installed)
            })?
        })
        .cloned()
}

fn cross_line_update(
    instance: &instances::Instance,
    target_line: &instances::GameLine,
    check: bool,
    confirm_world_loss: bool,
    as_json: bool,
) -> Result<(), Error> {
    let installed = backend::installed();
    let (target, sunrise_error) = match backend::releases() {
        Ok(releases) => (
            resolve_cross_line_target(target_line, instance.channel, &releases, &installed),
            None,
        ),
        Err(error) => (
            installed_target_for_line(target_line, instance.channel, &installed)
                .map(|tag| (tag, false)),
            Some(error),
        ),
    };
    if check {
        return cross_line_check(
            instance,
            target_line,
            target.as_ref(),
            sunrise_error.as_deref(),
            as_json,
        );
    }
    let Some((tag, needs_install)) = target else {
        return Err(sunrise_error
            .map(|e| format!("Sunrise's update check failed: {e}"))
            .unwrap_or_else(|| {
                trf(
                    "No Sunrise build is available for Minecraft {game}.",
                    &[("game", target_line.as_str())],
                )
            })
            .into());
    };
    let target_tag = if needs_install {
        let installed_tag =
            backend::install_tag(&tag, true, progress(format!("Installing {tag}")))?;
        if !as_json {
            println!("Sunrise: installed {installed_tag}.");
        }
        for (reused, from) in backend::reuse_prepared_everywhere() {
            if !as_json {
                eprintln!("Prepared {reused} with the resources of {from}.");
            }
        }
        installed_tag
    } else {
        tag
    };
    switch::run_with_choice(
        instance,
        &target_tag,
        Some(BuildChoice::Follow(instance.channel)),
        confirm_world_loss,
        as_json,
    )
}

fn cross_line_check(
    instance: &instances::Instance,
    target_line: &instances::GameLine,
    target: Option<&(String, bool)>,
    sunrise_error: Option<&str>,
    as_json: bool,
) -> Result<(), Error> {
    let (launcher, launcher_error) = match backend::refresh_launcher_update() {
        Ok(release) => (release, None),
        Err(error) => (None, Some(error)),
    };
    if as_json {
        json(serde_json::json!({
            "profile": instance.id,
            "game_line": target_line.as_str(),
            "sunrise": target.map(|(tag, _)| tag),
            "installed": target.is_some_and(|(_, needs_install)| !needs_install),
            "launcher": launcher.as_ref().and_then(|r| backend::launcher_version(&r.tag)),
            "launcher_current": backend::VERSION,
            "sunrise_error": sunrise_error,
            "launcher_error": launcher_error,
        }));
        return check_error(sunrise_error, launcher_error.as_ref());
    }
    match target {
        None if sunrise_error.is_some() => println!("Sunrise: not checked."),
        None => println!(
            "{}",
            trf(
                "Sunrise: no build is available for Minecraft {game}.",
                &[("game", target_line.as_str())],
            )
        ),
        Some((tag, true)) => println!("Sunrise: {tag} is available."),
        Some((tag, false)) => println!(
            "{}",
            trf(
                "Sunrise: {build} is already installed; run update without --check to switch.",
                &[("build", tag)],
            )
        ),
    }
    apply_launcher_update(launcher.as_ref(), launcher_error.is_some(), true)?;
    check_error(sunrise_error, launcher_error.as_ref())
}

fn check_error(
    sunrise_error: Option<&str>,
    launcher_error: Option<&backend::LauncherCheckError>,
) -> Result<(), Error> {
    match (sunrise_error, launcher_error) {
        (None, None) => Ok(()),
        (Some(e), None) => Err(format!("Sunrise's update check failed: {e}").into()),
        (None, Some(e)) => Err(format!("The launcher's update check failed: {e}").into()),
        (Some(s), Some(l)) => Err(format!(
            "Both update checks failed: Sunrise's ({s}) and the launcher's ({l})"
        )
        .into()),
    }
}

fn apply_updates(updates: &backend::Updates, check: bool, as_json: bool) -> Result<(), Error> {
    if as_json && check {
        json(serde_json::json!({
            "sunrise": updates.sunrise.as_ref().map(|r| &r.tag),
            "launcher": updates.launcher.as_ref().and_then(|r| backend::launcher_version(&r.tag)),
            "launcher_current": backend::VERSION,
            "sunrise_error": updates.sunrise_error,
            "launcher_error": updates.launcher_error,
        }));
        return check_error(
            updates.sunrise_error.as_deref(),
            updates.launcher_error.as_ref(),
        );
    }
    match &updates.sunrise {
        None if updates.sunrise_error.is_some() => println!("Sunrise: not checked."),
        None => println!("Sunrise: up to date."),
        Some(r) if check => println!("Sunrise: {} is available.", r.tag),
        Some(r) => {
            let tag =
                backend::install_tag(&r.tag, true, progress(format!("Installing {}", r.tag)))?;
            println!("Sunrise: installed {tag}.");
        }
    }
    apply_launcher_update(
        updates.launcher.as_ref(),
        updates.launcher_error.is_some(),
        check,
    )?;
    check_error(
        updates.sunrise_error.as_deref(),
        updates.launcher_error.as_ref(),
    )
}

fn apply_launcher_update(
    launcher: Option<&Release>,
    failed: bool,
    check: bool,
) -> Result<(), Error> {
    match launcher {
        None if failed => println!("Launcher: not checked."),
        None => println!("Launcher: {} is up to date.", backend::VERSION),
        Some(r) => {
            let version = backend::launcher_version(&r.tag).unwrap_or_default();
            if check {
                println!(
                    "Launcher: {version} is available (this is {}).",
                    backend::VERSION
                );
            } else if !backend::self_update_allowed() {
                println!("Launcher: {version} is available; this build does not replace itself.");
            } else {
                backend::self_update(r, progress(format!("Updating the launcher to {version}")))?;
                println!("Launcher: updated to {version}. Restart the launcher to use it.");
            }
        }
    }
    Ok(())
}
