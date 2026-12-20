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

pub(super) fn run(
    instance: &instances::Instance,
    tag: &str,
    confirm_world_loss: bool,
    as_json: bool,
) -> Result<(), Error> {
    run_with_choice(instance, tag, None, confirm_world_loss, as_json)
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
                let mut out = io::stderr().lock();
                write_question(question, &mut out)?;
                approve(
                    tty,
                    question.worlds.needed(),
                    question.has_omissions(),
                    confirm_world_loss,
                    io::stdin().lock(),
                    out,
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

pub(super) fn approve(
    tty: bool,
    worlds_risk: bool,
    omissions: bool,
    confirm_world_loss: bool,
    mut input: impl BufRead,
    mut output: impl Write,
) -> io::Result<SwitchDecision> {
    if confirm_world_loss && worlds_risk && !omissions {
        return Ok(SwitchDecision::TurnOff);
    }
    if !tty {
        if worlds_risk && !omissions {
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
    #[test]
    fn only_an_explicit_terminal_answer_accepts_the_sealed_decision() {
        let decide = |tty, omissions, reply: &str| {
            approve(tty, false, omissions, false, reply.as_bytes(), Vec::new()).unwrap()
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
    fn confirm_world_loss_controls_non_tty_world_upgrade_without_bypassing_omissions() {
        let mut out = Vec::new();
        assert_eq!(
            approve(false, true, false, false, &[][..], &mut out).unwrap(),
            SwitchDecision::Cancel
        );
        assert!(String::from_utf8(out)
            .unwrap()
            .contains("--confirm-world-loss"));

        let mut out = Vec::new();
        assert_eq!(
            approve(false, true, false, true, &[][..], &mut out).unwrap(),
            SwitchDecision::TurnOff
        );
        assert!(out.is_empty());

        let mut out = Vec::new();
        assert_eq!(
            approve(false, true, true, true, &[][..], &mut out).unwrap(),
            SwitchDecision::Cancel
        );
        assert!(String::from_utf8(out)
            .unwrap()
            .contains("To decide, run Switch in a terminal."));
    }
}
