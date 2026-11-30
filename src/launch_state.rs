//! What Play says and does, decided once: the profile header on Home and the status strip on
//! every other page both draw [`View`], so neither can show a state the other lacks.
//!
//! [`Facts`] is what the launcher knows (a download under way, a build's error, a held update),
//! read by [`Launcher::launch_facts`]; [`Facts::view`] is the whole table, with nothing drawn and
//! nothing read, so every row of it is tested. The launch itself is `play_game`'s, which owns
//! the sign-in, install, prepare, build and trust gates.
use super::*;
use crate::launcher_messages::settle_managed_play_error;
use crate::sheets::{Sheet, WayOut};
use sunrise_launcher::browser::sunrise::InstallProgress;
use sunrise_launcher::managed_play::StartError;

/// What the launcher knows that Play depends on.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Facts {
    /// The current game build install phase.
    pub installing: Option<backend::InstallPhase>,
    pub preparing: bool,
    /// Native mods are being built.
    pub building: bool,
    pub starting: bool,
    /// The step the start is at, once it has said (`Main::Step`).
    pub step: Option<backend::PlayStep>,
    /// Live detail line shown beside/under "Preparing…" while Play is working.
    pub play_detail: Option<String>,
    /// Mods are being added, removed or updated.
    pub mutating: bool,
    pub registry: Option<InstallProgress>,
    pub registry_accepts_play: bool,
    /// What the download, preparation and start under way can be stopped by.
    pub install_stoppable: bool,
    pub prepare_stoppable: bool,
    pub start_stoppable: bool,
    /// A stop was asked and the work is winding down.
    pub stopping: bool,
    /// The game runs.
    pub running: bool,
    /// An account is selected, or the developer's offline Play is on.
    pub signed_in: bool,
    /// The selected profile has an installed build to play.
    pub installed: bool,
    /// The profile's saved build choice differs from the build it plays: Play becomes the
    /// action that runs the switch. True when the chosen build still has to be downloaded.
    pub switch_build: Option<bool>,
    /// The configured data folder could be opened, regardless of any move notice.
    pub located: bool,
    pub client_error: Option<String>,
    pub install_recovery: Option<(std::path::PathBuf, String)>,
    /// The game's own files were not found.
    pub prepare_error: Option<String>,
    pub native_error: Option<String>,
    pub build_result: Option<String>,
    pub install_error: Option<String>,
    pub crash: Option<String>,
    /// The build the profile stays on can't be built for any more (`build_gone`).
    pub build_gone: Option<instances::Channel>,
    /// The name of the build a held update would move to.
    pub held: Option<String>,
    /// The available release for the selected profile, if Home can offer an update.
    pub update: Option<String>,
    /// How many mods the game was made without.
    pub mods_off: usize,
    pub pending_mods: bool,
    /// Play was pressed while the list of builds loaded: it goes on when the list arrives.
    pub waiting_for_builds: bool,
    /// The list of builds is here and none suits the selected profile.
    pub no_build_match: bool,
}

/// Play itself: what it says, in the order the states win.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Main {
    Installing(backend::InstallPhase),
    Preparing,
    Building,
    Starting,
    /// Starting, and the step it is at before the game opens.
    Step(backend::PlayStep),
    ChangingMods,
    RegistryInstall(InstallProgress, bool),
    /// The game runs: the button stops it.
    Stop,
    SignIn,
    Install,
    /// The chosen build is not the one the profile plays, and has to be downloaded first.
    InstallBuild,
    /// The chosen build is on disk: only the switch is left.
    SwitchBuild,
    Play,
    BuildAndPlay,
}

/// The one action beside Play: one at most, and one name for each.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Act {
    /// Stops the build of native mods.
    StopBuild,
    /// Reopens the stopped managed Play build, with its results and retry.
    BuildResult,
    /// Opens the problem's whole text: "Fix…" with a way out of it, "Details…" with only more
    /// to read.
    Notice {
        text: String,
        way_out: Option<WayOut>,
    },
    /// "Fix…" for a held update: choose what to do with it.
    Resolve,
    /// "Update game".
    Update,
    /// "Sign in": a start refused for want of a signed-in account opens the sign-in.
    SignIn,
    /// "Choose build": no build suits the profile, so the chooser opens.
    ChooseBuild,
}

/// Work Play waits for that Stop ends: a game download, a preparation, or the start of the
/// game (its download, preparation and mod build).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Halt {
    Install,
    Prepare,
    Start,
}

/// How long after Play is pressed a second press on the same button is ignored: Play turns into
/// Stop under the cursor, and a double click must not cancel the launch it just started.
pub(crate) const PLAY_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(600);

/// Whether a press at `now` lands inside the debounce window of the Play pressed at `pressed`.
pub(crate) fn debounced(pressed: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    pressed.is_some_and(|at| now.saturating_duration_since(at) < PLAY_DEBOUNCE)
}

/// Whether Stop asks first: only a game that is running holds anything unsaved. Stopping a start
/// that has not opened the game yet loses nothing.
pub(crate) fn stop_asks(main: Main) -> bool {
    main == Main::Stop
}

/// What the strip's one button does, off Home.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum StripAct {
    /// One of Play's own actions, under its own name.
    Act(Act),
    StopGame,
    /// Stop an active registry install or native build-tools download.
    StopInstall,
    /// Stop the game download, preparation or start Play waits for.
    Stop(Halt),
    /// Nothing can be done from here: Home has Play and the whole story.
    Home,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct View {
    pub main: Main,
    /// Whether Play can be pressed.
    pub enabled: bool,
    /// One sentence beside Play: a problem, a held update, a newer build.
    pub said: Option<String>,
    /// Live counted Play step detail, shown in the status line under the Play row while Play
    /// downloads or prepares.
    pub play_detail: Option<String>,
    /// "{build} is available", while Update game is the action: Home draws it with its button
    /// in the played line's place, above the Play row.
    pub offer: Option<String>,
    /// That sentence is a problem.
    pub failed: bool,
    pub act: Option<Act>,
    /// Why Play can't be pressed, when it can't: its tooltip.
    pub blocked: Option<&'static str>,
    /// What stops the work under way, when it can be stopped.
    pub halt: Option<Halt>,
    /// The work was asked to stop and is winding down.
    pub stopping: bool,
    /// "2 mods not on this build": said only when nothing else is.
    pub mods_off: Option<usize>,
}

/// The first sentence of `text`, or its first line when that is shorter.
fn first_sentence(text: &str) -> &str {
    let line = text.trim().lines().next().unwrap_or_default();
    match line.find(". ") {
        Some(end) => &line[..=end],
        None => line,
    }
}

/// The step of Play a problem came from: what the plain sentence says could not be done.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Checking the builds, signing in, starting the game's process.
    Start,
    /// Copying the game's own files.
    Prepare,
    /// Building native mods.
    Build,
    /// Downloading and unpacking a game build.
    Install,
    /// The game ran and stopped: the launcher wrote the summary itself.
    Crash,
}

/// The longest sentence said beside Play: more is cut at a word, and opens whole as Details.
const BRIEF: usize = 110;
/// How every message for a connection that could not be made starts (`backend`, `github`,
/// `browser::download`).
const NO_CONNECTION: &str = "No connection";

/// Whether `sentence` is one the launcher could have written for a player: it starts with a
/// capital or a digit, ends as a sentence does, and holds only words, numbers and a
/// sentence's punctuation. An address, a path, an identifier, a code or a bare diagnostic is
/// not one. This lets through what reads as plain words, not what is known to be harmless: a
/// message that fails it is never said, only kept for Details.
fn plain_sentence(sentence: &str) -> bool {
    let starts = sentence
        .chars()
        .next()
        .is_some_and(|c| c.is_uppercase() || c.is_ascii_digit());
    let ends = sentence.ends_with(['.', '!', '?', '…']);
    let words = sentence.split_whitespace().count() >= 3;
    let plain = sentence
        .chars()
        .all(|c| c.is_alphanumeric() || " .,'’\"“”!?…-–():;%".contains(c));
    // "name: value" chains and codes in brackets are a program's, not a sentence's.
    let coded = sentence.matches(": ").count() > 1 || sentence.contains("::");
    starts && ends && words && plain && !coded
}

/// What a step could not do, when nothing more can be said in plain words.
fn stopped(step: Step) -> &'static str {
    match step {
        Step::Start => tr("The game couldn't start."),
        Step::Prepare => tr("The game's files couldn't be prepared."),
        Step::Build => tr("The mods couldn't be built."),
        Step::Install => tr("The game couldn't be installed."),
        Step::Crash => tr("The game stopped."),
    }
}

/// One short, plain sentence for a problem. A connection that could not be made says so, by
/// the step that needed it. A message whose first sentence reads as plain words is the
/// launcher's own and is said as written, cut at a word when long. Anything else (an address,
/// a system error, a path, a program's output, a diagnostic) is not said at all: the step says
/// what it could not do, and the whole message opens word for word behind "Details…".
fn plain(step: Step, raw: &str) -> String {
    if raw.trim_start().starts_with(NO_CONNECTION) {
        return match step {
            Step::Install => tr("No connection: the game couldn't be downloaded."),
            Step::Build => tr("No connection: the mod tools couldn't be downloaded."),
            Step::Prepare => tr("No connection: the game's files couldn't be downloaded."),
            Step::Start | Step::Crash => {
                tr("No connection: Sunrise couldn't check what it needs to play.")
            }
        }
        .to_string();
    }
    let sentence = first_sentence(raw);
    // The system's own words end in its error number, however much like a sentence they read.
    let systems = raw.lines().next().is_some_and(|l| l.contains("(os error"));
    if systems || !plain_sentence(sentence) {
        return stopped(step).to_string();
    }
    if sentence.chars().count() <= BRIEF {
        return sentence.to_string();
    }
    // Cut at a word, never inside one.
    let cut: String = sentence.chars().take(BRIEF).collect();
    let at = cut.rfind(' ').unwrap_or(cut.len());
    format!("{}…", cut[..at].trim_end_matches([',', ';', ':']))
}

impl Facts {
    /// Something is under way that Play waits for (`Launcher::launch_busy`).
    pub(crate) fn busy(&self) -> bool {
        self.mutating
            || self.installing.is_some()
            || self.preparing
            || self.building
            || self.starting
    }

    /// Work done on the selected profile, which switching profiles would leave pointing at
    /// another one. A game build downloading is not: it goes to the versions every profile
    /// shares, and a build switch keeps the profile it was started on.
    pub(crate) fn holds_profile(&self) -> bool {
        self.mutating || self.preparing || self.building || self.starting
    }

    /// Why a press on Play, or on a world or server's Play, would do nothing now.
    pub(crate) fn blocked(&self) -> Option<&'static str> {
        if !self.located {
            Some(tr(
                "The data folder isn't available. Fix it in Settings first.",
            ))
        } else if self.running || self.starting {
            Some(tr("The game is already running."))
        } else if self.busy() {
            Some(tr("Wait for the current work to finish."))
        } else {
            None
        }
    }

    pub(crate) fn view(&self) -> View {
        let busy = self.busy();
        let main = if let Some(progress) = self.installing {
            Main::Installing(progress)
        } else if self.preparing {
            Main::Preparing
        } else if self.building {
            Main::Building
        } else if self.starting {
            self.step.map_or(Main::Starting, Main::Step)
        } else if let Some(stage) = self.registry {
            Main::RegistryInstall(stage, self.registry_accepts_play && self.signed_in)
        } else if self.mutating {
            Main::ChangingMods
        } else if self.running {
            Main::Stop
        } else if self.switch_build.is_some() && !self.signed_in {
            // Installing or switching a build prepares it, and preparing may download Minecraft
            // from Mojang for the account that owns it: a player with no ready account (none, or
            // its sign-in expired) signs in first, never halfway through.
            Main::SignIn
        } else if let Some(download) = self.switch_build {
            if download {
                Main::InstallBuild
            } else {
                Main::SwitchBuild
            }
        } else if !self.signed_in {
            Main::SignIn
        } else if !self.installed {
            Main::Install
        } else if self.pending_mods {
            Main::BuildAndPlay
        } else {
            Main::Play
        };
        // A held update says so itself and its sheet carries the build's words: only then is
        // the build's error left to it.
        let step = |step: Step, error: &Option<String>| error.clone().map(|e| (step, e));
        let problem = step(Step::Start, &self.client_error)
            .or_else(|| step(Step::Prepare, &self.prepare_error))
            .or_else(|| step(Step::Build, &self.build_result))
            .or_else(|| step(Step::Build, &self.native_error).filter(|_| self.held.is_none()))
            .or_else(|| step(Step::Install, &self.install_error))
            .or_else(|| step(Step::Crash, &self.crash));
        // A problem is said in one plain sentence; whatever else there is opens as a sheet,
        // word for word.
        let brief = problem
            .as_ref()
            .map(|(step, raw)| plain(*step, raw))
            .or_else(|| {
                self.no_build_match.then(|| {
                    tr("No downloadable build matches this profile. Choose a game build.")
                        .to_string()
                })
            });
        // The way out belongs to the step whose problem is said, never to another's left over.
        let failed_at = problem.as_ref().map(|(step, _)| *step);
        let problem = problem.map(|(_, raw)| raw);
        let more = brief
            .as_deref()
            .is_some_and(|b| b != problem.as_deref().unwrap_or_default().trim());
        let hold = self
            .held
            .as_ref()
            .map(|to| trf("The update to {build} is on hold", &[("build", to)]));
        let update = self
            .update
            .as_ref()
            .filter(|_| self.installed && !busy && !self.running);
        let recovery = self
            .install_recovery
            .as_ref()
            .filter(|_| !busy && !self.running);
        let failed = (recovery.is_some() || brief.is_some()) && !self.building;
        let play_detail = self
            .play_detail
            .clone()
            .filter(|_| busy && !self.building && !failed);
        let said = recovery
            .map(|_| tr("A mod install couldn't be finished.").into())
            .or(brief)
            .filter(|_| !self.building)
            // Not a problem: Play is only waiting, and goes on by itself.
            .or_else(|| {
                self.waiting_for_builds.then(|| {
                    tr("Checking available builds. Play will continue when the list is ready.")
                        .to_string()
                })
            })
            .or_else(|| hold.clone())
            .or_else(|| update.map(|build| trf("{build} is available", &[("build", build)])));
        let way_out = match failed_at {
            Some(Step::Prepare) => Some(WayOut::MinecraftFolder),
            Some(Step::Build) => self.build_gone.filter(|_| !busy).map(WayOut::Newest),
            _ => None,
        };
        let offer = update.map(|build| trf("{build} is available", &[("build", build)]));
        let act = if self.building {
            Some(Act::StopBuild)
        } else if let Some((home, detail)) = recovery {
            Some(Act::Notice {
                text: detail.clone(),
                way_out: Some(WayOut::ProfileFolder(home.clone())),
            })
        } else if failed_at == Some(Step::Start) && !self.signed_in {
            Some(Act::SignIn)
        } else if self.no_build_match && failed_at.is_none() {
            Some(Act::ChooseBuild)
        } else if failed_at == Some(Step::Build) && self.build_result.is_some() {
            Some(Act::BuildResult)
        } else if let Some(text) = problem.filter(|_| way_out.is_some() || more) {
            Some(Act::Notice { text, way_out })
        } else if hold.is_some() && !busy {
            Some(Act::Resolve)
        } else {
            update.map(|_| Act::Update)
        };
        let offer = offer.filter(|_| matches!(act, Some(Act::Update)));
        // Mods the game was made without are no problem to raise: one quiet line, at most.
        let mods_off =
            (said.is_none() && !self.building && self.mods_off > 0).then_some(self.mods_off);
        let halt = match main {
            Main::Installing(_) if self.install_stoppable => Some(Halt::Install),
            Main::Preparing if self.prepare_stoppable => Some(Halt::Prepare),
            Main::Starting | Main::Step(_) if self.start_stoppable => Some(Halt::Start),
            _ => None,
        };
        let enabled = location_allows_action(
            self.located,
            busy && !matches!(main, Main::RegistryInstall(_, true)),
        );
        View {
            main,
            blocked: self.blocked().filter(|_| !enabled),
            halt,
            stopping: halt.is_some() && self.stopping,
            enabled,
            said,
            play_detail,
            offer,
            failed,
            act,
            mods_off,
        }
    }
}

impl Main {
    pub(crate) fn label(self) -> SharedString {
        match self {
            Main::Installing(phase) => crate::mods_page::install::stage_label(phase.into()).into(),
            Main::Preparing => tr("Preparing…").into(),
            Main::Building => tr("Building mods…").into(),
            Main::Starting => tr("Starting…").into(),
            Main::Step(backend::PlayStep::Assets) => tr("Checking game files…").into(),
            Main::Step(backend::PlayStep::Mods) => tr("Updating mods…").into(),
            Main::Step(backend::PlayStep::Download) => tr("Downloading the game…").into(),
            Main::Step(backend::PlayStep::Prepare) => tr("Preparing…").into(),
            Main::Step(backend::PlayStep::Native) => tr("Building mods…").into(),
            Main::Step(backend::PlayStep::SignIn) => tr("Signing in…").into(),
            Main::ChangingMods => tr("Changing mods…").into(),
            Main::RegistryInstall(stage, _) => crate::mods_page::install::stage_label(stage).into(),
            Main::Stop => tr("Stop game").into(),
            // Signed out, Play says so before it is pressed; pressing it opens the sign-in,
            // and the game still waits for a press once it is done.
            Main::SignIn => tr("Sign in to play").into(),
            Main::Install => tr("Install and play").into(),
            Main::InstallBuild => tr("Install build").into(),
            Main::SwitchBuild => tr("Switch build").into(),
            Main::Play => tr("Play").into(),
            Main::BuildAndPlay => tr("Build mods and play").into(),
        }
    }

    /// What Play does first, or why it can't be pressed, said only as its tooltip: no line is
    /// added to the page.
    pub(crate) fn tooltip(self) -> Option<SharedString> {
        match self {
            Main::RegistryInstall(_, true) => Some(tr("Play when the install is ready").into()),
            _ => None,
        }
    }

    /// Something Play waits for, as the strip says it off Home.
    pub(crate) fn under_way(self) -> bool {
        matches!(
            self,
            Main::Installing(_)
                | Main::Preparing
                | Main::Building
                | Main::Starting
                | Main::Step(_)
                | Main::ChangingMods
                | Main::RegistryInstall(..)
        )
    }
}

impl Act {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Act::StopBuild => tr("Stop"),
            Act::Notice {
                way_out: Some(_), ..
            }
            | Act::Resolve => tr("Fix…"),
            Act::BuildResult | Act::Notice { way_out: None, .. } => tr("Details…"),
            Act::Update => tr("Update game"),
            Act::SignIn => tr("Sign in"),
            Act::ChooseBuild => tr("Choose build"),
        }
    }
}

/// What Update game saves with the switch: a profile kept on one build is kept on the new one;
/// one that follows its channel goes on following it (nothing saved), so the channel's next
/// build still reaches it.
pub(crate) fn update_choice(
    pinned: bool,
) -> Option<sunrise_launcher::browser::sunrise::BuildChoice> {
    pinned.then_some(sunrise_launcher::browser::sunrise::BuildChoice::Keep)
}

impl StripAct {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            StripAct::Act(act) => act.label(),
            StripAct::StopGame | StripAct::StopInstall | StripAct::Stop(_) => tr("Stop"),
            StripAct::Home => tr("Go to Home"),
        }
    }
}

impl View {
    /// What the strip shows on a page other than Home, and its one action: work under way
    /// first, then what failed, then a held update, then a running game. None when there is
    /// nothing to tell (a newer build and mods left out wait on Home).
    pub(crate) fn strip(&self) -> Option<(SharedString, StripAct)> {
        if self.main.under_way() {
            let act = match (&self.act, self.main) {
                (Some(Act::StopBuild), _) => StripAct::Act(Act::StopBuild),
                (_, Main::RegistryInstall(stage, _))
                    if !matches!(
                        stage,
                        sunrise_launcher::browser::sunrise::InstallProgress::Publishing
                    ) =>
                {
                    StripAct::StopInstall
                }
                _ => self.halt.map_or(StripAct::Home, StripAct::Stop),
            };
            return Some((
                self.play_detail
                    .clone()
                    .map(Into::into)
                    .unwrap_or_else(|| self.main.label()),
                act,
            ));
        }
        match (&self.said, &self.act) {
            (
                Some(said),
                Some(act @ (Act::BuildResult | Act::Notice { .. } | Act::ChooseBuild)),
            ) if self.failed => Some((said.clone().into(), StripAct::Act(act.clone()))),
            (Some(said), _) if self.failed => Some((said.clone().into(), StripAct::Home)),
            (Some(said), Some(Act::Resolve)) => {
                Some((said.clone().into(), StripAct::Act(Act::Resolve)))
            }
            _ if self.main == Main::Stop => {
                Some((tr("The game is running").into(), StripAct::StopGame))
            }
            _ => None,
        }
    }
}

/// A data-folder notice is not a lock. Play and profile switching require access to the
/// configured data and no work that would be interrupted by the action.
pub(crate) fn location_allows_action(located: bool, busy: bool) -> bool {
    located && !busy
}

impl Launcher {
    /// The selected profile's channel, when its last build failed because the build it stays on
    /// has no mod tools any more and another build is the way on (`sdk_cache::way_on`).
    fn build_gone(&self) -> Option<instances::Channel> {
        let error = self.native_error.as_ref()?;
        let instance = self.selected_instance()?;
        let mine = self.native_for.as_deref() == Some(instance.id.as_str());
        (mine
            && instance.version.is_some()
            && native_mods::sdk_cache::way_on(error)
                == Some(native_mods::sdk_cache::WayOn::OtherBuild))
        .then_some(instance.channel)
    }

    pub(super) fn launch_activity(&self) -> Facts {
        let play_detail = if self.installing.is_some() {
            self.install_detail.clone()
        } else if self.preparing {
            self.prepare_detail.clone()
        } else if self.native_step.is_some() {
            None
        } else if self.starting_client.is_some() || self.play_admission.is_some() {
            self.play_detail.clone()
        } else {
            None
        };
        Facts {
            installing: self.installing.as_ref().map(|(_, progress)| *progress),
            preparing: self.preparing,
            building: self.native_step.is_some(),
            starting: self.starting_client.is_some() || self.play_admission.is_some(),
            step: self.play_step,
            play_detail,
            // A switch flipped on a Home card takes a moment and shows itself on its card: Play
            // and the profile list don't turn to "Changing mods…" and back for it (the flash a
            // flip used to make). Play still waits for it (`play_game`).
            mutating: (self.mutating() && !self.ui.home.tabs.quiet) || self.switch_busy(),
            registry: self.registry_stage(),
            registry_accepts_play: self.registry_accepts_play(),
            running: self.client.is_some(),
            install_stoppable: self.install_stop.is_some(),
            prepare_stoppable: self.prepare_stop.is_some(),
            // Only the admitted worker (not a pack's legacy start) holds a stop.
            start_stoppable: self.starting_client.is_some() && self.native_cancellation.is_some(),
            stopping: self.halting(),
            ..Facts::default()
        }
    }

    /// Why a world's or server's Play button should be disabled now, or None when a press
    /// starts the game. Mirrors the refusal at the top of `play_game`.
    pub(crate) fn play_blocked_reason(&self) -> Option<&'static str> {
        let facts = Facts {
            located: !self.location_unavailable,
            ..self.launch_activity()
        };
        let refused = self.client.is_some()
            || (self.launch_busy() && !self.registry_accepts_play())
            || self.location_unavailable;
        facts.blocked().filter(|_| refused)
    }

    /// A stop was asked of the game download, preparation or start under way.
    pub(crate) fn halting(&self) -> bool {
        [
            &self.install_stop,
            &self.prepare_stop,
            &self.native_cancellation,
        ]
        .into_iter()
        .flatten()
        .any(|stop| stop.is_stopped())
    }

    /// Stops what Play waits for. Nothing asks first: what was downloaded stays for next time.
    pub(crate) fn halt(&mut self, halt: Halt) {
        match halt {
            Halt::Install => {
                if let Some(stop) = &self.install_stop {
                    stop.stop();
                }
            }
            Halt::Prepare => {
                if let Some(stop) = &self.prepare_stop {
                    stop.stop();
                }
            }
            // The start's worker holds the same stop as a native build: its download, its
            // preparer and its build all check it, and the game never opens after it.
            Halt::Start => self.stop_build(),
        }
    }

    pub(crate) fn launch_facts(&self) -> Facts {
        let active = self.selected_instance();
        let launch = self.ui.home.mods.launch();
        let held = self.held_update();
        let pending = active.and_then(|i| self.pending_build(i));
        Facts {
            signed_in: self.account_ready(),
            installed: active.and_then(|i| self.version_of(i)).is_some(),
            switch_build: pending.as_ref().map(|tag| !self.installed.contains(tag)),
            located: !self.location_unavailable,
            client_error: self.client_error.clone(),
            install_recovery: self
                .play_install_recovery
                .as_ref()
                .filter(|(home, _)| active.is_some_and(|i| i.home == *home))
                .cloned(),
            prepare_error: self.prepare_error.clone(),
            native_error: self.native_error.clone(),
            build_result: self.build_here().and_then(|run| match &run.end {
                Some(crate::mods::build_run::End::Stopped(stop)) if run.for_play => {
                    Some(stop.summary.clone())
                }
                _ => None,
            }),
            install_error: self.install_error.as_ref().map(|(_, e)| e.clone()),
            crash: self.crash.as_ref().map(|c| c.summary.clone()),
            build_gone: self.build_gone(),
            held: held.map(|h| h.to),
            // A chosen build waits to be installed: an update would be a second answer.
            update: self
                .game_update()
                .filter(|_| pending.is_none())
                .map(|r| crate::sheets::build_name(&r.tag)),
            mods_off: launch.map_or(0, |summary| summary.mods_off),
            pending_mods: launch.is_some_and(|summary| summary.pending_mods),
            waiting_for_builds: self.ui.after_list.is_some(),
            no_build_match: self.ui.no_build_match,
            ..self.launch_activity()
        }
    }

    /// Stop on the banner while Play waits: ignored for a moment after Play, so the double click
    /// that started the launch doesn't also stop it.
    pub(crate) fn halt_pressed(&mut self, halt: Halt) {
        if debounced(self.ui.play_pressed, std::time::Instant::now()) {
            return;
        }
        self.halt(halt);
    }

    /// Play was pressed: it stops a running game (after asking), else starts the selected
    /// profile.
    pub(crate) fn press_play(&mut self) {
        let now = std::time::Instant::now();
        if debounced(self.ui.play_pressed, now) {
            return;
        }
        if self.client.is_some() {
            if stop_asks(self.launch_facts().view().main) {
                self.ask_to_stop_game();
            } else if let Some(client) = &self.client {
                client.kill();
            }
            return;
        }
        self.ui.play_pressed = Some(now);
        if self
            .selected_instance()
            .is_some_and(|i| self.pending_build(i).is_some())
        {
            // Play is the install action while the chosen build isn't the one played.
            self.switch_to_chosen_build();
        } else {
            self.play_from_home();
        }
    }

    pub(crate) fn launch_act(&mut self, act: &Act) {
        match act {
            Act::StopBuild => self.stop_build(),
            Act::BuildResult => self.show_build_logs(),
            Act::Notice { text, way_out } => self.open_notice(text.clone(), way_out.clone()),
            Act::Resolve => self.open_sheet(Sheet::Resolve),
            // A build waiting to be installed signs in to install it; else to play.
            Act::SignIn if self.launch_facts().switch_build.is_some() => self.sign_in_to_install(),
            Act::SignIn => self.sign_in_to_play(),
            Act::ChooseBuild => self.open_sheet(Sheet::Build),
            // One press: download, prepare and switch to the channel's newest build, in the
            // switch dialog, as the channel rows do. A following profile keeps following; one
            // that stays on a build stays on the new one.
            Act::Update => {
                if let Some(tag) = self.game_update().map(|release| release.tag.clone()) {
                    let pinned = self
                        .selected_instance()
                        .is_some_and(|i| i.version.is_some());
                    self.begin_switch(tag, update_choice(pinned));
                }
            }
        }
    }

    pub(crate) fn strip_act(&mut self, act: &StripAct) {
        match act {
            StripAct::Act(act) => self.launch_act(act),
            StripAct::StopGame => self.ask_to_stop_game(),
            StripAct::StopInstall => self.stop_registry_install(),
            StripAct::Stop(halt) => self.halt(*halt),
            StripAct::Home => self.navigate(crate::frame::Page::Home),
        }
    }
    pub(crate) fn on_play_message(&mut self, msg: Msg, cx: &mut Context<Self>) {
        match msg {
            Msg::Playing(playing) => self.playing = playing,
            Msg::PlayDownload(fraction) => {
                if self.starting_client.is_some() {
                    self.play_step = Some(backend::PlayStep::Download);
                    self.play_download = Some(fraction);
                }
            }
            Msg::PlayDetail(detail) => {
                // A switch's steps come as SwitchDetail, from its own operation.
                if self.starting_client.is_some() {
                    self.play_detail = Some(detail);
                }
            }
            Msg::PrepareDetail(detail) => {
                if self.preparing {
                    self.prepare_detail = Some(detail);
                }
            }
            Msg::PlayStep(step) => {
                if self.starting_client.is_some() {
                    self.play_step = Some(step);
                    self.play_download = None;
                    self.play_detail = None;
                }
                if crate::launcher_messages::finish_play_build_at_handoff(
                    self.mods_state.build.as_mut(),
                    step,
                ) || (step == backend::PlayStep::SignIn && self.native_step.take().is_some())
                {
                    self.native_step = None;
                    self.native_progress = None;
                    if self.ui.sheet == Some(crate::sheets::Sheet::ModBuild) {
                        self.close_sheet();
                    }
                    self.refresh_installed();
                }
            }
            Msg::ManagedBuild {
                instance,
                profile,
                base,
                mods,
            } => {
                let selected = self.selected_instance().is_some_and(|i| i.id == instance);
                let lines = self.build_lines(mods, selected);
                self.native_for = Some(instance.clone());
                self.native_failed_mods.clear();
                self.mods_state.build = Some(crate::mods::build_run::Run::start(
                    instance,
                    profile,
                    crate::sheets::build_name(&base),
                    lines,
                    true,
                ));
            }
            Msg::ManagedBuildLog(output) => {
                if let Some(run) = self.mods_state.build.as_mut().filter(|run| run.for_play) {
                    run.log = Some(output);
                }
            }
            Msg::ManagedClient { instance, result } => {
                self.native_cancellation = None;
                self.native_step = None;
                self.native_progress = None;
                let active_play_build = self
                    .mods_state
                    .build
                    .as_ref()
                    .is_some_and(|run| run.for_play && run.running());
                let cancelled = result.as_ref().as_ref().is_err_and(|error| {
                    settle_managed_play_error(error, active_play_build, || {
                        self.cancel_launcher_restart()
                    })
                });
                let mut captured_build_error = false;
                let mut close_build_sheet = false;
                if let (Some(run), Err(error)) = (&mut self.mods_state.build, result.as_ref()) {
                    if active_play_build {
                        (captured_build_error, close_build_sheet) =
                            crate::launcher_messages::route_active_play_build_error(
                                run, error, cancelled,
                            );
                    }
                }
                if captured_build_error
                    && !close_build_sheet
                    && self.ui.sheet.is_none()
                    && self.ui.page == crate::frame::Page::Home
                {
                    self.open_sheet(crate::sheets::Sheet::ModBuild);
                }
                if close_build_sheet && self.ui.sheet == Some(crate::sheets::Sheet::ModBuild) {
                    self.close_sheet();
                }
                if !self.mods_state.build.as_ref().is_some_and(|run| {
                    run.for_play && matches!(run.end, Some(crate::mods::build_run::End::Stopped(_)))
                }) {
                    self.play_retry = None;
                }
                self.starting_client = None;
                self.play_step = None;
                self.play_download = None;
                self.play_detail = None;
                self.accounts = Accounts::load();
                self.load_auth_statuses(false);
                match *result {
                    Ok(game) => {
                        self.client_error = game.notice;
                        self.play_registry_notices = game.registry_notices;
                        for notice in &self.play_registry_notices {
                            console_page::keep_line(
                                &mut self.prepare_log,
                                &mut self.log_revision,
                                notice.clone(),
                            );
                        }
                        if game.owner {
                            self.owner = Some(true);
                        }
                        self.refresh_installed();
                        self.client_home = Some(game.instance.home.clone());
                        self.client_run = Some((game.instance, Instant::now()));
                        self.client = Some(backend::monitor_game(
                            game.child,
                            self.tx.clone(),
                            game.runtime,
                        ));
                        if self.play_registry_notices.is_empty() {
                            self.step_aside(cx);
                        }
                    }
                    Err(StartError::Journal(problem)) => {
                        self.play_install_recovery = Some((instance.home, problem.details()));
                    }
                    Err(StartError::Account(refused)) => {
                        if refused.keyring.is_none() {
                            self.owner = Some(false);
                            self.sign_in_screen.open = true;
                        }
                        self.client_error = Some(refused.in_window());
                    }
                    Err(_) if cancelled => (),
                    Err(StartError::Native(error, _)) => {
                        self.native_for = Some(instance.id);
                        if !active_play_build {
                            self.native_failed(error.to_string(), &[]);
                        }
                    }
                    Err(StartError::Hook(error)) => self.client_error = Some(error.to_string()),
                    Err(StartError::Other(_)) if captured_build_error => (),
                    Err(
                        StartError::UnknownSpawn(error)
                        | StartError::Snapshot(error)
                        | StartError::Other(error),
                    ) => {
                        self.client_error = Some(error);
                    }
                }
            }
            Msg::PlayRecorded => self.reload_instances(),
            Msg::GameExitSettled => self.finishing_game -= 1,
            Msg::PlayAdmission(home, result) => {
                let Some(intent) = self.play_admission.take() else {
                    return;
                };
                if self
                    .selected_instance()
                    .is_none_or(|i| i.home != home || !intent.matches_profile(i))
                {
                    return;
                }
                self.play_install_recovery = None;
                match result {
                    Ok(()) => self.play_after_journal_check(intent, &home),
                    Err(problem) => self.play_install_recovery = Some((home, problem.details())),
                }
            }
            _ => unreachable!("not a play message"),
        }
    }
}

mod stop_game;
#[cfg(test)]
mod tests;
pub(crate) mod waiting;
