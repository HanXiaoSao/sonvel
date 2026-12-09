//! 开机自动运行。
//!
//! 只写当前用户的 `Run` 键（`HKCU`），不碰 `HKLM`：
//! 不要求管理员权限，也不需要安装器配合。
//!
//! 值名固定为 `sonvel`，写入的是带引号的可执行文件绝对路径——
//! 路径里有空格时，不带引号会被 Windows 截断成错误的命令行。

use std::path::Path;

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "sonvel";

/// 开启或关闭开机自动运行。
///
/// 关闭时删除值；值本来就不存在也算成功（幂等）。
pub fn apply(enabled: bool) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if enabled {
        let (key, _) = hkcu
            .create_subkey_with_flags(RUN_KEY, KEY_WRITE)
            .map_err(|error| format!("无法打开开机启动注册表项：{error}"))?;
        let exe = std::env::current_exe().map_err(|error| format!("无法获取程序路径：{error}"))?;
        let command = format!("\"{}\"", exe.display());
        key.set_value(VALUE_NAME, &command)
            .map_err(|error| format!("写入开机启动项失败：{error}"))?;
    } else {
        let Ok(key) = hkcu.open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_WRITE) else {
            // 键不存在说明从未写入过，直接当作已关闭。
            return Ok(());
        };
        match key.delete_value(VALUE_NAME) {
            Ok(()) => {}
            // 值不存在同样视为成功。
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("删除开机启动项失败：{error}")),
        }
    }
    Ok(())
}

/// 读取系统里是否已经登记了开机启动。
///
/// 以注册表为准，而不是以配置文件为准：用户可能在任务管理器里禁用过，
/// 那种情况下配置写 true 但系统实际不生效。
pub fn is_enabled() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = hkcu.open_subkey_with_flags(RUN_KEY, KEY_READ) else {
        return false;
    };
    let value: Result<String, _> = key.get_value(VALUE_NAME);
    value.is_ok_and(|command| command_matches_current_exe(&command))
}

/// 注册表里的命令是否指向当前可执行文件。
///
/// 开发时 `target/debug/sonvel.exe` 和安装后的路径不同，只比较文件名
/// 会在换构建目录后误判，因此这里比较规范化后的完整路径。
fn command_matches_current_exe(command: &str) -> bool {
    let Some(exe) = std::env::current_exe().ok() else {
        return false;
    };
    let recorded = command.trim().trim_matches('"');
    if recorded.is_empty() {
        return false;
    }
    paths_equal(Path::new(recorded), &exe)
}

fn paths_equal(left: &Path, right: &Path) -> bool {
    let normalize = |path: &Path| {
        std::fs::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .to_lowercase()
    };
    normalize(left) == normalize(right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_command_is_unwrapped() {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let command = format!("\"{}\"", exe.display());
        assert!(command_matches_current_exe(&command));
    }

    #[test]
    fn unrelated_command_does_not_match() {
        assert!(!command_matches_current_exe(r#""C:\Windows\notepad.exe""#));
        assert!(!command_matches_current_exe(""));
    }
}
