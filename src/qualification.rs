use super::{
    EVIDENCE_REF, Evidence, FORMAT, Publication, Qualified, Recipes, Update, check_recipes,
    command, ensure_clean, family_key, fetch_exact, git, global_identity, import_family, init,
    load_evidence, path, published, remote_refs, reusable, validate_family,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    time::Instant,
};
use tempfile::Builder;

fn commit_tree(dir: &Path, tree: &str, parent: Option<&str>, message: &str) -> Result<String> {
    let mut args = vec![
        "-c",
        "user.name=cargo-patches publisher",
        "-c",
        "user.email=cargo-patches@users.noreply.github.com",
        "-c",
        "commit.gpgsign=false",
        "commit-tree",
        tree,
    ];
    if let Some(parent) = parent {
        args.extend(["-p", parent]);
    }
    args.extend(["-m", message]);
    git(dir, &args)
}
fn make_candidate(
    root: &Path,
    staging: &Path,
    tree: &str,
    previous: Option<&str>,
    name: &str,
    source: &str,
    reference: &str,
) -> Result<String> {
    if let Some(previous) = previous {
        git(
            staging,
            &["fetch", "--quiet", "--no-tags", path(root)?, previous],
        )?;
    }
    let commit = commit_tree(
        staging,
        tree,
        previous,
        &format!("Publish {name}\n\nPatch source: {source}"),
    )?;
    git(
        root,
        &["fetch", "--quiet", "--no-tags", path(staging)?, &commit],
    )?;
    git(root, &["update-ref", reference, &commit])?;
    Ok(commit)
}
fn record_update(updates: &mut Vec<Update>, reference: String, old: Option<String>, new: String) {
    updates.push(Update {
        reference,
        old,
        new,
    });
}
pub(super) fn qualify(root: &Path, out: Option<&Path>, full: bool) -> Result<()> {
    ensure!(
        env::var_os("RUSTC_WRAPPER").is_some_and(|v| !v.is_empty())
            || command(
                root,
                "cargo",
                &[
                    "config",
                    "get",
                    "build.rustc-wrapper",
                    "-Z",
                    "unstable-options"
                ]
            )
            .is_ok_and(|output| !output.is_empty()),
        "mandatory managed sccache wrapper must be configured"
    );
    let start = Instant::now();
    let source = ensure_clean(root)?;
    let recipes: Recipes = serde_json::from_slice(&fs::read(root.join("packages.json"))?)?;
    check_recipes(&recipes)?;
    let refs = remote_refs(root)?;
    let evidence = load_evidence(root, &refs)?;
    let global = global_identity(root)?;
    let mut qualified = BTreeMap::new();
    let mut expected = BTreeMap::new();
    let mut updates = Vec::new();
    let mut bundle_refs = Vec::new();
    let mut parents = BTreeSet::new();
    let mut executed = 0;
    // Keep imported workspaces in the runner's ordinary workspace filesystem.
    // The managed Cargo runtime has a private /tmp mount, so placing Cargo
    // project roots under /tmp collides with that runtime's mount cleanup.
    let scratch_parent = env::var_os("RUNNER_TEMP").map(PathBuf::from).unwrap_or(
        root.parent()
            .context("missing checkout parent")?
            .to_path_buf(),
    );
    let scratch = Builder::new()
        .prefix("cargo-patches-")
        .tempdir_in(scratch_parent)?;
    for (family, packages) in &recipes {
        let key = family_key(root, &global, family, packages)?;
        let branch = format!("refs/heads/generated/{family}");
        let (previous, latest) = published(&refs, family)?;
        expected.insert(branch.clone(), previous.clone());
        if !full && reusable(evidence.as_ref(), family, &key, previous.as_ref()) {
            println!(
                "{family}: reuse qualified published {}",
                previous.as_deref().context("missing previous")?
            );
            qualified.insert(
                family.clone(),
                Qualified {
                    key,
                    commit: previous.context("missing previous")?,
                },
            );
            continue;
        }
        executed += 1;
        let temp = scratch.path().join(family);
        fs::create_dir(&temp)?;
        let begin = Instant::now();
        let staging = import_family(root, &temp, family, packages)?;
        let tree = git(&staging, &["write-tree"])?;
        println!("{family}: import {:.3}s", begin.elapsed().as_secs_f64());
        let validation = Instant::now();
        validate_family(root, &temp, &staging, family, packages)?;
        println!(
            "{family}: validation {:.3}s",
            validation.elapsed().as_secs_f64()
        );
        if out.is_some() {
            if let Some(old) = &previous {
                fetch_exact(root, &branch, old)?;
            }
            let unchanged = previous
                .as_ref()
                .map(|old| git(root, &["rev-parse", &format!("{old}^{{tree}}")]))
                .transpose()?
                .as_ref()
                == Some(&tree);
            let commit = if unchanged {
                previous.context("unchanged family without previous")?
            } else {
                let candidate_ref = format!("refs/patch-candidates/families/{family}");
                let commit = make_candidate(
                    root,
                    &staging,
                    &tree,
                    previous.as_deref(),
                    family,
                    &source,
                    &candidate_ref,
                )?;
                if let Some(parent) = &previous {
                    parents.insert(parent.clone());
                }
                bundle_refs.push(candidate_ref);
                let tag = format!(
                    "refs/tags/{family}-v0.0.{}",
                    latest.checked_add(1).context("tag overflow")?
                );
                record_update(&mut updates, branch, previous, commit.clone());
                expected.insert(tag.clone(), None);
                record_update(&mut updates, tag, None, commit.clone());
                commit
            };
            qualified.insert(family.clone(), Qualified { key, commit });
        }
        fs::remove_dir_all(&temp)?;
    }
    println!(
        "Qualification: {executed}/{} families executed, {} reused, {:.3}s total",
        recipes.len(),
        recipes.len() - executed,
        start.elapsed().as_secs_f64()
    );
    if let Some(out) = out {
        // Only a successful complete check produces the publication bundle.
        // Evidence and generated ref updates are committed by one atomic push.
        ensure!(!out.exists(), "publication output directory already exists");
        fs::create_dir_all(out)?;
        let previous = refs.get(EVIDENCE_REF).cloned();
        if let Some(old) = &previous {
            fetch_exact(root, EVIDENCE_REF, old)?;
            parents.insert(old.clone());
        }
        let stage = scratch.path().join("evidence");
        init(&stage)?;
        let evidence = Evidence {
            format: FORMAT,
            source: source.clone(),
            families: qualified,
        };
        fs::write(
            stage.join("evidence.json"),
            serde_json::to_string_pretty(&evidence)? + "\n",
        )?;
        git(&stage, &["add", "evidence.json"])?;
        let tree = git(&stage, &["write-tree"])?;
        let commit = make_candidate(
            root,
            &stage,
            &tree,
            previous.as_deref(),
            "qualification-evidence",
            &source,
            "refs/patch-candidates/evidence",
        )?;
        bundle_refs.push("refs/patch-candidates/evidence".into());
        expected.insert(EVIDENCE_REF.into(), previous.clone());
        record_update(&mut updates, EVIDENCE_REF.into(), previous, commit);
        let bundle = out.join("changes.bundle");
        let mut args = vec!["bundle", "create", path(&bundle)?];
        args.extend(bundle_refs.iter().map(String::as_str));
        let exclusions: Vec<String> = parents.into_iter().map(|p| format!("^{p}")).collect();
        args.extend(exclusions.iter().map(String::as_str));
        git(root, &args)?;
        let publication = Publication {
            format: FORMAT,
            source,
            expected,
            updates,
        };
        fs::write(
            out.join("publication.json"),
            serde_json::to_string_pretty(&publication)? + "\n",
        )?;
        for reference in bundle_refs {
            git(root, &["update-ref", "-d", &reference])?;
        }
    }
    Ok(())
}
