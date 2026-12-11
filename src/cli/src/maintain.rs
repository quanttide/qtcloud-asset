//! 资产结构维护：按契约给仓库的资产目录对账。
//!
//! 三类差异：契约登记了但目录不在（missing）、契约声明过的父目录下冒出未登记子目录
//! （unregistered）、登记过的资产目录里的空目录（empty）。
//!
//! 默认只对账不改动；`--apply` 建缺失目录，`--apply --prune-empty` 顺带清空目录。

use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::Path;

use crate::contract::Contract;

/// 对账时一律不进入的目录名：构建产物与缓存，不是资产。
const IGNORED_DIRS: [&str; 7] = [
    "target",
    "node_modules",
    "dist",
    "build",
    "__pycache__",
    "vendor",
    "venv",
];

/// 对账结果：三类差异各自成列，按路径排序。
#[derive(Debug, Default, Serialize)]
pub struct MaintainPlan {
    /// 契约登记了、目录里没有
    pub missing: Vec<String>,
    /// 契约声明过的父目录下、契约没登记的子目录
    pub unregistered: Vec<String>,
    /// 登记过的资产目录里的空目录
    pub empty: Vec<String>,
}

impl MaintainPlan {
    /// 待处理条数
    pub fn pending(&self) -> usize {
        self.missing.len() + self.unregistered.len() + self.empty.len()
    }

    /// 与契约一致
    pub fn is_clean(&self) -> bool {
        self.pending() == 0
    }
}

/// 按契约对账；只算，不动。
pub fn plan(contract: &Contract) -> Result<MaintainPlan> {
    plan_at(contract, contract.path())
}

/// 按契约对账指定根目录；只算，不动。
pub fn plan_at(contract: &Contract, root: &Path) -> Result<MaintainPlan> {
    let mut missing = Vec::new();
    let mut unregistered = BTreeSet::new();
    let mut empty = BTreeSet::new();
    let mut registered: BTreeSet<String> = BTreeSet::new();
    let mut parents: BTreeSet<String> = BTreeSet::new();

    for (_, asset) in contract.assets() {
        // `oss://` 这类远端资产不是仓内目录，不参与对账
        if asset.path.contains("://") {
            continue;
        }
        let path = trim_path(&asset.path);
        if path.is_empty() {
            continue;
        }
        if let Some(parent) = Path::new(&path).parent() {
            if let Some(parent) = parent.to_str() {
                if !parent.is_empty() {
                    parents.insert(parent.to_string());
                }
            }
        }
        registered.insert(path);
    }

    for path in &registered {
        if !root.join(path).exists() {
            missing.push(path.clone());
        }
    }
    missing.sort();

    // 父目录自己就是一个资产（如 src/cli 登记为 cli_docs）时，它的子目录归更深层的资产管，
    // 不再逐个要求登记，否则 scripts/、skills/ 这类附属目录全成噪音。
    for parent in &parents {
        if registered.contains(parent) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(root.join(parent)) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.path().is_dir() || skip_dir(&entry.file_name()) {
                continue;
            }
            let rel = format!("{parent}/{}", entry.file_name().to_string_lossy());
            if !registered.contains(&rel) {
                unregistered.insert(rel);
            }
        }
    }

    for path in &registered {
        let dir = root.join(path);
        if !dir.is_dir() {
            continue;
        }
        let walker = walkdir::WalkDir::new(&dir)
            .into_iter()
            .filter_entry(|entry| !skip_dir(entry.file_name()));
        for entry in walker.filter_map(Result::ok) {
            if !entry.file_type().is_dir() {
                continue;
            }
            if is_empty_dir(entry.path()) {
                let rel = entry.path().strip_prefix(root).unwrap_or(entry.path());
                empty.insert(rel.to_string_lossy().to_string());
            }
        }
    }

    Ok(MaintainPlan {
        missing,
        unregistered: unregistered.into_iter().collect(),
        empty: empty.into_iter().collect(),
    })
}

/// 落盘：建缺失目录、清空目录。返回（建的个数，清的个数）。
pub fn apply(
    plan: &MaintainPlan,
    root: &Path,
    create_missing: bool,
    prune_empty: bool,
) -> Result<(usize, usize)> {
    let mut created = 0;
    let mut pruned = 0;

    if create_missing {
        for path in &plan.missing {
            let dir = root.join(path);
            std::fs::create_dir_all(&dir)
                .with_context(|| format!("建不了目录: {}", dir.display()))?;
            created += 1;
        }
    }

    if prune_empty {
        // 深的先删：子目录清掉之后父目录才会空出来
        let mut empties = plan.empty.clone();
        empties.sort_by_key(|path| std::cmp::Reverse(path.matches('/').count()));
        for path in &empties {
            if std::fs::remove_dir(root.join(path)).is_ok() {
                pruned += 1;
            }
        }
    }

    Ok((created, pruned))
}

#[derive(clap::Args)]
pub struct MaintainArgs {
    /// 契约根（默认从当前目录向上查找）
    #[arg(short, long)]
    pub root: Option<String>,

    /// 落盘：建缺失目录
    #[arg(long)]
    pub apply: bool,

    /// 清掉空目录（需配合 --apply）
    #[arg(long)]
    pub prune_empty: bool,

    /// JSON 格式输出
    #[arg(long)]
    pub json: bool,

    /// 详细输出
    #[arg(short, long)]
    pub verbose: bool,
}

/// JSON 输出结构
#[derive(Serialize)]
struct MaintainReport<'a> {
    root: String,
    applied: bool,
    created: usize,
    pruned: usize,
    pending: usize,
    plan: &'a MaintainPlan,
}

pub fn execute(args: MaintainArgs) -> Result<()> {
    let contract = match args.root.as_deref() {
        Some(root) => Contract::load_at(Path::new(root))?,
        None => Contract::load()?,
    };
    let root = contract.path().to_path_buf();
    let plan = plan(&contract)?;

    let (created, pruned) = if args.apply {
        apply(&plan, &root, true, args.prune_empty)?
    } else {
        (0, 0)
    };

    if args.json {
        let report = MaintainReport {
            root: root.display().to_string(),
            applied: args.apply,
            created,
            pruned,
            pending: plan.pending(),
            plan: &plan,
        };
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        crate::render::print_header("资产结构维护");
        crate::render::print_info(&format!("契约根: {}", root.display()));

        println!("缺失目录 {}", plan.missing.len());
        for path in &plan.missing {
            println!("  {path}");
        }
        println!("未登记目录 {}", plan.unregistered.len());
        for path in &plan.unregistered {
            println!("  {path}");
        }
        println!("空目录 {}", plan.empty.len());
        for path in &plan.empty {
            println!("  {path}");
        }

        if args.apply {
            crate::render::print_success(&format!(
                "已创建 {created} 个目录，清理 {pruned} 个空目录"
            ));
        } else if plan.is_clean() {
            crate::render::print_success("资产结构符合契约");
        } else {
            crate::render::print_warning("有差异未处理：加 --apply 落盘");
        }
    }

    if !args.apply && !plan.is_clean() {
        std::process::exit(1);
    }
    Ok(())
}

/// 契约里的路径统一成不带末尾斜杠的相对路径。
fn trim_path(path: &str) -> String {
    path.trim().trim_end_matches('/').replace('\\', "/")
}

/// 构建产物与缓存目录、隐藏目录一律不进。
fn skip_dir(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    name.starts_with('.') || IGNORED_DIRS.contains(&name.as_ref())
}

fn is_empty_dir(path: &Path) -> bool {
    std::fs::read_dir(path)
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    fn write_contract(root: &Path, body: &str) {
        fs::create_dir_all(root.join(".quanttide/asset")).unwrap();
        let mut file = fs::File::create(root.join(".quanttide/asset/contract.yaml")).unwrap();
        writeln!(file, "{body}").unwrap();
        drop(file);
    }

    /// 契约登记 docs/brd、docs/prd、docs/add；实际有 brd（空）、prd（有文件）、misc（未登记）
    fn fixture() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("project");
        write_contract(
            &root,
            "assets:\n  brd:\n    type: docs\n    path: docs/brd\n  prd:\n    type: docs\n    path: docs/prd\n  add:\n    type: docs\n    path: docs/add\n",
        );
        fs::create_dir_all(root.join("docs/brd")).unwrap();
        fs::create_dir_all(root.join("docs/prd")).unwrap();
        fs::write(root.join("docs/prd/a.md"), "# 甲").unwrap();
        fs::create_dir_all(root.join("docs/misc")).unwrap();
        tmp
    }

    #[test]
    fn 对账检出缺目录未登记目录与空目录() {
        let tmp = fixture();
        let root = tmp.path().join("project");
        let contract = Contract::load_at(&root).unwrap();
        let plan = plan_at(&contract, &root).unwrap();

        assert_eq!(plan.missing, vec!["docs/add".to_string()]);
        assert!(plan.unregistered.iter().any(|path| path == "docs/misc"));
        assert!(plan.empty.iter().any(|path| path == "docs/brd"));
        assert!(!plan.empty.iter().any(|path| path == "docs/prd"));
        assert!(!plan.is_clean());
    }

    #[test]
    fn 结构齐全时对账干净() {
        let tmp = fixture();
        let root = tmp.path().join("project");
        fs::create_dir_all(root.join("docs/add")).unwrap();
        fs::write(root.join("docs/add/b.md"), "# 乙").unwrap();
        fs::remove_dir(root.join("docs/misc")).unwrap();
        fs::write(root.join("docs/brd/c.md"), "# 丙").unwrap();

        let contract = Contract::load_at(&root).unwrap();
        let plan = plan_at(&contract, &root).unwrap();
        assert!(plan.is_clean(), "实际差异: {plan:?}");
    }

    #[test]
    fn 落盘建缺失目录并清空目录() {
        let tmp = fixture();
        let root = tmp.path().join("project");
        let contract = Contract::load_at(&root).unwrap();
        let plan = plan_at(&contract, &root).unwrap();

        let (created, pruned) = apply(&plan, &root, true, true).unwrap();
        assert_eq!(created, 1);
        assert!(pruned >= 1);
        assert!(root.join("docs/add").is_dir());
        assert!(!root.join("docs/brd").exists());
        // 有文件的目录不被清
        assert!(root.join("docs/prd/a.md").is_file());
    }

    #[test]
    fn 只对账时不碰文件系统() {
        let tmp = fixture();
        let root = tmp.path().join("project");
        let contract = Contract::load_at(&root).unwrap();
        let plan = plan_at(&contract, &root).unwrap();
        let (created, pruned) = apply(&plan, &root, false, false).unwrap();

        assert_eq!(created, 0);
        assert_eq!(pruned, 0);
        assert!(!root.join("docs/add").exists());
        assert!(root.join("docs/brd").is_dir());
    }

    #[test]
    fn 契约里带末尾斜杠也能认出同一个目录() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("project");
        write_contract(
            &root,
            "assets:\n  brd:\n    type: docs\n    path: docs/brd/\n",
        );
        fs::create_dir_all(root.join("docs/brd")).unwrap();
        fs::write(root.join("docs/brd/a.md"), "# 甲").unwrap();

        let contract = Contract::load_at(&root).unwrap();
        let plan = plan_at(&contract, &root).unwrap();
        assert!(plan.is_clean(), "实际差异: {plan:?}");
    }

    #[test]
    fn 远端资产路径不参与对账() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("project");
        write_contract(
            &root,
            "assets:\n  buckets:\n    type: asset\n    path: oss://\n",
        );

        let contract = Contract::load_at(&root).unwrap();
        let plan = plan_at(&contract, &root).unwrap();
        assert!(plan.missing.is_empty(), "实际差异: {plan:?}");
    }

    #[test]
    fn 资产自己的子目录不再要求登记() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("project");
        write_contract(
            &root,
            "assets:\n  cli_docs:\n    type: docs\n    path: src/cli\n  cli_code:\n    type: code\n    path: src/cli/src\n",
        );
        fs::create_dir_all(root.join("src/cli/src")).unwrap();
        fs::create_dir_all(root.join("src/cli/scripts")).unwrap();
        fs::write(root.join("src/cli/src/main.rs"), "fn main() {}").unwrap();

        let contract = Contract::load_at(&root).unwrap();
        let plan = plan_at(&contract, &root).unwrap();
        assert!(
            plan.unregistered.is_empty(),
            "src/cli 自身是资产，其子目录不该要求登记: {plan:?}"
        );
    }

    #[test]
    fn 构建产物里的空目录不进报告() {
        let tmp = fixture();
        let root = tmp.path().join("project");
        fs::create_dir_all(root.join("docs/prd/target/debug/out")).unwrap();
        fs::create_dir_all(root.join("docs/prd/node_modules")).unwrap();

        let contract = Contract::load_at(&root).unwrap();
        let plan = plan_at(&contract, &root).unwrap();
        assert!(
            !plan.empty.iter().any(|path| path.contains("target")),
            "实际差异: {plan:?}"
        );
        assert!(
            !plan.empty.iter().any(|path| path.contains("node_modules")),
            "实际差异: {plan:?}"
        );
        // 记录本身的空目录仍要被报出来
        assert!(plan.empty.iter().any(|path| path == "docs/brd"));
    }
}
