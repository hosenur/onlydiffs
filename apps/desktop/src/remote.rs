//! Opening a repository on an SSH host, and answering what ssh asks on the way there.

use onlydiffs_core::contract::SshHostEntry;
use rune::TextEdit;

use crate::{OpenRequest, State, review, ssh};

/// The New Remote Host dialog while it's open.
pub struct AddHost {
    pub address: TextEdit,
    pub error: Option<String>,
}

impl State {
    pub fn open_add_host(&mut self) {
        self.add_host = Some(AddHost { address: TextEdit::new(""), error: None });
    }

    pub fn close_add_host(&mut self) {
        self.add_host = None;
        if let Some(dialog) = self.new_project.as_mut() {
            dialog.awaiting_host = None;
        }
    }

    /// Saves the address typed in the dialog as a host, with any options it carried, and
    /// closes the dialog. It doesn't connect.
    pub fn add_host(&mut self) {
        let Some(add) = self.add_host.as_mut() else { return };
        let command = match ssh::target::parse_ssh_command(&add.address.text) {
            Ok(command) => command,
            Err(error) => {
                add.error = Some(error.message().to_owned());
                return;
            }
        };
        let entry = self
            .settings
            .remember_host(SshHostEntry { alias: command.destination, args: command.args })
            .clone();
        ssh::hosts().set_args(&entry.alias, entry.args);
        self.save_settings();
        self.add_host = None;
        self.host_added(&entry.alias);
    }

    /// The picker's Open on host: dials the host (or reuses its connection), finds the
    /// repository at or above the path there, and opens it as a project on that host.
    pub fn open_remote(&mut self) {
        let command = match ssh::target::parse_ssh_command(&self.remote_host.text) {
            Ok(command) => command,
            Err(error) => {
                self.error = Some(error.message().to_owned());
                return;
            }
        };
        let path = self.remote_path.text.trim().to_owned();
        if path.is_empty() {
            self.error = Some("Enter a path on the host, like ~/code/app.".into());
            return;
        }
        let entry = self
            .settings
            .remember_host(SshHostEntry { alias: command.destination, args: command.args })
            .clone();
        ssh::hosts().set_args(&entry.alias, entry.args);
        self.save_settings();
        self.request(OpenRequest::Remote { host: entry.alias, path });
    }

    /// Puts a remembered host in the picker's host field.
    pub fn use_host(&mut self, alias: &str) {
        self.remote_host = TextEdit::new(alias);
    }

    /// Hands ssh what was typed for the prompt on screen.
    pub fn answer_ssh_prompt(&mut self) {
        if let Some(prompt) = self.ssh_prompt.take() {
            let answer = std::mem::replace(&mut self.ssh_answer, TextEdit::new(""));
            ssh::hosts().answer(prompt.id, Some(answer.text.to_string()));
        }
    }

    /// Cancels the prompt on screen, which ssh takes as a refusal.
    pub fn cancel_ssh_prompt(&mut self) {
        if let Some(prompt) = self.ssh_prompt.take() {
            self.ssh_answer = TextEdit::new("");
            ssh::hosts().answer(prompt.id, None);
        }
    }

    /// Records the key on screen in `known_hosts`, then opens what was being opened.
    pub fn trust_host_key(&mut self) {
        if let Some(ask) = self.host_key.take() {
            self.request(OpenRequest::Trust { host: ask.host, key: ask.key, then: Box::new(ask.retry) });
        }
    }

    pub fn reject_host_key(&mut self) {
        self.host_key = None;
    }

    /// Closes the connection to `alias`. The next thing that needs the host dials it again.
    pub fn disconnect_host(&mut self, alias: &str) {
        let alias = alias.to_owned();
        review::runtime().spawn(async move { ssh::hosts().disconnect(&alias).await });
    }

    /// Forgets `alias` and the options it was added with. Its projects stay.
    pub fn forget_host(&mut self, alias: &str) {
        self.settings.ssh_hosts.retain(|host| host.alias != alias);
        ssh::hosts().set_args(alias, Vec::new());
        self.save_settings();
        self.disconnect_host(alias);
    }

    pub fn save_settings(&mut self) {
        if let Some(path) = &self.settings_path
            && let Err(error) = self.settings.save(path)
        {
            self.error = Some(format!("Couldn't save settings: {error}"));
        }
    }

    /// Takes what changed about hosts since the last poll; true when the window should
    /// draw again.
    pub fn poll_hosts(&mut self) -> bool {
        let revision = ssh::hosts().revision();
        if revision == self.hosts_seen {
            return false;
        }
        self.hosts_seen = revision;
        let prompt = ssh::hosts().prompt();
        if prompt.as_ref().map(|prompt| prompt.id) != self.ssh_prompt.as_ref().map(|prompt| prompt.id) {
            self.ssh_answer = TextEdit::new("");
        }
        self.ssh_prompt = prompt;
        true
    }
}
