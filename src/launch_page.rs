//! Launch options, from the gear's profile menu on Home: what runs around a profile's game
//! (`sunrise_launcher::launch`): a command before it, a wrapper, an after-exit command,
//! environment variables and, on Linux, the GameMode, MangoHud and dedicated-card switches. The
//! dialog is `launch_page/dialog.rs`; Save writes through `instances::edit`, as
//! `instance launch` does on the command line.
use super::servers_page::Field;
use super::*;

use sunrise_launcher::instances::Instance;
use sunrise_launcher::launch;

mod dialog;

/// The open Launch options dialog's state besides its text fields.
pub(super) struct LaunchPanel {
    /// The profile it is for.
    instance: String,
    /// Its name, for the title.
    name: String,
    /// Why the last Save did not keep the options.
    error: Option<String>,
    /// GameMode, MangoHud and the dedicated card, as flipped.
    switches: [bool; 3],
    /// Which of the switches this computer can use.
    found: launch::Found,
}

impl Launcher {
    /// Opens the dialog for `instance`, its fields holding what is saved and the first one the
    /// keyboard's.
    pub(super) fn open_launch_options(
        &mut self,
        instance: &Instance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let l = &instance.launch;
        for (field, text) in [
            (Field::PreLaunch, l.pre_launch.clone()),
            (Field::Wrapper, l.wrapper.clone()),
            (Field::LaunchEnv, launch::env_line(&l.env)),
            (Field::PostExit, l.post_exit.clone()),
        ] {
            self.servers.text(field).set(text);
        }
        self.launch = Some(LaunchPanel {
            instance: instance.id.clone(),
            name: instance.name.clone(),
            error: None,
            switches: [l.gamemode, l.mangohud, l.dedicated_gpu],
            found: launch::Found::here(),
        });
        self.open_sheet(crate::sheets::Sheet::LaunchOptions);
        let first = self.focus_handle(Field::PreLaunch, cx);
        window.focus(&first, cx);
    }

    /// The panel, while its dialog is open for `id`.
    fn panel_for(&self, id: &str) -> Option<&LaunchPanel> {
        self.launch.as_ref().filter(|p| {
            p.instance == id && self.ui.sheet == Some(crate::sheets::Sheet::LaunchOptions)
        })
    }

    /// What the hook fields hold now, when the dialog is open for `id`: the commands before and
    /// after the game, the wrapper and the variables, as typed.
    pub(super) fn hooks_typed(&self, id: &str) -> Option<[String; 4]> {
        self.panel_for(id)?;
        let typed = |f: Field| self.servers.value(f).trim().to_string();
        Some([
            typed(Field::PreLaunch),
            typed(Field::Wrapper),
            typed(Field::PostExit),
            typed(Field::LaunchEnv),
        ])
    }

    /// The Linux switches as flipped in the dialog open for `id`.
    pub(super) fn switches_typed(&self, id: &str) -> Option<[bool; 3]> {
        self.panel_for(id).map(|p| p.switches)
    }

    /// Parse the open command fields (and the flipped switches) without writing any instance
    /// settings.
    pub(super) fn parsed_launch(&self, id: &str) -> Option<Result<launch::Launch, String>> {
        let fields = self.hooks_typed(id)?;
        let saved = self.instances.list.iter().find(|i| i.id == id)?;
        let [gamemode, mangohud, dedicated_gpu] = self.switches_typed(id)?;
        Some(
            parse_commands(saved.launch.clone(), fields).map(|mut launch| {
                launch.gamemode = gamemode;
                launch.mangohud = mangohud;
                launch.dedicated_gpu = dedicated_gpu;
                launch
            }),
        )
    }

    /// Whether any field or switch differs from what the profile has saved.
    pub(super) fn launch_changed(&self) -> bool {
        let Some(panel) = self.launch.as_ref() else {
            return false;
        };
        let Some(saved) = self.instances.list.iter().find(|i| i.id == panel.instance) else {
            return false;
        };
        let l = &saved.launch;
        if panel.switches != [l.gamemode, l.mangohud, l.dedicated_gpu] {
            return true;
        }
        let Some([pre, wrapper, post, env]) = self.hooks_typed(&panel.instance) else {
            return false;
        };
        pre != l.pre_launch.trim()
            || wrapper != l.wrapper.trim()
            || post != l.post_exit.trim()
            || env != launch::env_line(&l.env).trim()
    }

    /// Save: writes the options and closes the dialog, or keeps it open with the reason.
    pub(super) fn save_launch(&mut self) {
        let Some(id) = self.launch.as_ref().map(|p| p.instance.clone()) else {
            return;
        };
        let Some(parsed) = self.parsed_launch(&id) else {
            return;
        };
        match parsed.and_then(|draft| instances::edit(&id, |m| m.launch = draft)) {
            Ok(_) => {
                self.reload_instances();
                self.launch = None;
                self.close_sheet();
            }
            Err(error) => {
                if let Some(p) = &mut self.launch {
                    p.error = Some(error);
                }
            }
        }
    }
}

fn parse_commands(
    mut launch: launch::Launch,
    [pre, wrapper, post, env]: [String; 4],
) -> Result<launch::Launch, String> {
    launch.env = launch::parse_env(&env)?;
    launch.pre_launch = pre;
    launch.wrapper = wrapper;
    launch.post_exit = post;
    Ok(launch)
}

#[cfg(test)]
mod command_tests {
    use super::*;

    #[test]
    fn parsing_commands_is_an_unsaved_draft() {
        let saved = launch::Launch::default();
        let fields = [
            "backup".into(),
            "wrapper".into(),
            "after".into(),
            "MODE=play".into(),
        ];
        let draft = parse_commands(saved.clone(), fields).unwrap();
        assert!(saved.pre_launch.is_empty());
        assert!(saved.env.is_empty());
        assert_eq!(draft.pre_launch, "backup");
        assert_eq!(draft.wrapper, "wrapper");
        assert_eq!(draft.post_exit, "after");
        assert_eq!(draft.env.get("MODE").unwrap(), "play");
        assert!(parse_commands(
            saved,
            [
                String::new(),
                String::new(),
                String::new(),
                "not an assignment".into()
            ]
        )
        .is_err());
    }
}
