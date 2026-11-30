//! "Sign out {name}?": the question before an account is removed, from the chip's menu and from
//! Settings › Account.

use super::*;
use crate::widgets::button::{danger, secondary};

impl Launcher {
    /// Asks before signing `uuid` out of this launcher.
    pub(crate) fn ask_to_sign_out(&mut self, uuid: &str) {
        if self.account_locked() {
            self.say_account_locked();
            return;
        }
        self.account_menu.signing_out = Some(uuid.to_owned());
        self.open_sheet(Sheet::SignOut);
    }

    fn confirm_sign_out(&mut self) {
        let uuid = self.account_menu.signing_out.take();
        self.close_sheet();
        if let Some(uuid) = uuid {
            self.remove_account(&uuid);
        }
    }

    fn cancel_sign_out(&mut self) {
        self.account_menu.signing_out = None;
        self.close_sheet();
    }

    /// The dialog, or nothing when the account is gone.
    pub(crate) fn sign_out_sheet(&mut self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let uuid = self.account_menu.signing_out.as_deref()?;
        let name = self
            .accounts
            .accounts
            .iter()
            .find(|a| a.uuid == uuid)?
            .name
            .clone();
        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(crate::sheets::title(trf(
                "Sign out {name}?",
                &[("name", &name)],
            )))
            .child(div().text_color(rgb(palette().muted)).child(trf(
                "You'll need to sign in with Microsoft again to play as {name}.",
                &[("name", &name)],
            )))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        secondary("sign-out-cancel", tr("Cancel")).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.cancel_sign_out();
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        danger("sign-out-confirm", tr("Sign out")).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.confirm_sign_out();
                                cx.notify();
                            },
                        )),
                    ),
            );
        Some(crate::sheets::frame("sign-out", 440., body, cx))
    }
}
