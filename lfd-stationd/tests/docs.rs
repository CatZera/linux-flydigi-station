//! 仓库发布卫生的文档接缝测试(工单 14):文档之间互相指认的部分
//! 用测试钉住,防止后续改动悄悄断链——
//!
//! * README 的本地相对链接全部可解析;
//! * 验收 runbook(docs/acceptance.md)五条验收标准齐全、步骤可勾选,
//!   指向 `docs/verified.md` 的锚点真实存在;
//! * verified.md 的待验总览表结构统一(模式/固件版本/结果列),且
//!   **不虚构已验证结果**:任何非"待验证"的结果行必须同时填了
//!   模式与固件版本(空或 `—` 都算没填);
//! * NOTICE 覆盖全部移植来源;README 写明不可改名的服务/规则名
//!   (`lfd-stationd` / `72-lfd-stationd.rules`,与安装互指)。

use std::fs;
use std::path::{Path, PathBuf};

/// 工作区根(本测试位于 lfd-stationd/tests/)。
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("lfd-stationd 应位于工作区根下")
        .to_path_buf()
}

fn read(rel: &str) -> String {
    fs::read_to_string(repo_root().join(rel)).unwrap_or_else(|e| panic!("读取 {rel} 失败:{e}"))
}

/// 提取 markdown 行内链接目标(`[文字](目标)`),跳过外链与纯锚点。
/// 不追求完整 markdown 语法——仓库文档只用这一种链接形态,解析器
/// 保持比文档本身更简单。
fn local_link_targets(markdown: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let bytes = markdown.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b']' && bytes[i + 1] == b'(' {
            let start = i + 2;
            match markdown[start..].find(')') {
                Some(end_rel) => {
                    let target = markdown[start..start + end_rel].trim().to_string();
                    let is_external = target.starts_with("http://")
                        || target.starts_with("https://")
                        || target.starts_with("mailto:");
                    if !target.is_empty() && !is_external && !target.starts_with('#') {
                        targets.push(target);
                    }
                    i = start + end_rel;
                }
                None => break,
            }
        } else {
            i += 1;
        }
    }
    targets
}

/// 链接目标拆掉 `#锚点`,返回(文件路径相对 doc 所在目录, 锚点)。
fn split_target(target: &str) -> (String, Option<String>) {
    match target.split_once('#') {
        Some((path, anchor)) => (path.to_string(), Some(anchor.to_string())),
        None => (target.to_string(), None),
    }
}

#[test]
fn readme_local_links_resolve() {
    let readme = read("README.md");
    let targets = local_link_targets(&readme);
    assert!(
        targets.len() >= 5,
        "README 应该有一组本地文档链接,实际 {targets:?}"
    );
    for target in &targets {
        let (path, _anchor) = split_target(target);
        let resolved = repo_root().join(&path);
        assert!(
            resolved.exists(),
            "README 链接 {target} 指向的 {path} 不存在(相对仓库根)"
        );
    }
}

#[test]
fn acceptance_runbook_covers_all_five_criteria_with_checkable_steps() {
    let runbook = read("docs/acceptance.md");
    for n in 1..=5 {
        assert!(
            runbook.contains(&format!("## 验收 {n}")),
            "docs/acceptance.md 缺少『验收 {n}』章节"
        );
    }
    let checkboxes = runbook.lines().filter(|l| l.starts_with("- [ ]")).count();
    assert!(
        checkboxes >= 12,
        "验收 runbook 的可勾选步骤太少:{checkboxes}(预期逐条拆到 12 步以上)"
    );
}

#[test]
fn acceptance_runbook_anchors_exist_in_verified() {
    let runbook = read("docs/acceptance.md");
    let verified = read("docs/verified.md");
    let mut linked = 0;
    for target in local_link_targets(&runbook) {
        // 跨文件锚点(verified.md#acc1)必须落在 verified.md 真实存在的锚点上;
        // 相对路径部分按文档所在目录解析。
        let (path, anchor) = split_target(&target);
        if path.is_empty() {
            continue;
        }
        let resolved = repo_root().join("docs").join(&path);
        assert!(
            resolved.exists(),
            "acceptance.md 链接 {target} 指向的文件不存在"
        );
        if let Some(anchor) = anchor {
            linked += 1;
            assert!(
                verified.contains(&format!("<a id=\"{anchor}\"></a>")),
                "acceptance.md 链接的锚点 #{anchor} 在 docs/verified.md 里不存在"
            );
        }
    }
    assert!(
        linked >= 5,
        "acceptance.md 应把五条验收各自链接到 verified.md 的待验行,实际只有 {linked} 个锚点链接"
    );
}

#[test]
fn verified_master_table_is_uniform_and_honest() {
    let verified = read("docs/verified.md");
    let header = verified
        .lines()
        .find(|l| l.starts_with("| 编号 |"))
        .expect("verified.md 应有待验总览表(表头以『| 编号 |』开头)");
    for column in ["验证项", "命令/操作", "模式", "固件版本", "结果"] {
        assert!(
            header.contains(column),
            "verified.md 总览表头缺列:{column}(统一结构:命令、模式、固件版本、结果)"
        );
    }

    let columns: Vec<&str> = header.trim_matches('|').split('|').map(str::trim).collect();
    let idx = |name: &str| {
        columns
            .iter()
            .position(|c| *c == name)
            .unwrap_or_else(|| panic!("总览表头缺列 {name}"))
    };
    let (i_mode, i_fw, i_result) = (idx("模式"), idx("固件版本"), idx("结果"));

    let mut rows = 0;
    let mut in_table = false;
    for line in verified.lines() {
        if line.starts_with("| 编号 |") {
            in_table = true;
            continue;
        }
        if !in_table {
            continue;
        }
        if !line.starts_with('|') {
            break; // 表结束
        }
        if line.starts_with("|---") || line.starts_with("| ---") {
            continue; // 分隔行
        }
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        assert!(cells.len() == columns.len(), "总览表行列数不一致:{line}");
        let unfilled = ["", "—", "—(待填)"];
        let result = cells[i_result];
        let mode = cells[i_mode];
        let fw = cells[i_fw];
        assert!(
            result == "待验证" || (!unfilled.contains(&mode) && !unfilled.contains(&fw)),
            "verified.md 总览表这一行声明了结果『{result}』但模式/固件版本未填,\
             不允许出现无出处的已验证结果:{line}"
        );
        rows += 1;
    }
    assert!(
        rows >= 22,
        "verified.md 待验总览行数 {rows} 少于与 14 张工单对账后的预期(≥22)"
    );
}

#[test]
fn notice_covers_all_porting_sources_and_readme_pins_fixed_names() {
    let notice = read("NOTICE");
    for source in [
        "flydigi-apex4-linux",
        "space-station-mac",
        "openflydigi",
        "inputtino",
        "vader5",
    ] {
        assert!(notice.contains(source), "NOTICE 缺少移植来源登记:{source}");
    }
    assert!(
        notice.contains("GPL-2.0"),
        "NOTICE 应保留 vader5 只作架构参考(GPL-2.0,不移植代码)的声明"
    );

    let readme = read("README.md");
    // 服务名与规则名和安装互指,不可改:README 必须继续写明这两个名字。
    assert!(
        readme.contains("72-lfd-stationd.rules"),
        "README 必须写明 udev 规则名 72-lfd-stationd.rules(与 lfd-stationctl install 互指)"
    );
    assert!(
        readme.contains("systemctl --user") && readme.contains("lfd-stationd"),
        "README 必须写明服务名 lfd-stationd 与 systemctl --user 管理命令"
    );
}
