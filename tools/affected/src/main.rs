//! Which of the workspace's tests a change between two commits reaches,
//! as a cargo-nextest filterset and the `-p` list to build.
//!
//! A trial of selecting CI's tests from a pull request's diff, with
//! determinator (from the guppy project, MIT OR Apache-2.0, by the
//! cargo-guppy contributors): every changed file is matched to its
//! package or to a rule in `rules.toml`, the two commits' package
//! graphs are compared for dependency changes, and the affected set is
//! those packages and everything that depends on them.
//!
//! ```text
//! greycard-affected [--repo DIR] [--worktree DIR] [--cache DIR]
//!                   [--format filterset|args|json] [--lock-deep] BASE HEAD
//! ```
//!
//! Both package graphs are read with `cargo metadata` in one scratch
//! worktree (`--worktree`, made if missing), checked out at each
//! commit in turn: determinator compares package ids, and a path
//! package's id holds its directory, so the two graphs must come from
//! the same place. `--cache` keeps each commit's metadata as JSON.
//!
//! Output: `all()` when a change reaches everything, `none()` when it
//! reaches no test, else `package(=a) | package(=b) | ...`. `args`
//! prints the `-p` flags (or `--workspace`, or nothing for none).

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};
use camino::Utf8PathBuf;
use determinator::{Determinator, rules::DeterminatorRules, rules::PathMatch};
use guppy::graph::{BuildTargetId, DependencyDirection, PackageGraph, PackageSource};

const RULES: &str = include_str!("../rules.toml");

/// greycard-core's integration tests that read every crate's sources
/// or manifests (layering also reads docs/architecture.md and
/// fuzz/Cargo.toml). Run whenever anything under crates/ changes, even
/// where greycard-core itself is not affected.
const SCANNING_TESTS: [&str; 2] = ["layering", "scratch_removal"];

struct Args {
    repo: PathBuf,
    worktree: Option<PathBuf>,
    cache: Option<PathBuf>,
    format: String,
    lock_deep: bool,
    base: String,
    head: String,
}

fn args() -> Result<Args> {
    let mut a = std::env::args().skip(1);
    let mut repo = PathBuf::from(".");
    let (mut worktree, mut cache, mut format, mut lock_deep) =
        (None, None, "filterset".into(), false);
    let mut revs = Vec::new();
    while let Some(arg) = a.next() {
        match arg.as_str() {
            "--repo" => repo = a.next().context("--repo DIR")?.into(),
            "--worktree" => worktree = Some(a.next().context("--worktree DIR")?.into()),
            "--cache" => cache = Some(a.next().context("--cache DIR")?.into()),
            "--format" => format = a.next().context("--format KIND")?,
            "--lock-deep" => lock_deep = true,
            s if s.starts_with('-') => bail!("unknown flag {s}"),
            _ => revs.push(arg),
        }
    }
    let [base, head]: [String; 2] = revs.try_into().map_err(|_| anyhow::anyhow!("BASE HEAD"))?;
    Ok(Args {
        repo,
        worktree,
        cache,
        format,
        lock_deep,
        base,
        head,
    })
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(String::from_utf8(out.stdout)?)
}

/// `cargo metadata` for `rev`, run in `worktree` checked out there.
fn metadata(repo: &Path, worktree: &Path, cache: Option<&Path>, rev: &str) -> Result<String> {
    let sha = git(repo, &["rev-parse", &format!("{rev}^{{commit}}")])?
        .trim()
        .to_string();
    let cached = cache.map(|c| c.join(format!("{sha}.json")));
    if let Some(c) = &cached
        && let Ok(json) = std::fs::read_to_string(c)
    {
        return Ok(json);
    }
    if !worktree.join(".git").exists() {
        git(
            repo,
            &[
                "worktree",
                "add",
                "--detach",
                &worktree.to_string_lossy(),
                &sha,
            ],
        )?;
    } else {
        git(
            worktree,
            &["checkout", "--quiet", "--detach", "--force", &sha],
        )?;
    }
    let out = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--all-features"])
        .current_dir(worktree)
        .output()?;
    if !out.status.success() {
        bail!(
            "cargo metadata at {sha}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let json = String::from_utf8(out.stdout)?;
    if let Some(c) = &cached {
        std::fs::create_dir_all(c.parent().unwrap())?;
        std::fs::write(c, &json)?;
    }
    Ok(json)
}

fn main() -> Result<()> {
    let a = args()?;
    let repo = PathBuf::from(git(&a.repo, &["rev-parse", "--show-toplevel"])?.trim());
    let worktree = match &a.worktree {
        Some(w) => w.clone(),
        None => repo.join("target/affected-worktree"),
    };
    let worktree = std::path::absolute(worktree)?;
    let old = PackageGraph::from_json(metadata(&repo, &worktree, a.cache.as_deref(), &a.base)?)?;
    let new = PackageGraph::from_json(metadata(&repo, &worktree, a.cache.as_deref(), &a.head)?)?;

    let diff = git(
        &repo,
        &[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            &a.base,
            &a.head,
        ],
    )?;
    let paths: Vec<Utf8PathBuf> = diff
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(Into::into)
        .collect();

    // A file in a path package outside the workspace (the vendored
    // femtovg renderer) marks the workspace packages that depend on it.
    let mut rules = String::new();
    for p in new.packages().filter(|p| !p.in_workspace()) {
        if let PackageSource::Path(dir) = p.source() {
            let dependents: Vec<&str> = new
                .query_reverse([p.id()])?
                .resolve()
                .packages(DependencyDirection::Forward)
                .filter(|d| d.in_workspace())
                .map(|d| d.name())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let dir = dir.as_str().trim_end_matches('/');
            rules += &format!(
                "[[path-rule]]\nglobs = [\"{dir}/**\"]\nmark-changed = {dependents:?}\n\n"
            );
        }
    }
    let mut toml = RULES.to_string();
    if a.lock_deep {
        toml = toml.replacen("    \"Cargo.lock\",\n", "", 1);
    }
    // Generated rules go first; the file's catch-alls come after.
    let rules = DeterminatorRules::parse(&format!("{rules}{toml}"))?;

    let mut det = Determinator::new(&old, &new);
    det.set_rules(&rules)?;
    det.add_changed_paths(&paths);
    let reasons: Vec<String> = paths
        .iter()
        .filter_map(|p| match det.match_path(p, |_| ()) {
            PathMatch::RuleMatchedAll => Some(format!("{p} (rule)")),
            PathMatch::NoMatches => Some(format!("{p} (no package or rule)")),
            _ => None,
        })
        .collect();
    let set = det.compute();

    let members: BTreeSet<&str> = new.workspace().iter().map(|p| p.name()).collect();
    let mut affected: BTreeSet<&str> = set
        .affected_set
        .packages(DependencyDirection::Forward)
        .filter(|p| p.in_workspace())
        .map(|p| p.name())
        .collect();
    let all = !reasons.is_empty() || affected == members;
    let scanning = !all
        && !affected.contains("greycard-core")
        && paths.iter().any(|p| {
            p.starts_with("crates") || p == "docs/architecture.md" || p == "fuzz/Cargo.toml"
        });
    if all {
        affected = members.clone();
    }

    let filterset = if all {
        "all()".to_string()
    } else {
        let mut terms: Vec<String> = affected.iter().map(|p| format!("package(={p})")).collect();
        if scanning {
            terms.extend(
                SCANNING_TESTS
                    .iter()
                    .map(|t| format!("binary_id(=greycard-core::{t})")),
            );
        }
        match terms.is_empty() {
            true => "none()".into(),
            false => terms.join(" | "),
        }
    };
    let mut build: BTreeSet<&str> = affected.clone();
    if scanning {
        build.insert("greycard-core");
    }
    let cargo_args = if all {
        "--workspace".to_string()
    } else {
        build
            .iter()
            .map(|p| format!("-p {p}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    // Test binaries cargo links for the selection: a library's unit
    // tests, each bin and each tests/ target.
    let binaries: usize = new
        .workspace()
        .iter()
        .filter(|p| build.contains(p.name()))
        .map(|p| {
            p.build_targets()
                .filter(|t| {
                    matches!(
                        t.id(),
                        BuildTargetId::Library | BuildTargetId::Binary(_) | BuildTargetId::Test(_)
                    )
                })
                .count()
        })
        .sum();

    match a.format.as_str() {
        "filterset" => println!("{filterset}"),
        "args" => println!("{cargo_args}"),
        "json" => {
            let list = |s: &BTreeSet<&str>| {
                s.iter()
                    .map(|p| format!("\"{p}\""))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let changed: BTreeSet<&str> = set
                .path_changed_set
                .packages(DependencyDirection::Forward)
                .filter(|p| p.in_workspace())
                .map(|p| p.name())
                .collect();
            println!(
                "{{\"files\":{},\"all\":{all},\"none\":{},\"ui\":{},\"binaries\":{binaries},\
                 \"changed\":[{}],\"affected\":[{}],\"reasons\":{:?},\"filterset\":{:?},\"args\":{:?}}}",
                paths.len(),
                filterset == "none()",
                affected.contains("greycard-ui"),
                list(&changed),
                list(&affected),
                reasons,
                filterset,
                cargo_args,
            );
        }
        f => bail!("unknown format {f}"),
    }
    Ok(())
}
