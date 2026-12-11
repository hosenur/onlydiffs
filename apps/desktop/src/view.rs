use onlydiffs_core::contract::{ChangeStatus, FileChange};
use rune::color::hex;
use rune::tok::type_;
use rune::{
    Color, Curve, Cx, Easing, El, GrowthSpec, ScrollSpec, TextStyle, Transition, col, el, icon, rich, row,
    text, text_input,
};

use crate::State;
use crate::agents::{LineReference, SessionChoice};
use crate::engine::{Line, RowKind, SplitRow};
use crate::projects::folder_name;
use crate::review::{Patch, Text};

pub const TOOLBAR_HEIGHT: f32 = rune_kit::shell::TOOLBAR_HEIGHT;
const CONTROL_HEIGHT: f32 = 24.0;
const ROW_HEIGHT: f32 = 19.0;
const FILE_ROW_HEIGHT: f32 = 23.0;
const PROJECT_BAR_HEIGHT: f32 = 34.0;
/// How many projects the home page lists; the rest are a ⌘K away.
const RECENT_PROJECTS: usize = 5;
const PANEL_RADIUS: f32 = 8.0;
const PANEL_INSET: f32 = 6.0;
const SMALL: TextStyle = TextStyle::new(11.0, 500.0);
const CODE: TextStyle = TextStyle::new(12.0, 400.0).mono();

#[derive(Clone, Copy)]
struct Palette {
    base: Color,
    surface: Color,
    border: Color,
    input: Color,
    selected: Color,
    hover: Color,
    text: Color,
    muted: Color,
    accent: Color,
    accent_hover: Color,
    on_accent: Color,
    selection: Color,
    added: Color,
    added_bg: Color,
    removed: Color,
    removed_bg: Color,
    focus: Color,
    theme: &'static crate::themes::Theme,
}

impl Palette {
    fn for_theme(theme: &'static crate::themes::Theme) -> Self {
        let color = |value: &str| hex(value).unwrap_or(Color::WHITE);
        let accent = color(&theme.accent);
        Self {
            base: color(&theme.base),
            surface: color(&theme.surface),
            border: color(&theme.border),
            input: color(&theme.input),
            selected: color(&theme.selected),
            hover: color(&theme.hover),
            text: color(&theme.text),
            muted: color(&theme.muted),
            accent,
            accent_hover: color(&theme.accent_hover),
            on_accent: color(&theme.on_accent),
            selection: color(&theme.selection),
            added: color(&theme.added),
            added_bg: color(&theme.added_bg),
            removed: color(&theme.removed),
            removed_bg: color(&theme.removed_bg),
            focus: Color { a: 0.33, ..accent },
            theme,
        }
    }
}

enum ButtonStyle {
    Selected,
    Plain,
}

fn button(
    key: &str,
    label: &str,
    style: ButtonStyle,
    p: Palette,
    press: impl Fn(&mut State) + 'static,
) -> El {
    let (fill, hover, text_color) = match style {
        ButtonStyle::Selected => (p.selected, p.hover, p.accent),
        ButtonStyle::Plain => (p.surface, p.hover, p.text),
    };
    el().key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(8.0)
        .center()
        .radius(4.0)
        .fill(fill)
        .hover(hover)
        .child(text(label).font(SMALL).color(text_color))
        .on_press(press)
}

fn label(value: impl Into<String>, color: Color) -> El {
    text(value).font(SMALL).color(color)
}

fn path_input(s: &State, p: Palette) -> El {
    text_input(&s.path, CODE)
        .key("repo-path")
        .label("Repository path")
        .placeholder("/path/to/repository", p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .px(7.0)
        .py(4.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(|s: &mut State| &mut s.path)
        .on_submit(|s: &mut State, _| s.open())
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let p = Palette::for_theme(crate::themes::find(s.settings.theme.as_deref()));
    el().key("root")
        .w_full()
        .h_full()
        .child(screen(s, cx, p))
        .children(s.palette.as_ref().map(|open| command_palette(s, open, p)))
        .children(s.commit_dialog.as_ref().map(|dialog| commit_dialog(s, dialog, p)))
        .children(s.host_key.as_ref().map(|ask| host_key_dialog(ask, p)))
        .children(s.ssh_prompt.as_ref().map(|prompt| ssh_prompt_dialog(s, prompt, p)))
        .children(s.new_project.as_ref().map(|dialog| new_project_dialog(dialog, p)))
        .children(s.confirm_skips.as_ref().map(|confirm| confirm_skips_dialog(confirm, p)))
        // After New Project, which can open it on top of itself.
        .children(s.add_host.as_ref().map(|add| add_host_dialog(add, p)))
}

/// A one-line text field in the app's style.
fn field(
    edit: &rune::TextEdit,
    key: &str,
    name: &str,
    placeholder: &str,
    p: Palette,
    on_edit: fn(&mut State) -> &mut rune::TextEdit,
) -> El {
    text_input(edit, CODE)
        .key(key)
        .label(name)
        .placeholder(placeholder, p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .px(7.0)
        .py(4.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(on_edit)
}

/// A dialog over the dimmed window: a title, an optional line of explanation, a body, and
/// buttons along the bottom right. Escape and a press outside call `close`; focus stays
/// inside while it's open. The panel is keyed `key`, the dimmed window `{key}-scrim`.
struct Modal {
    key: String,
    title: String,
    close: fn(&mut State),
    width: f32,
    note: Option<String>,
    body: Vec<El>,
    actions: Vec<El>,
}

impl Modal {
    fn new(key: &str, title: impl Into<String>, close: fn(&mut State)) -> Self {
        Self { key: key.into(), title: title.into(), close, width: 420.0, note: None, body: Vec::new(), actions: Vec::new() }
    }

    fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Muted text under the title, wrapped to the panel.
    fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    fn child(mut self, child: El) -> Self {
        self.body.push(child);
        self
    }

    fn children(mut self, children: impl IntoIterator<Item = El>) -> Self {
        self.body.extend(children);
        self
    }

    /// A button in the bottom row; the main one goes last.
    fn action(mut self, action: El) -> Self {
        self.actions.push(action);
        self
    }

    fn build(self, p: Palette) -> El {
        let panel = col()
            .key(self.key.clone())
            .role("dialog")
            .label(self.title.clone())
            .w(self.width)
            .px(14.0)
            .py(14.0)
            .gap(10.0)
            .radius(PANEL_RADIUS)
            .fill(p.surface)
            .border(1.0, p.border)
            .modal(true, self.close)
            .child(text(self.title).font(type_::LABEL).color(p.text))
            .children(self.note.map(|note| label(note, p.muted).wrap()))
            .children(self.body)
            .children((!self.actions.is_empty()).then(|| {
                row().w_full().gap(6.0).center_y().child(el().grow(1.0)).children(self.actions)
            }));
        scrim(&format!("{}-scrim", self.key), panel)
    }
}

/// New Project: a title, then one or more Git folders, each typed or chosen.
fn new_project_dialog(dialog: &crate::new_project::NewProject, p: Palette) -> El {
    let title = text_input(&dialog.title, type_::LABEL)
        .key("new-project-title")
        .label("Title")
        .placeholder("Defaults to the first folder's name", p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .autofocus()
        .single_line()
        .w_full()
        .px(8.0)
        .py(5.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(|s: &mut State| &mut s.new_project.as_mut().expect("the dialog is open").title)
        .on_submit(|s: &mut State, _| s.create_project());
    let several = dialog.folders.len() > 1;
    let folders = dialog.folders.iter().enumerate().map(|(index, folder)| {
        let local = folder.host.is_none();
        let machine = row()
            .key(format!("new-project-machine/{index}"))
            .role("button")
            .label(format!("Machine for folder {}", index + 1))
            .focusable(true)
            .press_on_return()
            .focus_ring(1.0, 1.0, p.accent)
            .h(CONTROL_HEIGHT)
            .w(112.0)
            .px(8.0)
            .gap(6.0)
            .radius(4.0)
            .center_y()
            .fill(p.input)
            .hover(p.hover)
            .child(icon(if local { &crate::icons::LAPTOP } else { &crate::icons::SERVER }, 12.0).color(p.muted))
            .child(
                text(folder.host.clone().unwrap_or_else(|| "This Mac".into()))
                    .font(SMALL)
                    .color(p.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(icon(&crate::icons::CHEVRON_DOWN, 10.0).color(p.muted))
            .on_press_tx(move |s: &mut State, tx| s.choose_folder_machine(index, tx));
        let field = text_input(&folder.path, CODE)
            .key(format!("new-project-folder/{index}"))
            .label(format!("Folder {}", index + 1))
            .placeholder(if local { "/path/to/repository" } else { "~/code/app" }, p.muted)
            .color(p.text)
            .caret(p.text, p.selection)
            .focus_ring(1.0, 1.0, p.accent)
            .single_line()
            .grow(1.0)
            .min_w(0.0)
            .px(8.0)
            .py(5.0)
            .radius(4.0)
            .fill(p.input)
            .on_edit(move |s: &mut State| &mut s.new_project.as_mut().expect("the dialog is open").folders[index].path)
            .on_submit(|s: &mut State, _| s.create_project());
        let choose = el()
            .key(format!("new-project-choose/{index}"))
            .role("button")
            .focusable(true)
            .press_on_return()
            .focus_ring(1.0, 1.0, p.accent)
            .h(CONTROL_HEIGHT)
            .px(8.0)
            .radius(4.0)
            .center()
            .fill(p.input)
            .hover(p.hover)
            .child(text("Choose…").font(SMALL).color(p.text))
            .on_press_tx(move |s: &mut State, tx| s.choose_project_folder(index, tx));
        let remove = el()
            .key(format!("new-project-remove/{index}"))
            .role("button")
            .label(format!("Remove folder {}", index + 1))
            .focusable(true)
            .press_on_return()
            .focus_ring(1.0, 1.0, p.accent)
            .w(CONTROL_HEIGHT)
            .h(CONTROL_HEIGHT)
            .radius(4.0)
            .center()
            .hover(p.hover)
            .child(icon(&crate::icons::XMARK, 12.0).color(p.muted))
            .on_press(move |s: &mut State| s.remove_project_folder(index));
        row()
            .w_full()
            .gap(5.0)
            .center_y()
            .child(machine)
            .child(field)
            // The system's folder picker only sees this Mac.
            .children(local.then_some(choose))
            .children(several.then_some(remove))
    });
    let add_folder = row()
        .key("new-project-add-folder")
        .role("button")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(6.0)
        .gap(6.0)
        .radius(4.0)
        .center_y()
        .hover(p.hover)
        .child(icon(&crate::icons::PLUS, 12.0).color(p.accent))
        .child(label("Add another folder", p.accent))
        .on_press(State::add_project_folder);
    Modal::new("new-project-dialog", "New Project", State::close_new_project)
        .width(560.0)
        .child(col().w_full().gap(4.0).child(label("Title", p.muted)).child(title))
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(label(if several { "Folders" } else { "Folder" }, p.muted))
                .children(folders)
                .child(row().child(add_folder)),
        )
        .children(dialog.error.clone().map(|error| label(error, p.removed).key("new-project-error").wrap()))
        .action(button("new-project-cancel", "Cancel", ButtonStyle::Plain, p, State::close_new_project))
        .action(primary("new-project-create", "Create", p, State::create_project))
        .build(p)
}

/// New Remote Host: the address to save, as an alias or the ssh command used to reach it.
/// The files the model would leave out of the review, for the user to confirm: each can be
/// kept for review, and Ignore confirms the list without staging anything.
fn confirm_skips_dialog(confirm: &crate::skip::Confirm, p: Palette) -> El {
    let count = confirm.files.len();
    let kept = confirm.keep.len();
    let rows = confirm.files.iter().map(|(path, verdict)| {
        let keep = confirm.keep.contains(path);
        let toggled = path.clone();
        row()
            .key(format!("confirm-skip/{path}"))
            .w_full()
            .py(5.0)
            .gap(10.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
            .child(icon(crate::file_icon::for_path(path, p.theme.dark), 16.0).a11y_hidden())
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(
                        text(path.clone())
                            .font(SMALL.mono())
                            .color(if keep { p.text } else { p.muted })
                            .w_full()
                            .truncate_middle(),
                    )
                    .child(label(format!("{} · score {}", verdict.reason, verdict.score), p.muted).truncate()),
            )
            .child(
                el().key(format!("confirm-skip-keep/{path}"))
                    .role("checkbox")
                    .label(format!("Don't ignore {path}"))
                    .checked(keep)
                    .focusable(true)
                    .press_on_return()
                    .focus_ring(1.0, 1.0, p.accent)
                    .h(CONTROL_HEIGHT)
                    .px(8.0)
                    .radius(4.0)
                    .center()
                    .fill(if keep { p.selected } else { p.surface })
                    .border(1.0, if keep { p.accent } else { p.border })
                    .hover(p.hover)
                    .child(label(if keep { "Reviewing" } else { "Don't ignore" }, if keep { p.accent } else { p.text }))
                    .on_press(move |s: &mut State| s.toggle_keep(&toggled)),
            )
    });
    let files = if count == 1 { "file" } else { "files" };
    let (title, note, accept) = if confirm.ignored {
        (
            format!("{count} ignored {files}"),
            "Left out of the review at your word. Bring any back with Don't ignore.",
            if kept == 0 { "Done".to_owned() } else { format!("Review {kept} again") },
        )
    } else {
        (
            format!("{count} {files} likely {} no review", if count == 1 { "needs" } else { "need" }),
            "Ignore hides these changes from review without staging them. They return if edited again.",
            if kept == 0 { format!("Ignore {count}") } else { format!("Ignore {}, review {kept}", count - kept) },
        )
    };
    Modal::new("confirm-skips", title, State::later_skips)
    .width(620.0)
    .note(note)
    .child(col().key("confirm-skips-list").w_full().max_h(360.0).scroll(ScrollSpec::default()).children(rows))
    .action(button("confirm-skips-later", if confirm.ignored { "Cancel" } else { "Later" }, ButtonStyle::Plain, p, State::later_skips))
    .action(primary("confirm-skips-accept", &accept, p, State::accept_skips))
    .build(p)
}

fn add_host_dialog(add: &crate::remote::AddHost, p: Palette) -> El {
    let input = text_input(&add.address, CODE)
        .key("add-host-address")
        .label("Address")
        .placeholder("build-box, or ssh me@10.0.0.4 -p 2222", p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .autofocus()
        .single_line()
        .w_full()
        .px(8.0)
        .py(5.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(|s: &mut State| &mut s.add_host.as_mut().expect("the dialog is open").address)
        .on_submit(|s: &mut State, _| s.add_host());
    Modal::new("add-host-dialog", "New Remote Host", State::close_add_host)
        .note("An alias from ~/.ssh/config, or the ssh command you use to reach it. Options like a port or a key are kept.")
        .child(input)
        .children(add.error.clone().map(|error| label(error, p.removed).key("add-host-error").wrap()))
        .action(button("add-host-cancel", "Cancel", ButtonStyle::Plain, p, State::close_add_host))
        .action(primary("add-host-confirm", "Add", p, State::add_host))
        .build(p)
}

/// The window dimmed behind a dialog.
/// A dialog's dimmed backdrop, with the panel on it. Both fade in and out; the panel also
/// grows from just under its size, staying centred, so it arrives rather than appears. Under
/// Reduce Motion it's a short crossfade.
fn scrim(key: &str, panel: El) -> El {
    let enter = || Curve::tween(0.20, Easing::EASE_OUT);
    let leave = || Curve::tween(0.15, Easing::EASE_IN);
    let panel = panel.transition(Transition::scale(0.97)).transition_motion(enter(), leave());
    col()
        .key(key)
        .transition(Transition::opacity())
        .transition_motion(enter(), leave())
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .items_center()
        .pt(120.0)
        .fill(hex("#00000066").expect("a valid scrim colour"))
        .child(panel)
}

/// The forms the home page used to show: name and folders, a path, and a host. Not on the page
/// now; the New Project and New Remote Host buttons will open them.
#[allow(dead_code)]
fn project_form(s: &State, p: Palette) -> El {
    let browse = el()
        .key("choose-folders")
        .role("button")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(8.0)
        .radius(4.0)
        .center()
        .fill(p.accent)
        .hover(p.accent_hover)
        .child(label("Choose folders…", p.on_accent))
        .on_press_tx(State::choose_folders);
    col()
        .w_full()
        .gap(9.0)
        .child(row().w_full().gap(5.0).center_y().child(project_name_input(s, p)).child(browse))
        .child(
            row()
                .w_full()
                .gap(5.0)
                .center_y()
                .child(path_input(s, p))
                .child(button("open", "Open folder", ButtonStyle::Plain, p, State::open)),
        )
        .child(remote_controls(s, p))
}

/// A home-page action: an icon and its name. `press` is None while it does nothing yet.
fn icon_button(
    key: &str,
    glyph: &'static rune::Icon,
    name: &str,
    primary: bool,
    p: Palette,
    press: Option<fn(&mut State)>,
) -> El {
    let (fill, hover, color) =
        if primary { (p.accent, p.accent_hover, p.on_accent) } else { (p.surface, p.hover, p.text) };
    row()
        .key(key)
        .role("button")
        .label(name)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(12.0)
        .gap(7.0)
        .radius(4.0)
        .center()
        .fill(fill)
        .hover(hover)
        .child(icon(glyph, 14.0).color(color))
        .child(label(name, color))
        .on_press(move |s: &mut State| {
            if let Some(press) = press {
                press(s)
            }
        })
}

/// A dialog's main button.
fn primary(key: &str, name: &str, p: Palette, press: fn(&mut State)) -> El {
    el().key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(12.0)
        .radius(4.0)
        .center()
        .fill(p.accent)
        .hover(p.accent_hover)
        .child(label(name, p.on_accent))
        .on_press(press)
}

/// A first connection to a host: its key's fingerprint, to check before trusting it.
fn host_key_dialog(ask: &crate::HostKeyAsk, p: Palette) -> El {
    let panel = col()
        .key("host-key-dialog")
        .role("dialog")
        .label(format!("Trust {}?", ask.host))
        .w(460.0)
        .px(14.0)
        .py(14.0)
        .gap(10.0)
        .radius(PANEL_RADIUS)
        .fill(p.surface)
        .border(1.0, p.border)
        .modal(true, State::reject_host_key)
        .child(text(format!("Trust {}?", ask.host)).font(type_::LABEL).color(p.text))
        .child(
            label(
                format!(
                    "This Mac hasn't connected to {} before. Check that the fingerprint below is the one \
                     its administrator gave you; trusting it adds it to your known_hosts, as ssh would.",
                    ask.key.host
                ),
                p.muted,
            )
            .wrap(),
        )
        .child(
            col()
                .w_full()
                .gap(3.0)
                .px(8.0)
                .py(6.0)
                .radius(4.0)
                .fill(p.input)
                .child(label(ask.key.key_type.clone(), p.muted))
                .child(text(ask.key.fingerprint.clone()).key("host-key-fingerprint").font(CODE).color(p.text).wrap()),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(el().grow(1.0))
                .child(button("host-key-cancel", "Cancel", ButtonStyle::Plain, p, State::reject_host_key))
                .child(primary("host-key-trust", "Trust and connect", p, State::trust_host_key)),
        );
    scrim("host-key-scrim", panel)
}

/// Something ssh asks while it connects: a password, a passphrase, a confirmation.
fn ssh_prompt_dialog(s: &State, prompt: &crate::ssh::PromptView, p: Palette) -> El {
    let mut input = text_input(&s.ssh_answer, type_::LABEL)
        .key("ssh-answer")
        .label(prompt.text.clone())
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .autofocus()
        .single_line()
        .w_full()
        .px(8.0)
        .py(5.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(|s: &mut State| &mut s.ssh_answer)
        .on_submit(|s: &mut State, _| s.answer_ssh_prompt());
    if prompt.secret {
        input = input.secure();
    }
    let panel = col()
        .key("ssh-prompt-dialog")
        .role("dialog")
        .label(format!("{} asks", prompt.host))
        .w(420.0)
        .px(14.0)
        .py(14.0)
        .gap(10.0)
        .radius(PANEL_RADIUS)
        .fill(p.surface)
        .border(1.0, p.border)
        .modal(true, State::cancel_ssh_prompt)
        .child(text(format!("Connecting to {}", prompt.host)).font(type_::LABEL).color(p.text))
        .child(label(prompt.text.clone(), p.muted).key("ssh-prompt-text").wrap())
        .child(input)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(el().grow(1.0))
                .child(button("ssh-prompt-cancel", "Cancel", ButtonStyle::Plain, p, State::cancel_ssh_prompt))
                .child(primary("ssh-prompt-answer", "Continue", p, State::answer_ssh_prompt)),
        );
    scrim("ssh-prompt-scrim", panel)
}

fn screen(s: &State, cx: &mut Cx<State>, p: Palette) -> El {
    use rune_kit::shell::{SIDEBAR, SplitView};

    let [top, right, bottom, left] = cx.safe_area();
    let chrome = cx.chrome_insets();
    cx.caption_color(p.text);
    let repo = s.repo.as_ref().filter(|_| !s.home && !s.opening);
    let mut toolbar = row()
        .key("onlydiffs-toolbar")
        .h(TOOLBAR_HEIGHT)
        .pl(chrome.leading + 8.0)
        .pr(chrome.trailing + 6.0)
        .gap(5.0)
        .center_y()
        .fill(p.base)
        .window_drag()
        .child(home_button(s, p))
        .children(repo.map(|_| {
            let title = if s.sidebar.is_open() { "Hide files" } else { "Show files" };
            el().key("sidebar-toggle")
                .role("button")
                .label(title)
                .help(title)
                .expanded(s.sidebar.is_open())
                .focusable(true)
                .press_on_return()
                .focus_ring(1.0, 1.0, p.accent)
                .size(CONTROL_HEIGHT, CONTROL_HEIGHT)
                .center()
                .radius(4.0)
                .hover(p.hover)
                .child(icon(&SIDEBAR, 16.0).color(p.text).a11y_hidden())
                .on_press(|s: &mut State| s.sidebar.toggle())
        }))
        .child(el().grow(1.0));
    let settings_button = button(
        "settings",
        "Settings",
        if s.settings_open { ButtonStyle::Selected } else { ButtonStyle::Plain },
        p,
        |s| if s.settings_open { s.close_settings() } else { s.open_settings() },
    )
    .help("Settings  ⌘,");
    if let Some(repo) = repo {
        toolbar = toolbar
            .child(
                label(crate::review::display(s.host.as_deref(), &repo.repo_path), p.muted)
                    .grow(2.0)
                    .truncate_middle(),
            )
            .child(claude_status(s, p))
            .children(commit_note(s, p))
            .children((!repo.files.is_empty()).then(|| commit_button(s, p)))
            .child(button(
                "refresh",
                "Refresh",
                ButtonStyle::Plain,
                p,
                State::refresh,
            ));
    }
    toolbar = toolbar.children(update_status(s, p)).child(settings_button);

    let mut window = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .pt(top)
        .pr(right)
        .pb(bottom)
        .pl(left)
        .fill(p.base);
    // Opening a project or folder: the orb in place of whatever was there.
    if s.opening {
        return window.child(toolbar).child(
            col()
                .key("loading-repository")
                .role("status")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .gap(14.0)
                .child(crate::orb::orb(p.theme.dark))
                .child(label("Opening…", p.muted)),
        );
    }
    let error = || {
        s.error.as_ref().map(|error| {
            label(error.clone(), p.removed)
                .key("repository-error")
                .px(8.0)
                .py(2.0)
                .truncate()
        })
    };
    let Some(repo) = repo else {
        window = window.child(toolbar).children(error());
        if s.settings_open {
            return window.child(
                row()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .px(PANEL_INSET)
                    .pb(PANEL_INSET)
                    .child(settings_page(s, p)),
            );
        }
        // What's left under the toolbar and any status line, for the picker to centre in.
        let status_lines = usize::from(s.error.is_some());
        let height = cx.window_size().1 - top - bottom - TOOLBAR_HEIGHT - 20.0 * status_lines as f32;
        return window.child(project_picker(s, height, p));
    };
    let project = s.current_project();
    let repo_name = project.map_or_else(|| folder_name(&repo.repo_path), |project| &project.name);
    let sidebar = col()
        .key("sidebar")
        .h_full()
        .min_h(0.0)
        .fill(p.base)
        .child(
            col()
                .px(8.0)
                .pt(4.0)
                .pb(8.0)
                .gap(3.0)
                .child(
                    row()
                        .w_full()
                        .gap(5.0)
                        .center_y()
                        .child(
                            icon(&crate::icons::PROJECT, 14.0)
                                .color(p.text)
                                .a11y_hidden(),
                        )
                        .child(
                            text(repo_name)
                                .font(type_::TITLE)
                                .color(p.text)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(label(format!("{} changed", repo.files.len()), p.muted)),
                )
                .child(
                    row()
                        .w_full()
                        .gap(5.0)
                        .center_y()
                        .child(
                            icon(&crate::icons::BRANCH, 14.0)
                                .color(p.accent)
                                .a11y_hidden(),
                        )
                        .child(
                            text(repo.branch.clone())
                                .font(SMALL.mono())
                                .color(p.accent)
                                .grow(1.0)
                                .truncate(),
                        ),
                ),
        )
        .children(
            project
                .filter(|project| project.folders.len() > 1)
                .map(|project| {
                    let open = s.place();
                    let folders = project.folders.iter().map(|folder| {
                        let active = open.as_ref() == Some(folder);
                        let path = folder.display();
                        let folder = folder.clone();
                        row()
                            .key(format!("folder/{path}"))
                            .role("button")
                            .label(format!("Review folder {path}"))
                            .help(path.clone())
                            .checked(active)
                            .focusable(true)
                            .press_on_return()
                            .focus_ring(1.0, -1.0, p.accent)
                            .w_full()
                            .h(21.0)
                            .px(5.0)
                            .gap(5.0)
                            .radius(4.0)
                            .center_y()
                            .fill(if active { p.selected } else { p.base })
                            .hover(p.hover)
                            .child(
                                icon(crate::file_icon::folder(p.theme.dark), 14.0).a11y_hidden(),
                            )
                            .child(
                                label(
                                    match &folder.host {
                                        None => folder_name(&folder.root).to_owned(),
                                        Some(host) => format!("{} · {host}", folder_name(&folder.root)),
                                    },
                                    if active { p.accent } else { p.text },
                                )
                                    .grow(1.0)
                                    .truncate_middle(),
                            )
                            .on_press(move |s: &mut State| s.open_folder(&folder))
                    });
                    col()
                        .key("project-folders")
                        .w_full()
                        .px(3.0)
                        .pb(4.0)
                        .child(label("Folders", p.muted).px(5.0).py(2.0))
                        .child(
                            col()
                                .key("folder-list")
                                .w_full()
                                .max_h(106.0)
                                .scroll(ScrollSpec::default())
                                .children(folders),
                        )
                        .child(el().w_full().h(1.0).fill(p.border))
                }),
        )
        .child(review_tabs(s, repo.files.iter().filter(|file| file.staged).count(), p))
        .children((!s.show_staged).then(|| skipped_row(s, p)).flatten())
        .child(if s.tree.is_empty() && (!s.settings.show_all_files || s.show_staged) {
            let title = if s.show_staged {
                "Nothing staged"
            } else if repo.files.is_empty() {
                "No changed files"
            } else {
                "No files left to review"
            };
            let detail = if s.show_staged {
                "Accept a change to stage it here."
            } else if repo.files.is_empty() {
                "The working tree is clean."
            } else {
                "Ignored and staged changes are out of the review queue."
            };
            col()
                .key("file-tree-empty")
                .w_full()
                .px(8.0)
                .py(10.0)
                .gap(6.0)
                .child(label(title, p.text).wrap())
                .child(label(detail, p.muted).wrap())
                .children((!s.show_staged && !s.skips.is_empty()).then(|| {
                    button("open-ignored-files", "Ignored files…", ButtonStyle::Plain, p, State::open_ignored)
                }))
                .children((!s.show_staged).then(|| button("show-all-files", "Show all files", ButtonStyle::Plain, p, |s| {
                    s.set_show_all_files(true);
                })))
        } else {
            file_tree(s, p)
        });
    let file = s.main_file();
    let main = match file {
        Some(file) => review_panel(p)
            .child(
                pane_header(file.path.clone(), p)
                    .children(s.viewing.is_none().then(|| accept_button(s, file, p)))
                    .children((!s.panes.is_empty()).then(|| zoom_button(s, crate::panes::MAIN, p))),
            )
            .child(el().w_full().h(1.0).fill(p.border))
            .child(diff(s, Shown::Main(file), p))
            .children(s.composing.then(|| composer(s, p))),
        None => review_panel(p).child(message(
            if repo.files.is_empty() { "Working tree clean" } else { "Pick a file" },
            "Open any file from the tree. Changed files are marked with their status and line counts.",
            p,
        )),
    };
    let review = if s.settings_open { settings_page(s, p) } else { panes(s, main, p) };
    let mut kit = rune_kit::Kit::neutral(p.theme.dark);
    kit.c.bg_deep = p.base;
    kit.c.bg_base = p.base;
    // SplitView's straight sidebar seam would show behind the review panel's rounded corners.
    kit.c.border_muted = Color::TRANSPARENT;
    kit.c.border_focus = p.accent;
    let shell = SplitView::new(review)
        .sidebar(&s.sidebar, |s: &mut State| &mut s.sidebar, sidebar)
        .hide_sidebar_toggle()
        .flat_main(true)
        .frame_inset(0.0)
        .grip_tab_stop(true)
        .grip_labels("Resize file sidebar", "Resize inspector")
        .reduced_motion(cx.is_reduced_motion())
        .build(&kit);
    window
        .child(
            el()
                .key("workspace")
                .w_full()
                .grow(1.0)
                .min_w(0.0)
                .min_h(0.0)
                .pl(PANEL_INSET)
                .pr(PANEL_INSET)
                .pb(PANEL_INSET)
                .child(shell)
                // The shell reserves this band on both sides. Keep the existing
                // window-wide controls above it, in place of two separate toolbars.
                .child(toolbar.pin(Some(0.0), Some(0.0), Some(0.0), None).raise()),
        )
        .children(error())
        .child(project_tabs(s, p))
}

fn review_tabs(s: &State, staged: usize, p: Palette) -> El {
    let tab = |key: &str, title: &str, selected: bool, press: fn(&mut State)| {
        button(key, title, if selected { ButtonStyle::Selected } else { ButtonStyle::Plain }, p, press)
            .role("radio")
            .checked(selected)
            .px(4.0)
    };
    row().key("sidebar-views").role("radiogroup").label("File list").px(5.0).pb(4.0).gap(2.0)
        .child(tab("review-files", "Needs review", !s.show_staged && !s.settings.show_all_files, |s| s.set_show_all_files(false)))
        .child(tab("staged-files", "Staged", s.show_staged, State::show_staged_files)
            .label(format!("Staged ({staged})")).help(format!("{staged} changes staged in Git")))
        .child(tab("all-files", "All", !s.show_staged && s.settings.show_all_files, |s| s.set_show_all_files(true)))
}

/// The app name; inside a project it is the way back to all projects.
fn home_button(s: &State, p: Palette) -> El {
    let title = text("onlydiffs").font(type_::TITLE).color(p.text);
    if s.home {
        return title.pr(3.0);
    }
    el().key("project-home")
        .role("button")
        .label("All projects")
        .help("All projects")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(5.0)
        .radius(4.0)
        .center()
        .hover(p.hover)
        .child(title)
        .on_press(State::projects)
}

fn project_tabs(s: &State, p: Palette) -> El {
    let tabs = s.projects.iter().map(|project| {
        let active = s.active_project.as_deref() == Some(project.id.as_str());
        let id = project.id.clone();
        row()
            .key(format!("project-tab/{id}"))
            .role("tab")
            .checked(active)
            .help(project.name.clone())
            .focusable(true)
            .press_on_return()
            .h(CONTROL_HEIGHT)
            .px(8.0)
            .radius(4.0)
            .center_y()
            .fill(if active { p.selected } else { p.base })
            .border(1.0, if active { p.border } else { p.base })
            .focus_ring(1.0, 1.0, p.accent)
            .hover(p.hover)
            .child(
                label(
                    project.name.clone(),
                    if active { p.accent } else { p.muted },
                )
                .max_w(160.0)
                .truncate(),
            )
            .on_press(move |state: &mut State| state.open_project(&id))
    });
    col()
        .key("project-bar")
        .w_full()
        .h(PROJECT_BAR_HEIGHT)
        .fill(p.base)
        .child(el().w_full().h(1.0).fill(p.border))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .px(4.0)
                .center_y()
                .gap(4.0)
                .child(
                    row()
                        .key("project-tabs")
                        .role("tablist")
                        .label("Projects")
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .center_y()
                        .scroll_x()
                        .child(row().h_full().center_y().gap(3.0).pr(4.0).children(tabs)),
                ),
        )
}

fn project_name_input(s: &State, p: Palette) -> El {
    text_input(&s.project_name, type_::LABEL)
        .key("project-name")
        .label("Project name")
        .placeholder("Project name (optional)", p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .px(7.0)
        .py(4.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(|s: &mut State| &mut s.project_name)
}

/// Opening a folder on another machine: the host as `ssh` would take it, and a path there.
fn remote_controls(s: &State, p: Palette) -> El {
    let host = field(
        &s.remote_host,
        "remote-host",
        "SSH host",
        "build-box, or ssh me@10.0.0.4 -p 2222",
        p,
        |s| &mut s.remote_host,
    )
    .on_submit(|s: &mut State, _| s.open_remote());
    let path = field(&s.remote_path, "remote-path", "Path on the host", "~/code/app", p, |s| {
        &mut s.remote_path
    })
    .max_w(170.0)
    .on_submit(|s: &mut State, _| s.open_remote());
    let known = s.settings.ssh_hosts.iter().map(|entry| {
        let alias = entry.alias.clone();
        el().key(format!("known-host/{alias}"))
            .role("button")
            .label(format!("Use {alias}"))
            .help(entry.command())
            .focusable(true)
            .press_on_return()
            .focus_ring(1.0, 1.0, p.accent)
            .h(20.0)
            .px(7.0)
            .radius(10.0)
            .center()
            .fill(p.surface)
            .border(1.0, p.border)
            .hover(p.hover)
            .child(text(alias.clone()).font(SMALL.mono()).color(p.text))
            .on_press(move |s: &mut State| s.use_host(&alias))
    });
    col()
        .key("remote-controls")
        .w_full()
        .gap(5.0)
        .pt(4.0)
        .child(label(
            "Or open one on another machine over SSH: an alias from ~/.ssh/config, or the ssh command you use.",
            p.muted,
        )
        .wrap()
        .w_full())
        .child(
            row()
                .w_full()
                .gap(5.0)
                .center_y()
                .child(host)
                .child(path)
                .child(button("open-remote", "Open on host", ButtonStyle::Plain, p, State::open_remote)),
        )
        .children((!s.settings.ssh_hosts.is_empty()).then(|| row().gap(4.0).wrap().children(known)))
}

/// A project on the home page: its name as the header, then each of its folders with the
/// machine it's on. Pressing anywhere on it opens the project; `current` marks the one
/// already open.
fn project_card(project: &crate::projects::Project, current: bool, p: Palette) -> El {
    let id = project.id.clone();
    let header = row()
        .w_full()
        .h(30.0)
        .px(10.0)
        .gap(7.0)
        .center_y()
        .child(icon(&crate::icons::PROJECT, 13.0).color(if current { p.accent } else { p.muted }))
        .child(text(project.name.clone()).font(type_::LABEL).color(p.text).grow(1.0).min_w(0.0).truncate())
        .children(current.then(|| label("Open", p.accent)));
    let folders = project.folders.iter().map(|folder| {
        let local = folder.host.is_none();
        row()
            .w_full()
            .h(20.0)
            .gap(6.0)
            .center_y()
            .child(icon(if local { &crate::icons::LAPTOP } else { &crate::icons::SERVER }, 11.0).color(p.muted))
            .children(folder.host.clone().map(|host| text(host).font(SMALL).color(p.muted)))
            .child(
                text(crate::review::short_path(folder.host.as_deref(), &folder.root))
                    .font(SMALL.mono())
                    .color(p.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate_middle(),
            )
            .help(folder.display())
    });
    col()
        .key(format!("project/{id}"))
        .role("button")
        .label(format!("Open project {}", project.name))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .w_full()
        .radius(6.0)
        .fill(if current { p.selected } else { p.surface })
        .hover(p.hover)
        .border(1.0, if current { p.accent } else { p.border })
        .child(header)
        .child(el().w_full().h(1.0).fill(p.border))
        .child(col().w_full().px(10.0).py(6.0).gap(1.0).children(folders))
        .on_press(move |s: &mut State| s.open_project(&id))
}

/// The home page; its content sits centred in `height` and scrolls when it's taller.
fn project_picker(s: &State, height: f32, p: Palette) -> El {
    let mut list = col().gap(8.0).w_full().min_w(0.0);
    if s.projects.is_empty() {
        list = list.child(label(
            "No projects yet. Open a repository to add one.",
            p.muted,
        ));
    }
    for project in crate::projects::recent(&s.projects, RECENT_PROJECTS) {
        let current = s.active_project.as_deref() == Some(project.id.as_str());
        list = list.child(project_card(project, current, p));
    }
    let controls = col()
        .key("project-controls")
        .w_full()
        .max_w(520.0)
        .min_w(0.0)
        .gap(9.0)
        .child(row().w_full().center().child(label("onlydiffs", p.text)))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(icon_button("new-project", &crate::icons::FOLDER_PLUS, "New Project", true, p, Some(State::open_new_project)))
                .child(icon_button("new-remote-host", &crate::icons::SERVER, "New Remote Host", false, p, Some(State::open_add_host))),
        )
        .child(row().w_full().h(1.0).fill(p.border))
        .child(label(
            match s.projects.len() {
                count if count > RECENT_PROJECTS => format!("RECENT PROJECTS  ·  {RECENT_PROJECTS} of {count}"),
                count => format!("RECENT PROJECTS  ·  {count}"),
            },
            p.muted,
        ))
        .child(list);
    col()
        .key("project-picker")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .scroll(ScrollSpec::default())
        .child(
            col()
                .w_full()
                .min_h(height.max(0.0))
                .center()
                .padding(8.0)
                .gap(6.0)
                .child(controls),
        )
}

fn review_panel(p: Palette) -> El {
    col()
        .key("review-panel")
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .min_w(0.0)
        .radius(PANEL_RADIUS)
        .clip_rounded(PANEL_RADIUS)
        .fill(p.surface)
        .border(1.0, p.border)
        .border_layout()
}

fn message(title: &str, detail: &str, p: Palette) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .center()
        .gap(3.0)
        .padding(8.0)
        .child(text(title).font(type_::TITLE).color(p.text))
        .child(label(detail, p.muted).truncate())
}

/// Which diff a pane draws: the main review's, or extra pane `index`'s.
#[derive(Clone, Copy)]
enum Shown<'a> {
    Main(&'a FileChange),
    Pane(usize),
}

/// The patch, the path and a key prefix for what `shown` draws.
fn shown_patch<'a>(s: &'a State, shown: Shown) -> Option<(&'a Option<Result<Patch, String>>, &'a str, String, u64)> {
    match shown {
        Shown::Main(_) => {
            let file = s.main_file()?;
            Some((&s.patch, file.path.as_str(), String::new(), s.generation))
        }
        Shown::Pane(index) => {
            let pane = s.panes.get(index)?;
            Some((&pane.patch, pane.path.as_str(), format!("pane{}/", pane.id), pane.generation))
        }
    }
}

/// A pane's bottom corners, just inside its 1 point border.
const BOTTOM_CORNERS: [f32; 4] = [0.0, 0.0, PANEL_RADIUS - 1.0, PANEL_RADIUS - 1.0];

fn diff(s: &State, shown: Shown, p: Palette) -> El {
    let round_bottom = !matches!(shown, Shown::Main(_)) || !s.composing;
    let Some((patch, _, prefix, generation)) = shown_patch(s, shown) else {
        return el();
    };
    let id = match shown {
        Shown::Main(file) => file.id.clone(),
        Shown::Pane(index) => s.panes[index].file_id.clone(),
    };
    let patch = match patch {
        Some(Ok(Patch::Text(patch))) if patch.rows.is_empty() => {
            return match shown {
                Shown::Main(_) if s.viewing.is_some() => message("Empty file", "This file has no lines.", p),
                _ => message("No text changes", "The file may have changed in mode or name only.", p),
            };
        }
        Some(Ok(Patch::Text(patch))) => patch,
        Some(Ok(Patch::Binary)) => {
            return message("Binary file", "A text diff is not available.", p);
        }
        Some(Err(error)) => return message("Couldn't load diff", error, p),
        None => return message("Loading diff…", "Reading both versions of this file.", p),
    };
    let split = s.split();
    let pane = match shown {
        Shown::Main(_) => None,
        Shown::Pane(index) => Some(index),
    };
    let count = if split {
        patch.split.len()
    } else {
        patch.rows.len()
    };
    let rows = col()
        .key(format!("{prefix}diff-rows"))
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows_version((generation, split))
        .virtual_rows(
            count,
            ROW_HEIGHT,
            |_: &State, i| format!("diff-row/{i}").into(),
            move |s: &State, i| {
                // The main pane's file is looked up again: rows outlive this frame's borrow.
                let shown = match pane {
                    Some(index) => Shown::Pane(index),
                    None => match s.main_file() {
                        Some(file) => Shown::Main(file),
                        None => return el(),
                    },
                };
                let Some((Some(Ok(Patch::Text(patch))), path, _, _)) = shown_patch(s, shown) else {
                    return el();
                };
                let held = s.held();
                let at = Target {
                    path,
                    current: &held,
                    patch,
                };
                if split {
                    match patch.split.get(i) {
                        Some(SplitRow { left, right }) => row()
                            .w_full()
                            .h(ROW_HEIGHT)
                            .child(line(left.as_ref(), true, at, p).grow(1.0))
                            .child(el().w(1.0).h_full().fill(p.border))
                            .child(line(right.as_ref(), false, at, p).grow(1.0)),
                        None => el(),
                    }
                } else {
                    match patch.rows.get(i) {
                        Some(value) => row()
                            .w_full()
                            .h(ROW_HEIGHT)
                            .child(line(Some(value), false, at, p).grow(1.0)),
                        None => el(),
                    }
                }
            },
        );
    // Code text is selectable: a drag picks part of a line, or a run of lines, and adds it to
    // the composer as a chip once the press lets go. A click still refers to the whole line.
    let rows = rows.selection_group(true).on_selection_change(move |s: &mut State, change, _| {
        if change.dragging() {
            return;
        }
        let (Some(selection), Some(range)) = (change.selection(), change.virtual_document_selection()) else {
            return;
        };
        // The path starts at the line's own row, keyed `line/<label>/<left side>` (escaped).
        let left = range.start().child_path().split('/').next().is_some_and(|row| row.ends_with("%2Ftrue"));
        s.reference_selection(pane, range.start().row_index(), range.end().row_index(), left, selection.text());
    });
    col()
        .key(format!("{prefix}diff/{id}/{split}"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        // The pane's rounded clip doesn't reach into a scroll view, so rows would paint over
        // its bottom corners; round them here, inside the pane's border. With the composer
        // under it, the composer is the bottom and rounds them instead.
        .clip_corners(if round_bottom { BOTTOM_CORNERS } else { [0.0; 4] })
        .child(rows)
}

/// The file a diff row belongs to, and the line the composer is open on.
#[derive(Clone, Copy)]
struct Target<'a> {
    path: &'a str,
    /// What the composer holds; lines inside any of it are lit.
    current: &'a [&'a LineReference],
    patch: &'a Text,
}

/// What clicking `value` refers to: a removed line by its old number, any other by its new one.
fn reference_for(value: &Line, path: &str) -> Option<LineReference> {
    let removed = value.kind == RowKind::Removed;
    let line = if removed {
        value.old_number
    } else {
        value.new_number.or(value.old_number)
    }?;
    Some(LineReference {
        path: path.to_owned(),
        line: Some(line),
        end: None,
        removed,
        text: value.text.clone(),
        excerpt: None,
    })
}

/// Whether `reference` takes in the line `clicked` refers to.
fn covers(reference: &LineReference, clicked: &LineReference) -> bool {
    let (Some(first), Some(line)) = (reference.line, clicked.line) else { return false };
    reference.path == clicked.path
        && reference.removed == clicked.removed
        && (first..=reference.end.unwrap_or(first)).contains(&line)
}

fn line(value: Option<&Line>, left_side: bool, at: Target, p: Palette) -> El {
    let Some(value) = value else {
        // The same padding as a line: a grown half gets its share plus its padding, so
        // halves that pad differently split a row unevenly.
        return el().h(ROW_HEIGHT).min_w(0.0).px(6.0).fill(p.surface);
    };
    let reference = reference_for(value, at.path);
    let current = reference
        .as_ref()
        .is_some_and(|reference| at.current.iter().any(|held| covers(held, reference)));
    let (mark, foreground, background) = match value.kind {
        RowKind::Added => ("+", p.added, p.added_bg),
        RowKind::Removed => ("−", p.removed, p.removed_bg),
        RowKind::Context => (" ", p.muted, p.surface),
    };
    let number = if left_side {
        value.old_number
    } else {
        value.new_number.or(value.old_number)
    };
    let mut line_row = row()
        .h(ROW_HEIGHT)
        .min_w(0.0)
        .px(6.0)
        .center_y()
        .gap(4.0)
        .fill(if current { p.selection } else { background });
    if let Some(reference) = reference {
        let label = reference.label();
        line_row = line_row
            .key(format!("line/{label}/{left_side}"))
            .role("button")
            .label(format!("Message Claude about {label}"))
            .hover(p.selection)
            .on_press(move |s: &mut State| s.compose(reference.clone()));
    }
    line_row
        .child(
            row().w(32.0).justify_end().child(
                text(number.map(|n| n.to_string()).unwrap_or_default())
                    .font(SMALL.mono())
                    .color(p.muted),
            ),
        )
        .child(text(mark).font(SMALL.mono()).color(foreground).w(8.0))
        .child(code(value, at.patch, p))
}

fn tone_color(ready: bool, any: bool, p: Palette) -> Color {
    if ready {
        p.added
    } else if any {
        p.accent
    } else {
        p.muted
    }
}

/// An agent's mark. Claude's keeps its own colour; the rest take `color`.
fn agent_icon(agent: crate::Agent, size: f32, color: Color) -> El {
    match agent {
        crate::Agent::Claude => icon(&crate::icons::CLAUDE, size),
        crate::Agent::Codex => icon(&crate::icons::OPENAI, size).color(color),
        crate::Agent::OpenCode => icon(&crate::icons::OPENCODE, size).color(color),
        crate::Agent::Antigravity => icon(&crate::icons::ANTIGRAVITY, size).color(color),
    }
}

/// What a session's chip in the composer says: the agent, and which of its sessions
/// when another session among `choices` is the same agent.
pub fn chip_name(choice: &SessionChoice, choices: &[&SessionChoice]) -> String {
    let agent = choice.tie.agent;
    if choices.iter().filter(|other| other.tie.agent == agent).count() > 1 {
        format!("{} · {}", agent.name(), session_name(choice))
    } else {
        agent.name().to_owned()
    }
}

pub fn session_name(choice: &SessionChoice) -> String {
    choice
        .tie
        .title
        .clone()
        .unwrap_or_else(|| choice.tie.folder())
}

/// The toolbar's word on the agents: whether a message sent now would land, and where.
fn claude_status(s: &State, p: Palette) -> El {
    let found: Vec<_> = s.sessions.iter().flatten().collect();
    let ready = s.ready_sessions();
    let (label, detail) = match (&s.sessions, s.target(), ready.len()) {
        (None, _, _) => ("Agents · checking…".to_owned(), String::new()),
        (_, Some(target), _) => (
            if target.route() == "Herdr" {
                format!("{} · {} · Herdr", target.tie.agent.name(), session_name(target))
            } else {
                format!("{} · {}", target.tie.agent.name(), session_name(target))
            },
            format!(
                "Messages go to pid {} in {}, {}.",
                target.tie.pid,
                target.tie.folder(),
                match target.route() {
                    "channel" => "over the onlydiffs channel",
                    "Herdr" => "submitted to its terminal via Herdr",
                    _ => "typed into its Rex pane",
                }
            ),
        ),
        (_, None, _) if s.picked_session().is_some_and(|choice| choice.unavailable.is_some()) => {
            let choice = s.picked_session().expect("a picked session");
            (
                format!("{} · not reachable", choice.tie.agent.name()),
                choice.unavailable.unwrap_or_default().to_owned(),
            )
        }
        (_, None, 0) => match found.first() {
            Some(choice) => (
                format!("{} · not reachable", choice.tie.agent.name()),
                choice.unavailable.unwrap_or_default().to_owned(),
            ),
            None => (
                "No agent session".to_owned(),
                crate::agents::claude::explain_unreachable(&[]),
            ),
        },
        (_, None, count) => (format!("{count} agent sessions"), "Pick one in the composer.".to_owned()),
    };
    // Which agent, and Rex beside it when a message would be typed into its pane: a session
    // with the onlydiffs channel takes it there, even when it runs in Rex.
    let shown = s.target().or(s.picked_session()).or(found.first().copied());
    let agent_icon = shown.map(|choice| agent_icon(choice.tie.agent, 14.0, p.text).key("agent-icon"));
    let via_rex = s.target().is_some_and(|target| target.route() == "Rex");
    row()
        .key("claude-status")
        .role("status")
        .label(label.clone())
        .help(detail)
        .gap(5.0)
        .px(4.0)
        .center_y()
        .child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(tone_color(!ready.is_empty(), !found.is_empty(), p)),
        )
        .children(agent_icon.map(|agent| agent.a11y_hidden()))
        .children(via_rex.then(|| {
            el().key("rex-icon").size(14.0, 14.0).radius(3.0).pixels(&crate::icons::rex()).a11y_hidden()
        }))
        .child(label_text(label, p.muted))
}

fn label_text(value: String, color: Color) -> El {
    label(value, color)
}

fn composer(s: &State, p: Palette) -> El {
    let ready = s.ready_sessions();
    let target = s.target();
    let chips = (ready.len() > 1 || (target.is_none() && !ready.is_empty())).then(|| {
        row().gap(3.0).children(ready.iter().enumerate().map(|(index, choice)| {
            let pid = choice.tie.pid;
            let pick = crate::agents::Pick::of(choice);
            let picked = target.is_some_and(|target| pick.is(target));
            let name = chip_name(choice, &ready);
            let key = if ready[..index].iter().any(|other| other.tie.pid == pid) {
                format!("session/{pid}/{index}")
            } else {
                format!("session/{pid}")
            };
            row().key(key)
                .role("radio")
                .label(name.clone())
                .checked(picked)
                .help(format!(
                    "pid {} in {}, via {}",
                    pid,
                    choice.tie.folder(),
                    choice.route()
                ))
                .focusable(true)
                .press_on_return()
                .focus_ring(1.0, 1.0, p.accent)
                .h(20.0)
                .px(6.0)
                .gap(4.0)
                .radius(4.0)
                .center_y()
                .fill(if picked { p.selected } else { p.surface })
                .border(1.0, if picked { p.accent } else { p.border })
                .hover(p.hover)
                .child(agent_icon(choice.tie.agent, 12.0, if picked { p.accent } else { p.muted }).a11y_hidden())
                .child(label(name, if picked { p.accent } else { p.muted }))
                .on_press(move |s: &mut State| s.choose(pick.clone()))
        }))
    });
    let can_send = target.is_some() && !s.sending;
    let send = el()
        .key("send")
        .role("button")
        .label(match target {
            Some(target) => format!("Send to {}", target.tie.agent.name()),
            None => "Send".to_owned(),
        })
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(10.0)
        .radius(4.0)
        .center()
        .fill(if can_send { p.accent } else { p.selected })
        .hover(if can_send { p.accent_hover } else { p.selected })
        .child(label(
            if s.sending { "Sending…" } else { "Send" },
            if can_send { p.on_accent } else { p.muted },
        ))
        .on_press(State::send);
    let input = text_input(&s.draft, type_::LABEL)
        .key("composer-input")
        .label("Message about the referenced code")
        .placeholder(
            format!(
                "Ask {}… click lines or select code to refer to them here",
                target.map_or("the agent", |target| target.tie.agent.name())
            ),
            p.muted,
        )
        .pill_colors(p.selected, Some(p.accent))
        .on_escape(|s: &mut State, _| s.close_composer())
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .autofocus()
        .grow(1.0)
        .min_w(0.0)
        .max_h(96.0)
        .px(7.0)
        .py(4.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(|s: &mut State| &mut s.draft)
        .on_submit(|s: &mut State, _| s.send());
    let note = s.sent.as_ref().map(|result| match result {
        Ok(to) => label(format!("Sent to {to}"), p.added).key("sent"),
        Err(error) => label(error.clone(), p.removed).key("send-error").truncate(),
    });
    col()
        .key("composer")
        .clip_corners(BOTTOM_CORNERS)
        .w_full()
        .px(7.0)
        .py(6.0)
        .gap(5.0)
        .fill(p.base)
        .border_sides([1.0, 0.0, 0.0, 0.0], p.border)
        .on_escape(|s: &mut State, _| s.close_composer())
        .child(
            row().w_full().gap(5.0).child(input).child(send),
        )
        .children(chips.map(|chips| row().w_full().gap(6.0).center_y().child(label("To", p.muted)).child(chips)))
        .children(note)
}

/// A line of code in the theme's syntax colours, its tabs drawn as four spaces.
fn code(value: &Line, patch: &Text, p: Palette) -> El {
    let (highlights, number) = if value.kind == RowKind::Removed {
        (patch.old.as_deref(), value.old_number)
    } else {
        (patch.new.as_deref(), value.new_number)
    };
    let spans = highlights
        .zip(number)
        .and_then(|(highlights, number)| highlights.lines.get(number.checked_sub(1)? as usize));
    let source = value.text.as_str();
    // Where each byte of the line lands once tabs are expanded.
    let mut shown = String::with_capacity(source.len());
    let mut at = vec![0; source.len() + 1];
    for (index, ch) in source.char_indices() {
        at[index] = shown.len();
        if ch == '\t' {
            shown.push_str("    ");
        } else {
            shown.push(ch);
        }
    }
    at[source.len()] = shown.len();
    let spans = spans
        .into_iter()
        .flatten()
        .filter(|span| span.range.start < span.range.end && span.range.end <= source.len())
        .map(|span| {
            let (color, italic) = crate::syntax::theme::style(span.id, &p.theme.syntax);
            let styled = rune::Span::new(at[span.range.start], at[span.range.end]).color(color);
            if italic { styled.italic() } else { styled }
        })
        .collect();
    rich(shown, spans)
        .font(CODE)
        .color(p.text)
        .selectable(true)
        .selection_color(p.selection)
        .grow(1.0)
        .min_w(0.0)
        .truncate()
}

/// The ⌘K palette over a dimmed window: a search field, then the matching rows by section.
fn command_palette(s: &State, open: &crate::palette::Open, p: Palette) -> El {
    let rows = s.palette_rows();
    let input = text_input(&open.query, type_::LABEL)
        .key("palette-input")
        .label("Search files, projects and commands")
        .placeholder("Search files, or run a command…", p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .autofocus()
        .single_line()
        .w_full()
        .px(12.0)
        .py(10.0)
        .on_edit(|s: &mut State| &mut s.palette.as_mut().expect("the palette is open").query)
        .on_input_change(|s: &mut State, _| s.palette_edited())
        .on_input_key(|s: &mut State, key, tx| s.palette_key(key, tx))
        .on_submit(|s: &mut State, tx| {
            let highlight = s.palette.as_ref().map_or(0, |open| open.highlight);
            s.run_palette_tx(highlight, tx);
        });
    let mut list = col().key("palette-list").w_full().max_h(360.0).px(5.0).pb(5.0).gap(1.0);
    let mut section = "";
    for (index, item) in rows.iter().enumerate() {
        if item.section != section {
            section = item.section;
            list = list.child(
                text(section)
                    .font(SMALL)
                    .color(p.muted)
                    .px(7.0)
                    .pt(8.0)
                    .pb(3.0),
            );
        }
        let lit = index == open.highlight;
        let mut line = row()
            .key(crate::palette::row_key(index))
            .role("option")
            .label(item.label.clone())
            .h(28.0)
            .px(7.0)
            .gap(6.0)
            .center_y()
            .radius(4.0)
            .fill(if lit { p.selected } else { p.surface })
            .hover(p.hover)
            .on_press_tx(move |s: &mut State, tx| s.run_palette_tx(index, tx));
        if let crate::palette::Command::OpenFile(_) = item.command {
            line = line.child(
                icon(crate::file_icon::for_path(&item.label, p.theme.dark), 14.0).a11y_hidden(),
            );
        }
        let color = match (lit, item.ignored) {
            (true, _) => p.accent,
            (false, true) => p.muted,
            (false, false) => p.text,
        };
        list = list.child(
            line.child(
                text(item.label.clone())
                    .font(type_::LABEL)
                    .color(color)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate_middle(),
            )
            .children(item.ignored.then(|| {
                el().key("ignored-badge")
                    .px(5.0)
                    .py(1.0)
                    .radius(4.0)
                    .border(1.0, p.border)
                    .child(label("ignored", p.muted))
            }))
            .children((!item.hint.is_empty()).then(|| label(item.hint.clone(), p.muted))),
        );
    }
    if rows.is_empty() {
        list = list.child(label("Nothing matches.", p.muted).px(7.0).py(8.0));
    }
    let panel = col()
        .key("palette")
        .role("dialog")
        .label("Command palette")
        .w(520.0)
        .radius(PANEL_RADIUS)
        .fill(p.surface)
        .border(1.0, p.border)
        .clip_rounded(PANEL_RADIUS)
        .modal(true, State::close_palette)
        .child(input)
        .child(el().w_full().h(1.0).fill(p.border))
        .child(list.scroll(ScrollSpec::default()));
    col()
        .key("palette-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .items_center()
        .pt(84.0)
        .fill(hex("#00000066").expect("a valid scrim colour"))
        .child(panel)
}

/// A pane's title bar: the file's icon and path.
fn pane_header(path: String, p: Palette) -> El {
    row()
        .w_full()
        .h(32.0)
        .px(7.0)
        .gap(3.0)
        .center_y()
        .child(
            icon(crate::file_icon::for_path(&path, p.theme.dark), 14.0).a11y_hidden(),
        )
        .child(text(path).font(CODE).color(p.text).grow(1.0).min_w(0.0).truncate_middle())
}

/// An extra pane: its file, a close button, and the diff.
fn extra_pane(s: &State, index: usize, p: Palette) -> El {
    let pane = &s.panes[index];
    let id = pane.id;
    let close = el()
        .key(format!("close-pane/{id}"))
        .role("button")
        .label("Close this pane")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .size(20.0, 20.0)
        .radius(4.0)
        .center()
        .hover(p.hover)
        .child(label("×".to_owned(), p.muted))
        .on_press(move |s: &mut State| s.close_pane(id));
    let body = if pane.gone {
        message("No longer changed", "This file left the change list.", p)
    } else {
        diff(s, Shown::Pane(index), p)
    };
    let focused = s.focused_pane == id;
    focus_on_press(review_panel(p), id)
        .key(format!("pane/{id}"))
        .border(1.0, if focused { p.focus } else { p.border })
        .child(
            pane_header(pane.path.clone(), p)
                .children(
                    s.repo
                        .as_ref()
                        .and_then(|repo| repo.files.iter().find(|file| file.id == pane.file_id))
                        .filter(|_| !pane.gone)
                        .map(|file| accept_button(s, file, p)),
                )
                .child(zoom_button(s, id, p))
                .child(close),
        )
        .child(el().w_full().h(1.0).fill(p.border))
        .child(body)
}

/// The panes as the layout tree has them, each divider draggable.
fn panes(s: &State, main: El, p: Palette) -> El {
    let kit = rune_kit::Kit::neutral(true);
    let mut main = Some(main);
    match s.zoomed_pane() {
        Some(id) => node(s, &crate::panes::Node::Leaf(id), &mut main, &kit, p),
        None => node(s, &s.layout, &mut main, &kit, p),
    }
}

fn node(s: &State, at: &crate::panes::Node, main: &mut Option<El>, kit: &rune_kit::Kit, p: Palette) -> El {
    match at {
        crate::panes::Node::Leaf(crate::panes::MAIN) => {
            let main = main.take().unwrap_or_else(el);
            if s.panes.is_empty() {
                main
            } else {
                let border = if s.focused_pane == crate::panes::MAIN { p.focus } else { p.border };
                focus_on_press(main.border(1.0, border), crate::panes::MAIN)
            }
        }
        crate::panes::Node::Leaf(id) => match s.panes.iter().position(|pane| pane.id == *id) {
            Some(index) => extra_pane(s, index, p),
            None => el(),
        },
        crate::panes::Node::Split { id, axis, ratio, first, second } => {
            let split = *id;
            let first = node(s, first, main, kit, p);
            let second = node(s, second, main, kit, p);
            rune_kit::SplitPane::new(*axis, *ratio, first, second)
                .key(format!("pane-split/{split}"))
                .min_sizes(180.0, 180.0)
                .divider_width(6.0)
                .divider_color(p.base)
                .active_color(p.accent)
                .on_change(move |s: &mut State, ratio| s.set_split_ratio(split, ratio))
                .build(kit)
                .grow(1.0)
                .min_w(0.0)
                .min_h(0.0)
                .w_full()
                .h_full()
        }
    }
}

/// The settings page, in place of the review: the diff layout is set here and nowhere else.
fn settings_page(s: &State, p: Palette) -> El {
    let current = s.settings.diff_layout;
    let choices = row().gap(3.0).children(crate::settings::DiffLayout::ALL.iter().map(|&layout| {
        let picked = layout == current;
        el().key(format!("layout/{}", layout.id()))
            .role("radio")
            .label(format!("{} diffs", layout.label()))
            .checked(picked)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.0, 1.0, p.accent)
            .h(CONTROL_HEIGHT)
            .px(10.0)
            .radius(4.0)
            .center()
            .fill(if picked { p.selected } else { p.surface })
            .border(1.0, if picked { p.accent } else { p.border })
            .hover(p.hover)
            .child(label(layout.label(), if picked { p.accent } else { p.text }))
            .on_press(move |s: &mut State| s.set_layout(layout))
    }));
    let setting = |name: &str, detail: &str, control: El| {
        row()
            .w_full()
            .py(10.0)
            .gap(12.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(name.to_owned()).font(type_::LABEL).color(p.text))
                    .child(text(detail.to_owned()).font(SMALL).color(p.muted).wrap().w_full()),
            )
            .child(control)
    };
    review_panel(p)
        .key("settings-page")
        .on_escape(|s: &mut State, _| s.close_settings())
        .child(
            row()
                .w_full()
                .h(32.0)
                .px(12.0)
                .center_y()
                .child(text("Settings").font(type_::LABEL).color(p.text).grow(1.0))
                .child(button("close-settings", "Done", ButtonStyle::Plain, p, State::close_settings)),
        )
        .child(el().w_full().h(1.0).fill(p.border))
        .child(
            col()
                .w_full()
                .max_w(560.0)
                .px(16.0)
                .pt(14.0)
                .child(text("Appearance").font(SMALL).color(p.muted).pt(14.0).pb(2.0))
                .child(setting(
                    "Theme",
                    "Vesper, Rosé Pine, or Catppuccin. Vesper is the default.",
                    theme_choice(p),
                ))
                .child(text("Diffs").font(SMALL).color(p.muted).pt(14.0).pb(2.0))
                .child(setting(
                    "Layout",
                    "Unified puts removed lines above the lines that replace them; Split puts the old version on the left.",
                    choices,
                ))
                .child(setting(
                    "Sidebar",
                    "Changed files lists only the files with changes that need review. All files lists every file in the folder, the changed ones marked.",
                    row().gap(3.0).children([(false, "Changed files"), (true, "All files")].map(|(all, name)| {
                        let picked = s.settings.show_all_files == all;
                        el().key(format!("sidebar/{}", if all { "all" } else { "changed" }))
                            .role("radio")
                            .label(name)
                            .checked(picked)
                            .focusable(true)
                            .press_on_return()
                            .focus_ring(1.0, 1.0, p.accent)
                            .h(CONTROL_HEIGHT)
                            .px(10.0)
                            .radius(4.0)
                            .center()
                            .fill(if picked { p.selected } else { p.surface })
                            .border(1.0, if picked { p.accent } else { p.border })
                            .hover(p.hover)
                            .child(label(name, if picked { p.accent } else { p.text }))
                            .on_press(move |s: &mut State| s.set_show_all_files(all))
                    })),
                ))
                .child(text("Review").font(SMALL).color(p.muted).pt(14.0).pb(2.0))
                .child(setting(
                    "Groq API key",
                    "Picks the changed files that likely need no review, with a fast model on Groq. Only paths and line counts are sent, never file contents. Kept in plain text in ~/.onlydiffs/settings.json.",
                    row()
                        .w(300.0)
                        .gap(6.0)
                        .center_y()
                        .child(
                            field(&s.groq_key, "groq-key", "Groq API key", "gsk_…", p, |s| &mut s.groq_key)
                                .on_submit(|s: &mut State, _| s.save_groq_key()),
                        )
                        .child(button("groq-key-save", "Save", ButtonStyle::Plain, p, State::save_groq_key)),
                ))
                .child(text("SSH hosts").font(SMALL).color(p.muted).pt(14.0).pb(2.0))
                .children(s.settings.ssh_hosts.is_empty().then(|| {
                    label("None yet. Open a folder on a host from the Projects page to add one.", p.muted).py(10.0)
                }))
                .children(s.settings.ssh_hosts.iter().map(|entry| {
                    let info = crate::ssh::hosts().info(&entry.alias);
                    let detail = match &info {
                        Some(info) => format!(
                            "Connected · {} · git {}{}",
                            info.platform,
                            info.git_version,
                            if info.channel_registered { "" } else { " · Claude Code there isn't set up for messages" }
                        ),
                        None => "Not connected".to_owned(),
                    };
                    let forget = entry.alias.clone();
                    let disconnect = entry.alias.clone();
                    let controls = row()
                        .gap(4.0)
                        .children(info.is_some().then(|| {
                            button(
                                &format!("disconnect/{disconnect}"),
                                "Disconnect",
                                ButtonStyle::Plain,
                                p,
                                move |s| s.disconnect_host(&disconnect),
                            )
                        }))
                        .child(button(
                            &format!("forget/{forget}"),
                            "Forget",
                            ButtonStyle::Plain,
                            p,
                            move |s| s.forget_host(&forget),
                        ));
                    setting(&entry.command(), &detail, controls)
                })),
        )
}

fn theme_choice(p: Palette) -> El {
    row()
        .key("theme-choice")
        .role("button")
        .label(format!("Theme: {}", p.theme.name))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(10.0)
        .gap(6.0)
        .radius(4.0)
        .center_y()
        .fill(p.surface)
        .border(1.0, p.border)
        .hover(p.hover)
        .child(el().size(10.0, 10.0).radius(5.0).fill(p.accent))
        .child(label(p.theme.name.clone(), p.text))
        .child(label("▾", p.muted))
        .on_press_tx(|s: &mut State, tx| s.choose_theme(tx))
}

/// Any press inside the pane, on a diff line included, focuses it; the press still does what
/// it does.
fn focus_on_press(pane: El, id: u64) -> El {
    pane.on_any_press(move |s: &mut State, _, at: rune::PointerEvent, _| {
        if at.x >= 0.0 && at.y >= 0.0 && at.x <= at.w && at.y <= at.h {
            s.focus_pane(id);
        }
    })
}

/// Zoom: the pane takes the whole review area, the others staying open behind it. Restore
/// puts the layout back as it was.
fn zoom_button(s: &State, id: u64, p: Palette) -> El {
    let zoomed = s.zoomed_pane() == Some(id);
    let (glyph, name) = if zoomed {
        (&crate::icons::RESTORE, "Restore pane")
    } else {
        (&crate::icons::ZOOM, "Zoom pane")
    };
    el().key(format!("zoom-pane/{id}"))
        .role("button")
        .label(name)
        .help(name)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .size(20.0, 20.0)
        .radius(4.0)
        .center()
        .hover(p.hover)
        .child(icon(glyph, 12.0).color(if zoomed { p.accent } else { p.muted }))
        .on_press(move |s: &mut State| s.toggle_zoom(id))
}

/// The updater in the toolbar: quiet until there is something to say, then "Restart to
/// Update" once a new version is in place.
fn update_status(s: &State, p: Palette) -> Option<El> {
    use crate::update::Status;
    let percent = |progress: Option<f32>| progress.map_or(String::new(), |f| format!(" {:.0}%", f * 100.0));
    Some(match &s.update {
        Status::Idle => return None,
        Status::Checking => label("Checking for updates…", p.muted).key("update-status"),
        Status::Downloading { version, progress } => {
            label(format!("Downloading {version}…{}", percent(*progress)), p.muted).key("update-status")
        }
        Status::Installing { version } => label(format!("Installing {version}…"), p.muted).key("update-status"),
        Status::UpToDate => label("onlydiffs is up to date", p.muted).key("update-status"),
        Status::Errored(error) => label(format!("Update failed: {error}"), p.removed)
            .key("update-status")
            .help(error.clone())
            .max_w(320.0)
            .truncate(),
        Status::Updated { version } => el()
            .key("restart-to-update")
            .role("button")
            .label(format!("Restart to update to {version}"))
            .help(format!("{version} is installed; restart to run it"))
            .focusable(true)
            .press_on_return()
            .focus_ring(1.0, 1.0, p.accent)
            .h(CONTROL_HEIGHT)
            .px(10.0)
            .radius(4.0)
            .center()
            .fill(p.accent)
            .hover(p.accent_hover)
            .child(label("Restart to Update", p.on_accent))
            .on_press_tx(|_: &mut State, tx| tx.relaunch()),
    })
}

/// Commit only the index unless the user explicitly opts into committing everything.
fn commit_button(s: &State, p: Palette) -> El {
    el().key("commit")
        .role("button")
        .label("Commit staged")
        .help("Commit only what's staged in Git.")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(10.0)
        .radius(4.0)
        .center()
        .fill(p.accent)
        .hover(p.accent_hover)
        .child(label(if s.committing { "Committing…" } else { "Commit staged" }, p.on_accent))
        .on_press(State::commit)
}

/// What the last commit did, for a few seconds.
fn commit_note(s: &State, p: Palette) -> Option<El> {
    use crate::commit::Outcome;
    let (outcome, _) = s.commit_note.as_ref()?;
    Some(match outcome {
        Ok(Outcome::Sent(to)) => label(format!("Sent to {to}"), p.added).key("commit-note"),
        Ok(Outcome::Committed { hash, subject }) => {
            label(format!("Committed {hash} · {subject}"), p.added).key("commit-note").max_w(280.0).truncate()
        }
        Err(error) => label(error.clone(), p.removed).key("commit-note").help(error.clone()).max_w(280.0).truncate(),
    })
}

fn commit_dialog(s: &State, dialog: &crate::commit::Dialog, p: Palette) -> El {
    let all = dialog.mode == crate::commit::Mode::All;
    let (title, explain) = if all {
        ("Commit all changes", "This stages and commits everything Git sees, including changes hidden by OnlyDiffs’ review filter.")
    } else if s.has_staged_changes() {
        ("Commit staged", "Only staged changes will be committed. Unstaged edits stay in the working tree.")
    } else {
        ("Commit staged", "Nothing is staged. Accept the changes you want to commit first.")
    };
    let input = text_input(&dialog.message, type_::LABEL)
        .key("commit-message")
        .label("Commit message")
        .placeholder("What changed, and why", p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .autofocus()
        .w_full()
        .min_h(64.0)
        .max_h(160.0)
        .px(8.0)
        .py(6.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(|s: &mut State| &mut s.commit_dialog.as_mut().expect("the dialog is open").message)
        .on_submit(|s: &mut State, _| s.commit_with_message());
    let ready = !dialog.message.text.trim().is_empty() && !s.committing && (all || s.has_staged_changes());
    let commit = el()
        .key("commit-confirm")
        .role("button")
        .label(title)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(12.0)
        .radius(4.0)
        .center()
        .fill(if ready { p.accent } else { p.selected })
        .hover(if ready { p.accent_hover } else { p.selected })
        .child(label(if s.committing { "Committing…" } else { title }, if ready { p.on_accent } else { p.muted }))
        .on_press(State::commit_with_message);
    let panel = col()
        .key("commit-dialog")
        .role("dialog")
        .label(title)
        .w(460.0)
        .px(14.0)
        .py(14.0)
        .gap(10.0)
        .radius(PANEL_RADIUS)
        .fill(p.surface)
        .border(1.0, p.border)
        .modal(true, State::close_commit_dialog)
        .child(text(title).font(type_::LABEL).color(p.text))
        .child(label(explain, p.muted).wrap())
        .child(input)
        .children(dialog.error.clone().map(|error| label(error, p.removed).key("commit-error").wrap()))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(if all {
                    button("commit-mode-staged", "Commit staged instead", ButtonStyle::Plain, p, State::commit)
                } else {
                    button("commit-mode-all", "Commit all changes…", ButtonStyle::Plain, p, State::commit_all_changes)
                })
                .child(el().grow(1.0))
                .child(button("commit-cancel", "Cancel", ButtonStyle::Plain, p, State::close_commit_dialog))
                .child(commit),
        );
    col()
        .key("commit-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .items_center()
        .pt(120.0)
        .fill(hex("#00000066").expect("a valid scrim colour"))
        .child(panel)
}

/// Stage the selected change, or explicitly unstage a row from the index.
fn accept_button(s: &State, file: &onlydiffs_core::contract::FileChange, p: Palette) -> El {
    let id = file.id.clone();
    let busy = s.accepting.as_deref() == Some(file.id.as_str());
    let (title, help) = if file.staged {
        ("Unstage", format!("Take {} out of staging without discarding it.", file.path))
    } else {
        ("Accept", format!("Stage the change to {}", file.path))
    };
    let mut button = row()
        .key(format!("accept/{}", file.id))
        .role("button")
        .label(format!("{title} {}", file.path))
        .help(help)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(22.0)
        .px(8.0)
        .gap(4.0)
        .radius(4.0)
        .center()
        .on_press(move |s: &mut State| s.toggle_accept(&id));
    button = if file.staged {
        button
            .border(1.0, p.border)
            .hover(p.hover)
            .child(label("✓", p.added))
            .child(label(title, p.muted))
    } else {
        button
            .fill(p.accent)
            .hover(p.accent_hover)
            .child(label(if busy { "Accepting…" } else { title }, p.on_accent))
    };
    button
}


/// Above the tree: how many changed files likely need no review, and a switch to mark them
/// like the rest; or why that couldn't be worked out.
fn skipped_row(s: &State, p: Palette) -> Option<El> {
    let row_of = |key: &str| row().key(key).w_full().px(8.0).py(5.0).gap(6.0).center_y();
    if let Some(error) = &s.skip_error {
        return Some(
            row_of("skipped-error")
                .help(format!("Couldn't check which files need review: {error}"))
                .child(label(error.clone(), p.removed).grow(1.0).min_w(0.0).truncate())
                .child(
                    el().key("skipped-retry")
                        .role("button")
                        .label("Check again which files need review")
                        .focusable(true)
                        .press_on_return()
                        .focus_ring(1.0, 1.0, p.accent)
                        .px(6.0)
                        .py(2.0)
                        .radius(4.0)
                        .hover(p.hover)
                        .child(label("Retry", p.accent))
                        .on_press(State::retry_skips),
                ),
        );
    }
    // Only while some wait to be confirmed (the list was put off with Later); once accepted,
    // the ignored files are reached from the command palette.
    let count = s.awaiting_count();
    if count == 0 || s.confirm_skips.is_some() {
        return None;
    }
    let what = format!("{count} {} likely need{} no review", if count == 1 { "file" } else { "files" }, if count == 1 { "s" } else { "" });
    Some(
        row_of("skipped-files")
            .child(label(what, p.muted).grow(1.0).min_w(0.0).truncate())
            .child(
                el().key("skipped-review")
                    .role("button")
                    .label("Confirm the files that likely need no review")
                    .focusable(true)
                    .press_on_return()
                    .focus_ring(1.0, 1.0, p.accent)
                    .px(6.0)
                    .py(2.0)
                    .radius(4.0)
                    .hover(p.hover)
                    .child(label("Review", p.accent))
                    .on_press(State::offer_confirmation),
            ),
    )
}

/// Every file in the project, folders first, the changed ones marked with their status and
/// line counts and the folders holding them with a dot. A changed file opens its diff; any
/// other opens whole. Right-click a changed file for the pane menu.
fn file_tree(s: &State, p: Palette) -> El {
    use crate::files::{Entry, entry};
    use rune_kit::{FileNode, Kit, Tree, TreeItem, TreeStyle};
    let kit = Kit::neutral(p.theme.dark);
    let mut style = TreeStyle::from_kit(&kit)
        .label(type_::LABEL, p.text, p.accent)
        .hover(p.hover)
        .chevron_colors(p.muted, p.accent)
        .radius(4.0);
    style.row_height = FILE_ROW_HEIGHT;
    style.selected = p.selected;
    style.guide = p.border;
    Tree::new(|s: &State| &s.tree, |s: &mut State| &mut s.tree, FileNode::label)
        .row(move |node, tree_row| {
            // Material icons: a folder by its name, open or closed as it shows; a file by its type. The
            // tree keeps presses on a leading element for that element, so a file's icon opens
            // it itself, as a press on the name does.
            let item = if node.dir {
                let open = tree_row.expanded.unwrap_or(false);
                TreeItem::new(node.name.clone())
                    .leading(icon(crate::file_icon::folder_shown(&node.path, open, p.theme.dark), 14.0)
                        .help(node.path.clone()).a11y_hidden())
            } else {
                let path = node.path.clone();
                TreeItem::new(node.name.clone()).leading(
                    icon(crate::file_icon::for_path(&node.path, p.theme.dark), 14.0)
                        .help(node.path.clone())
                        .a11y_hidden()
                        .key("file-glyph")
                        .on_press(move |s: &mut State| s.open_path(&path)),
                )
            };
            match entry(node) {
                Some(Entry::Changed { status, staged, additions, deletions, skip }) => {
                    let (letter, color) = match status {
                        ChangeStatus::Added => ("A", p.added),
                        ChangeStatus::Modified => ("M", p.accent),
                        ChangeStatus::Deleted => ("D", p.removed),
                        ChangeStatus::Renamed => ("R", p.accent),
                        ChangeStatus::Untracked => ("U", p.added),
                    };
                    // Shown though it likely needs no review: muted, with why on hover.
                    let color = if skip.is_some() { p.muted } else { color };
                    item.label_color(color).trailing(
                        row()
                            .gap(4.0)
                            .center_y()
                            .children(skip.clone().map(|reason| {
                                label("ignored", p.muted).key("skip-mark").help(format!("Likely needs no review: {reason}"))
                            }))
                            .children((*additions > 0).then(|| label(format!("+{additions}"), p.added)))
                            .children((*deletions > 0).then(|| label(format!("−{deletions}"), p.removed)))
                            .children(staged.then(|| label("S", p.accent)))
                            .child(text(letter).font(SMALL.mono()).color(color)),
                    )
                }
                Some(Entry::Holds) => item.dot(p.accent),
                None => item,
            }
        })
        .on_select(|s: &mut State, id, _| {
            if !s.tree.is_branch(id) {
                let path = id.to_owned();
                s.open_path(&path);
            }
        })
        .on_menu(|s: &mut State, id, at, tx| {
            if let Some(index) = s.changed_index(id) {
                s.file_menu(index, at, tx);
            }
        })
        .scroll_bar(true)
        .style(style)
        .name("Files")
        .build(s, &kit)
        .key("files")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
}
