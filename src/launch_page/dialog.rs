//! The Launch options dialog, framed and laid out as the New profile and Create a server dialogs
//! are: small muted labels over fields, a line under each saying what it does, the Linux switches
//! as rows, and Cancel and Save along the foot.
use super::*;
use crate::paint::palette;
use crate::settings::hint;
use crate::sheets::{frame, title};
use crate::widgets::button::{button, secondary, Look, Size, Style};
use crate::widgets::check::switch;
use crate::widgets::feedback::{banner, Tone};
use gpui::rgb;
use sunrise_launcher::i18n::tr_key;

/// The dialog's text fields are as wide as its plate inside the padding.
const FIELD_WIDTH: f32 = 512.;

/// One switch of the dialog: its place in `LaunchPanel::switches`, id, label and what it does.
type Switch = (usize, &'static str, &'static str, &'static str);

const SWITCHES: [Switch; 3] = [
    (
        0,
        "launch-gamemode",
        tr_key("GameMode"),
        tr_key("Asks GameMode for a performance boost while the game runs."),
    ),
    (
        1,
        "launch-mangohud",
        tr_key("MangoHud"),
        tr_key("Shows the frame rate and other numbers over the game."),
    ),
    (
        2,
        "launch-dedicated-gpu",
        tr_key("Dedicated graphics card"),
        tr_key("Runs the game on the faster card of a computer that has two."),
    ),
];

/// A switch row: its label and what it does on the left, the switch on the right.
fn switch_row((i, id, label, about): Switch, on: bool, cx: &mut Context<Launcher>) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(tokens::LABEL)).child(tr(label)))
                .child(hint(tr(about))),
        )
        .child(
            switch(id, on).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(p) = &mut this.launch {
                    p.switches[i] = !p.switches[i];
                }
                cx.notify();
            })),
        )
}

impl Launcher {
    /// A text field of the dialog: a small muted label over it and a line under it.
    fn launch_part(
        &mut self,
        f: Field,
        label: &'static str,
        about: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let field = self.field(f, "", FIELD_WIDTH, cx).w_full().min_w_0();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(tokens::SMALL))
                    .text_color(rgb(palette().muted))
                    .child(tr(label)),
            )
            .child(field)
            .child(hint(tr(about)))
    }

    /// The Linux switches this computer can use (or that are on and so can be turned off).
    fn launch_switches(&self, cx: &mut Context<Self>) -> Option<Div> {
        let panel = self.launch.as_ref()?;
        let found = [
            panel.found.gamemode,
            panel.found.mangohud,
            panel.found.two_gpus,
        ];
        let rows: Vec<Div> = SWITCHES
            .into_iter()
            .filter(|&(i, ..)| found[i] || panel.switches[i])
            .map(|s| switch_row(s, panel.switches[s.0], cx))
            .collect();
        (!rows.is_empty()).then(|| div().flex().flex_col().gap(px(12.)).children(rows))
    }

    /// Cancel and Save, under the reason the last Save failed when there is one.
    fn launch_footer(&self, cx: &mut Context<Self>) -> Div {
        let error = self.launch.as_ref().and_then(|p| p.error.clone());
        let dirty = self.launch_changed();
        let save = button(
            "launch-save",
            tr("Save"),
            Look::new(Style::Primary, Size::Medium).disabled(!dirty),
        );
        let save = if dirty {
            save.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.save_launch();
                cx.notify();
            }))
        } else {
            save.tooltip(crate::widgets::tooltip::tip(tr("Nothing changed")))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(error.map(|e| banner(Tone::Danger, e, None)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        secondary("launch-cancel", tr("Cancel")).on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.close_sheet();
                                cx.notify();
                            },
                        )),
                    )
                    .child(save),
            )
    }

    /// The dialog over the page while `Sheet::LaunchOptions` is open.
    pub(crate) fn launch_sheet(&mut self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let Some(name) = self.launch.as_ref().map(|p| p.name.clone()) else {
            self.ui.sheet = None;
            return None;
        };
        let heading = trf("Launch options · {profile}", &[("profile", &name)]);
        let before = self.launch_part(
            Field::PreLaunch,
            tr_key("Before the game starts"),
            tr_key("A shell command. The game starts only if it succeeds."),
            cx,
        );
        let wrapper = self.launch_part(
            Field::Wrapper,
            tr_key("Run the game through"),
            tr_key("A program the game's command runs under, for example nice -n 5."),
            cx,
        );
        let env = self.launch_part(
            Field::LaunchEnv,
            tr_key("Environment variables"),
            tr_key("NAME=value, separated by spaces. Put a value with spaces in quotes."),
            cx,
        );
        let after = self.launch_part(
            Field::PostExit,
            tr_key("After the game exits"),
            tr_key("A shell command that runs once the game has closed."),
            cx,
        );
        let body = div()
            .flex()
            .flex_col()
            .child(title(heading))
            .child(before)
            .child(wrapper)
            .child(env)
            .child(after)
            .children(self.launch_switches(cx))
            .child(hint(tr(
                "The game and the commands get INST_NAME (the profile's name), INST_ID (its id) and INST_DIR and INST_MC_DIR (its folder).",
            )))
            .child(self.launch_footer(cx));
        Some(frame("launch-options", 560., body, cx))
    }
}
