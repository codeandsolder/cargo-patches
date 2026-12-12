use super::{
    EVIDENCE_REF, Evidence, FORMAT, MAIN_REF, Publication, Recipes, Refs, check_recipes,
    ensure_clean, family_name, fetch_exact, git, hex, live, path, published, remote_refs,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

fn valid_ref(reference: &str) -> bool {
    reference == EVIDENCE_REF
        || reference
            .strip_prefix("refs/heads/generated/")
            .is_some_and(family_name)
        || reference
            .strip_prefix("refs/tags/")
            .and_then(|s| s.rsplit_once("-v0.0."))
            .is_some_and(|(family, number)| {
                family_name(family)
                    && number
                        .parse::<u64>()
                        .is_ok_and(|n| n > 0 && n.to_string() == number)
            })
}
fn validate_publication_inventory(p: &Publication, refs: &Refs, recipes: &Recipes) -> Result<()> {
    check_recipes(recipes)?;
    let updates: BTreeMap<_, _> = p
        .updates
        .iter()
        .map(|u| (u.reference.as_str(), u))
        .collect();
    let mut expected = BTreeMap::from([(EVIDENCE_REF.to_owned(), refs.get(EVIDENCE_REF).cloned())]);
    let mut count = 1;
    for family in recipes.keys() {
        let branch = format!("refs/heads/generated/{family}");
        let (previous, latest) = published(refs, family)?;
        expected.insert(branch.clone(), previous.clone());
        if let Some(u) = updates.get(branch.as_str()) {
            ensure!(u.old == previous, "stale family update: {family}");
            let tag = format!(
                "refs/tags/{family}-v0.0.{}",
                latest.checked_add(1).context("tag overflow")?
            );
            let tagged = updates
                .get(tag.as_str())
                .context("family update lacks its next immutable tag")?;
            ensure!(
                tagged.old.is_none() && tagged.new == u.new,
                "branch/tag update mismatch: {family}"
            );
            expected.insert(tag, None);
            count += 2;
        }
    }
    ensure!(
        expected == p.expected && count == p.updates.len(),
        "publication contains missing, extra or stale refs"
    );
    Ok(())
}
pub(super) fn publish(root: &Path, artifact: &Path) -> Result<()> {
    let p: Publication = serde_json::from_slice(&fs::read(artifact.join("publication.json"))?)?;
    ensure!(
        p.format == FORMAT && hex(&p.source, 40) && ensure_clean(root)? == p.source,
        "publication artifact does not match checked-out source"
    );
    let refs = remote_refs(root)?;
    if refs.get(MAIN_REF) != Some(&p.source) {
        println!("Skipping stale patch queue revision; newer main CI will publish");
        return Ok(());
    }
    ensure!(
        p.expected
            .iter()
            .all(|(r, old)| valid_ref(r) && old.as_ref().is_none_or(|sha| hex(sha, 40))),
        "invalid expected ref"
    );
    let mut seen = BTreeSet::new();
    ensure!(
        p.updates.iter().all(|u| valid_ref(&u.reference)
            && hex(&u.new, 40)
            && p.expected.get(&u.reference) == Some(&u.old)
            && seen.insert(&u.reference)),
        "invalid publication updates"
    );
    ensure!(
        seen.contains(&EVIDENCE_REF.to_owned()),
        "missing qualification evidence update"
    );
    for (reference, old) in &p.expected {
        ensure!(
            refs.get(reference) == old.as_ref(),
            "publication changed since qualification: {reference}"
        );
    }
    let recipes: Recipes = serde_json::from_slice(&fs::read(root.join("packages.json"))?)?;
    validate_publication_inventory(&p, &refs, &recipes)?;
    // Fetch only the exact old objects required by the incremental bundle.
    let mut fetched = BTreeSet::new();
    for u in &p.updates {
        if let Some(old) = &u.old
            && fetched.insert(old)
        {
            fetch_exact(root, &u.reference, old)?;
        }
    }
    let bundle = artifact.join("changes.bundle");
    git(root, &["bundle", "verify", path(&bundle)?])?;
    git(
        root,
        &[
            "fetch",
            "--quiet",
            "--no-tags",
            path(&bundle)?,
            "refs/patch-candidates/*:refs/patch-candidates/*",
        ],
    )?;
    for u in &p.updates {
        ensure!(
            git(root, &["cat-file", "-t", &u.new])? == "commit",
            "publication update must identify a commit"
        );
        if u.reference.starts_with("refs/heads/") {
            let parents = git(root, &["rev-list", "--parents", "-n1", &u.new])?;
            let mut ids = parents.split_whitespace();
            ensure!(
                ids.next() == Some(u.new.as_str())
                    && ids.next() == u.old.as_deref()
                    && ids.next().is_none(),
                "publication would not preserve exact parent"
            );
        }
    }
    let evidence_update = p
        .updates
        .iter()
        .find(|u| u.reference == EVIDENCE_REF)
        .context("missing evidence update")?;
    let evidence: Evidence = serde_json::from_str(&git(
        root,
        &["show", &format!("{}:evidence.json", evidence_update.new)],
    )?)?;
    ensure!(
        evidence.format == FORMAT
            && evidence.source == p.source
            && evidence.families.keys().eq(recipes.keys()),
        "qualification inventory mismatch"
    );
    for (family, q) in &evidence.families {
        let branch = format!("refs/heads/generated/{family}");
        let head = p
            .updates
            .iter()
            .find(|u| u.reference == branch)
            .map(|u| &u.new)
            .or_else(|| refs.get(&branch));
        ensure!(
            head == Some(&q.commit) && hex(&q.key, 64),
            "qualification does not identify published family {family}"
        );
    }
    if remote_refs(root)?.get(MAIN_REF) != Some(&p.source) {
        println!("Main changed during preparation; newer CI will publish");
        return Ok(());
    }
    let leases: Vec<String> = p
        .updates
        .iter()
        .map(|u| {
            format!(
                "--force-with-lease={}:{}",
                u.reference,
                u.old.as_deref().unwrap_or("")
            )
        })
        .collect();
    let refspecs: Vec<String> = p
        .updates
        .iter()
        .map(|u| format!("{}:{}", u.new, u.reference))
        .collect();
    let mut args = vec!["push", "--atomic"];
    args.extend(leases.iter().map(String::as_str));
    args.push("origin");
    args.extend(refspecs.iter().map(String::as_str));
    live(root, "git", &args)?;
    println!("Published {} ref updates atomically", p.updates.len());
    Ok(())
}
