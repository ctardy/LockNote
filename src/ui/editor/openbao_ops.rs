// Tools > Sync with OpenBao...: the window side of `openbao_flow`.
// Part of the EditorForm implementation.

#[allow(unused_imports)]
use super::*;

use super::openbao_flow::{DialogResult, OpenBaoSteps};
use crate::features::openbao::{SyncConfig, VAULT_CATEGORY};
use crate::features::vault::categories::CategoryError;
use crate::features::vault::SecretEntry;

impl EditorForm {
    /// Tools > Sync with OpenBao...: dialog, preview, import (openbao_flow).
    pub(super) fn on_openbao_sync(&self) {
        let epoch = self.lock_epoch();
        let outcome = super::openbao_flow::run(&mut FormOpenBaoSteps { form: self }, epoch);
        eprintln!("INFO openbao: sync ended outcome={:?}", outcome);
    }
}

/// `OpenBaoSteps` on the real window.
pub(super) struct FormOpenBaoSteps<'a> {
    pub(super) form: &'a EditorForm,
}

impl OpenBaoSteps for FormOpenBaoSteps<'_> {
    fn stored(&self) -> (SyncConfig, Zeroizing<String>) {
        // Copied out: no borrow of the settings across the dialog.
        let s = self.form.settings.borrow();
        let config = SyncConfig { url: s.openbao_url.clone(), mount: s.openbao_mount.clone(), path: s.openbao_path.clone() };
        let token = Zeroizing::new(s.openbao_token.clone());
        drop(s);
        (config, token)
    }

    fn show_dialog(&mut self, config: &SyncConfig, stored_token: &Zeroizing<String>) -> Option<DialogResult> {
        let fetched = crate::ui::dialogs::openbao_sync::OpenBaoSyncDialog::show(config, stored_token)?;
        let crate::ui::dialogs::openbao_sync::Fetched { config, token, remember, report } = fetched;
        Some(DialogResult { config, token, remember, report })
    }

    fn still_valid(&self, epoch: u64) -> bool {
        self.form.still_valid(epoch)
    }

    fn secrets(&self) -> Vec<SecretEntry> {
        self.form.vault_panel.get_secrets()
    }

    fn find_category(&self) -> Result<Option<String>, CategoryError> {
        // Same rule as the category dialogs and the SSH keys: a category
        // matching "OpenBao" for the user's locale is reused.
        let same = crate::ui::vault_panel::same_category_name;
        for c in self.form.vault_categories() {
            if same(&c, VAULT_CATEGORY)? {
                return Ok(Some(c));
            }
        }
        Ok(None)
    }

    fn create_category(&mut self) -> Result<String, CategoryError> {
        let mut list = self.form.vault_categories();
        let same = crate::ui::vault_panel::same_category_name;
        let name = crate::features::vault::categories::add(&mut list, VAULT_CATEGORY, &same)?;
        self.form.apply_vault_categories(list);
        Ok(name)
    }

    fn category_error(&mut self, e: &CategoryError) {
        self.form.show_vault_category_error(e);
    }

    fn confirm(&mut self, text: &str) -> bool {
        let title = t("openbao.title");
        self.form.confirm(&nwg::MessageParams {
            title: &title,
            content: text,
            buttons: nwg::MessageButtons::YesNo,
            icons: nwg::MessageIcons::Question,
        })
    }

    fn set_secrets(&mut self, secrets: Vec<SecretEntry>) {
        self.form.vault_panel.set_secrets(secrets);
        self.form.clear_vault_search();
        self.form.refresh_vault_tree(None);
        self.form.mark_modified();
    }

    fn store_settings(&mut self, config: &SyncConfig, token: Option<&str>) {
        {
            let mut s = self.form.settings.borrow_mut();
            s.openbao_url = config.url.clone();
            s.openbao_mount = config.mount.clone();
            s.openbao_path = config.path.clone();
            // The previous token is wiped in place, never freed as it stands.
            zeroize::Zeroize::zeroize(&mut s.openbao_token);
            if let Some(token) = token {
                s.openbao_token.push_str(token);
            }
        }
        self.form.mark_modified();
    }

    fn inform(&mut self, text: &str) {
        self.form.inform(&t("openbao.title"), text);
    }
}
