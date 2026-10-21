//! SDL 隐身接缝测试(工单 08):物理手柄默认对 SDL 游戏隐藏,机制是
//! environment.d 的 ignore hint(SDL2/SDL3 两种拼写都写);`lfd-stationd --no-hide`
//! 撤销。内容为金样本断言(期望值来自调研材料记录的真实 hint),文件
//! 管理为行为断言(给定目录,断言写出/移除的文件)。

use std::fs;
use std::path::PathBuf;

use lfd_stationd::hide::{CONF_NAME, conf_content, ensure_hidden, ensure_visible};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lfd-stationd-hide-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn hide_conf_covers_both_sdl_hint_spellings() {
    let content = conf_content();
    // 两种拼写都要求在:SDL3 改了 hint 名,应用不认识的会被忽略,
    // 只写一个会让另一半 SDL 程序看到双重输入
    assert!(
        content.contains("SDL_JOYSTICK_IGNORE_DEVICES=0x04b4/0x2412"),
        "缺 SDL_JOYSTICK 拼写:\n{content}"
    );
    assert!(
        content.contains("SDL_GAMECONTROLLER_IGNORE_DEVICES=0x04b4/0x2412"),
        "缺 SDL_GAMECONTROLLER 拼写:\n{content}"
    );
}

#[test]
fn ensure_hidden_writes_the_conf_once_and_idempotently() {
    let dir = temp_dir("write");
    let path = ensure_hidden(&dir).unwrap();
    assert_eq!(path, dir.join(CONF_NAME));
    let first = fs::read_to_string(&path).unwrap();
    assert_eq!(first, conf_content());

    ensure_hidden(&dir).unwrap(); // 重跑不产生副本、不改内容
    assert_eq!(fs::read_to_string(&path).unwrap(), first);
    let entries: Vec<_> = fs::read_dir(&dir).unwrap().collect();
    assert_eq!(entries.len(), 1, "目录里只有一份隐身配置");
}

#[test]
fn ensure_hidden_creates_missing_environment_d_dir() {
    let dir = temp_dir("mkdir").join("environment.d"); // 目录尚不存在
    ensure_hidden(&dir).unwrap();
    assert!(dir.join(CONF_NAME).is_file());
}

#[test]
fn ensure_visible_removes_the_conf_and_tolerates_absence() {
    let dir = temp_dir("remove");
    ensure_hidden(&dir).unwrap();
    ensure_visible(&dir).unwrap();
    assert!(!dir.join(CONF_NAME).exists(), "--no-hide 应移除隐身配置");

    ensure_visible(&dir).unwrap(); // 本来就没有:安静成功
}
