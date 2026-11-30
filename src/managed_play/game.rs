//! Build the actual admitted client command, then transfer its profile and cache claims.
use super::{first::VerifiedSnapshot, unsettled, Active, Profile, StartError};
use crate::{
    backend::{self, RuntimeGuard},
    native_mods::Cancellation,
    process::{child::Child, leases::ChildLeases},
    run_leases,
};
use cap_std::{ambient_authority, fs::Dir};
use std::{io, path::Path, process::Command};
use sunrise_launcher_smod::{
    holder,
    selection::{Argument, LaunchArguments},
};

struct SpawnHooks<'a, J, B> {
    proof: Option<VerifiedSnapshot>,
    prepare_jars: J,
    hook: Option<(&'a crate::launch::Launch, &'a dyn Fn(String))>,
    before_spawn: B,
}

impl Profile {
    /// The caller applies account, profile and player settings before this boundary. This
    /// method accepts the final, unwrapped game command; it never starts an outer wrapper.
    pub fn spawn_direct(
        &self,
        active: &Active,
        cancellation: &Cancellation,
        command: Command,
        piped: bool,
    ) -> Result<(Child, RuntimeGuard), String> {
        self.spawn_selected(
            active,
            cancellation,
            command,
            &[],
            piped,
            SpawnHooks {
                proof: None,
                prepare_jars: |_: &Command| Ok(()),
                hook: None,
                before_spawn: |_: &mut Command| Ok(()),
            },
        )
        .map_err(String::from)
    }

    /// Apply instance switches and hooks, then start either the exact image or the
    /// one-time relay authenticated by this same launcher admission.
    pub fn spawn_configured(
        &self,
        active: &Active,
        cancellation: &Cancellation,
        command: Command,
        launch: &crate::launch::Launch,
        piped: bool,
    ) -> Result<(Child, RuntimeGuard), StartError> {
        self.spawn_checked_account(
            active,
            cancellation,
            command,
            (launch, piped, &|_| {}, None),
            |_| Ok(()),
            |_| Ok(()),
        )
    }

    pub(super) fn spawn_checked_account(
        &self,
        active: &Active,
        cancellation: &Cancellation,
        mut command: Command,
        (launch, piped, hook_log, proof): (
            &crate::launch::Launch,
            bool,
            &dyn Fn(String),
            Option<VerifiedSnapshot>,
        ),
        prepare_jars: impl FnOnce(&Command) -> Result<(), String>,
        before_spawn: impl FnOnce(&mut Command) -> Result<(), StartError>,
    ) -> Result<(Child, RuntimeGuard), StartError> {
        let wrapper = crate::launch::managed_wrapper(&mut command, launch);
        self.spawn_selected(
            active,
            cancellation,
            command,
            &wrapper,
            piped,
            SpawnHooks {
                proof,
                prepare_jars,
                hook: Some((launch, hook_log)),
                before_spawn,
            },
        )
    }

    fn spawn_selected<J, B>(
        &self,
        active: &Active,
        cancellation: &Cancellation,
        command: Command,
        wrapper: &[std::ffi::OsString],
        piped: bool,
        hooks: SpawnHooks<'_, J, B>,
    ) -> Result<(Child, RuntimeGuard), StartError>
    where
        J: FnOnce(&Command) -> Result<(), String>,
        B: FnOnce(&mut Command) -> Result<(), StartError>,
    {
        let SpawnHooks {
            proof,
            prepare_jars,
            hook,
            before_spawn,
        } = hooks;
        let selection = validate_selection(self.home(), &active.resource_path(), &command)?;
        prepare_jars(&command)?;
        cancellation.check()?;
        let proof = if let Some((launch, hook_log)) =
            hook.filter(|(launch, _)| !launch.pre_launch.trim().is_empty())
        {
            // Run the synchronous pre-launch hook before acquiring the manifest lock
            // (dropping any seal proof's lock guard first) so any helper or subcommand
            // acquiring `.mod-browser.lock` cannot deadlock, then verify the committed
            // profile, binaries, and prepared resources once before spawn.
            drop(proof);
            crate::launch::managed_pre_launch(&command, launch, piped, hook_log)
                .map_err(StartError::Hook)?;
            None
        } else {
            proof
        };
        let _manifest = self.verify_handoff(active, proof, cancellation)?;
        cancellation.check()?;
        let (mut command, runtime) = prepare(self.home(), active, command)?;
        let data = backend::data_dir();
        let data = data
            .canonicalize()
            .map_err(|error| super::at(&data, error))?;
        let cwd = command
            .get_current_dir()
            .expect("verified client working directory")
            .to_owned();
        let image = std::path::PathBuf::from(command.get_program());
        // Every step of the acquisition ends the step in the log, including a failure.
        let (leases, record) = logged("Locking the game's folders", || {
            let mut trees = holder::managed_lease_paths(&image, &selection, &data, &cwd)
                .map_err(|error| super::at(&image, error))?;
            // The runtime copy runs from its own folder; also retain the original install.
            let source = backend::version_dir(active.executable());
            let source = source
                .canonicalize()
                .map_err(|error| super::at(&source, error))?;
            for parent in source
                .ancestors()
                .take_while(|parent| parent.starts_with(&data) && *parent != data)
            {
                if !trees.iter().any(|(path, _)| path == parent) {
                    trees.push((parent.to_owned(), parent == source));
                }
            }
            // A capable game still receives the recording/capture protocol of legacy Play.
            let record = if holder::capable(&image).map_err(|error| super::at(&image, error))? {
                let record =
                    holder::RunRecord::new(data.clone(), trees.clone(), &selection.context)
                        .map_err(|error| super::at(&data, error))?;
                let directory = record
                    .direct_entry(&mut command)
                    .map_err(|error| super::at(&data, error))?;
                trees.push((directory.to_owned(), false));
                Some(record)
            } else {
                None
            };
            let dirs = trees
                .into_iter()
                .map(|(path, _)| Dir::open_ambient_dir(path, ambient_authority()))
                .collect::<io::Result<Vec<_>>>()
                .map_err(|error| error.to_string())?;
            let leases = ChildLeases::acquire(&data, &dirs).map_err(|error| error.to_string())?;
            #[cfg(windows)]
            let leases = {
                let mut leases = leases;
                leases
                    .retain(runtime.windows()?.files())
                    .map_err(|error| error.to_string())?;
                leases
            };
            #[cfg(not(windows))]
            let _ = &runtime;
            Ok::<_, String>((leases, record))
        })?;
        #[cfg(unix)]
        if piped {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        // Last, so the game's session file is as young as it can be: the checks above can
        // take longer than the game keeps one.
        before_spawn(&mut command)?;
        // Signing in can take a network round trip after the handoff's own checks: a Stop
        // pressed meanwhile still starts no game.
        cancellation.check()?;
        let profile = self.handoff();
        let child = if wrapper.is_empty() {
            let program = command.get_program().to_string_lossy().into_owned();
            leases
                .spawn_game(command, profile, piped)
                .map_err(|error| {
                    crate::i18n::trf(
                        "Could not run {program}: {error}",
                        &[("program", &program), ("error", &error.to_string())],
                    )
                })?
        } else {
            crate::process::relay::start(&command, wrapper, &leases, profile, piped)?
        };
        drop(record);
        Ok((child, runtime))
    }
}

fn prepare(
    home: &Path,
    active: &Active,
    mut command: Command,
) -> Result<(Command, RuntimeGuard), String> {
    let source = backend::version_dir(active.executable());
    let program = Path::new(command.get_program());
    let expected = source.join(backend::CLIENT);
    #[cfg(target_os = "macos")]
    let expected = if program
        == source
            .join("Sunrise.app/Contents/MacOS")
            .join(backend::CLIENT)
    {
        crate::game_app::verify_links(&source, program)
            .map_err(|error| super::at(program, error))?;
        program.to_owned()
    } else {
        expected
    };
    if program != expected {
        return Err(unsettled!());
    }
    // The source program was hashed by verified_handoff; a Mac bundle must hard-link it.
    // None of these fields may be selected by inherited environment or by instance Settings.
    for key in [
        run_leases::GAME,
        holder::ENV,
        holder::ENTRY,
        "SUNRISE_RUNTIME_DATA_ROOT",
        "SUNRISE_RUNTIME_LEASE_FDS",
        "SUNRISE_RUNTIME_LEASE_HANDLES",
        "SUNRISE_ACCOUNT_SESSIONS",
    ] {
        command.env_remove(key);
    }
    #[cfg(windows)]
    command.env_remove(crate::windows_runtime::SLOT);
    command.env("SUNRISE_HOME", home);
    run_leases::mark(&mut command, &source);
    let checking = crate::launcher_log::step("Checking the game's data file");
    let accelerated = active.allow_accelerator();
    checking.done(if accelerated { "used" } else { "not used" });
    if !accelerated {
        command.env("SUNRISE_NO_DATA_FILE", "1");
    }
    // On Windows this copies the game into its run folder.
    let (command, runtime) = logged("Setting up the game's run folder", || {
        backend::prepare_command(command)
    })?;
    #[cfg(windows)]
    logged("Checking the game's run copy", || {
        active.verify_runtime_copy(runtime.windows()?.game())
    })?;
    Ok((command, runtime))
}

/// Times one step between the file check and sign-in in the launcher log. A Windows player's
/// log had 11-15 s there with no line saying where they went (#701).
fn logged<T, E: AsRef<str>>(what: &str, run: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    let step = crate::launcher_log::step(what);
    let result = run();
    match &result {
        Ok(_) => step.done(""),
        Err(error) => step.failed(error),
    }
    result
}

fn validate_selection(
    home: &Path,
    resources: &Path,
    command: &Command,
) -> Result<LaunchArguments, String> {
    let invalid = || {
        crate::i18n::tr("The game arguments change the folders or mods selected for this profile.")
            .to_owned()
    };
    let same =
        |a: &Path, b: &Path| -> io::Result<bool> { Ok(a.canonicalize()? == b.canonicalize()?) };
    let selection = LaunchArguments::for_command(command).map_err(|error| error.to_string())?;
    let cwd = command.get_current_dir().ok_or_else(invalid)?;
    if !same(cwd, home).unwrap_or(false)
        || !same(&selection.context.game_dir, home).unwrap_or(false)
        || !same(&selection.context.home, home).unwrap_or(false)
        || !selection.context.dev_mods.is_empty()
        || selection.is_information_request()
        || selection.installation_side() != sunrise_launcher_smod::manifest::Side::Client
    {
        return Err(invalid());
    }
    let mut found = false;
    for arg in &selection.rest {
        if let Argument::Value(name, value) = arg {
            if name == "--resources" {
                if !same(&cwd.join(value), resources).unwrap_or(false) {
                    return Err(invalid());
                }
                found = true;
            }
        }
    }
    if !found {
        return Err(invalid());
    }
    Ok(selection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const BUILD: &str = "v0.1.7";
    const CASE: &str =
        "managed_play::game::tests::the_account_check_runs_after_the_start_up_checks_and_gates_the_spawn";

    /// #542: the account check (where Play writes the session file) runs only once the start-up
    /// checks of the image have passed, and nothing is spawned until it has answered.
    #[test]
    fn the_account_check_runs_after_the_start_up_checks_and_gates_the_spawn() {
        if std::env::var_os("SESSION_ORDER_FIXTURE").is_none() {
            let temp = tempfile::tempdir().unwrap();
            let root = backend::plain(temp.path().canonicalize().unwrap());
            assert!(Command::new(std::env::current_exe().unwrap())
                .args(["--exact", CASE, "--nocapture"])
                .env("SESSION_ORDER_FIXTURE", "1")
                .env("SUNRISE_HOME", root.join("game"))
                .env("SUNRISE_LAUNCHER_HOME", root.join("launcher"))
                .env("XDG_CONFIG_HOME", root.join("config"))
                .status()
                .unwrap()
                .success());
            return;
        }
        let home = backend::game_home();
        let folder = backend::version_dir(BUILD);
        let resources = backend::resources(BUILD);
        std::fs::create_dir_all(&resources).unwrap();
        std::fs::write(resources.join("sunrise-resources.json"), b"{}").unwrap();
        std::fs::write(folder.join(".installed"), []).unwrap();
        std::fs::write(folder.join(backend::CLIENT), "client").unwrap();
        std::fs::create_dir_all(home.join(sunrise_launcher_smod::mod_list::DIR)).unwrap();
        std::fs::write(
            home.join(sunrise_launcher_smod::index::browser_state::MANIFEST),
            br#"{"entries": []}"#,
        )
        .unwrap();
        let cancellation = Cancellation::default();
        let mut profile = Profile::open(&home, None).unwrap();
        let active = profile
            .begin_first(|| super::super::FirstBuild::installed(BUILD), |_| {})
            .unwrap()
            .commit(BUILD, &cancellation)
            .unwrap();
        let command = || {
            let mut command = Command::new(folder.join(backend::CLIENT));
            command
                .current_dir(&home)
                .arg("--resources")
                .arg(active.resource_path());
            command
        };
        let events = RefCell::new(Vec::<&str>::new());
        let attempt = || {
            let command = command();
            profile.spawn_selected(
                &active,
                &cancellation,
                command,
                &[],
                false,
                SpawnHooks {
                    proof: None,
                    prepare_jars: |_: &Command| Ok(()),
                    hook: None,
                    before_spawn: |command: &mut Command| {
                        events.borrow_mut().push("account check");
                        command.arg("--session-file").arg("written-here");
                        Err(StartError::Other("refused at the account check".into()))
                    },
                },
            )
        };

        // The image changed since it was checked: the start-up checks refuse, and the account
        // check (the session file) never happens.
        std::fs::write(folder.join(backend::CLIENT), "tampered").unwrap();
        assert!(attempt().is_err());
        assert!(
            events.borrow().is_empty(),
            "no session before the checks pass"
        );

        // The checks pass: the account check runs, and its refusal means no game starts.
        std::fs::write(folder.join(backend::CLIENT), "client").unwrap();
        let refused = attempt()
            .err()
            .map(|e| format!("{e:?}"))
            .unwrap_or_default();
        assert_eq!(*events.borrow(), ["account check"], "{refused}");
        assert!(
            refused.contains("refused at the account check"),
            "{refused}"
        );

        // Stop pressed while the account check signs in: the check answers, but no game starts.
        let stopped = {
            let command = command();
            profile.spawn_selected(
                &active,
                &cancellation,
                command,
                &[],
                false,
                SpawnHooks {
                    proof: None,
                    prepare_jars: |_: &Command| Ok(()),
                    hook: None,
                    before_spawn: |_: &mut Command| {
                        cancellation.stop();
                        Ok(())
                    },
                },
            )
        };
        let stopped = format!(
            "{:?}",
            stopped.err().expect("a stopped Play starts no game")
        );
        assert!(stopped.contains("cancelled"), "{stopped}");

        // A refused JAR preparation stops before running any configured pre-launch hook.
        let marker = home.join("pre-launch-ran");
        let launch = crate::launch::Launch {
            pre_launch: format!("echo ran > {}", marker.display()),
            ..Default::default()
        };
        let jar_refused = {
            let command = command();
            let mut hook_log = |_: String| {};
            profile.spawn_selected(
                &active,
                &Cancellation::default(),
                command,
                &[],
                false,
                SpawnHooks {
                    proof: None,
                    prepare_jars: |_: &Command| Err("jar preparation declined".into()),
                    hook: Some((&launch, &mut hook_log)),
                    before_spawn: |_: &mut Command| Ok(()),
                },
            )
        };
        assert!(
            format!("{:?}", jar_refused.err().expect("refused jars must fail"))
                .contains("jar preparation declined")
        );
        assert!(
            !marker.exists(),
            "pre-launch hook must not run when JAR preparation is refused"
        );
    }

    /// #708: a lock acquisition that fails ends its step with the safe error category, not
    /// "ended after ... with no result" and not the failed path.
    #[test]
    fn a_failed_lock_acquisition_ends_its_step_with_the_safe_error_category() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let mut command = Command::new(root.join("game"));
        command.current_dir(&root).arg("--resources").arg(&root);
        let selection = LaunchArguments::for_command(&command).unwrap();
        let missing = root.join("missing").join(backend::CLIENT);
        let (revision, _) = crate::launcher_log::since(0);
        logged("Locking the game's folders", || {
            holder::managed_lease_paths(&missing, &selection, &root, &root)
                .map(|_| ())
                .map_err(|error| format!("{}: {error}", missing.display()))
        })
        .expect_err("a missing image folder cannot be leased");
        let (_, lines) = crate::launcher_log::since(revision);
        let failed: Vec<_> = lines
            .iter()
            .filter(|line| line.contains("Locking the game's folders: failed after "))
            .collect();
        assert_eq!(failed.len(), 1, "{lines:#?}");
        assert!(
            failed[0].contains("entity not found"),
            "the safe category is missing: {}",
            failed[0]
        );
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("Locking the game's folders: ended after ")),
            "the failed acquisition was logged without a result: {lines:#?}"
        );
        assert!(
            !lines.iter().any(|line| line.contains("missing")),
            "the log kept a failed path: {lines:#?}"
        );
    }
}
