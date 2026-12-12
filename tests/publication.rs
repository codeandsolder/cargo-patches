use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("start git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("Git text")
        .trim()
        .to_owned()
}

fn setup(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "Patch qualification fixture"]);
    git(dir, &["config", "user.email", "fixture@example.invalid"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
}

fn commit(dir: &Path, name: &str) -> String {
    git(dir, &["add", "--all"]);
    git(dir, &["commit", "-qm", name]);
    git(dir, &["rev-parse", "HEAD"])
}

struct Fixture {
    _scratch: TempDir,
    remote: PathBuf,
    source: PathBuf,
    checkout: PathBuf,
    artifact: PathBuf,
    plan: Value,
    family_commit: String,
    evidence_commit: String,
}

impl Fixture {
    fn new() -> Self {
        let scratch = TempDir::new().expect("temporary repo");
        let remote = scratch.path().join("remote.git");
        let source = scratch.path().join("source");
        let checkout = scratch.path().join("checkout");
        let artifact = scratch.path().join("artifact");
        let family = scratch.path().join("family");
        let evidence = scratch.path().join("evidence");
        for dir in [&remote, &source, &artifact, &family, &evidence] {
            fs::create_dir(dir).expect("fixture directory");
        }
        git(&remote, &["init", "-q", "--bare", "-b", "main"]);
        setup(&source);
        fs::write(
            source.join("packages.json"),
            r#"{"alpha":[{"name":"alpha","version":"1.0.0","patch":"patches/alpha.patch"}]}"#,
        )
        .expect("recipes");
        let revision = commit(&source, "source");
        git(
            &source,
            &[
                "remote",
                "add",
                "origin",
                remote.to_str().expect("remote path"),
            ],
        );
        git(&source, &["push", "-q", "origin", "main"]);

        setup(&family);
        fs::write(family.join("payload"), "qualified family").expect("payload");
        let family_commit = commit(&family, "family");
        setup(&evidence);
        fs::write(evidence.join("evidence.json"),json!({"format":1,"source":revision,"families":{"alpha":{"key":"a".repeat(64),"commit":family_commit}}}).to_string()).expect("evidence");
        let evidence_commit = commit(&evidence, "qualification");
        for (dir, sha, reference) in [
            (
                &family,
                &family_commit,
                "refs/patch-candidates/families/alpha",
            ),
            (
                &evidence,
                &evidence_commit,
                "refs/patch-candidates/evidence",
            ),
        ] {
            git(
                &source,
                &[
                    "fetch",
                    "-q",
                    "--no-tags",
                    dir.to_str().expect("fixture path"),
                    sha,
                ],
            );
            git(&source, &["update-ref", reference, sha]);
        }
        git(
            &source,
            &[
                "bundle",
                "create",
                artifact
                    .join("changes.bundle")
                    .to_str()
                    .expect("bundle path"),
                "refs/patch-candidates/families/alpha",
                "refs/patch-candidates/evidence",
            ],
        );
        let plan = json!({
            "format":1,"source":revision,
            "expected":{"refs/heads/generated/alpha":null,"refs/tags/alpha-v0.0.1":null,"refs/heads/ci/qualified-families":null},
            "updates":[
                {"reference":"refs/heads/generated/alpha","old":null,"new":family_commit},
                {"reference":"refs/tags/alpha-v0.0.1","old":null,"new":family_commit},
                {"reference":"refs/heads/ci/qualified-families","old":null,"new":evidence_commit}
            ]
        });
        git(
            scratch.path(),
            &[
                "clone",
                "-q",
                "--branch",
                "main",
                remote.to_str().expect("remote path"),
                checkout.to_str().expect("checkout path"),
            ],
        );
        Self {
            _scratch: scratch,
            remote,
            source,
            checkout,
            artifact,
            plan,
            family_commit,
            evidence_commit,
        }
    }
    fn publish(&self) -> Output {
        fs::write(
            self.artifact.join("publication.json"),
            self.plan.to_string(),
        )
        .expect("publication plan");
        Command::new(env!("CARGO_BIN_EXE_cargo-patches"))
            .current_dir(&self.checkout)
            .args(["publish", self.artifact.to_str().expect("artifact path")])
            .output()
            .expect("start publisher")
    }
    fn assert_unpublished(&self) {
        assert!(
            git(
                &self.remote,
                &[
                    "for-each-ref",
                    "--format=%(refname)",
                    "refs/heads/generated",
                    "refs/heads/ci",
                    "refs/tags"
                ]
            )
            .is_empty()
        );
    }
}

#[test]
fn exact_bundle_publishes_family_tag_and_evidence() {
    let f = Fixture::new();
    let output = f.publish();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        git(&f.remote, &["rev-parse", "refs/heads/generated/alpha"]),
        f.family_commit
    );
    assert_eq!(
        git(&f.remote, &["rev-parse", "refs/tags/alpha-v0.0.1"]),
        f.family_commit
    );
    assert_eq!(
        git(
            &f.remote,
            &["rev-parse", "refs/heads/ci/qualified-families"]
        ),
        f.evidence_commit
    );
}

#[test]
fn stale_main_revision_cannot_publish() {
    let f = Fixture::new();
    fs::write(f.source.join("README.md"), "new main").expect("new source");
    commit(&f.source, "newer revision");
    git(&f.source, &["push", "-q", "origin", "main"]);
    let output = f.publish();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    f.assert_unpublished();
}

#[test]
fn a_missing_immutable_tag_prevents_the_entire_publication() {
    let mut f = Fixture::new();
    f.plan["expected"]
        .as_object_mut()
        .expect("expected refs")
        .remove("refs/tags/alpha-v0.0.1");
    f.plan["updates"].as_array_mut().expect("updates").remove(1);
    let output = f.publish();
    assert!(!output.status.success());
    f.assert_unpublished();
}

#[cfg(unix)]
#[test]
fn remote_rejection_does_not_partially_publish() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let hook = f.remote.join("hooks/update");
    fs::write(
        &hook,
        "#!/bin/sh\n[ \"$1\" != refs/heads/ci/qualified-families ]\n",
    )
    .expect("rejection hook");
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).expect("executable hook");
    let output = f.publish();
    assert!(!output.status.success());
    f.assert_unpublished();
}
