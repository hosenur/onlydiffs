//! The New Project dialog: a title, and the Git folders the project is made of, each on
//! this machine or on a saved SSH host.

use rune::{FileDialogOptions, PopupItem, PopupMenu, TextEdit};

use crate::review::Place;
use crate::{OpenRequest, State, review};

/// The New Project dialog while it's open.
pub struct NewProject {
    pub title: TextEdit,
    /// One row per folder; there's always at least one.
    pub folders: Vec<FolderField>,
    pub error: Option<String>,
    /// The row that asked for a new host, which gets it once New Remote Host adds it.
    pub awaiting_host: Option<usize>,
}

/// A folder row: which machine, and the path there.
pub struct FolderField {
    /// The saved host's alias; `None` for this Mac.
    pub host: Option<String>,
    pub path: TextEdit,
}

impl FolderField {
    pub fn new(host: Option<String>, path: &str) -> Self {
        Self { host, path: TextEdit::new(path) }
    }
}

/// The menu item that opens New Remote Host from a folder row.
const NEW_HOST: &str = "new-host";
/// The menu item for this Mac; hosts use their alias.
const THIS_MAC: &str = "this-mac";

impl State {
    pub fn open_new_project(&mut self) {
        self.new_project = Some(NewProject {
            title: TextEdit::new(""),
            folders: vec![FolderField::new(None, "")],
            error: None,
            awaiting_host: None,
        });
    }

    pub fn close_new_project(&mut self) {
        self.new_project = None;
    }

    pub fn add_project_folder(&mut self) {
        if let Some(dialog) = self.new_project.as_mut() {
            // A new row starts on the machine of the one above it.
            let host = dialog.folders.last().and_then(|folder| folder.host.clone());
            dialog.folders.push(FolderField::new(host, ""));
        }
    }

    pub fn remove_project_folder(&mut self, index: usize) {
        if let Some(dialog) = self.new_project.as_mut()
            && dialog.folders.len() > 1
            && index < dialog.folders.len()
        {
            dialog.folders.remove(index);
        }
    }

    /// Fills folder `index` from the system's folder picker. Picking several fills that field
    /// with the first and adds the rest as new ones.
    pub fn choose_project_folder(&mut self, index: usize, tx: &mut rune::Tx) {
        tx.open_files(
            FileDialogOptions {
                title: "Choose a Git folder for the project".into(),
                allow_directories: true,
                ..Default::default()
            },
            move |state: &mut Self, answer, _| {
                let Some(dialog) = state.new_project.as_mut() else { return };
                match answer {
                    Ok(Some(paths)) => {
                        let mut paths = paths.into_iter().map(|path| path.to_string_lossy().into_owned());
                        if let Some(first) = paths.next() {
                            match dialog.folders.get_mut(index) {
                                Some(field) => *field = FolderField::new(None, &first),
                                None => dialog.folders.push(FolderField::new(None, &first)),
                            }
                        }
                        dialog.folders.extend(paths.map(|path| FolderField::new(None, &path)));
                        dialog.error = None;
                    }
                    Ok(None) => {}
                    Err(error) => dialog.error = Some(error.to_string()),
                }
            },
        );
    }

    /// The machine menu under folder row `index`: this Mac, every saved host, and a way to add
    /// one.
    pub fn choose_folder_machine(&mut self, index: usize, tx: &mut rune::Tx) {
        let Some(dialog) = self.new_project.as_ref() else { return };
        let current = dialog.folders.get(index).and_then(|folder| folder.host.clone());
        let menu = PopupMenu::new()
            .item(PopupItem::new(THIS_MAC, "This Mac").checked(current.is_none()))
            .separator()
            .items(self.settings.ssh_hosts.iter().map(|host| {
                PopupItem::new(host.alias.clone(), host.alias.clone()).checked(current.as_deref() == Some(&host.alias))
            }))
            .separator()
            .item(PopupItem::new(NEW_HOST, "New Remote Host…"));
        tx.popup_menu(menu, format!("new-project-machine/{index}"), move |s: &mut State, picked, _| {
            match picked {
                Some(NEW_HOST) => {
                    if let Some(dialog) = s.new_project.as_mut() {
                        dialog.awaiting_host = Some(index);
                    }
                    s.open_add_host();
                }
                Some(id) => s.set_folder_machine(index, (id != THIS_MAC).then(|| id.to_owned())),
                None => {}
            }
        });
    }

    pub fn set_folder_machine(&mut self, index: usize, host: Option<String>) {
        if let Some(folder) = self.new_project.as_mut().and_then(|dialog| dialog.folders.get_mut(index)) {
            folder.host = host;
        }
    }

    /// New Remote Host saved `alias`: the folder row that asked for it moves there.
    pub fn host_added(&mut self, alias: &str) {
        if let Some(index) = self.new_project.as_mut().and_then(|dialog| dialog.awaiting_host.take()) {
            self.set_folder_machine(index, Some(alias.to_owned()));
        }
    }

    /// Checks the folders on this Mac are in Git repositories, then creates the project and
    /// opens it. A host's folders are checked once it connects, while the project opens.
    /// Blank rows are skipped; an empty title takes the first folder's name.
    pub fn create_project(&mut self) {
        let Some(dialog) = self.new_project.as_mut() else { return };
        let folders: Vec<Place> = dialog
            .folders
            .iter()
            .map(|folder| Place { host: folder.host.clone(), root: folder.path.text.trim().to_owned() })
            .filter(|folder| !folder.root.is_empty())
            .collect();
        if folders.is_empty() {
            dialog.error = Some("Add a folder for the project.".into());
            return;
        }
        for folder in folders.iter().filter(|folder| folder.host.is_none()) {
            if let Err(error) = review::resolve(&folder.root) {
                dialog.error = Some(error);
                return;
            }
        }
        let name = dialog.title.text.trim().to_owned();
        self.new_project = None;
        self.request(OpenRequest::Create { name, folders });
    }
}
