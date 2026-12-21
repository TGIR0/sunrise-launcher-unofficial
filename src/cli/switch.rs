//! Human approval for the same sealed plan as the desktop chooser.
use super::*;
use std::{
    io::{self, BufRead, Write},
    sync::atomic::{AtomicBool, Ordering},
};
use sunrise_launcher::browser::sunrise::{
    switch_profile_build_v2, BuildChoice, SwitchDecision, SwitchHooks, SwitchQuestion, Switched,
    Target, V2SwitchHooks,
};

#[derive(clap::Args)]
pub(super) struct SwitchArgs {
    /// The target build tag
    pub(super) tag: String,
    /// The profile to switch (name or id; defaults to the selected profile)
    #[arg(long)]
    pub(super) profile: Option<String>,
    /// Allow a switch that could irreversibly upgrade or risk saved worlds
    #[arg(long)]
    pub(super) confirm_world_loss: bool,
}

static BEFORE_CUTOFF: AtomicBool = AtomicBool::new(true);

#[cfg(unix)]
extern "C" fn interrupt(_: libc::c_int) {
    if BEFORE_CUTOFF.swap(false, Ordering::SeqCst) {
        // SAFETY: _exit is async-signal-safe. Only private stage bytes exist before cutoff.
        unsafe { libc::_exit(130) }
    }
}

#[cfg(windows)]
unsafe extern "system" fn interrupt(kind: u32) -> i32 {
    use windows_sys::Win32::System::{
        Console::CTRL_C_EVENT,
        Threading::{GetCurrentProcess, TerminateProcess},
    };
    if kind != CTRL_C_EVENT {
        return 0;
    }
    if BEFORE_CUTOFF.swap(false, Ordering::SeqCst) {
        // SAFETY: this pseudo-handle is our process. Only private stage bytes exist.
        unsafe {
            TerminateProcess(GetCurrentProcess(), 130);
        }
    }
    1
}

fn catch_interrupt() -> io::Result<()> {
    #[cfg(unix)]
    {
        // SAFETY: the C handler performs only lock-free atomics and _exit.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = interrupt as *const () as usize;
            libc::sigemptyset(&mut action.sa_mask);
            if libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut()) == -1 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    #[cfg(windows)]
    {
        // SAFETY: the handler has the required ABI and outlives this CLI process.
        if unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(interrupt), 1) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub(super) fn exact_switch_choice(
    instance: &instances::Instance,
    tag: &str,
) -> Option<BuildChoice> {
    exact_switch_choice_at(&backend::data_dir(), instance, tag)
}

fn exact_switch_choice_at(
    data: &Path,
    instance: &instances::Instance,
    tag: &str,
) -> Option<BuildChoice> {
    let crossing_line = sunrise_launcher::managed_play::installed_game_line_at(data, tag)
        .is_some_and(|line| line != instance.game_line);
    (crossing_line || instance.version.is_some()).then_some(BuildChoice::Keep)
}

pub(super) fn run(
    instance: &instances::Instance,
    tag: &str,
    confirm_world_loss: bool,
    as_json: bool,
) -> Result<(), Error> {
    run_with_choice(
        instance,
        tag,
        exact_switch_choice(instance, tag),
        confirm_world_loss,
        as_json,
    )
}

pub(super) fn run_with_choice(
    instance: &instances::Instance,
    tag: &str,
    choice: Option<BuildChoice>,
    confirm_world_loss: bool,
    as_json: bool,
) -> Result<(), Error> {
    let target = Target::of(instance)?;
    let identity = target.identity();
    catch_interrupt().map_err(|error| error.to_string())?;
    let tty = io::stdin().is_terminal() && io::stderr().is_terminal();
    let cancellation = native_mods::Cancellation::default();
    let hooks = SwitchHooks {
        cancellation: &cancellation,
        progress: &|_| {},
        approve: &|question| {
            let ask = || -> io::Result<SwitchDecision> {
                approve_question(
                    question,
                    tty,
                    confirm_world_loss,
                    io::stdin().lock(),
                    io::stderr().lock(),
                )
            };
            ask().map_err(|error| error.to_string())
        },
        at_cutoff: &|| {
            let mut out = io::stderr().lock();
            writeln!(out, "{}", tr("Applying the switch."))
                .and_then(|()| out.flush())
                .map_err(|error| error.to_string())?;
            if BEFORE_CUTOFF.swap(false, Ordering::SeqCst) {
                Ok(())
            } else {
                Err(cancelled())
            }
        },
    };
    let result = switch_profile_build_v2(
        &target,
        identity,
        tag,
        choice,
        V2SwitchHooks {
            switch: hooks,
            confirm_publisher_change: None,
            pin_dir: None,
            recover_held: false,
        },
    )?;
    write_result(instance, tag, result, as_json)
}

fn write_question(question: &SwitchQuestion, out: &mut impl Write) -> io::Result<()> {
    writeln!(
        out,
        "{}",
        trf("Switch to {build}?", &[("build", &question.build)])
    )?;
    if question.has_omissions() {
        writeln!(out, "{}", question.omission_summary())?;
    }
    for line in question
        .hold_lines()
        .chain(question.removed.iter().map(|(name, reason)| {
            trf(
                "{mod} was taken down: {reason}",
                &[("mod", name), ("reason", reason)],
            )
        }))
        .chain(question.world_lines())
    {
        writeln!(out, "{}", line.replace(char::is_control, " "))?;
    }
    Ok(())
}

fn write_result(
    instance: &instances::Instance,
    tag: &str,
    result: Switched,
    as_json: bool,
) -> Result<(), Error> {
    let mut output = io::stdout().lock();
    match result {
        Switched::Stayed => return Err(cancelled().into()),
        Switched::AlreadySelected if as_json => writeln!(
            output,
            "{}",
            serde_json::json!({"profile": instance.id, "build": tag, "changed": false})
        ),
        Switched::AlreadySelected => writeln!(
            output,
            "{}",
            trf("This profile already plays {build}.", &[("build", tag)])
        ),
        Switched::Changed(active) if as_json => writeln!(
            output,
            "{}",
            serde_json::json!({
                "profile": instance.id,
                "build": active.base(),
                "image": active.executable(),
                "changed": true,
            })
        ),
        Switched::Changed(active) => {
            let mut report = || -> io::Result<()> {
                writeln!(
                    output,
                    "{}",
                    trf("Profile game build: {build}", &[("build", active.base())])
                )?;
                if let Some(changes) = active.pending_changes() {
                    if let Some(base) = changes.base().filter(|base| *base != active.base()) {
                        writeln!(
                            output,
                            "{}",
                            trf("Report for game build: {build}", &[("build", base)])
                        )?;
                    }
                    for line in changes.held_lines() {
                        writeln!(output, "{line}")?;
                    }
                    for (name, reason) in changes.removed {
                        writeln!(
                            output,
                            "{}",
                            trf(
                                "{mod} was removed: {reason}",
                                &[("mod", name), ("reason", reason)]
                            )
                            .replace(char::is_control, " ")
                        )?;
                    }
                }
                Ok(())
            };
            report()
        }
    }
    .and_then(|()| output.flush())
    .map_err(|error| error.to_string().into())
}

fn cancelled() -> String {
    tr("Switch cancelled. Nothing was switched.").into()
}

fn has_mod_impact(question: &SwitchQuestion) -> bool {
    question.has_omissions() || !question.removed.is_empty() || !question.wanted_left_out.is_empty()
}

pub(super) fn approve_question(
    question: &SwitchQuestion,
    tty: bool,
    confirm_world_loss: bool,
    input: impl BufRead,
    mut output: impl Write,
) -> io::Result<SwitchDecision> {
    write_question(question, &mut output)?;
    approve(question, tty, confirm_world_loss, input, output)
}

pub(super) fn approve(
    question: &SwitchQuestion,
    tty: bool,
    confirm_world_loss: bool,
    mut input: impl BufRead,
    mut output: impl Write,
) -> io::Result<SwitchDecision> {
    let worlds_risk = question.worlds.needed();
    let omissions = question.has_omissions();
    let mod_impact = has_mod_impact(question);
    if confirm_world_loss && worlds_risk && !mod_impact {
        return Ok(SwitchDecision::TurnOff);
    }
    if !tty {
        if worlds_risk && !mod_impact {
            writeln!(
                output,
                "{}",
                tr("Nothing was changed. Use --confirm-world-loss only if you accept this risk.")
            )?;
        } else {
            writeln!(output, "{}", tr("To decide, run Switch in a terminal."))?;
        }
        return Ok(SwitchDecision::Cancel);
    }
    let prompt = if omissions {
        tr("[y] Switch and turn them off, [r] Switch and remove them, [N] Cancel")
    } else {
        tr("Switch anyway? [y/N]")
    };
    write!(output, "{prompt} ")?;
    output.flush()?;
    let mut reply = String::new();
    input.read_line(&mut reply)?;
    Ok(if !reply.ends_with('\n') {
        SwitchDecision::Cancel
    } else if reply.trim().eq_ignore_ascii_case("y") {
        SwitchDecision::TurnOff
    } else if omissions && reply.trim().eq_ignore_ascii_case("r") {
        SwitchDecision::Remove
    } else {
        SwitchDecision::Cancel
    })
}

/// `switch`: the profile it names (default: the selected one) to `tag`.
pub(super) fn profile(args: SwitchArgs, as_json: bool) -> Result<(), Error> {
    let instance = instances::read_profile(args.profile.as_deref())?;
    switch::run(&instance, &args.tag, args.confirm_world_loss, as_json)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn blank_question(build: &str) -> SwitchQuestion {
        SwitchQuestion {
            build: build.into(),
            worlds: Default::default(),
            held: Vec::new(),
            unproved: Vec::new(),
            reasons: BTreeMap::new(),
            removed: Vec::new(),
            wanted_left_out: Vec::new(),
        }
    }

    fn sample_instance(line: &str, version: Option<&str>) -> instances::Instance {
        instances::Instance {
            id: "main".into(),
            name: "Main".into(),
            kind: instances::Kind::Own,
            work: PathBuf::from("/tmp/main"),
            home: PathBuf::from("/tmp/main"),
            incarnation: None,
            icon: None,
            group: None,
            version: version.map(str::to_owned),
            channel: instances::Channel::Stable,
            game_line: instances::GameLine::parse(line).unwrap(),
            native_profile: native_mods::Profile::Optimized,
            played: std::time::Duration::ZERO,
            last_played: None,
            launch: Default::default(),
        }
    }

    #[test]
    fn only_an_explicit_terminal_answer_accepts_the_sealed_decision() {
        let decide = |tty, omissions, reply: &str| {
            let mut q = blank_question("26.4-0.1.0");
            if omissions {
                q.held.push("Zoom263".into());
            }
            approve(&q, tty, false, reply.as_bytes(), Vec::new()).unwrap()
        };
        assert_eq!(decide(true, false, "y\n"), SwitchDecision::TurnOff);
        assert_eq!(decide(true, true, "r\n"), SwitchDecision::Remove);
        assert_eq!(decide(true, false, "r\n"), SwitchDecision::Cancel);
        for reply in ["", "\n", "no\n", "yes?\n", "y", "Y\r"] {
            assert_eq!(decide(true, true, reply), SwitchDecision::Cancel);
        }
        assert_eq!(decide(false, true, "r\n"), SwitchDecision::Cancel);
    }

    #[test]
    fn confirm_world_loss_blocks_revoked_only_and_wanted_mod_impacts_non_tty() {
        let mut world_only = blank_question("26.4-0.1.0");
        world_only.worlds.upgrade.push("Survival".into());

        let mut out = Vec::new();
        assert_eq!(
            approve(&world_only, false, false, &[][..], &mut out).unwrap(),
            SwitchDecision::Cancel
        );
        assert!(String::from_utf8(out)
            .unwrap()
            .contains("--confirm-world-loss"));

        let mut out = Vec::new();
        assert_eq!(
            approve(&world_only, false, true, &[][..], &mut out).unwrap(),
            SwitchDecision::TurnOff
        );
        assert!(out.is_empty());

        let mut with_omissions = world_only.clone();
        with_omissions.held.push("Zoom263".into());
        let mut out = Vec::new();
        assert_eq!(
            approve(&with_omissions, false, true, &[][..], &mut out).unwrap(),
            SwitchDecision::Cancel
        );
        assert!(String::from_utf8(out)
            .unwrap()
            .contains("To decide, run Switch in a terminal."));

        let mut revoked_only = world_only.clone();
        revoked_only
            .removed
            .push(("Revoked263".into(), "taken down by registry".into()));
        let mut out = Vec::new();
        assert_eq!(
            approve_question(&revoked_only, false, true, &[][..], &mut out).unwrap(),
            SwitchDecision::Cancel
        );
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("Revoked263 was taken down: taken down by registry"));
        assert!(text.contains("To decide, run Switch in a terminal."));

        let mut wanted_only = world_only;
        wanted_only.wanted_left_out.push("Needed263".into());
        let mut out = Vec::new();
        assert_eq!(
            approve(&wanted_only, false, true, &[][..], &mut out).unwrap(),
            SwitchDecision::Cancel
        );
        assert!(String::from_utf8(out)
            .unwrap()
            .contains("To decide, run Switch in a terminal."));
    }

    #[test]
    fn write_question_prints_incompatible_26_3_mods_and_26_4_world_upgrade_warning() {
        let mut q = blank_question("26.4-0.1.0");
        q.held.push("Zoom263".into());
        q.unproved.push("ShaderBridge263".into());
        q.reasons
            .insert("Zoom263".into(), "built for Minecraft 26.3".into());
        q.removed
            .push(("Revoked263".into(), "taken down by registry".into()));
        q.wanted_left_out.extend([
            "Zoom263".into(),
            "ShaderBridge263".into(),
            "Revoked263".into(),
        ]);
        q.worlds.upgrade.push("Survival".into());

        let mut out = Vec::new();
        assert_eq!(
            approve_question(&q, false, true, &[][..], &mut out).unwrap(),
            SwitchDecision::Cancel
        );
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("Switch to 26.4-0.1.0?"), "{text}");
        assert!(text.contains(&q.omission_summary()), "{text}");
        assert!(text.contains("Zoom263"), "{text}");
        assert!(text.contains("built for Minecraft 26.3"), "{text}");
        assert!(text.contains("ShaderBridge263"), "{text}");
        assert!(
            text.contains("Revoked263 was taken down: taken down by registry"),
            "{text}"
        );
        for line in q.world_lines() {
            assert!(text.contains(&line), "{text}");
        }
        assert!(text.contains("irreversibly upgraded"), "{text}");
        assert!(
            text.contains("To decide, run Switch in a terminal."),
            "{text}"
        );
    }

    #[test]
    fn exact_switch_choice_updates_pin_on_cross_line_and_pinned_moves() {
        let pinned_263 = sample_instance("26.3", Some("26.3-0.1.0"));
        let cross_pinned = exact_switch_choice(&pinned_263, "26.4-0.1.0");
        assert!(matches!(cross_pinned, Some(BuildChoice::Keep)));
        assert!(cross_pinned.unwrap().commit("26.4-0.1.0").is_ok());

        let unpinned_263 = sample_instance("26.3", None);
        assert!(matches!(
            exact_switch_choice(&unpinned_263, "26.4-0.1.0"),
            Some(BuildChoice::Keep)
        ));
        assert!(matches!(
            exact_switch_choice(&pinned_263, "26.3-0.2.0"),
            Some(BuildChoice::Keep)
        ));
        assert!(exact_switch_choice(&unpinned_263, "26.3-0.2.0").is_none());
    }

    #[test]
    fn exact_switch_choice_resolves_imported_build_cross_line_pin() {
        let data = tempfile::tempdir().unwrap();
        let tag = "imported-2026-12-20-2b3c4d5";
        let dir = data.path().join("versions").join(tag);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(sunrise_launcher::build_import::RECORD),
            serde_json::json!({ "base": "26.4.1-0.1.0", "file": "sunrise-client" }).to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.join("research-lock.json"),
            serde_json::json!({ "minecraft": { "version": "26.4.1" } }).to_string(),
        )
        .unwrap();

        let unpinned_264 = sample_instance("26.4", None);
        assert!(matches!(
            exact_switch_choice_at(data.path(), &unpinned_264, tag),
            Some(BuildChoice::Keep)
        ));
        let unpinned_2641 = sample_instance("26.4.1", None);
        assert!(exact_switch_choice_at(data.path(), &unpinned_2641, tag).is_none());
    }
}
