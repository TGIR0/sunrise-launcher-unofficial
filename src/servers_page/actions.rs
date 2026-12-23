//! The Servers page's actions: start, stop and restart, fix a problem, create a server and add a
//! folder, and the commands that drive them.

use super::*;

impl Launcher {
    /// `sunrise-server <args>` on the open server, as a job.
    pub(super) fn server_command(&mut self, label: &str, args: Vec<String>) {
        let Some(dir) = self.servers.open.clone() else {
            return;
        };
        let tx = self.tx.clone();
        self.servers.start_job(label.to_string(), move |log| {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let result = match args.first().copied() {
                Some("start" | "restart") => {
                    if args[0] == "start" {
                        log(tr("A new world takes a minute the first time").into());
                    }
                    run_managed_server(&tx, &dir, &args, log)
                }
                _ => servers::run_streamed(&dir, &args, log),
            };
            result.map(|_| String::new())
        });
    }

    pub(super) fn open_server(&mut self, dir: PathBuf) {
        if self.servers.open.as_ref() == Some(&dir) {
            return;
        }
        let s = &mut self.servers;
        s.statuses.remove(&dir);
        s.open = Some(dir);
        s.invalidate_faces();
        s.internet_address = false;
        s.reset_public_lookup();
        // Its settings may have changed while it was open.
        s.modes.clear();
        s.tab = Tab::Overview;
        s.config = None;
        s.backups.clear();
        s.service = None;
        s.update = None;
        s.pvp = None;
        s.problem = None;
        s.note = None;
        s.confirm_restore = None;
        s.confirm_delete = false;
        s.texts.remove(&Field::DeleteServer);
        s.texts.remove(&Field::Motd);
        s.texts.remove(&Field::Port);
        s.invalid = None;
        s.polled = None;
        self.load_details();
    }

    /// A command for the running game, through the control API; its answer shows in the console.
    pub(super) fn api_command(&mut self, line: String) {
        let Some(dir) = self.servers.open.clone() else {
            return;
        };
        let tx = self.servers.tx.clone();
        self.servers.log.push_back(format!("> {line}"));
        self.servers.console_scroll.handle.scroll_to_bottom();
        std::thread::spawn(move || {
            let result = servers::Api::open(&dir)
                .ok_or_else(|| tr("The server isn't running.").to_string())
                .and_then(|a| a.command(&line));
            if let Err(e) = result {
                let _ = tx.send(Event::Failed(e));
            }
        });
    }

    pub(super) fn start_server(&mut self) {
        let Some(dir) = self.servers.open.clone() else {
            return;
        };
        recover(&STARTED_HERE).push(dir.clone());
        if let Some(outcome) = self.servers.settings_outcomes.get_mut(&dir) {
            outcome.restart.clear();
        }
        let tx = self.tx.clone();
        self.servers.start_job("Starting", move |log| {
            if let Some(api) = servers::Api::open(&dir) {
                if let Ok(status) = api.call("GET", "/api/v1/status", None) {
                    if status["phase"] == "stopped"
                        && api.call("POST", "/api/v1/start", None).is_ok()
                    {
                        return Ok(String::new());
                    }
                }
            }
            log(tr("A new world takes a minute the first time").into());
            run_managed_server(&tx, &dir, &["start"], log).map(|_| String::new())
        });
    }

    pub(super) fn stop_server(&mut self) {
        let Some(dir) = self.servers.open.clone() else {
            return;
        };
        self.servers.start_job("Stopping", move |log| {
            // The running server's API first; when it can't be reached or refuses, the CLI,
            // whose error is the job's.
            let via_api = servers::Api::open(&dir)
                .is_some_and(|api| api.call("POST", "/api/v1/stop", None).is_ok());
            if via_api {
                return Ok(String::new());
            }
            servers::run_streamed(&dir, &["stop"], log).map(|_| String::new())
        });
    }

    pub(super) fn restart_server(&mut self) {
        let Some(dir) = self.servers.open.clone() else {
            return;
        };
        if let Some(outcome) = self.servers.settings_outcomes.get_mut(&dir) {
            outcome.restart.clear();
        }
        let tx = self.tx.clone();
        self.servers.start_job("Restarting", move |log| {
            // The running server's API first; when it can't be reached or refuses, the CLI,
            // whose error is the job's.
            let via_api = servers::Api::open(&dir)
                .is_some_and(|api| api.call("POST", "/api/v1/restart", None).is_ok());
            if via_api {
                return Ok(String::new());
            }
            run_managed_server(&tx, &dir, &["restart"], log).map(|_| String::new())
        });
    }

    pub(super) fn fix(&mut self, fix: Fix, cx: &mut Context<Self>) {
        self.servers.problem = None;
        match fix {
            Fix::UsePort(port) => {
                self.set_setting("server.port", port.to_string());
                self.servers.texts.remove(&Field::Port);
                self.servers.note = Some(trf(
                    "The server now uses port {port}. Press Start again.",
                    &[("port", &port.to_string())],
                ));
            }
            Fix::Prepare => {
                self.servers.invalidate_faces();
                match self.prepare_fix_plan() {
                    PreparePlan::CopyFrom { tag, required } => {
                        self.servers
                            .start_job(crate::i18n::tr_key("Copying the game files"), move |log| {
                                copy_server_runtime(&tag, required.as_deref(), log)
                            });
                    }
                    PreparePlan::PrepareInstalled { tag } => {
                        self.servers.create = None;
                        self.go(Page::Play);
                        if !self.preparing {
                            self.prepare_version(tag);
                        }
                    }
                    PreparePlan::PrepareSelected => {
                        self.servers.create = None;
                        self.go(Page::Play);
                        if !self.preparing {
                            self.prepare();
                        }
                    }
                    PreparePlan::Unavailable(problem) => {
                        self.servers.problem = Some(problem);
                    }
                }
            }
            Fix::AgreeEula => {
                if let Some(c) = &mut self.servers.create {
                    c.eula = true;
                    c.eula_missing = false;
                } else if let Some(dir) = &self.servers.open {
                    if let Err(e) = backend::agree_eula(dir) {
                        self.servers.problem = Some(Problem::plain(e));
                    }
                }
            }
            Fix::ShowLog => {
                self.servers.tab = Tab::Overview;
                if let Some(dir) = &self.servers.open {
                    crate::toast::open(cx, &dir.join("logs"));
                }
            }
        }
    }

    pub(super) fn open_create(&mut self, cx: &mut Context<Self>) {
        self.focus_handle(Field::Name, cx);
        self.servers.focus_soon = Some(Field::Name);
        let worlds = servers::player_worlds(&backend::game_home());
        let name = if self.servers.list.is_empty() {
            "My server".to_string()
        } else {
            format!("Server {}", self.servers.list.len() + 1)
        };
        // The glass dialog starts with an empty name (its placeholder says the default) and the
        // player as the first friend.
        let glass = self.theme.glass;
        let own = own_name(&self.accounts).unwrap_or_default();
        self.servers
            .text(Field::Name)
            .set(if glass { String::new() } else { name });
        self.servers.selected = (!glass).then_some(Field::Name);
        self.servers.text(Field::Seed).set(String::new());
        self.servers
            .text(Field::Players)
            .set(if glass { String::new() } else { own.clone() });
        let friends = if glass && !own.is_empty() {
            vec![own]
        } else {
            Vec::new()
        };
        // Nothing to run it with yet: said as the form opens, not after it is filled in.
        self.servers.problem = servers::create_blocked(self.selected().map(String::as_str));
        self.servers.create_scroll = Scrollbar::default();
        self.servers.create = Some(Create {
            new_world: true,
            copy: worlds.first().map(|w| w.1.clone()),
            worlds,
            mode: "survival",
            difficulty: "normal",
            max_players: 10,
            friends_only: true,
            check_accounts: true,
            eula: false,
            eula_missing: false,
            friends,
        });
    }

    pub(super) fn create_server(&mut self) {
        if self.servers.creating {
            return;
        }
        let Some(c) = &mut self.servers.create else {
            return;
        };
        if !c.eula {
            c.eula_missing = true;
            // The box is the form's last line, under the fold in a small window: bring it up
            // to where the footer's message points.
            // (`Scrollbar::page("host-create")` gives the form its handle.)
            if let Some(body) = crate::frame::drawn_scroll("host-create") {
                body.scroll_to_bottom();
            }
            return;
        }
        let Some(c) = self.servers.create.as_ref() else {
            return;
        };
        let world = match (&c.copy, c.new_world) {
            (Some(dir), false) => World::Copy(dir.clone()),
            _ => World::New {
                seed: self.servers.value(Field::Seed).to_string(),
            },
        };
        let mut players = c.friends.clone();
        for p in self.servers.value(Field::Players).split([',', ' ']) {
            if !p.is_empty() && !players.iter().any(|q| q == p) {
                players.push(p.to_string());
            }
        }
        let name = self.servers.value(Field::Name).trim().to_string();
        let spec = NewServer {
            name: if !name.is_empty() {
                name
            } else if self.servers.list.is_empty() {
                "My server".into()
            } else {
                format!("Server {}", self.servers.list.len() + 1)
            },
            world,
            game_mode: c.mode.into(),
            difficulty: c.difficulty.into(),
            max_players: c.max_players,
            friends_only: c.friends_only,
            check_accounts: c.check_accounts,
            players,
            eula: c.eula,
        };
        let tag = self.selected().cloned();
        let tx = self.servers.tx.clone();
        self.servers.creating = true;
        self.servers.invalidate_faces();
        self.servers.problem = None;
        self.servers.job_log.clear();
        std::thread::spawn(move || {
            let lines = tx.clone();
            let log = move |l: String| {
                let _ = lines.send(Event::Line(l));
            };
            let _ = tx.send(Event::Created(servers::create(&spec, tag.as_deref(), &log)));
        });
    }

    pub(super) fn add_server_folder(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await {
                if let Some(dir) = paths.pop() {
                    let _ = this.update(cx, |this, cx| {
                        this.add_existing(dir);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn prepare_fix_plan(&self) -> PreparePlan {
        let required = self
            .servers
            .create
            .is_none()
            .then(|| {
                self.servers
                    .open
                    .as_deref()
                    .and_then(servers::server_game_version)
            })
            .flatten();
        plan_prepare_fix(
            required.as_deref(),
            self.selected().map(String::as_str),
            &self.installed,
        )
    }

    /// A folder with a server.toml joins the list; a vanilla server folder is set up first (its
    /// server.properties becomes server.toml; its world, lists and EULA stay).
    fn add_existing(&mut self, dir: PathBuf) {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Server".into());
        let tag = self.selected().cloned();
        let installed = self.installed.clone();
        let tx = self.servers.tx.clone();
        self.servers.creating = true;
        self.servers.invalidate_faces();
        self.servers.problem = None;
        std::thread::spawn(move || {
            let result = (|| {
                prepare_existing_server(&dir, tag.as_deref(), &installed)?;
                let entry = Entry {
                    name,
                    dir,
                    host: None,
                };
                servers::add(entry.clone()).map_err(Problem::plain)?;
                Ok(entry)
            })();
            let _ = tx.send(Event::Created(result));
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum PreparePlan {
    CopyFrom {
        tag: String,
        required: Option<String>,
    },
    PrepareInstalled {
        tag: String,
    },
    PrepareSelected,
    Unavailable(Problem),
}

fn missing_mc_line_problem(version: &str) -> Problem {
    Problem::plain(trf(
        "This server uses Minecraft {version}. Install and prepare a Sunrise build for Minecraft {version} first.",
        &[("version", version)],
    ))
}

fn runtime_ready(required: Option<&str>) -> bool {
    match required {
        Some(req) => servers::program_for(req).is_some() && servers::game_files_ready_for(req),
        None => servers::program().is_some() && servers::game_files_ready(),
    }
}

fn verify_runtime_ready(required: Option<&str>) -> Result<(), Problem> {
    if runtime_ready(required) {
        return Ok(());
    }
    Err(match required {
        Some(req) => missing_mc_line_problem(req),
        None => Problem::plain(tr("The server's game files are still not prepared.")),
    })
}

fn candidate_tags<'a>(preferred: Option<&'a str>, installed: &'a [String]) -> Vec<&'a str> {
    let mut out = Vec::with_capacity(installed.len() + usize::from(preferred.is_some()));
    if let Some(tag) = preferred {
        out.push(tag);
    }
    for tag in installed {
        if preferred != Some(tag.as_str()) {
            out.push(tag.as_str());
        }
    }
    out
}

fn best_matching_tag(matches: &[&str], ready_only: bool) -> Option<String> {
    let picked = matches
        .iter()
        .copied()
        .find(|tag| backend::is_prepared(tag) && servers::can_host(tag).is_ok())
        .or_else(|| {
            matches
                .iter()
                .copied()
                .find(|tag| servers::can_host(tag).is_ok())
        })
        .or_else(|| {
            matches
                .iter()
                .copied()
                .find(|tag| backend::is_prepared(tag))
        });
    if picked.is_some() || ready_only {
        return picked.map(str::to_owned);
    }
    matches
        .iter()
        .copied()
        .find(|tag| servers::has_server_program(tag))
        .or_else(|| matches.first().copied())
        .map(str::to_owned)
}

fn matching_server_tag(
    required: Option<&str>,
    preferred: Option<&str>,
    installed: &[String],
) -> Result<String, Problem> {
    let Some(req) = required else {
        return preferred
            .map(str::to_owned)
            .ok_or_else(|| Problem::plain(tr("Install a Sunrise version first.")));
    };
    let matches: Vec<&str> = candidate_tags(preferred, installed)
        .into_iter()
        .filter(|tag| servers::tag_game_version(tag).ok().as_deref() == Some(req))
        .collect();
    best_matching_tag(&matches, false).ok_or_else(|| missing_mc_line_problem(req))
}

fn plan_prepare_fix(
    required: Option<&str>,
    preferred: Option<&str>,
    installed: &[String],
) -> PreparePlan {
    let Some(req) = required else {
        return match preferred {
            Some(tag) if backend::is_prepared(tag) || servers::can_host(tag).is_ok() => {
                PreparePlan::CopyFrom {
                    tag: tag.to_owned(),
                    required: None,
                }
            }
            _ => PreparePlan::PrepareSelected,
        };
    };
    let matches: Vec<&str> = candidate_tags(preferred, installed)
        .into_iter()
        .filter(|tag| servers::tag_game_version(tag).ok().as_deref() == Some(req))
        .collect();
    if let Some(tag) = best_matching_tag(&matches, true) {
        return PreparePlan::CopyFrom {
            tag,
            required: Some(req.to_owned()),
        };
    }
    if let Some(tag) = matches
        .iter()
        .find(|tag| servers::has_server_program(tag))
        .copied()
    {
        return PreparePlan::PrepareInstalled {
            tag: tag.to_owned(),
        };
    }
    PreparePlan::Unavailable(missing_mc_line_problem(req))
}

fn copy_server_runtime(
    tag: &str,
    required: Option<&str>,
    log: &dyn Fn(String),
) -> Result<String, Problem> {
    log(trf(
        "Copying the game files prepared for Sunrise {tag}",
        &[("tag", tag)],
    ));
    servers::set_up(tag).map_err(Problem::plain)?;
    verify_runtime_ready(required)?;
    Ok(tr("The game files are ready. Press Start again.").to_string())
}

fn prepare_existing_server(
    dir: &Path,
    tag: Option<&str>,
    installed: &[String],
) -> Result<(), Problem> {
    let need_init = !dir.join("server.toml").is_file();
    let persisted = servers::server_game_version(dir);
    if need_init && persisted.is_none() {
        if let Some(tag) = tag {
            let game_version = servers::tag_game_version(tag).map_err(Problem::plain)?;
            if !runtime_ready(Some(&game_version)) {
                servers::set_up(tag).map_err(Problem::plain)?;
                verify_runtime_ready(Some(&game_version))?;
            }
            servers::write_server_game_version(dir, &game_version)
                .map_err(|e| Problem::plain(e.to_string()))?;
            servers::run(dir, &["init", "--yes"])?;
            return Ok(());
        }
    }
    if !runtime_ready(persisted.as_deref()) {
        let matching_tag = matching_server_tag(persisted.as_deref(), tag, installed)?;
        servers::set_up(&matching_tag).map_err(Problem::plain)?;
        verify_runtime_ready(persisted.as_deref())?;
    }
    if need_init {
        servers::run(dir, &["init", "--yes"])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER_BIN: &str = if cfg!(windows) {
        "sunrise-server.exe"
    } else {
        "sunrise-server"
    };

    fn install_test_build(tag: &str, mc: &str, prepared: bool, has_server: bool) {
        let version = backend::version_dir(tag);
        std::fs::create_dir_all(&version).unwrap();
        std::fs::write(version.join(".installed"), "").unwrap();
        std::fs::write(
            version.join("research-lock.json"),
            serde_json::json!({"minecraft": {"version": mc}}).to_string(),
        )
        .unwrap();
        if has_server {
            std::fs::write(version.join(SERVER_BIN), format!("server-{tag}")).unwrap();
        }
        if prepared {
            let resources = version.join(".local/sunrise-client").join(mc);
            std::fs::create_dir_all(&resources).unwrap();
            std::fs::write(resources.join("sunrise-resources.json"), "{}").unwrap();
        }
    }

    #[test]
    fn server_recovery_resolves_and_verifies_persisted_minecraft_line() {
        const CHILD: &str = "SUNRISE_TEST_SERVER_RECOVERY_MC_LINE";
        if std::env::var_os(CHILD).is_none() {
            let root = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "servers_page::actions::tests::server_recovery_resolves_and_verifies_persisted_minecraft_line",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("SUNRISE_LAUNCHER_HOME", root.path().join("data"))
                .env("SUNRISE_HOME", root.path().join("game"))
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }

        install_test_build("26.3-0.1.0", "26.3", true, true);
        let dir_264 = backend::data_dir().join("servers/mc264");
        std::fs::create_dir_all(&dir_264).unwrap();
        std::fs::write(dir_264.join("server.toml"), "[server]\nport = 25565\n").unwrap();
        servers::write_server_game_version(&dir_264, "26.4").unwrap();

        let only_263 = vec!["26.3-0.1.0".to_string()];
        let err = prepare_existing_server(&dir_264, Some("26.3-0.1.0"), &only_263).unwrap_err();
        assert!(err.message.contains("26.4"), "got: {}", err.message);
        assert!(!servers::runtime_root().join("current-26.3").exists());
        assert!(!servers::runtime_root().join("current").exists());
        assert!(!servers::game_files_ready_for("26.4"));

        match plan_prepare_fix(Some("26.4"), Some("26.3-0.1.0"), &only_263) {
            PreparePlan::Unavailable(problem) => {
                assert!(problem.message.contains("26.4"), "got: {}", problem.message);
            }
            other => panic!("expected Unavailable for missing 26.4 build, got {other:?}"),
        }

        // Even when 26.3 runtime exists, recovery for 26.4 must still fail instead of succeeding.
        servers::set_up("26.3-0.1.0").unwrap();
        let err = prepare_existing_server(&dir_264, Some("26.3-0.1.0"), &only_263).unwrap_err();
        assert!(err.message.contains("26.4"), "got: {}", err.message);
        let err = copy_server_runtime("26.3-0.1.0", Some("26.4"), &|_| {}).unwrap_err();
        assert!(err.message.contains("26.4"), "got: {}", err.message);

        // An unprepared 26.4 build is selected for preparation rather than preparing 26.3.
        install_test_build("26.4-0.1.0", "26.4", false, true);
        let with_unprepared_264 = vec!["26.4-0.1.0".to_string(), "26.3-0.1.0".to_string()];
        assert_eq!(
            plan_prepare_fix(Some("26.4"), Some("26.3-0.1.0"), &with_unprepared_264),
            PreparePlan::PrepareInstalled {
                tag: "26.4-0.1.0".into(),
            }
        );
        let err = prepare_existing_server(&dir_264, Some("26.3-0.1.0"), &with_unprepared_264)
            .unwrap_err();
        assert!(err.message.contains("26.4"), "got: {}", err.message);
        assert!(!servers::game_files_ready_for("26.4"));

        // A prepared hostable 26.4 build is picked over selected 26.3 and serverless/unprepared 26.4 builds.
        install_test_build("26.4-noserver", "26.4", true, false);
        install_test_build("26.4-0.2.0", "26.4", true, true);
        install_test_build("26.4-0.3.0", "26.4", true, true);
        let installed = vec![
            "26.4-noserver".to_string(),
            "26.4-0.1.0".to_string(),
            "26.4-0.3.0".to_string(),
            "26.4-0.2.0".to_string(),
            "26.3-0.1.0".to_string(),
        ];
        assert_eq!(
            matching_server_tag(Some("26.4"), Some("26.3-0.1.0"), &installed).unwrap(),
            "26.4-0.3.0"
        );
        assert_eq!(
            matching_server_tag(Some("26.4"), Some("26.4-0.2.0"), &installed).unwrap(),
            "26.4-0.2.0"
        );
        assert_eq!(
            plan_prepare_fix(Some("26.4"), Some("26.3-0.1.0"), &installed),
            PreparePlan::CopyFrom {
                tag: "26.4-0.3.0".into(),
                required: Some("26.4".into()),
            }
        );

        prepare_existing_server(&dir_264, Some("26.3-0.1.0"), &installed).unwrap();
        assert!(servers::program_for("26.4").is_some());
        assert!(servers::game_files_ready_for("26.4"));
        assert_eq!(
            servers::runtime_release_for("26.4").as_deref(),
            Some("26.4-0.3.0")
        );
        copy_server_runtime("26.4-0.3.0", Some("26.4"), &|_| {}).unwrap();

        // Legacy servers without `.sunrise-game-version` continue using the preferred build.
        assert!(matching_server_tag(None, None, &installed).is_err());
        assert_eq!(
            matching_server_tag(None, Some("26.3-0.1.0"), &installed).unwrap(),
            "26.3-0.1.0"
        );
        assert_eq!(
            plan_prepare_fix(None, Some("26.3-0.1.0"), &installed),
            PreparePlan::CopyFrom {
                tag: "26.3-0.1.0".into(),
                required: None,
            }
        );
        assert_eq!(
            plan_prepare_fix(None, Some("26.4-0.1.0"), &installed),
            PreparePlan::PrepareSelected
        );
    }
}
