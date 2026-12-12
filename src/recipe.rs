use super::{
    command, digest, family_name, git, hex, init, live, package_name, path, relative_path, text,
    tracked_inputs,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Recipe {
    name: String,
    pub(super) patch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rev: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace_packages: Option<Vec<Member>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    replacements: Vec<Replacement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    exclude_files: Vec<Exclusion>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Member {
    name: String,
    manifest: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Replacement {
    from: String,
    count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rev: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Exclusion {
    path: String,
    checksum: String,
}
pub(super) type Recipes = BTreeMap<String, Vec<Recipe>>;
fn git_source(url: Option<&str>, branch: Option<&str>, rev: Option<&str>) -> Result<()> {
    let url = url.context("missing Git URL")?;
    let suffix = url
        .strip_prefix("https://github.com/")
        .and_then(|s| s.strip_suffix(".git"))
        .context("invalid Git URL")?;
    ensure!(
        suffix.split('/').count() == 2
            && suffix.split('/').all(|p| !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))),
        "invalid Git URL"
    );
    ensure!(
        branch.is_some_and(|s| !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))),
        "invalid Git branch"
    );
    ensure!(rev.is_some_and(|s| hex(s, 40)), "invalid Git revision");
    Ok(())
}
pub(super) fn check_recipes(recipes: &Recipes) -> Result<()> {
    ensure!(!recipes.is_empty(), "empty recipe inventory");
    for (family, packages) in recipes {
        ensure!(
            family_name(family) && !packages.is_empty(),
            "invalid family {family}"
        );
        let mut names = BTreeSet::new();
        for pkg in packages {
            ensure!(
                package_name(&pkg.name)
                    && names.insert(&pkg.name)
                    && pkg.patch == format!("patches/{}.patch", pkg.name),
                "invalid package {}",
                pkg.name
            );
            if let Some(version) = &pkg.version {
                let (core, suffix) = version
                    .split_once('-')
                    .map_or((version.as_str(), None), |(a, b)| (a, Some(b)));
                ensure!(
                    core.split('.').count() == 3
                        && core
                            .split('.')
                            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                        && suffix.is_none_or(|s| !s.is_empty()
                            && s.bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')))
                        && pkg.url.is_none()
                        && pkg.rev.is_none()
                        && pkg.branch.is_none()
                        && pkg.workspace_packages.is_none(),
                    "invalid registry source {}",
                    pkg.name
                );
            } else {
                git_source(
                    pkg.url.as_deref(),
                    pkg.branch.as_deref(),
                    pkg.rev.as_deref(),
                )?;
            }
            if let Some(members) = &pkg.workspace_packages {
                let mut unique = BTreeSet::new();
                for m in members {
                    ensure!(
                        package_name(&m.name)
                            && unique.insert(&m.name)
                            && relative_path(&m.manifest)
                            && m.manifest.ends_with("/Cargo.toml"),
                        "invalid workspace member {}",
                        m.name
                    );
                }
                ensure!(
                    unique.contains(&pkg.name),
                    "missing primary workspace package"
                );
            }
            for e in &pkg.exclude_files {
                ensure!(
                    relative_path(&e.path) && hex(&e.checksum, 64),
                    "invalid exclusion"
                );
            }
            for r in &pkg.replacements {
                ensure!(!r.from.is_empty(), "empty replacement");
                if r.url.is_some() {
                    ensure!(r.to.is_none(), "ambiguous replacement");
                    git_source(r.url.as_deref(), r.branch.as_deref(), r.rev.as_deref())?;
                } else {
                    ensure!(
                        r.to.is_some() && r.branch.is_none() && r.rev.is_none(),
                        "invalid replacement"
                    );
                }
            }
        }
    }
    Ok(())
}
fn index_path(name: &str) -> Result<String> {
    ensure!(
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
        "invalid registry name"
    );
    let n = name.to_ascii_lowercase();
    Ok(match n.len() {
        1 | 2 => format!("{}/{n}", n.len()),
        3 => format!("3/{}/{n}", &n[..1]),
        _ => format!("{}/{}/{n}", &n[..2], &n[2..4]),
    })
}
fn select_checksum(index: &str, name: &str, version: &str) -> Result<String> {
    let mut found = None;
    for line in index.lines().filter(|l| !l.trim().is_empty()) {
        let v: serde_json::Value = serde_json::from_str(line)?;
        if v["name"] == name && v["vers"] == version {
            let checksum = v["cksum"]
                .as_str()
                .filter(|s| hex(s, 64))
                .context("invalid registry checksum")?;
            ensure!(
                found.replace(checksum.to_owned()).is_none(),
                "duplicate registry entry"
            );
        }
    }
    found.with_context(|| format!("missing registry checksum {name}@{version}"))
}
fn fetch_registry(dir: &Path, name: &str, version: &str, archive: &Path) -> Result<String> {
    let url = format!("https://index.crates.io/{}", index_path(name)?);
    let index = text(
        dir,
        "curl",
        &[
            "--fail",
            "--silent",
            "--show-error",
            "--retry",
            "3",
            "--connect-timeout",
            "15",
            "--max-time",
            "60",
            "--proto",
            "=https",
            &url,
        ],
    )?;
    let expected = select_checksum(&index, name, version)?;
    let url = format!("https://static.crates.io/crates/{name}/{name}-{version}.crate");
    live(
        dir,
        "curl",
        &[
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--retry",
            "3",
            "--proto",
            "=https",
            "--output",
            path(archive)?,
            &url,
        ],
    )?;
    ensure!(
        digest(&fs::read(archive)?) == expected,
        "registry archive checksum mismatch: {name}"
    );
    Ok(expected)
}
pub(super) fn import_family(
    root: &Path,
    scratch: &Path,
    family: &str,
    packages: &[Recipe],
) -> Result<PathBuf> {
    let staging = scratch.join("staging");
    init(&staging)?;
    let mut provenance = Vec::new();
    for pkg in packages {
        let source = scratch.join(format!("source-{}", pkg.name));
        fs::create_dir(&source)?;
        // git apply must run at an independent repository root, even for
        // registry archives inside a temporary enclosing Git worktree.
        git(&source, &["init", "--quiet"])?;
        let mut record = serde_json::to_value(pkg)?;
        let revision = if let Some(version) = &pkg.version {
            let archive = scratch.join(format!("{}.crate", pkg.name));
            let checksum = fetch_registry(scratch, &pkg.name, version, &archive)?;
            live(
                &source,
                "tar",
                &[
                    "-xf",
                    path(&archive)?,
                    "--strip-components=1",
                    "--no-same-owner",
                    "--no-same-permissions",
                ],
            )?;
            record["checksum"] = serde_json::Value::String(checksum.clone());
            format!("{version} (sha256 {checksum})")
        } else {
            let rev = pkg.rev.as_deref().context("missing Git revision")?;
            git(
                &source,
                &[
                    "fetch",
                    "--quiet",
                    "--depth=1",
                    "--no-tags",
                    pkg.url.as_deref().context("missing URL")?,
                    rev,
                ],
            )?;
            ensure!(
                git(&source, &["rev-parse", "FETCH_HEAD"])? == rev,
                "source revision mismatch"
            );
            git(&source, &["checkout", "--quiet", "--detach", "FETCH_HEAD"])?;
            ensure!(
                !git(&source, &["ls-files", "--stage"])?
                    .lines()
                    .any(|l| l.starts_with("160000 ")),
                "submodule import requires explicit policy"
            );
            rev.to_owned()
        };
        let patch = root.join(&pkg.patch);
        git(&source, &["apply", "--check", path(&patch)?])?;
        git(&source, &["apply", path(&patch)?])?;
        let manifest = source.join("Cargo.toml");
        let mut contents = fs::read_to_string(&manifest)?;
        for r in &pkg.replacements {
            ensure!(
                contents.matches(&r.from).count() == r.count,
                "manifest replacement count mismatch: {}",
                pkg.name
            );
            let replacement = if let Some(url) = &r.url {
                format!(
                    "git = \"{url}\", rev = \"{}\"",
                    r.rev.as_deref().context("missing replacement revision")?
                )
            } else {
                r.to.clone().context("missing replacement")?
            };
            contents = contents.replace(&r.from, &replacement);
        }
        fs::write(&manifest, &contents)?;
        if pkg.workspace_packages.is_none() {
            ensure!(
                contents
                    .lines()
                    .any(|l| l == format!("name = \"{}\"", pkg.name)),
                "package name mismatch: {}",
                pkg.name
            );
        }
        for e in &pkg.exclude_files {
            let file = source.join(&e.path);
            ensure!(
                fs::canonicalize(&file)?.starts_with(fs::canonicalize(&source)?)
                    && digest(&fs::read(&file)?) == e.checksum,
                "excluded file checksum/path mismatch"
            );
            fs::remove_file(file)?;
        }
        if source.join(".git").exists() {
            fs::remove_dir_all(source.join(".git"))?;
        }
        fs::rename(source, staging.join(&pkg.name))?;
        println!("{family}: {} @ {revision} applied", pkg.name);
        provenance.push(record);
    }
    // Preserve the established publication provenance byte format, including
    // object key ordering. Existing families must not get spurious tags.
    write_provenance(root, &staging, family, packages, &provenance)?;
    git(&staging, &["add", "--force", "--all"])?;
    Ok(staging)
}
fn write_provenance(
    root: &Path,
    staging: &Path,
    family: &str,
    packages: &[Recipe],
    records: &[serde_json::Value],
) -> Result<()> {
    // serde_json's preserve_order feature retains the authored recipe order.
    let config: serde_json::Value = serde_json::from_slice(&fs::read(root.join("packages.json"))?)?;
    let original = config[family].as_array().context("invalid family")?;
    let mut output = Vec::new();
    for (i, pkg) in packages.iter().enumerate() {
        let mut map = serde_json::Map::new();
        if let Some(version) = &pkg.version {
            map.insert("name".into(), pkg.name.clone().into());
            map.insert("version".into(), version.clone().into());
            map.insert("checksum".into(), records[i]["checksum"].clone());
            for (key, value) in original[i].as_object().context("invalid recipe")? {
                if key != "name" && key != "version" {
                    map.insert(key.clone(), value.clone());
                }
            }
        } else {
            map = original[i].as_object().context("invalid recipe")?.clone();
        }
        output.push(serde_json::Value::Object(map));
    }
    let mut doc = serde_json::Map::new();
    doc.insert("family".into(), family.into());
    doc.insert("packages".into(), output.into());
    fs::write(
        staging.join("provenance.json"),
        serde_json::to_string_pretty(&doc)? + "\n",
    )?;
    Ok(())
}
pub(super) fn validate_family(
    root: &Path,
    scratch: &Path,
    staging: &Path,
    family: &str,
    packages: &[Recipe],
) -> Result<()> {
    for pkg in packages {
        let manifest = staging.join(&pkg.name).join("Cargo.toml");
        let metadata: serde_json::Value = serde_json::from_str(&text(
            staging,
            "cargo",
            &[
                "metadata",
                "--no-deps",
                "--format-version",
                "1",
                "--manifest-path",
                path(&manifest)?,
            ],
        )?)?;
        let discovered = metadata["packages"]
            .as_array()
            .context("missing cargo packages")?;
        if let Some(members) = &pkg.workspace_packages {
            let workspace = staging.join(&pkg.name);
            ensure!(
                metadata["workspace_root"] == path(&workspace)?,
                "unexpected workspace root"
            );
            let ids = metadata["workspace_members"]
                .as_array()
                .context("missing workspace members")?;
            for member in members {
                let expected = workspace.join(&member.manifest);
                ensure!(
                    discovered.iter().any(|p| p["name"] == member.name
                        && p["manifest_path"] == path(&expected).unwrap_or("")
                        && ids.contains(&p["id"])),
                    "workspace package not discoverable: {}",
                    member.name
                );
            }
        } else {
            ensure!(
                discovered.iter().any(|p| p["name"] == pkg.name
                    && p["manifest_path"] == path(&manifest).unwrap_or("")),
                "package not discoverable: {}",
                pkg.name
            );
        }
    }
    let source_spec = format!("validation/{family}");
    let inputs = tracked_inputs(root, &source_spec)?;
    if !inputs.is_empty() {
        let validation = scratch.join("spec");
        for (_, name) in inputs {
            let source = root.join(&name);
            let relative = Path::new(&name).strip_prefix(&source_spec)?;
            let target = validation.join(relative);
            fs::create_dir_all(target.parent().context("missing input parent")?)?;
            fs::copy(source, target)?;
        }
        let validation_root = if packages.iter().any(|p| p.workspace_packages.is_some()) {
            scratch.join(format!("validation-{family}"))
        } else {
            staging.to_path_buf()
        };
        fs::create_dir_all(&validation_root)?;
        for file in ["Cargo.toml", "Cargo.lock"] {
            let dst = validation_root.join(file);
            ensure!(!dst.exists(), "validation would overwrite imported content");
            fs::copy(validation.join(file), dst)?;
        }
        println!("{family}: running checked family validation");
        live(
            &validation_root,
            "bash",
            &[path(&validation.join("test.sh"))?],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_paths_and_exact_checksums() -> Result<()> {
        for (name, expected) in [
            ("a", "1/a"),
            ("ab", "2/ab"),
            ("Syn", "3/s/syn"),
            ("Fuser", "fu/se/fuser"),
        ] {
            assert_eq!(index_path(name)?, expected);
        }
        assert!(index_path("../foo").is_err());
        let hash = "a".repeat(64);
        let index = serde_json::json!({"name":"foo","vers":"1.0.0","cksum":hash}).to_string();
        assert_eq!(select_checksum(&index, "foo", "1.0.0")?, hash);
        assert!(select_checksum(&index, "foo", "1.0.1").is_err());
        assert!(select_checksum(&index, "bar", "1.0.0").is_err());
        assert!(select_checksum(&format!("{index}\n{index}"), "foo", "1.0.0").is_err());
        Ok(())
    }
}
