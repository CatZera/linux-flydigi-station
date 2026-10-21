//! `lfd-stationctl config` 子命令:配置档(config blob + LED blob)的备份、
//! 恢复与保存。
//!
//! 内部按变化原因拆成三个内聚模块(公开路径保持 `lfd_stationctl::config::*`
//! 不变,调用方无感):
//!
//! - [`dump_file`]——`.ap4dump` 备份文件的格式编解码(纯字节布局);
//! - [`device`]——设备编排:面向 [`crate::transport::CommandTransport`]
//!   的读路径、写路径与 flash 保存;
//! - [`cli`]——CLI 参数解析、文件装载与帮助文案。
//!
//! 槽位口径只有一份:[`cli::parse_slot_value`] 统一 0–7 区间校验
//! (0–3 = 手柄配置档,4–7 = NS 模式 profile)。

mod cli;
mod device;
mod dump_file;

pub use cli::{
    RestoreArgs, SaveArgs, config_usage, load_restore_file, parse_restore_args, parse_save_args,
    parse_slot_only_args, parse_slot_positional, parse_slot_value,
};
pub use device::{
    RESTORE_SLOT_MAX, RestoreDiff, RestoreRequest, read_config_blob, read_led_blob,
    run_config_dump, run_config_restore, run_config_save, write_config_blob, write_led_blob,
};
pub use dump_file::{
    ConfigDump, DUMP_FORMAT_VERSION, DUMP_HEADER_LEN, DUMP_MAGIC, DumpFile, parse_dump_file,
};
