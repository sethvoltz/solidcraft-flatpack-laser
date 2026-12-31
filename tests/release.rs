//! Runs the release scripts in .github in small git repos.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(program: &str, args: &[&str], dir: &Path) -> String {
    let out = Command::new(program).args(args).current_dir(dir).env("GITHUB_REPOSITORY", "me/plugin").output().unwrap();
    assert!(out.status.success(), "{program} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn commit(dir: &Path, message: &str) {
    let identity = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
    run("git", &[&identity[..], &["commit", "-q", "--allow-empty", "-m", message]].concat(), dir);
}

/// A repo with these tags on its first commit.
fn repo(test: &str, tags: &[&str]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("next-version-{test}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    run("git", &["init", "-q"], &dir);
    commit(&dir, "feat!: start");
    for tag in tags {
        run("git", &["-c", "tag.gpgsign=false", "tag", tag], &dir);
    }
    dir
}

fn next(dir: &Path) -> String {
    run(concat!(env!("CARGO_MANIFEST_DIR"), "/.github/next-version.sh"), &[], dir)
}

fn after(test: &str, messages: &[&str]) -> String {
    let dir = repo(test, &["v1.2.3"]);
    messages.iter().for_each(|m| commit(&dir, m));
    next(&dir)
}

#[test]
fn each_type_bumps_its_part() {
    assert_eq!(after("fix", &["fix: a"]), "1.2.4");
    assert_eq!(after("perf", &["perf(scope): a"]), "1.2.4");
    assert_eq!(after("feat", &["feat(scope): a"]), "1.3.0");
    assert_eq!(after("breaking", &["feat!: a"]), "2.0.0");
    assert_eq!(after("breaking-scope", &["fix(scope)!: a"]), "2.0.0");
}

#[test]
fn the_largest_bump_wins_in_any_order() {
    assert_eq!(after("fix-last", &["feat: a", "fix: b"]), "1.3.0");
    assert_eq!(after("fix-first", &["fix: a", "feat: b"]), "1.3.0");
    assert_eq!(after("breaking-first", &["fix!: a", "feat: b"]), "2.0.0");
}

#[test]
fn other_commits_release_nothing() {
    assert_eq!(after("none", &[]), "");
    assert_eq!(after("other", &["docs: a", "ci: b", "build(deps): c", "feature: d", "Fix things"]), "");
}

#[test]
fn text_below_the_subject_is_ignored() {
    assert_eq!(after("body", &["build(deps): a\n\nfeat!: from a changelog\nBREAKING CHANGE: theirs"]), "");
}

#[test]
fn counts_from_the_highest_release_tag() {
    let dir = repo("tags", &["v0.9.0", "v0.10.0", "v2.0.0-rc.1", "vNext"]);
    commit(&dir, "fix: a");
    assert_eq!(next(&dir), "0.10.1");
}

#[test]
fn a_rerun_after_the_release_does_nothing() {
    let dir = repo("rerun", &["v1.0.0"]);
    commit(&dir, "feat: a");
    assert_eq!(next(&dir), "1.1.0");
    run("git", &["-c", "tag.gpgsign=false", "tag", "v1.1.0"], &dir);
    assert_eq!(next(&dir), "");
}

fn notes(dir: &Path, version: &str) -> String {
    run(concat!(env!("CARGO_MANIFEST_DIR"), "/.github/release-notes.sh"), &[version], dir)
}

#[test]
fn notes_group_commits_oldest_first_and_leave_out_the_rest() {
    let dir = repo("notes", &["v1.2.3"]);
    let messages = [
        "fix: first fix", "feat(svg): new thing", "docs: skipped", "fix(dialog)!: changed: a thing",
        "Not conventional", "fix: second fix\n\nfeat: not a subject", "perf: faster", "revert: old idea",
    ];
    let hashes = messages.map(|m| {
        commit(&dir, m);
        run("git", &["rev-parse", "--short", "HEAD"], &dir)
    });
    let [fix1, feat, _, breaking, _, fix2, perf, revert] = &hashes;
    let expected = format!(
        "## Breaking changes\n\n- **dialog:** changed: a thing ({breaking})\n\n\
         ## Features\n\n- **svg:** new thing ({feat})\n\n\
         ## Bug fixes\n\n- first fix ({fix1})\n- second fix ({fix2})\n\n\
         ## Performance\n\n- faster ({perf})\n\n\
         ## Reverts\n\n- old idea ({revert})\n\n\
         [All changes](https://github.com/me/plugin/compare/v1.2.3...v2.0.0)"
    );
    assert_eq!(notes(&dir, "2.0.0"), expected);
}

/// Whether check-version.sh accepts this version in the manifest, and what it prints.
fn check(dir: &Path, version: &str) -> (bool, String) {
    std::fs::write(dir.join("solidcraft-workshop.json"), format!("{{\"version\": \"{version}\"}}")).unwrap();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/.github/check-version.sh");
    let out = Command::new(script).current_dir(dir).output().unwrap();
    (out.status.success(), String::from_utf8(out.stdout).unwrap().trim().to_owned())
}

#[test]
fn the_manifest_needs_the_next_version_before_a_release() {
    let dir = repo("check-release", &["v1.2.3"]);
    commit(&dir, "feat: a");
    let error = |have| (false, format!("::error file=solidcraft-workshop.json::Set \"version\" to 1.3.0, not {have}"));
    assert_eq!(check(&dir, "1.3.0"), (true, String::new()));
    assert_eq!(check(&dir, "1.2.3"), error("1.2.3"));
    assert_eq!(check(&dir, "1.2.4"), error("1.2.4"));
}

#[test]
fn the_manifest_keeps_the_last_version_without_a_release() {
    let dir = repo("check-none", &["v1.2.3"]);
    commit(&dir, "docs: a");
    assert_eq!(check(&dir, "1.2.3"), (true, String::new()));
    assert_eq!(check(&dir, "1.2.4"), (false, "::error file=solidcraft-workshop.json::Set \"version\" to 1.2.3, not 1.2.4".to_owned()));
}

/// The Workshop shows its own manifest, so it has to say what plugin.json does.
#[test]
fn the_workshop_manifest_matches_the_plugin() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path| serde_json::from_str::<Value>(&std::fs::read_to_string(root.join(path)).unwrap()).unwrap();
    let (workshop, plugin) = (read("solidcraft-workshop.json"), read("plugin/plugin.json"));
    for (theirs, ours) in [("id", "id"), ("name", "name"), ("summary", "description"), ("min_app_version", "min_host_version")] {
        assert_eq!(workshop[theirs], plugin[ours], "{theirs}");
    }
    let permissions: Vec<_> = plugin["runtime"]["permissions"].as_object().unwrap().keys().collect();
    assert_eq!(workshop["permissions"], serde_json::json!(permissions));
    for file in workshop["files"].as_array().unwrap() {
        if let Some(path) = file["path"].as_str() {
            assert!(std::fs::read(root.join(path)).unwrap().starts_with(b"\x89PNG\r\n\x1a\n"), "{path} is a PNG");
        }
    }
}
