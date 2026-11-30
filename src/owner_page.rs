//! The owner gate in the window (`sunrise_launcher::account::launch`): the screen that asks for a
//! Microsoft account that owns Minecraft: Java Edition. It covers the launcher once for players
//! without one (those who played offline before the gate), and again whenever Play is refused.
//! The sign-in runs on it, code and all: the code in the centre, the way to its page under it,
//! and what Microsoft is doing under that.
use super::*;
use crate::paint::palette;
use crate::widgets::button::{button, secondary, Look, Size, Style};
use crate::widgets::focus::Reach as _;
use gpui::rgb;

mod code;
mod open_menu;
mod status;

impl Launcher {
    /// Opens the screen and starts the sign-in on it; a sign-in already under way (its code on
    /// screen, or Microsoft still answering) is shown as it is, not started over.
    pub(crate) fn sign_in_to_play(&mut self) {
        self.sign_in_screen.install = false;
        self.open_sign_in();
    }

    /// [`Self::sign_in_to_play`] for an install that needs the account first: a mod, a pack or a
    /// build. The screen says "Sign in to install".
    pub(crate) fn sign_in_to_install(&mut self) {
        self.sign_in_screen.install = true;
        self.open_sign_in();
    }

    fn open_sign_in(&mut self) {
        self.sign_in_screen.open = true;
        if !self.sign_in_under_way() {
            code::forget();
            self.start_sign_in();
        }
    }

    /// The screen's own sign-in button. After a failed Sign in again it retries that same
    /// account, so a different Microsoft account is still refused and who plays stays as it was.
    fn sign_in_from_screen(&mut self) {
        if self.sign_in_under_way() {
            self.sign_in_screen.open = true;
        } else {
            code::forget();
            self.retry_sign_in();
        }
    }

    fn sign_in_under_way(&self) -> bool {
        self.sign_in.is_some() && !matches!(self.sign_in_state, None | Some(SignInState::Done(_)))
    }

    /// Closes it; it comes back with the next refused Play.
    fn close_owner_screen(&mut self) {
        self.cancel_sign_in();
        self.sign_in_screen.open = false;
        open_menu::close_menu();
        code::forget();
        if !self.settings.owner_notice_seen {
            self.settings.owner_notice_seen = true;
            self.save_settings();
        }
    }

    /// Closes the Open button's menu, and says whether it was open: Escape closes it before
    /// the sheet.
    pub(crate) fn close_sign_in_menu(&self) -> bool {
        open_menu::close_menu()
    }

    /// What the screen is called: adding an account beside the ones here is not signing in to
    /// play.
    fn sign_in_title(&self) -> &'static str {
        crate::account_chip::sign_in_title(
            self.sign_in_screen.target.is_some(),
            self.accounts.accounts.len(),
            self.sign_in_screen.install,
        )
    }

    /// What the sign-in is at, as the sheet shows it.
    fn owner_shown(&self) -> Shown<'_> {
        if account::client_id().is_none() {
            return Shown::Error(tr(account::NOT_CONFIGURED));
        }
        match &self.sign_in_state {
            Some(SignInState::Starting) => Shown::Asking,
            Some(SignInState::Working(phase)) => Shown::Working(phase.label()),
            Some(SignInState::Code(code)) => Shown::Code(&code.verification_uri, &code.user_code),
            Some(SignInState::Done(Err(e))) => Shown::Error(e),
            Some(SignInState::Done(Ok(_))) | None => Shown::Idle,
        }
    }

    pub(crate) fn owner_screen(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let configured = account::client_id().is_some();
        let state = self.owner_shown();
        // The chip keeps the code once Microsoft has taken it, or once it has died, so the
        // sheet does not jump while the sign-in goes on or fails.
        match state {
            Shown::Code(_, user_code) => code::remember(user_code),
            Shown::Asking => code::forget(),
            _ => {}
        }
        if !matches!(state, Shown::Code(..)) {
            open_menu::close_menu();
        }
        let body = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .px(px(28.))
            .pt(px(26.))
            .pb(px(22.))
            .child(self.owner_head());
        let body = self.owner_body(body, state, configured, cx);
        let card = div()
            .id("owner-card")
            .flex()
            .flex_col()
            // A set width: text measured at it wraps where it is drawn. Never taller or wider
            // than the window: a small one scrolls the sheet.
            .w(px(520.))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .track_scroll(&crate::widgets::scrolls::scrolls("sign-in"))
            .rounded(crate::tokens::r(crate::tokens::R_PANEL))
            .border_1()
            .border_color(rgb(palette().line))
            // Solid, as the other sheets are: the page behind must not read through it.
            .bg(rgb(palette().raised))
            .text_color(rgb(palette().text))
            .child(body)
            .child(self.owner_foot(state, cx));
        // The launcher stays behind, dimmed: the sheet is over it, not instead of it. Unlike the
        // other sheets a press outside does not close it: only "Not now" and Escape do.
        div()
            .id("owner-gate")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(16.))
            .bg(palette().scrim())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(card)
    }

    /// The title and, under it, what the account is for, both centred. Adding one beside the
    /// others needs a line; a player stopped at Play is told why.
    fn owner_head(&self) -> Div {
        let adding = self.sign_in_screen.target.is_none() && !self.accounts.accounts.is_empty();
        let lede: Vec<&str> = if adding {
            vec![tr("Use the account that owns Minecraft: Java Edition.")]
        } else {
            vec![tr(
                "Sunrise needs a Microsoft account that owns Minecraft: Java Edition, like other launchers.",
            )]
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .pb(px(6.))
            .child(
                div()
                    .text_center()
                    .child(crate::sheets::title(tr(self.sign_in_title()).into())),
            )
            .children(lede.into_iter().map(|line| {
                said(line, crate::tokens::BODY, palette().muted)
                    .w_full()
                    .text_center()
            }))
    }

    /// The middle of the sheet for each state: the code and the way to its page while it is
    /// out, placeholders while Microsoft is asked, the phase while the sign-in goes on, and the
    /// dead code with what went wrong after a failure, with Microsoft's button to start again.
    fn owner_body(
        &self,
        body: Div,
        state: Shown<'_>,
        configured: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        match state {
            Shown::Code(uri, user_code) => {
                let has_private = microsoft::has_private_window();
                body.child(code::enter_at(short_link(uri)))
                    .child(code::chip(code::Chip::Live(user_code)))
                    .child(open_menu::split(uri, has_private, cx))
                    .children((!has_private).then(|| {
                        said(
                            tr("Open this link in a private window to pick another account."),
                            crate::tokens::LABEL,
                            palette().muted,
                        )
                        .w_full()
                        .text_center()
                    }))
                    .child(status::waiting(tr(
                        "Waiting for Microsoft… the window goes on by itself.",
                    )))
            }
            Shown::Asking => body
                .child(code::enter_at(short_link(code::USUAL_PAGE)))
                .child(code::chip(code::Chip::Waiting))
                .child(status::waiting(tr("Asking Microsoft…"))),
            Shown::Working(what) => body
                .children(code::last().map(|old| code::chip(code::Chip::Used(old))))
                .child(status::waiting(tr(what))),
            Shown::Error(e) => body
                .children(
                    code::last()
                        .filter(|_| configured)
                        .map(|old| code::chip(code::Chip::Dead(old))),
                )
                .child(status::notice(e))
                .children(configured.then(|| self.owner_sign_in_button(cx))),
            Shown::Idle => body.child(self.owner_sign_in_button(cx)),
        }
    }

    /// Microsoft's own button, as Microsoft publishes it (`microsoft`): starts the sign-in again.
    fn owner_sign_in_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        microsoft::sign_in_button("owner-sign-in", &self.theme)
            .w_full()
            .justify_center()
            .tab_index(0)
            .seen()
            .focus_visible(|s| s.shadow(crate::widgets::focus::focus_ring(palette().focus)))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.sign_in_from_screen();
                cx.notify();
            }))
    }

    /// The foot under a hairline: Use a different account at the left while a code is out, the
    /// way out at the right (Cancel while a sign-in runs, Not now otherwise).
    fn owner_foot(&self, state: Shown<'_>, cx: &mut Context<Self>) -> Div {
        let other = match state {
            Shown::Code(uri, _) => {
                let uri = uri.to_string();
                Some(
                    button(
                        "owner-other",
                        tr("Use a different account"),
                        Look::new(Style::Ghost, Size::Medium).icon("user-multiple-02"),
                    )
                    .on_click(move |_, _, cx| microsoft::use_different_account(&uri, cx)),
                )
            }
            _ => None,
        };
        let running = matches!(state, Shown::Asking | Shown::Code(..) | Shown::Working(_));
        let later = secondary(
            "owner-later",
            if running { tr("Cancel") } else { tr("Not now") },
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.close_owner_screen();
            cx.notify();
        }));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .pl(px(22.))
            .pr(px(20.))
            .py(px(14.))
            .border_t_1()
            .border_color(rgb(palette().divider))
            .child(div().flex().flex_wrap().gap(px(8.)).children(other))
            .child(later)
    }
}

/// A paragraph of the sheet at `size` in `color`.
fn said(text: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .text_color(rgb(color))
        .child(text.into())
}

/// What the sheet shows of the sign-in.
#[derive(Clone, Copy)]
enum Shown<'a> {
    Idle,
    /// Microsoft is asked for a code.
    Asking,
    /// What the sign-in is doing after the code was entered.
    Working(&'static str),
    /// The page and the code to enter there.
    Code(&'a str, &'a str),
    Error(&'a str),
}

/// `https://www.microsoft.com/link` as `microsoft.com/link`.
fn short_link(uri: &str) -> &str {
    let uri = uri
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    uri.strip_prefix("www.").unwrap_or(uri)
}

#[cfg(test)]
mod tests;
