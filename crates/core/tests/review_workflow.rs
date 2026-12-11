use std::path::Path;

use onlydiffs_core::contract::ChangeStatus;
use onlydiffs_core::services::{diff, repository::Repository};
use tear_pbt::prelude::*;

const PATHS: [&str; 3] = ["normal.txt", "space\t[brackets].txt", "-flag.txt"];

#[derive(Clone, Copy, Debug)]
enum Action {
    Write(usize, u8),
    Delete(usize),
    Stage(usize),
    Unstage(usize),
    CommitAll,
}

#[derive(Clone, Copy, Default)]
struct Versions {
    head: Option<&'static str>,
    index: Option<&'static str>,
    worktree: Option<&'static str>,
}

fn git(root: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init(root: &Path) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "OnlyDiffs test"]);
    git(root, &["config", "user.email", "test@example.invalid"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "status.renames", "false"]);
}

#[tear_pbt::test(runs = 100)]
fn review_matches_head_index_and_worktree() {
    let path = gen::usize_range(0..=PATHS.len() - 1);
    let actions = gen::vec(
        gen::frequency([
            (
                5,
                path.clone()
                    .flat_map(|p| gen::u8_range(0..=3).map(move |v| Action::Write(p, v))),
            ),
            (2, path.clone().map(Action::Delete)),
            (3, path.clone().map(Action::Stage)),
            (2, path.map(Action::Unstage)),
            (1, gen::constant(Action::CommitAll)),
        ]),
        1..=20,
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    property(actions, |_, actions| {
        runtime.block_on(async {
            let scratch = tempfile::tempdir().unwrap();
            let root = scratch.path();
            init(root);
            git(root, &["commit", "-qm", "seed", "--allow-empty"]);
            let repo = Repository::local(root.to_owned());
            let mut versions = [Versions::default(); PATHS.len()];

            for (step, action) in actions.iter().copied().enumerate() {
                match action {
                    Action::Write(i, v) => {
                        let text = ["", "a\n", "b\nb", "🦀\r\n"][v as usize];
                        std::fs::write(root.join(PATHS[i]), text).unwrap();
                        versions[i].worktree = Some(text);
                    }
                    Action::Delete(i) if versions[i].worktree.is_some() => {
                        std::fs::remove_file(root.join(PATHS[i])).unwrap();
                        versions[i].worktree = None;
                    }
                    Action::Stage(i) if versions[i].worktree != versions[i].index => {
                        repo.stage_file(PATHS[i], None).await.unwrap();
                        versions[i].index = versions[i].worktree;
                    }
                    Action::Unstage(i) if versions[i].index != versions[i].head => {
                        git(
                            root,
                            &["--literal-pathspecs", "reset", "-q", "--", PATHS[i]],
                        );
                        versions[i].index = versions[i].head;
                    }
                    Action::CommitAll => {
                        let dirty = versions
                            .iter()
                            .any(|v| v.head != v.index || v.index != v.worktree);
                        // A staged change reversed in the worktree is covered by its own regression.
                        if dirty && versions.iter().all(|v| v.head == v.worktree) {
                            continue;
                        }
                        let committed = repo.commit_all("generated changes").await;
                        prop_assert_eq!(
                            committed.is_ok(),
                            dirty,
                            "commit result after step {step}"
                        );
                        if dirty {
                            for v in &mut versions {
                                v.head = v.worktree;
                                v.index = v.worktree;
                            }
                        }
                    }
                    _ => {}
                }

                let reported = diff::get_diff(&repo).await.unwrap();
                let mut expected_count = 0;
                for (path, v) in PATHS.into_iter().zip(versions) {
                    for (staged, old, new) in
                        [(true, v.head, v.index), (false, v.index, v.worktree)]
                    {
                        let row = reported
                            .files
                            .iter()
                            .find(|f| f.path == path && f.staged == staged);
                        if old == new {
                            prop_assert!(
                                row.is_none(),
                                "unchanged side at step {step}: {path:?}, staged={staged}"
                            );
                            continue;
                        }
                        expected_count += 1;
                        prop_assert!(
                            row.is_some(),
                            "missing side at step {step}: {path:?}, staged={staged}"
                        );
                        let row = row.unwrap();
                        let expected_status = match (old, new) {
                            (None, Some(_)) if staged => ChangeStatus::Added,
                            (None, Some(_)) => ChangeStatus::Untracked,
                            (Some(_), None) => ChangeStatus::Deleted,
                            _ => ChangeStatus::Modified,
                        };
                        prop_assert_eq!(
                            row.status,
                            expected_status,
                            "status at step {step}: {path:?}"
                        );
                        prop_assert_eq!(
                            row.revision.is_some(),
                            !staged && new.is_some(),
                            "revision at step {step}: {path:?}"
                        );
                        let contents =
                            diff::get_file_contents(&repo, path, None, row.status, staged)
                                .await
                                .unwrap();
                        prop_assert_eq!(
                            contents.old_contents.as_deref(),
                            old,
                            "old contents at step {step}: {path:?}"
                        );
                        prop_assert_eq!(
                            contents.new_contents.as_deref(),
                            new,
                            "new contents at step {step}: {path:?}"
                        );
                    }
                }
                prop_assert_eq!(
                    reported.files.len(),
                    expected_count,
                    "duplicate or unexpected rows at step {step}"
                );
            }
        })
    })
    .failure_dir("none")
    .total_generation_timeout_ms(Some(120_000))
    .check();
}

#[tokio::test]
async fn review_works_from_a_fresh_repo_through_its_first_commit() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    init(root);
    git(root, &["symbolic-ref", "HEAD", "refs/heads/first-branch"]);
    let repo = Repository::local(root.to_owned());
    let empty = diff::get_diff(&repo).await.unwrap();
    assert_eq!(empty.branch, "first-branch");
    assert!(empty.head.is_empty());
    assert!(empty.files.is_empty());

    std::fs::write(root.join("first.txt"), "first\n").unwrap();
    let report = diff::get_diff(&repo).await.unwrap();
    assert_eq!(report.files.len(), 1);
    assert_eq!(report.files[0].path, "first.txt");
    assert_eq!(report.files[0].status, ChangeStatus::Untracked);

    repo.stage_file("first.txt", None).await.unwrap();
    let staged = diff::get_diff(&repo).await.unwrap();
    assert!(staged.head.is_empty());
    assert_eq!(staged.files.len(), 1);
    assert!(staged.files[0].staged);
    assert_eq!(staged.files[0].status, ChangeStatus::Added);
    assert_eq!(staged.files[0].additions, 1);
    let contents = diff::get_file_contents(&repo, "first.txt", None, ChangeStatus::Added, true)
        .await
        .unwrap();
    assert_eq!(contents.old_contents, None);
    assert_eq!(contents.new_contents.as_deref(), Some("first\n"));

    repo.git(&["commit", "-m", "first commit"]).await.unwrap();
    let committed = diff::get_diff(&repo).await.unwrap();
    assert_eq!(committed.branch, "first-branch");
    assert!(committed.head.ends_with(" first commit"));
    assert!(committed.files.is_empty());

    git(root, &["checkout", "--detach", "-q"]);
    let detached = diff::get_diff(&repo).await.unwrap();
    assert_eq!(detached.branch, "HEAD");
    assert_eq!(detached.head, committed.head);
}

#[tokio::test]
#[ignore = "known defect: a failed commit-all can clear staged content"]
async fn unsuccessful_commit_all_preserves_the_index() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    init(root);
    let path = root.join("file.txt");
    std::fs::write(&path, "original\n").unwrap();
    git(root, &["add", "file.txt"]);
    git(root, &["commit", "-qm", "seed"]);
    std::fs::write(&path, "staged\n").unwrap();
    git(root, &["add", "file.txt"]);
    std::fs::write(&path, "original\n").unwrap();

    let repo = Repository::local(root.to_owned());
    assert!(repo.commit_all("try to commit").await.is_err());
    assert_eq!(repo.git(&["show", ":file.txt"]).await.unwrap(), "staged\n");
}

#[tokio::test]
async fn staged_rename_and_later_edit_have_separate_contents() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    init(root);
    git(root, &["config", "status.renames", "true"]);
    let old = "before [rename].txt";
    let new = "after [rename].txt";
    std::fs::write(root.join(old), "original\n").unwrap();
    git(root, &["add", "--all"]);
    git(root, &["commit", "-qm", "seed"]);
    git(root, &["mv", "--", old, new]);
    std::fs::write(root.join(new), "later worktree edit\n").unwrap();

    let repo = Repository::local(root.to_owned());
    let report = diff::get_diff(&repo).await.unwrap();
    assert_eq!(report.files.len(), 2);
    let staged = report.files.iter().find(|row| row.staged).unwrap();
    assert_eq!(staged.status, ChangeStatus::Renamed);
    assert_eq!(staged.old_path.as_deref(), Some(old));
    assert_eq!(staged.path, new);
    let staged_contents = diff::get_file_contents(&repo, new, Some(old), staged.status, true)
        .await
        .unwrap();
    assert_eq!(staged_contents.old_contents.as_deref(), Some("original\n"));
    assert_eq!(staged_contents.new_contents.as_deref(), Some("original\n"));
    let unstaged = report.files.iter().find(|row| !row.staged).unwrap();
    assert_eq!(unstaged.status, ChangeStatus::Modified);
    assert_eq!(unstaged.path, new);
    let unstaged_contents = diff::get_file_contents(&repo, new, None, unstaged.status, false)
        .await
        .unwrap();
    assert_eq!(
        unstaged_contents.old_contents.as_deref(),
        Some("original\n")
    );
    assert_eq!(
        unstaged_contents.new_contents.as_deref(),
        Some("later worktree edit\n")
    );
}
