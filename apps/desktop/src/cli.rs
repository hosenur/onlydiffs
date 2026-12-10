//! Local, JSON-only project commands for scripts and coding agents.

use crate::{
    projects::{Project, Projects},
    review,
};
use serde_json::{Value, json};
use std::io;

const USAGE: &str = "\
onlydiffs projects list
onlydiffs projects create NAME FOLDER [FOLDER ...]
onlydiffs projects add-folder PROJECT FOLDER
onlydiffs projects remove-folder PROJECT FOLDER
onlydiffs projects rename PROJECT NEW_NAME
onlydiffs projects remove PROJECT
onlydiffs sessions [FOLDER ...]
onlydiffs rex-sessions [HOST]
onlydiffs skips FOLDER
onlydiffs check-update

PROJECT is a project ID or an unambiguous name. Removing a project or folder never touches the folders on disk.
`sessions` lists the agent sessions working in FOLDERs, or every reachable one here when none are given. A FOLDER on an SSH host is written HOST:PATH; it is looked for through Rex and herdr-core.
`rex-sessions` lists Claude Code, Codex, OpenCode and Antigravity (`agy`) running directly in Rex panes here, or on HOST through Rex.
`skips` asks Groq, with the key from Settings, to score every changed file in FOLDER (HOST:PATH on a host) for review, without saving the verdicts.
`check-update` says whether a newer release is out, without installing it.";

pub fn run(args: Vec<String>) -> Option<i32> {
    if matches!(args.as_slice(), [flag] if flag == "--version" || flag == "-V") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Some(0);
    }
    if matches!(args.as_slice(), [command] if command == "check-update") {
        return Some(crate::update::check_from_cli());
    }
    if args.first().map(String::as_str) == Some("sessions") {
        let folders: Vec<_> = args[1..].iter().map(|folder| place(folder)).collect();
        let choices = review::runtime().block_on(crate::agents::session_choices(&folders));
        let list: Vec<Value> = choices
            .into_iter()
            .map(|choice| {
                json!({
                    "agent": choice.tie.agent.name(),
                    "host": choice.tie.host,
                    "pid": choice.tie.pid,
                    "cwd": choice.tie.cwd,
                    "name": choice.tie.title,
                    "reachable": choice.unavailable.is_none(),
                    "route": choice.route(),
                    "rex_block": choice.rex.as_ref().map(|pane| &pane.block_id),
                    "herdr_terminal": choice.herdr.as_ref().map(|target| target.address()),
                    "unavailable": choice.unavailable,
                })
            })
            .collect();
        println!("{}", Value::Array(list));
        return Some(0);
    }
    if let [command, folder] = args.as_slice()
        && command == "skips"
    {
        let key = crate::settings::Settings::path()
            .map(|path| crate::settings::Settings::load(&path))
            .and_then(|settings| settings.groq_api_key);
        let Some(key) = key else {
            println!("{}", json!({ "error": "No Groq API key in Settings." }));
            return Some(1);
        };
        let folder = place(folder);
        let root = match &folder.host {
            None => review::resolve(&folder.root),
            Some(host) => review::runtime()
                .block_on(review::resolve_remote(host, &folder.root))
                .map_err(|error| error.message().to_owned()),
        };
        let result = root.map(|root| review::Place { host: folder.host.clone(), root }).and_then(|place| {
            let repo = review::load_repo(&place)?;
            let all = review::list_files(&place)?;
            let ask = crate::skip::Ask::new_files("", &place, &repo, &all, &Default::default());
            let started = std::time::Instant::now();
            let verdicts = review::runtime().block_on(crate::skip::judge(&key, &ask))?;
            Ok((ask.files.len(), verdicts, started.elapsed()))
        });
        return Some(match result {
            Ok((changed, verdicts, took)) => {
                let mut scored: Vec<_> = verdicts.into_iter().collect();
                scored.sort_by(|a, b| a.1.score.cmp(&b.1.score).then_with(|| a.0.cmp(&b.0)));
                let files: Vec<Value> = scored
                    .into_iter()
                    .map(|(path, verdict)| {
                        json!({ "path": path, "score": verdict.score, "below_cutoff": verdict.below_cutoff(), "reason": verdict.reason })
                    })
                    .collect();
                println!("{}", json!({ "changed": changed, "seconds": took.as_secs_f64(), "files": files }));
                0
            }
            Err(error) => {
                println!("{}", json!({ "error": error }));
                1
            }
        });
    }
    if args.first().map(String::as_str) == Some("rex-sessions") {
        return Some(
            match review::runtime().block_on(async {
                match args.get(1) {
                    Some(host) => crate::agents::rex::discover_on(host).await,
                    None => crate::agents::rex::discover().await,
                }
            }) {
                Ok(sessions) => {
                    let list: Vec<Value> = sessions
                        .into_iter()
                        .map(|session| {
                            json!({
                                "agent": session.agent.name(),
                                "pid": session.pid,
                                "cwd": session.cwd,
                                "session_id": session.session_id,
                                "session_label": session.session_label,
                                "block_id": session.block_id,
                                "block_label": session.block_label,
                            })
                        })
                        .collect();
                    println!("{}", Value::Array(list));
                    0
                }
                Err(error) => {
                    println!("{}", json!({ "error": error }));
                    1
                }
            },
        );
    }
    if args.first().map(String::as_str) != Some("projects") {
        return None;
    }
    let result = match args.get(1).map(String::as_str) {
        None | Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            return Some(0);
        }
        Some(_) => Projects::current()
            .ok_or_else(|| "No project state directory.".into())
            .and_then(|store| command(&store, &args[1..])),
    };
    Some(match result {
        Ok(value) => {
            println!("{value}");
            0
        }
        Err(error) => {
            println!("{}", json!({ "error": error }));
            1
        }
    })
}

fn command(store: &Projects, args: &[String]) -> Result<Value, String> {
    let bad = |error: io::Error| error.to_string();
    let value = |project| serde_json::to_value(project).map_err(|error| error.to_string());
    let (action, args) = args.split_first().ok_or(USAGE)?;
    match (action.as_str(), args) {
        ("list", []) => {
            serde_json::to_value(store.try_list().map_err(bad)?).map_err(|error| error.to_string())
        }
        ("create", [name, paths @ ..]) if !paths.is_empty() => {
            let project = Project::from_paths(name, paths)?;
            store.remember(&project).map_err(bad)?;
            value(project)
        }
        ("add-folder", [selector, path]) => {
            let root = review::resolve(path)?;
            value(
                store
                    .edit(selector, |project| {
                        let root = review::Place::local(root);
                        if !project.folders.contains(&root) {
                            project.folders.push(root);
                        }
                        Ok(())
                    })
                    .map_err(bad)?,
            )
        }
        ("remove-folder", [selector, path]) => {
            let resolved = review::resolve(path).ok();
            value(
                store
                    .edit(selector, |project| {
                        let index = project
                            .folders
                            .iter()
                            .position(|folder| {
                                folder.host.is_none()
                                    && (folder.root == *path || resolved.as_ref() == Some(&folder.root))
                            })
                            .ok_or_else(|| {
                                io::Error::other(format!("Folder is not in the project: {path}"))
                            })?;
                        if project.folders.len() == 1 {
                            return Err(io::Error::other(
                                "A project must keep at least one Git folder.",
                            ));
                        }
                        project.folders.remove(index);
                        Ok(())
                    })
                    .map_err(bad)?,
            )
        }
        ("rename", [selector, name]) if !name.trim().is_empty() => value(
            store
                .edit(selector, |project| {
                    project.name = name.trim().to_owned();
                    Ok(())
                })
                .map_err(bad)?,
        ),
        ("remove", [selector]) => value(store.remove(selector).map_err(bad)?),
        _ => Err(format!("Invalid project command.\n{USAGE}")),
    }
}

/// A folder as the CLI is given it: `HOST:PATH` on an SSH host, anything else here.
fn place(folder: &str) -> review::Place {
    match folder.split_once(':') {
        Some((host, path)) if !host.is_empty() && !host.contains('/') && path.starts_with(['/', '~']) => {
            review::Place { host: Some(host.to_owned()), root: path.to_owned() }
        }
        _ => review::Place::local(folder.to_owned()),
    }
}
