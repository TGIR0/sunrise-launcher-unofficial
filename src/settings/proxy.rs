//! Saving the Proxy field of Settings.
use super::*;

impl Launcher {
    /// Keeps the Proxy field in `settings.json`, and tells the parts that build their own agents
    /// (`sunrise-port-pack`) which proxy to use. An address that can't be used is not saved: the
    /// box keeps it and says why, and the proxy in use stays the one before.
    pub(crate) fn save_proxy(&mut self) {
        let value = self.proxy_input.text().trim().to_owned();
        if let Some(why) = sunrise_launcher::proxy::refuse(&value) {
            self.ui.settings.proxy_error = Some(why);
            return;
        }
        self.ui.settings.proxy_error = None;
        self.settings.proxy = (!value.is_empty()).then_some(value);
        self.save_settings();
        sunrise_launcher::proxy::announce(self.settings.proxy.clone());
    }
}
