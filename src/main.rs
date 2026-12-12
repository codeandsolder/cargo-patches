mod publication;
mod qualification;
mod recipe;

use anyhow::{Context, Result, bail, ensure};
use publication::publish;
use qualification::qualify;
use recipe::{Recipe, Recipes, check_recipes, import_family, validate_family};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const EVIDENCE_REF: &str = "refs/heads/ci/qualified-families";
const MAIN_REF: &str = "refs/heads/main";
const FORMAT: u32 = 1;

type Refs = BTreeMap<String, String>;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Qualified {
    key: String,
    commit: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    format: u32,
    source: String,
    families: BTreeMap<String, Qualified>,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Update {
    reference: String,
    old: Option<String>,
    new: String,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Publication {
    format: u32,
    source: String,
    expected: BTreeMap<String, Option<String>>,
    updates: Vec<Update>,
}

fn command(dir: &Path, program: &str, args: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .with_context(|| format!("start {program} {args:?}"))?;
    ensure!(
        output.status.success(),
        "{program} {args:?}: {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}
fn text(dir: &Path, program: &str, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(command(dir, program, args)?)?
        .trim_end()
        .to_owned())
}
fn git(dir: &Path, args: &[&str]) -> Result<String> {
    text(dir, "git", args)
}
fn live(dir: &Path, program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program).args(args).current_dir(dir).status()?;
    ensure!(status.success(), "{program} {args:?}: {status}");
    Ok(())
}
fn path(p: &Path) -> Result<&str> {
    p.to_str().context("non-UTF8 path")
}
fn hex_digest(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|b| {
            [
                char::from(HEX[usize::from(b >> 4)]),
                char::from(HEX[usize::from(b & 15)]),
            ]
        })
        .collect()
}
fn digest(bytes: &[u8]) -> String {
    hex_digest(&Sha256::digest(bytes))
}
fn hash_part(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}
fn hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn family_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn package_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}
fn relative_path(s: &str) -> bool {
    !s.contains('\\') && s.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}
fn init(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    git(dir, &["init", "--quiet"])?;
    git(dir, &["config", "user.name", "cargo-patches publisher"])?;
    git(
        dir,
        &[
            "config",
            "user.email",
            "cargo-patches@users.noreply.github.com",
        ],
    )?;
    git(dir, &["config", "commit.gpgsign", "false"])?;
    Ok(())
}
fn remote_refs(root: &Path) -> Result<Refs> {
    let output = git(root, &["ls-remote", "--refs", "origin"])?;
    output
        .lines()
        .map(|line| {
            let (sha, reference) = line
                .split_once('\t')
                .context("malformed remote reference")?;
            ensure!(hex(sha, 40), "malformed remote object identity");
            Ok((reference.to_owned(), sha.to_owned()))
        })
        .collect()
}
fn fetch_exact(root: &Path, reference: &str, expected: &str) -> Result<()> {
    ensure!(hex(expected, 40), "invalid expected object identity");
    if command(
        root,
        "git",
        &["cat-file", "-e", &format!("{expected}^{{commit}}")],
    )
    .is_ok()
    {
        return Ok(());
    }
    git(root, &["fetch", "--quiet", "--no-tags", "origin", expected])?;
    ensure!(
        git(root, &["rev-parse", "FETCH_HEAD"])? == expected,
        "remote object identity mismatch: {reference}"
    );
    Ok(())
}
fn load_evidence(root: &Path, refs: &Refs) -> Result<Option<Evidence>> {
    let Some(commit) = refs.get(EVIDENCE_REF) else {
        return Ok(None);
    };
    fetch_exact(root, EVIDENCE_REF, commit)?;
    let value: Evidence =
        serde_json::from_str(&git(root, &["show", &format!("{commit}:evidence.json")])?)?;
    ensure!(
        value.format == FORMAT
            && hex(&value.source, 40)
            && value
                .families
                .iter()
                .all(|(f, q)| family_name(f) && hex(&q.key, 64) && hex(&q.commit, 40)),
        "invalid qualification evidence"
    );
    Ok(Some(value))
}
fn published(refs: &Refs, family: &str) -> Result<(Option<String>, u64)> {
    let branch = format!("refs/heads/generated/{family}");
    let previous = refs.get(&branch).cloned();
    let prefix = format!("refs/tags/{family}-v0.0.");
    let mut latest = 0;
    for reference in refs.keys() {
        if let Some(suffix) = reference.strip_prefix(&prefix) {
            let number: u64 = suffix.parse().context("invalid publication tag")?;
            ensure!(
                number > 0 && suffix == number.to_string(),
                "noncanonical publication tag"
            );
            latest = latest.max(number);
        }
    }
    ensure!(
        previous.is_some() == (latest > 0)
            && (latest == 0 || refs.get(&format!("{prefix}{latest}")) == previous.as_ref()),
        "publication branch/tag mismatch: {family}"
    );
    Ok((previous, latest))
}
fn reusable(
    evidence: Option<&Evidence>,
    family: &str,
    key: &str,
    previous: Option<&String>,
) -> bool {
    evidence
        .and_then(|e| e.families.get(family))
        .is_some_and(|q| q.key == key && Some(&q.commit) == previous)
}
fn common_tree_identity(root: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    hash_part(&mut hash, b"cargo-patches family identity v1");
    // All tracked common inputs invalidate every family. README-only edits do
    // not; family recipes and validation trees are hashed separately.
    let tree = command(root, "git", &["ls-tree", "-rz", "HEAD"])?;
    for line in tree.split(|&b| b == 0).filter(|l| !l.is_empty()) {
        let tab = line
            .iter()
            .position(|&b| b == b'\t')
            .context("malformed git tree")?;
        let name = &line[tab + 1..];
        if name == b"packages.json"
            || name == b"README.md"
            || name.starts_with(b"patches/")
            || name.starts_with(b"validation/")
        {
            continue;
        }
        hash_part(&mut hash, line);
    }
    Ok(hex_digest(&hash.finalize()))
}
fn global_identity(root: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    hash_part(&mut hash, common_tree_identity(root)?.as_bytes());
    for (program, args) in [
        ("rustc", &["-vV"][..]),
        ("cargo", &["-V"][..]),
        ("rustup", &["target", "list", "--installed"][..]),
        ("rustup", &["component", "list", "--installed"][..]),
        ("uname", &["-srm"][..]),
        ("cc", &["--version"][..]),
        ("ld", &["--version"][..]),
        ("clang", &["--version"][..]),
        ("cmake", &["--version"][..]),
    ] {
        hash_part(&mut hash, program.as_bytes());
        hash_part(&mut hash, &command(root, program, args)?);
    }
    hash_part(&mut hash, &fs::read("/etc/os-release")?);
    let package_inventory = if Path::new("/usr/bin/dpkg-query").is_file() {
        command(root, "dpkg-query", &["-W", "-f=${Package}=${Version}\\n"])?
    } else if Path::new("/usr/bin/pacman").is_file() {
        command(root, "pacman", &["-Q"])?
    } else {
        bail!("unsupported native validation package inventory");
    };
    hash_part(&mut hash, &package_inventory);
    for name in [
        "ImageOS",
        "ImageVersion",
        "RUSTFLAGS",
        "RUSTDOCFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "CARGO_ENCODED_RUSTDOCFLAGS",
        "CARGO_BUILD_TARGET",
        "CARGO_INCREMENTAL",
        "CC",
        "CXX",
        "CFLAGS",
        "CXXFLAGS",
        "LDFLAGS",
    ] {
        hash_part(&mut hash, name.as_bytes());
        hash_part(&mut hash, env::var(name).unwrap_or_default().as_bytes());
    }
    Ok(hex_digest(&hash.finalize()))
}
fn tracked_inputs(root: &Path, spec: &str) -> Result<Vec<(Vec<u8>, String)>> {
    let output = command(root, "git", &["ls-tree", "-rz", "HEAD", "--", spec])?;
    output
        .split(|&b| b == 0)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let tab = line
                .iter()
                .position(|&b| b == b'\t')
                .context("malformed Git tree")?;
            ensure!(
                line.starts_with(b"100644 blob ") || line.starts_with(b"100755 blob "),
                "qualification inputs must be regular tracked files"
            );
            let name = String::from_utf8(line[tab + 1..].to_vec())?;
            ensure!(
                relative_path(&name)
                    && fs::symlink_metadata(root.join(&name))?
                        .file_type()
                        .is_file(),
                "qualification input is not a regular file: {name}"
            );
            Ok((line.to_vec(), name))
        })
        .collect()
}
fn family_key(root: &Path, global: &str, family: &str, packages: &[Recipe]) -> Result<String> {
    let mut hash = Sha256::new();
    hash_part(&mut hash, global.as_bytes());
    hash_part(&mut hash, family.as_bytes());
    hash_part(&mut hash, &serde_json::to_vec(packages)?);
    // Each family has a private staging tree, so sibling path dependencies
    // can only resolve members of that same family. External dependencies
    // are pinned by recipes and the family's checked lockfiles.
    for pkg in packages {
        let entries = tracked_inputs(root, &pkg.patch)?;
        ensure!(
            entries.len() == 1 && entries[0].1 == pkg.patch,
            "missing or invalid tracked patch {}",
            pkg.patch
        );
        hash_part(&mut hash, &entries[0].0);
    }
    for (record, _) in tracked_inputs(root, &format!("validation/{family}"))? {
        hash_part(&mut hash, &record);
    }
    Ok(hex_digest(&hash.finalize()))
}
fn ensure_clean(root: &Path) -> Result<String> {
    ensure!(
        git(root, &["status", "--porcelain", "--untracked-files=no"])?.is_empty(),
        "qualification requires a clean tracked checkout"
    );
    git(root, &["rev-parse", "HEAD"])
}
fn main() -> Result<()> {
    let cwd = env::current_dir()?;
    let root = PathBuf::from(git(&cwd, &["rev-parse", "--show-toplevel"])?);
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "check" => qualify(&root, None, false),
        [cmd, full] if cmd == "check" && full == "--full" => qualify(&root, None, true),
        [cmd, dir] if cmd == "prepare" => qualify(&root, Some(&cwd.join(dir)), false),
        [cmd, dir] if cmd == "publish" => publish(&root, &cwd.join(dir)),
        _ => bail!("usage: cargo-patches check [--full] | prepare DIRECTORY | publish DIRECTORY"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_published_evidence_reuses() {
        let commit = "a".repeat(40);
        let old = "b".repeat(40);
        let key = "c".repeat(64);
        let e = Evidence {
            format: FORMAT,
            source: old.clone(),
            families: BTreeMap::from([(
                "alpha".into(),
                Qualified {
                    key: key.clone(),
                    commit: commit.clone(),
                },
            )]),
        };
        assert!(reusable(Some(&e), "alpha", &key, Some(&commit)));
        assert!(!reusable(None, "alpha", &key, Some(&commit)));
        assert!(!reusable(Some(&e), "beta", &key, Some(&commit)));
        assert!(!reusable(Some(&e), "alpha", &key, Some(&old)));
        assert!(!reusable(Some(&e), "alpha", "different", Some(&commit)));
        assert!(!reusable(Some(&e), "alpha", &key, None));
    }
    #[test]
    fn branch_and_latest_tag_must_agree() -> Result<()> {
        let commit = "a".repeat(40);
        let earlier = "b".repeat(40);
        let mut refs = Refs::from([
            ("refs/heads/generated/alpha".into(), commit.clone()),
            ("refs/tags/alpha-v0.0.1".into(), earlier),
            ("refs/tags/alpha-v0.0.2".into(), commit.clone()),
        ]);
        assert_eq!(published(&refs, "alpha")?, (Some(commit), 2));
        assert_eq!(published(&refs, "beta")?, (None, 0));
        refs.remove("refs/tags/alpha-v0.0.2");
        assert!(published(&refs, "alpha").is_err());
        Ok(())
    }
}

#[cfg(test)]
mod qualification_tests {
    use super::*;
    use tempfile::TempDir;

    fn commit(root: &Path) -> Result<()> {
        git(root, &["add", "--all"])?;
        git(root, &["commit", "--quiet", "-m", "fixture revision"])?;
        Ok(())
    }

    #[test]
    fn exact_family_inputs_and_common_policy_control_reuse() -> Result<()> {
        let scratch = TempDir::new()?;
        let root = scratch.path();
        init(root)?;
        fs::create_dir_all(root.join("patches"))?;
        fs::create_dir_all(root.join("validation/beta"))?;
        fs::write(root.join("patches/alpha.patch"), "alpha")?;
        fs::write(root.join("patches/beta.patch"), "beta")?;
        fs::write(root.join("validation/beta/test.sh"), "original regression")?;
        fs::write(root.join("common-policy"), "initial policy")?;
        fs::write(
            root.join("packages.json"),
            r#"{"alpha":[{"name":"alpha","version":"1.0.0","patch":"patches/alpha.patch"}],"beta":[{"name":"beta","version":"1.0.0","patch":"patches/beta.patch"}]}"#,
        )?;
        commit(root)?;
        let recipes: Recipes = serde_json::from_slice(&fs::read(root.join("packages.json"))?)?;
        let keys = || -> Result<(String, String)> {
            let global = common_tree_identity(root)?;
            Ok((
                family_key(root, &global, "alpha", &recipes["alpha"])?,
                family_key(root, &global, "beta", &recipes["beta"])?,
            ))
        };
        let initial = keys()?;
        fs::write(root.join("README.md"), "documentation only")?;
        commit(root)?;
        assert_eq!(keys()?, initial);
        fs::write(root.join("patches/alpha.patch"), "new patch")?;
        commit(root)?;
        let changed_patch = keys()?;
        assert_ne!(changed_patch.0, initial.0);
        assert_eq!(changed_patch.1, initial.1);
        fs::write(root.join("validation/beta/test.sh"), "new regression")?;
        commit(root)?;
        let changed_test = keys()?;
        assert_eq!(changed_test.0, changed_patch.0);
        assert_ne!(changed_test.1, changed_patch.1);
        fs::write(root.join("common-policy"), "new policy")?;
        commit(root)?;
        let changed_policy = keys()?;
        assert_ne!(changed_policy.0, changed_test.0);
        assert_ne!(changed_policy.1, changed_test.1);
        let mut recipe = recipes["alpha"].clone();
        recipe[0].version = Some("1.0.1".into());
        assert_ne!(
            family_key(root, &common_tree_identity(root)?, "alpha", &recipe)?,
            changed_policy.0
        );
        Ok(())
    }
}
