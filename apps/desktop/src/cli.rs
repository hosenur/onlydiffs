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
onlydiffs rex-sessions
onlydiffs check-update

PROJECT is a project ID or an unambiguous name. Removing a project or folder never touches the folders on disk.
`sessions` lists the Claude Code sessions working in FOLDERs, or every reachable one when none are given.
`rex-sessions` lists Claude Code, Codex and OpenCode running directly in local Rex panes.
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
        let folders: Vec<_> = args[1..].iter().map(std::path::PathBuf::from).collect();
        let choices = review::runtime().block_on(crate::agents::session_choices(&folders));
        let list: Vec<Value> = choices
            .into_iter()
            .filter(|choice| choice.tie.agent == crate::Agent::Claude)
            .map(|choice| {
                json!({
                    "pid": choice.tie.pid,
                    "cwd": choice.tie.cwd,
                    "name": choice.tie.title,
                    "reachable": choice.unavailable.is_none(),
                    "route": choice.route(),
                    "rex_block": choice.rex.as_ref().map(|pane| &pane.block_id),
                    "unavailable": choice.unavailable,
                })
            })
            .collect();
        println!("{}", Value::Array(list));
        return Some(0);
    }
    if args.first().map(String::as_str) == Some("rex-sessions") {
        return Some(
            match review::runtime().block_on(crate::agents::rex::discover()) {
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
                            .position(|folder| folder == path || resolved.as_ref() == Some(folder))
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
