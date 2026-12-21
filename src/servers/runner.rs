//! Running `sunrise-server`, here or under its supervisor, and what it says when it fails.

use super::*;

/// `sunrise-server --dir <dir> <args>`.
pub fn command(dir: &Path, args: &[&str]) -> Result<Command, String> {
    supervisor_command(dir, args, None)
}

fn supervisor_command(
    dir: &Path,
    args: &[&str],
    resources: Option<&Path>,
) -> Result<Command, String> {
    let dir = backend::server_root(dir)?;
    if args
        .iter()
        .any(|arg| *arg == "--dir" || arg.starts_with("--dir="))
    {
        return Err(tr("The server command cannot change its server folder.").into());
    }
    let runtime = runtime_for_dir(&dir).ok_or(tr(
        "The server programs aren't set up yet: create a server, or press Prepare on its page.",
    ))?;
    if matches!(args.first(), Some(&"start" | &"restart" | &"run")) {
        publish_host_runtime(&dir, &runtime, resources)?;
    }
    let mut cmd = crate::process::command(&runtime.program);
    cmd.arg("--dir")
        .arg(&dir)
        .args(args)
        .env("SUNRISE_HOME", &dir);
    Ok(cmd)
}

/// The dedicated game starts directly, not through Play. Like Play it must be able to take
/// read leases on its install, resources and working directory. Publish them at explicit start:
/// this also covers older copies and new directories selected by a supervisor update.
fn publish_host_runtime(
    dir: &Path,
    runtime: &ResolvedRuntime,
    resources: Option<&Path>,
) -> Result<(), String> {
    let release = runtime
        .release_link
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let releases = backend::data_dir()
        .canonicalize()
        .map_err(|e| e.to_string())?
        .join("server-runtime/releases");
    // We own the completion marker only in the launcher's copy, never in a custom runtime.
    if release.parent() != Some(releases.as_path()) {
        return Ok(());
    }
    // Managed Start already asked the supervisor for its engine command before jar consent.
    // CLI starts use that same format-1 reply, never a guess based on the installed layout.
    let reported;
    let resources = match resources {
        Some(path) => path,
        None => {
            let probed = match engine_command(dir) {
                // A live supervisor handles the verb itself, even if the installed release
                // cannot describe a ready engine or still needs its own resources prepared.
                Ok(Some((_, resources))) if resources.pending && status(dir).running() => {
                    return Ok(());
                }
                Ok(probed) => probed,
                Err(_) if status(dir).running() => return Ok(()),
                Err(problem) => return Err(problem.message),
            };
            let Some(probed) = probed else {
                // Before engine-command the CLI forwarded these verbs directly. There is
                // no authoritative resource path to publish for those supervisors.
                return Ok(());
            };
            (_, reported) =
                prepare_host_resources(dir, probed).map_err(|problem| problem.message)?;
            &reported
        }
    };
    let _publication =
        crate::run_leases::installation().map_err(crate::native_mods::cache_error)?;
    for unit in [release.as_path(), resources, dir] {
        crate::run_leases::publish(unit).map_err(crate::native_mods::cache_error)?;
    }
    match fs::File::create_new(release.join(".installed")) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

fn supervisor_log(dir: &Path) -> PathBuf {
    dir.join("logs/supervisor.log")
}

fn log_length(dir: &Path) -> u64 {
    fs::metadata(supervisor_log(dir)).map_or(0, |m| m.len())
}

/// Runs one `sunrise-server` command to its end: what it printed, or the problem in plain words.
pub fn run(dir: &Path, args: &[&str]) -> Result<String, Problem> {
    let since = log_length(dir);
    let output = command(dir, args)
        .map_err(Problem::plain)?
        .stdin(Stdio::null())
        .output()
        .map_err(|e| unrun(&e))?;
    let out = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        Ok(out)
    } else {
        let err = String::from_utf8_lossy(&output.stderr);
        Err(Problem::explain(&format!("{out}\n{err}"), dir, since))
    }
}

/// Runs a long `sunrise-server` command, passing each line it prints to `line`.
pub fn run_streamed(dir: &Path, args: &[&str], line: &dyn Fn(String)) -> Result<(), Problem> {
    stream(dir, command(dir, args).map_err(Problem::plain)?, line)
}

/// Launcher-managed Start/Restart: prepare data using the supervisor's own command description.
/// The standalone supervisor still has no jar downloader or consent policy; a missing jar listed
/// by a registry mod of the server's folder downloads here without asking, like a client's start.
pub fn run_managed(
    dir: &Path,
    args: &[&str],
    line: &dyn Fn(String),
    permission: crate::jars::Permission<'_>,
) -> Result<(), Problem> {
    let probed = engine_command(dir)?.ok_or_else(|| {
        Problem::plain(tr(
            "This server's Sunrise build is too old to start from the launcher: update the server to a newer build.",
        ))
    })?;
    let (mut engine, resources) = prepare_host_resources(dir, probed)?;
    crate::jars::prepare_launch(&mut engine, &crate::launch::Launch::default(), permission)
        .map_err(|error| Problem::plain(error.to_string()))?;
    let supervisor = supervisor_command(dir, args, Some(&resources)).map_err(Problem::plain)?;
    stream(dir, supervisor, line)
}

/// The `format` of `sunrise-server engine-command --json` this launcher reads (sunrise-org/sunrise's docs/api/engine-command.md).
const ENGINE_COMMAND_FORMAT: u64 = 1;

#[derive(Debug)]
pub(super) struct EngineResources {
    pub(super) path: PathBuf,
    pub(super) pending: bool,
}

/// The engine and resources the supervisor would use, or `None` for a pre-protocol supervisor.
fn engine_command(dir: &Path) -> Result<Option<(Command, EngineResources)>, Problem> {
    let output = command(dir, &["engine-command", "--json"])
        .map_err(Problem::plain)?
        .stdin(Stdio::null())
        .output()
        .map_err(|e| unrun(&e))?;
    engine_from_reply(&output.stdout)
}

fn prepare_host_resources(
    dir: &Path,
    (engine, resources): (Command, EngineResources),
) -> Result<(Command, PathBuf), Problem> {
    if !resources.pending {
        return Ok((engine, resources.path));
    }
    let expected = resources.path;
    // For a pending managed install, init repairs its resources without changing server.toml
    // or recording a new EULA agreement (sunrise-org/sunrise#4620).
    run(dir, &["init", "--yes"])?;
    match engine_command(dir)? {
        Some((engine, resources)) if !resources.pending && resources.path == expected => {
            Ok((engine, resources.path))
        }
        _ => Err(Problem::plain(tr(
            "The server's game files are still not prepared.",
        ))),
    }
}

/// Why `sunrise-server` couldn't be run, in the launcher's language.
fn unrun(error: &std::io::Error) -> Problem {
    Problem::plain(trf(
        "Couldn't run sunrise-server: {error}",
        &[("error", &error.to_string())],
    ))
}

/// [`engine_command`]'s reply as a command, or the problem it names: missing game files are [`Fix::Prepare`].
pub(super) fn engine_from_reply(
    stdout: &[u8],
) -> Result<Option<(Command, EngineResources)>, Problem> {
    // A build from before `engine-command` answers with its usage, never with a JSON object, whatever its exit code.
    let Some(reply) = serde_json::from_slice::<serde_json::Value>(stdout)
        .ok()
        .filter(serde_json::Value::is_object)
    else {
        return Ok(None);
    };
    if reply["format"]
        .as_u64()
        .is_none_or(|format| format > ENGINE_COMMAND_FORMAT)
    {
        return Err(Problem::plain(tr(
            "This server's Sunrise build is newer than the launcher understands: update the launcher.",
        )));
    }
    if let Some(error) = reply.get("error") {
        let mut problem = Problem::plain(error["message"].as_str().unwrap_or_default());
        if error["kind"] == "resources" {
            problem.fix = Some(Fix::Prepare);
        }
        return Err(problem);
    }
    let unreadable = || {
        Problem::plain(tr(
            "This server's Sunrise build answered with a start command the launcher can't read: update the launcher.",
        ))
    };
    let text = |key: &str| reply[key].as_str().ok_or_else(unreadable);
    let mut engine = crate::process::command(text("program")?);
    for arg in reply["args"].as_array().into_iter().flatten() {
        engine.arg(arg.as_str().ok_or_else(unreadable)?);
    }
    engine.current_dir(text("cwd")?);
    for (key, value) in reply["env"].as_object().into_iter().flatten() {
        match value.as_str() {
            Some(value) => engine.env(key, value),
            None => engine.env_remove(key),
        };
    }
    let resources = EngineResources {
        path: PathBuf::from(text("resources")?),
        pending: Option::<bool>::deserialize(&reply["resources_pending"])
            .map_err(|_| unreadable())?
            .unwrap_or_default(),
    };
    Ok(Some((engine, resources)))
}

fn stream(dir: &Path, mut command: Command, line: &dyn Fn(String)) -> Result<(), Problem> {
    use std::io::{BufRead, BufReader, Read};
    let since = log_length(dir);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| unrun(&e))?;
    let (tx_err, rx_err) = std::sync::mpsc::channel();
    let mut err = child.stderr.take();
    std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(e) = &mut err {
            let _ = e.read_to_string(&mut text);
        }
        let _ = tx_err.send(text);
    });
    let (tx_line, rx_line) = std::sync::mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            for l in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx_line.send(l).is_err() {
                    break;
                }
            }
        });
    }
    let mut out = String::new();
    let status = loop {
        while let Ok(l) = rx_line.try_recv() {
            let shown = l
                .trim_start_matches(['.', ' '])
                .trim_start_matches("Starting");
            let shown = shown.trim_start_matches('.').trim();
            if !shown.is_empty() {
                line(shown.to_string());
            }
            out.push_str(&l);
            out.push('\n');
        }
        if let Some(status) = child
            .try_wait()
            .map_err(|e| Problem::plain(e.to_string()))?
        {
            std::thread::sleep(Duration::from_millis(100));
            while let Ok(l) = rx_line.try_recv() {
                let shown = l
                    .trim_start_matches(['.', ' '])
                    .trim_start_matches("Starting");
                let shown = shown.trim_start_matches('.').trim();
                if !shown.is_empty() {
                    line(shown.to_string());
                }
                out.push_str(&l);
                out.push('\n');
            }
            break status;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let err = rx_err
        .recv_timeout(Duration::from_millis(200))
        .unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        Err(Problem::explain(&format!("{out}\n{err}"), dir, since))
    }
}

/// What can be done about a problem, with one button.
#[derive(Clone, Debug, PartialEq)]
pub enum Fix {
    /// The port is taken: use this free one.
    UsePort(u16),
    /// The game files are missing: prepare them (Play page) and copy them for the servers.
    Prepare,
    /// The EULA isn't agreed to.
    AgreeEula,
    /// The game's own log says more.
    ShowLog,
}

/// A problem, in plain words.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub message: String,
    pub fix: Option<Fix>,
}

impl Problem {
    pub fn plain(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            fix: None,
        }
    }

    /// Reads what `sunrise-server` (and the game log it points at) said.
    /// `since` is the background server's log length before the command: only what it logged after counts.
    pub fn explain(output: &str, dir: &Path, since: u64) -> Self {
        let log = fs::read(supervisor_log(dir)).unwrap_or_default();
        let new = log.get(since as usize..).unwrap_or_default();
        Self::explain_with(output, &String::from_utf8_lossy(new), dir)
    }

    pub(super) fn explain_with(output: &str, log: &str, dir: &Path) -> Self {
        let both = format!("{output}\n{log}");
        let has = |s: &str| both.contains(s);
        // Vanilla says FAILED TO BIND TO PORT for any failure while starting; only these are a busy port.
        let busy = [
            "already in use",
            "Address in use",
            "Only one usage of each socket address",
        ];
        if busy.iter().any(|b| both.contains(b)) {
            let port = config(dir)
                .and_then(|c| c["server"]["port"].as_u64())
                .unwrap_or(25565) as u16;
            return Self {
                message: trf(
                    "Port {port} is already used by another program (maybe another server). Use a free port instead: friends then add it to the address.",
                    &[("port", &port.to_string())],
                ),
                fix: Some(Fix::UsePort(free_port(port + 1, &[]))),
            };
        }
        if has("no prepared game files") || has("not found next to the resources") {
            return Self {
                message: tr(
                    "The server needs the game files from your own Minecraft. Prepare them: it takes a few minutes, once.",
                )
                .into(),
                fix: Some(Fix::Prepare),
            };
        }
        if has("EULA") && !has("eula=true") {
            return Self {
                message: tr("Running a server needs your agreement to the Minecraft EULA.").into(),
                fix: Some(Fix::AgreeEula),
            };
        }
        if has("isn't up after") || has("the server stopped") {
            return Self {
                message: tr("The game didn't start. Its log below says why.").into(),
                fix: Some(Fix::ShowLog),
            };
        }
        let said = both
            .lines()
            .rev()
            .find_map(|l| l.strip_prefix("sunrise-server: "))
            .map(str::to_string)
            .or_else(|| {
                output
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| tr("sunrise-server failed without saying why").into());
        Self::plain(capitalised(&said))
    }
}

pub(super) fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use sunrise_launcher_smod::{
        locks::LockMode,
        runtime_leases::{open_directory, Registry},
    };

    #[test]
    fn create_and_supervisor_command_use_per_mc_runtime_and_publish_its_leases() {
        const CHILD: &str = "SUNRISE_TEST_PER_MC_SERVER_RUNTIME";
        if std::env::var_os(CHILD).is_none() {
            let root = tempfile::tempdir().unwrap();
            assert!(Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "servers::runner::tests::create_and_supervisor_command_use_per_mc_runtime_and_publish_its_leases",
                ])
                .env(CHILD, "1")
                .env("SUNRISE_LAUNCHER_HOME", root.path().join("data"))
                .env("SUNRISE_HOME", root.path().join("game"))
                .status()
                .unwrap()
                .success());
            return;
        }
        let rt = runtime_root();
        let install_build = |tag: &str, mc: &str, prepared: bool| {
            let version = backend::version_dir(tag);
            fs::create_dir_all(&version).unwrap();
            fs::write(version.join(".installed"), "").unwrap();
            fs::write(
                version.join("research-lock.json"),
                json!({"minecraft": {"version": mc}}).to_string(),
            )
            .unwrap();
            let res = game_files(&rt, mc);
            let script = format!(
                "#!/bin/sh\nset -eu\nprintf '%s:%s\\n' '{mc}' \"$3\" >> \"$2/invoked\"\ncase \"$3\" in\n  init) printf '[server]\\nport = 25565\\n[panel]\\nbind = \"127.0.0.1:8130\"\\n' > \"$2/server.toml\" ;;\n  engine-command) printf '{{\"format\":1,\"program\":\"engine\",\"args\":[\"--resources\",\"%s\"],\"cwd\":\"%s\",\"resources\":\"%s\"}}\\n' '{}' \"$2\" '{}' ;;\nesac\n",
                res.display(),
                res.display(),
            );
            let prog = version.join(PROGRAM);
            fs::write(&prog, script).unwrap();
            fs::set_permissions(&prog, fs::Permissions::from_mode(0o755)).unwrap();
            if prepared {
                let prep = version.join(".local/sunrise-client").join(mc);
                fs::create_dir_all(&prep).unwrap();
                fs::write(prep.join("sunrise-resources.json"), "{}").unwrap();
            }
        };
        install_build("v263", "26.3", true);
        install_build("v264", "26.4", true);
        install_build("v265", "26.5", false);

        set_up("v263").unwrap();
        assert!(game_files_ready());
        assert!(!game_files_ready_for("26.4"));
        assert!(create_blocked(Some("v264")).is_none());
        assert_eq!(
            create_blocked(Some("v265")).and_then(|p| p.fix),
            Some(Fix::Prepare)
        );

        let spec = NewServer {
            name: "mc264".into(),
            eula: true,
            ..NewServer::default()
        };
        let entry = create(&spec, Some("v264"), &|_| {}).unwrap();
        assert_eq!(server_game_version(&entry.dir).as_deref(), Some("26.4"));
        assert_eq!(
            fs::canonicalize(rt.join("current")).unwrap(),
            fs::canonicalize(rt.join("releases/v263")).unwrap()
        );
        assert_eq!(
            fs::canonicalize(rt.join("current-26.4")).unwrap(),
            fs::canonicalize(rt.join("releases/v264")).unwrap()
        );

        let cmd = supervisor_command(&entry.dir, &["start"], None).unwrap();
        assert_eq!(cmd.get_program(), rt.join("current-26.4").join(PROGRAM));
        assert_eq!(
            fs::read_to_string(entry.dir.join("invoked")).unwrap(),
            "26.4:init\n26.4:config\n26.4:engine-command\n"
        );
        assert!(rt.join("releases/v264/.installed").is_file());
        assert!(!rt.join("releases/v263/.installed").exists());

        let data = backend::data_dir();
        let registry = Registry::existing(&data).unwrap();
        for path in [
            rt.join("releases/v264"),
            game_files(&rt, "26.4"),
            entry.dir.clone(),
        ] {
            registry
                .lock(&open_directory(&path).unwrap(), LockMode::Shared)
                .unwrap();
        }

        let legacy_dir = data.join("servers/legacy");
        let missing_dir = data.join("servers/mc2641");
        fs::create_dir_all(&legacy_dir).unwrap();
        fs::create_dir_all(&missing_dir).unwrap();
        write_server_game_version(&missing_dir, "26.4.1").unwrap();
        assert!(supervisor_command(&missing_dir, &["status"], None).is_err());
        assert_eq!(
            supervisor_command(&legacy_dir, &["status"], None)
                .unwrap()
                .get_program(),
            rt.join("current").join(PROGRAM)
        );
    }
}
