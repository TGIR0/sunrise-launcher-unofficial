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
    /// Allow switching to another Minecraft version that could risk saved worlds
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
    scoped_update(
        &instance,
        &target_line,
        args.check,
        args.confirm_world_loss,
        as_json,
    )
}

pub(super) fn resolve_cross_line_target(
    line: &instances::GameLine,
    channel: instances::Channel,
    releases: &[Release],
    installed: &[String],
    known_nightly: Option<&str>,
) -> Result<Option<(String, bool)>, Error> {
    if let Some(release) = backend::latest_for_line(line, channel, releases) {
        let needs_install = !installed.iter().any(|tag| tag == &release.tag);
        return Ok(Some((release.tag.clone(), needs_install)));
    }
    Ok(installed_target_for_line(line, channel, installed, known_nightly)?.map(|tag| (tag, false)))
}

fn installed_nightly_for_line(
    line: &instances::GameLine,
    installed: &[String],
    known_nightly: Option<&str>,
) -> Result<Option<String>, Error> {
    if let Some(known) = known_nightly.filter(|tag| {
        instances::GameLine::of_tag(tag).as_ref() == Some(line)
            && installed.iter().any(|t| t == tag)
    }) {
        return Ok(Some(known.to_owned()));
    }
    let dated: Vec<(&str, &str)> = installed
        .iter()
        .filter(|tag| {
            instances::Channel::of_build(tag) == Some(instances::Channel::Nightly)
                && instances::GameLine::of_tag(tag).as_ref() == Some(line)
                && !sunrise_launcher::draft_releases::is_test_build(tag)
        })
        .filter_map(|tag| sunrise_launcher::nightly::date_of(tag).map(|date| (tag.as_str(), date)))
        .collect();
    let Some(newest_date) = dated.iter().map(|(_, date)| *date).max() else {
        return Ok(None);
    };
    let mut tied: Vec<&str> = dated
        .into_iter()
        .filter(|(_, date)| *date == newest_date)
        .map(|(tag, _)| tag)
        .collect();
    tied.sort_unstable();
    tied.dedup();
    if tied.len() > 1 {
        let builds = tied.join(", ");
        return Err(trf(
            "Multiple Nightly builds for Minecraft {game} on {date} are installed ({builds}) and none is recorded as current. Choose one explicitly: sunrise-launcher switch <tag>",
            &[
                ("game", line.as_str()),
                ("date", newest_date),
                ("builds", &builds),
            ],
        )
        .into());
    }
    Ok(tied.pop().map(str::to_owned))
}

fn installed_target_for_line(
    line: &instances::GameLine,
    channel: instances::Channel,
    installed: &[String],
    known_nightly: Option<&str>,
) -> Result<Option<String>, Error> {
    match channel {
        instances::Channel::Nightly => installed_nightly_for_line(line, installed, known_nightly),
        instances::Channel::Stable => {
            if let Some(stable) = instances::newest_installed_for_line(line, channel, installed) {
                return Ok(Some(stable.clone()));
            }
            installed_nightly_for_line(line, installed, known_nightly)
        }
        instances::Channel::Dev => {
            Ok(instances::newest_installed_for_line(line, channel, installed).cloned())
        }
    }
}

fn current_profile_build(instance: &instances::Instance) -> Option<String> {
    sunrise_launcher::managed_play::display_active(&instance.home)
        .ok()
        .flatten()
        .map(|active| active.base().to_owned())
        .or_else(|| instance.version.clone())
        .or_else(|| instance.resolve_version(None).ok())
}

fn is_newer_candidate(
    candidate: &str,
    current: &str,
    channel: instances::Channel,
    from_remote: bool,
    from_known_nightly: bool,
) -> bool {
    if candidate == current {
        return false;
    }
    let current_ch = instances::Channel::of_build(current);
    let candidate_ch = instances::Channel::of_build(candidate);
    if current_ch == Some(channel) && candidate_ch != Some(channel) {
        return false;
    }
    if current_ch != Some(channel) && candidate_ch == Some(channel) {
        return true;
    }
    let effective = candidate_ch.unwrap_or(channel);
    let order = backend::compare_game_versions(candidate, current);
    match effective {
        instances::Channel::Stable => order.is_gt(),
        instances::Channel::Nightly => {
            order.is_gt() || (order.is_eq() && (from_remote || from_known_nightly))
        }
        instances::Channel::Dev => order.is_gt() || (order.is_eq() && from_remote),
    }
}

pub(super) fn resolve_same_line_update(
    line: &instances::GameLine,
    channel: instances::Channel,
    pinned: bool,
    current_build: Option<&str>,
    releases: &[Release],
    installed: &[String],
    known_nightly: Option<&str>,
) -> Result<Option<(String, bool)>, Error> {
    if pinned {
        return Ok(None);
    }
    let remote = backend::latest_for_line(line, channel, releases);
    let (candidate, needs_install, from_remote, from_known_nightly) = match remote {
        Some(release) => {
            let local = installed_target_for_line(line, channel, installed, known_nightly)
                .ok()
                .flatten();
            match local {
                Some(local_tag)
                    if instances::Channel::of_build(&local_tag)
                        == instances::Channel::of_release(release)
                        && backend::compare_game_versions(&local_tag, &release.tag).is_gt() =>
                {
                    let from_known = known_nightly == Some(local_tag.as_str());
                    (local_tag, false, false, from_known)
                }
                _ => {
                    let needs_install = !installed.iter().any(|tag| tag == &release.tag);
                    (release.tag.clone(), needs_install, true, false)
                }
            }
        }
        None => match installed_target_for_line(line, channel, installed, known_nightly)? {
            Some(local_tag) => {
                let from_known = known_nightly == Some(local_tag.as_str());
                (local_tag, false, false, from_known)
            }
            None => return Ok(None),
        },
    };
    let newer = match current_build {
        None => true,
        Some(current) => is_newer_candidate(
            &candidate,
            current,
            channel,
            from_remote,
            from_known_nightly,
        ),
    };
    Ok(newer.then_some((candidate, needs_install)))
}

fn scoped_update(
    instance: &instances::Instance,
    target_line: &instances::GameLine,
    check: bool,
    confirm_world_loss: bool,
    as_json: bool,
) -> Result<(), Error> {
    let switching_line = *target_line != instance.game_line;
    let current_build = (!switching_line)
        .then(|| current_profile_build(instance))
        .flatten();
    let selected = backend::Settings::load().selected;
    let (installed, _, known_by_line) = backend::play_installations_by_line(selected.as_deref());
    let known_nightly = known_by_line.get(target_line).map(String::as_str);
    let (releases, sunrise_error) = match backend::releases() {
        Ok(releases) => (releases, None),
        Err(error) => (Vec::new(), Some(error)),
    };
    let target = if switching_line {
        resolve_cross_line_target(
            target_line,
            instance.channel,
            &releases,
            &installed,
            known_nightly,
        )?
    } else {
        resolve_same_line_update(
            target_line,
            instance.channel,
            instance.version.is_some(),
            current_build.as_deref(),
            &releases,
            &installed,
            known_nightly,
        )?
    };
    if check {
        return scoped_check(
            instance,
            target_line,
            switching_line,
            target.as_ref(),
            sunrise_error.as_deref(),
            as_json,
        );
    }
    let Some((tag, needs_install)) = target else {
        return handle_no_scoped_target(
            instance,
            target_line,
            switching_line,
            current_build.as_deref(),
            sunrise_error.as_deref(),
            as_json,
        );
    };
    apply_profile_target(
        instance,
        (&tag, needs_install),
        confirm_world_loss,
        as_json,
        install_for_update,
        switch::run_with_choice,
    )
}

fn install_for_update(tag: &str, as_json: bool) -> Result<String, Error> {
    let installed_tag = backend::install_tag(tag, true, progress(format!("Installing {tag}")))?;
    if !as_json {
        println!("Sunrise: installed {installed_tag}.");
    }
    for (reused, from) in backend::reuse_prepared_everywhere() {
        if !as_json {
            eprintln!("Prepared {reused} with the resources of {from}.");
        }
    }
    Ok(installed_tag)
}

fn apply_profile_target(
    instance: &instances::Instance,
    (tag, needs_install): (&str, bool),
    confirm_world_loss: bool,
    as_json: bool,
    install: impl FnOnce(&str, bool) -> Result<String, Error>,
    switch_profile: impl FnOnce(
        &instances::Instance,
        &str,
        Option<BuildChoice>,
        bool,
        bool,
    ) -> Result<(), Error>,
) -> Result<(), Error> {
    let target_tag = if needs_install {
        install(tag, as_json)?
    } else {
        tag.to_owned()
    };
    switch_profile(
        instance,
        &target_tag,
        Some(BuildChoice::Follow(instance.channel)),
        confirm_world_loss,
        as_json,
    )
}

fn handle_no_scoped_target(
    instance: &instances::Instance,
    target_line: &instances::GameLine,
    switching_line: bool,
    current_build: Option<&str>,
    sunrise_error: Option<&str>,
    as_json: bool,
) -> Result<(), Error> {
    if let Some(error) = sunrise_error {
        return Err(format!("Sunrise's update check failed: {error}").into());
    }
    if switching_line {
        return Err(trf(
            "No Sunrise build is available for Minecraft {game}.",
            &[("game", target_line.as_str())],
        )
        .into());
    }
    if as_json {
        json(serde_json::json!({
            "profile": instance.id,
            "game_line": target_line.as_str(),
            "build": current_build,
            "changed": false,
        }));
    } else {
        println!("Sunrise: up to date.");
    }
    Ok(())
}

fn scoped_check(
    instance: &instances::Instance,
    target_line: &instances::GameLine,
    switching_line: bool,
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
        None if switching_line => println!(
            "{}",
            trf(
                "Sunrise: no build is available for Minecraft {game}.",
                &[("game", target_line.as_str())],
            )
        ),
        None => println!("Sunrise: up to date."),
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

fn apply_updates_json(updates: &backend::Updates) -> Result<(), Error> {
    let installed_tag = updates
        .sunrise
        .as_ref()
        .map(|r| backend::install_tag(&r.tag, true, progress(format!("Installing {}", r.tag))))
        .transpose()?;
    let updated_launcher = match updates.launcher.as_ref() {
        Some(r) if backend::self_update_allowed() => {
            let version = backend::launcher_version(&r.tag)
                .unwrap_or_default()
                .to_owned();
            backend::self_update(r, progress(format!("Updating the launcher to {version}")))?;
            Some(version)
        }
        _ => None,
    };
    json(serde_json::json!({
        "sunrise": installed_tag,
        "changed": installed_tag.is_some() || updated_launcher.is_some(),
        "launcher": updated_launcher,
        "launcher_current": backend::VERSION,
        "sunrise_error": updates.sunrise_error,
        "launcher_error": updates.launcher_error,
    }));
    check_error(
        updates.sunrise_error.as_deref(),
        updates.launcher_error.as_ref(),
    )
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
    if as_json {
        return apply_updates_json(updates);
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

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use std::collections::BTreeMap;
    use sunrise_launcher::browser::sunrise::{SwitchDecision, SwitchQuestion};

    fn release(tag: &str, prerelease: bool, nightly: Option<&str>) -> Release {
        Release {
            tag: tag.to_owned(),
            name: String::new(),
            body: String::new(),
            date: String::new(),
            time: String::new(),
            published_at: String::new(),
            asset: Some(("asset".to_owned(), 1)),
            prerelease,
            nightly: nightly.map(str::to_owned),
            target_commitish: None,
            indexed: None,
        }
    }

    fn played_profile(home: PathBuf, line: &str, active_base: &str) -> instances::Instance {
        std::fs::create_dir_all(home.join("mod-browser")).unwrap();
        let mut active: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/active-build-v1.2.0.json"
        ))
        .unwrap();
        active["base"]["tag"] = serde_json::json!(active_base);
        active["executable"]["tag"] = serde_json::json!(active_base);
        std::fs::write(
            home.join("mod-browser/active-build.json"),
            serde_json::to_vec(&active).unwrap(),
        )
        .unwrap();
        instances::Instance {
            id: "main".into(),
            name: "Main".into(),
            kind: instances::Kind::Own,
            work: home.clone(),
            home,
            incarnation: None,
            icon: None,
            group: None,
            version: None,
            channel: instances::Channel::Stable,
            game_line: instances::GameLine::parse(line).unwrap(),
            native_profile: native_mods::Profile::Optimized,
            played: std::time::Duration::ZERO,
            last_played: None,
            launch: Default::default(),
        }
    }

    fn ok_target(result: Result<Option<(String, bool)>, Error>) -> Option<(String, bool)> {
        match result {
            Ok(target) => target,
            Err(error) => panic!("unexpected error: {error}"),
        }
    }

    #[test]
    fn same_line_scoped_update_compares_against_committed_profile_build() {
        let root = tempfile::tempdir().unwrap();
        let profile = played_profile(root.path().join("p"), "26.3", "26.3-0.1.0");
        let current = current_profile_build(&profile);
        assert_eq!(current.as_deref(), Some("26.3-0.1.0"));

        let l263 = instances::GameLine::legacy();
        let installed = vec!["26.3-0.2.0".to_owned(), "26.3-0.1.0".to_owned()];
        let catalogue = vec![
            release("26.3-0.2.0", false, None),
            release("26.3-0.1.0", false, None),
        ];

        assert_eq!(
            ok_target(resolve_same_line_update(
                &l263,
                instances::Channel::Stable,
                false,
                current.as_deref(),
                &catalogue,
                &installed,
                None,
            )),
            Some(("26.3-0.2.0".to_owned(), false))
        );
        assert_eq!(
            ok_target(resolve_same_line_update(
                &l263,
                instances::Channel::Stable,
                false,
                current.as_deref(),
                &[],
                &installed,
                None,
            )),
            Some(("26.3-0.2.0".to_owned(), false))
        );
        assert_eq!(
            ok_target(resolve_same_line_update(
                &l263,
                instances::Channel::Stable,
                false,
                Some("26.3-0.2.0"),
                &catalogue,
                &installed,
                None,
            )),
            None
        );
        assert_eq!(
            ok_target(resolve_same_line_update(
                &l263,
                instances::Channel::Stable,
                false,
                current.as_deref(),
                &[release("26.3-0.3.0", false, None)],
                &installed,
                None,
            )),
            Some(("26.3-0.3.0".to_owned(), true))
        );
        assert_eq!(
            ok_target(resolve_same_line_update(
                &l263,
                instances::Channel::Stable,
                false,
                current.as_deref(),
                &[release(
                    "nightly-26.3-2026-12-20-aaaaaaa",
                    true,
                    Some("nightly"),
                )],
                &["26.3-0.1.0".to_owned()],
                None,
            )),
            None
        );
    }

    #[test]
    fn same_line_scoped_update_preserves_pinned_profile() {
        let l264 = instances::GameLine::parse("26.4").unwrap();
        let installed = vec!["26.4-0.2.0".to_owned(), "26.4-0.1.0".to_owned()];
        let catalogue = vec![
            release("26.4-0.2.0", false, None),
            release("26.4-0.1.0", false, None),
        ];

        assert_eq!(
            ok_target(resolve_same_line_update(
                &l264,
                instances::Channel::Stable,
                true,
                Some("26.4-0.1.0"),
                &catalogue,
                &installed,
                None,
            )),
            None
        );
        assert_eq!(
            ok_target(resolve_same_line_update(
                &l264,
                instances::Channel::Stable,
                true,
                Some("26.4-0.1.0"),
                &[],
                &installed,
                None,
            )),
            None
        );
        assert_eq!(
            ok_target(resolve_same_line_update(
                &l264,
                instances::Channel::Stable,
                true,
                None,
                &catalogue,
                &installed,
                None,
            )),
            None
        );
        assert_eq!(
            ok_target(resolve_same_line_update(
                &l264,
                instances::Channel::Stable,
                false,
                Some("26.4-0.1.0"),
                &catalogue,
                &installed,
                None,
            )),
            Some(("26.4-0.2.0".to_owned(), false))
        );
    }

    #[test]
    fn offline_cross_line_nightly_tie_prefers_per_line_receipt_else_errors() {
        let root = tempfile::tempdir().unwrap();
        let l264 = instances::GameLine::parse("26.4").unwrap();
        let installed = vec![
            "nightly-26.4-2026-12-20-fffffff".to_owned(),
            "nightly-26.4-2026-12-20-1111111".to_owned(),
        ];
        std::fs::write(
            root.path().join(".nightly-current-26.4"),
            "nightly-26.4-2026-12-20-1111111",
        )
        .unwrap();
        let known =
            sunrise_launcher::nightly::known_install_for_line(root.path(), &l264, &installed, None)
                .map(String::as_str);
        assert_eq!(known, Some("nightly-26.4-2026-12-20-1111111"));

        assert_eq!(
            ok_target(resolve_cross_line_target(
                &l264,
                instances::Channel::Nightly,
                &[],
                &installed,
                known,
            )),
            Some(("nightly-26.4-2026-12-20-1111111".to_owned(), false))
        );
        let err =
            resolve_cross_line_target(&l264, instances::Channel::Nightly, &[], &installed, None)
                .unwrap_err()
                .to_string();
        assert!(err.contains("nightly-26.4-2026-12-20-1111111"), "{err}");
        assert!(err.contains("nightly-26.4-2026-12-20-fffffff"), "{err}");
        assert!(err.contains("sunrise-launcher switch <tag>"), "{err}");
    }

    #[test]
    fn offline_nightly_same_day_tie_without_receipt_returns_clear_error() {
        let l264 = instances::GameLine::parse("26.4").unwrap();
        let installed = vec![
            "nightly-26.4-2026-12-20-1a2b3c4".to_owned(),
            "nightly-26.4-2026-12-20-9f8e7d6".to_owned(),
        ];

        for result in [
            resolve_cross_line_target(&l264, instances::Channel::Nightly, &[], &installed, None),
            resolve_same_line_update(
                &l264,
                instances::Channel::Nightly,
                false,
                Some("nightly-26.4-2026-12-19-0000000"),
                &[],
                &installed,
                None,
            ),
        ] {
            let err = result.unwrap_err().to_string();
            assert!(err.contains("nightly-26.4-2026-12-20-1a2b3c4"), "{err}");
            assert!(err.contains("nightly-26.4-2026-12-20-9f8e7d6"), "{err}");
            assert!(err.contains("sunrise-launcher switch <tag>"), "{err}");
        }

        let online = vec![release(
            "nightly-26.4-2026-12-20-9f8e7d6",
            true,
            Some("nightly-26.4"),
        )];
        assert_eq!(
            ok_target(resolve_same_line_update(
                &l264,
                instances::Channel::Nightly,
                false,
                Some("nightly-26.4-2026-12-20-1a2b3c4"),
                &online,
                &installed,
                None,
            )),
            Some(("nightly-26.4-2026-12-20-9f8e7d6".to_owned(), false))
        );

        let mut with_newer = installed;
        with_newer.push("nightly-26.4-2026-12-21-aaaaaaa".to_owned());
        assert_eq!(
            ok_target(resolve_cross_line_target(
                &l264,
                instances::Channel::Nightly,
                &[],
                &with_newer,
                None,
            )),
            Some(("nightly-26.4-2026-12-21-aaaaaaa".to_owned(), false))
        );
    }

    #[test]
    fn update_confirm_world_loss_still_cancels_revoked_only_mod_removal_non_tty() {
        let cli = Cli::try_parse_from([
            "sunrise-launcher",
            "update",
            "--game",
            "26.4",
            "--confirm-world-loss",
        ])
        .unwrap();
        let Some(Cmd::Update(args)) = cli.command else {
            panic!("expected update");
        };
        assert!(args.confirm_world_loss);

        let root = tempfile::tempdir().unwrap();
        let profile = played_profile(root.path().join("p"), "26.3", "26.3-0.1.0");
        let mut question = SwitchQuestion {
            build: "26.4-0.1.0".into(),
            worlds: Default::default(),
            held: Vec::new(),
            unproved: Vec::new(),
            reasons: BTreeMap::new(),
            removed: vec![("Revoked263".into(), "taken down by registry".into())],
            wanted_left_out: Vec::new(),
        };
        question.worlds.newer.push("Survival".into());

        let mut stderr = Vec::new();
        let outcome = apply_profile_target(
            &profile,
            ("26.4-0.1.0", false),
            args.confirm_world_loss,
            false,
            |_, _| panic!("already installed"),
            |_inst, _tag, choice, confirm_world_loss, _json| {
                assert!(matches!(
                    choice,
                    Some(BuildChoice::Follow(instances::Channel::Stable))
                ));
                let decision = switch::approve_question(
                    &question,
                    false,
                    confirm_world_loss,
                    &[][..],
                    &mut stderr,
                )
                .unwrap();
                assert_eq!(decision, SwitchDecision::Cancel);
                Err(Error::from("cancelled"))
            },
        );
        assert!(outcome.is_err());
        let text = String::from_utf8(stderr).unwrap();
        assert!(
            text.contains("Revoked263 was taken down: taken down by registry"),
            "{text}"
        );
        assert!(
            text.contains("To decide, run Switch in a terminal."),
            "{text}"
        );
    }
}
