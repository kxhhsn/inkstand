//! The menu bar on macOS, for the window of the program and for the pages of
//! music services.

use tray_icon::menu::accelerator::{Accelerator, CMD_OR_CTRL, Code};
use tray_icon::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Result, Submenu};

pub const QUIT: &str = "quit";

/// The menu at the top of the screen of a Mac. The shortcuts that everybody
/// there knows come from it, also those for copying and pasting in the page.
///
/// The entry for Command + Q has the name `quit`, and whoever shows the menu
/// does what it says. That of the system would end the program at once.
pub fn show(quit: &str) -> Result<Menu> {
    let about = AboutMetadata {
        name: Some("砚屏".into()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        ..Default::default()
    };
    let quit = MenuItem::with_id(QUIT, quit, true, Some(Accelerator::new(CMD_OR_CTRL, Code::KeyQ)));
    let program = Submenu::with_items(
        "砚屏",
        true,
        &[
            &PredefinedMenuItem::about(Some("关于砚屏"), Some(about)),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some("隐藏砚屏")),
            &PredefinedMenuItem::hide_others(Some("隐藏其他")),
            &PredefinedMenuItem::show_all(Some("全部显示")),
            &PredefinedMenuItem::separator(),
            &quit,
        ],
    )?;
    let edit = Submenu::with_items(
        "编辑",
        true,
        &[
            &PredefinedMenuItem::undo(Some("撤销")),
            &PredefinedMenuItem::redo(Some("重做")),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::cut(Some("剪切")),
            &PredefinedMenuItem::copy(Some("复制")),
            &PredefinedMenuItem::paste(Some("粘贴")),
            &PredefinedMenuItem::select_all(Some("全选")),
        ],
    )?;
    let window = Submenu::with_items(
        "窗口",
        true,
        &[&PredefinedMenuItem::minimize(Some("最小化")), &PredefinedMenuItem::close_window(Some("关闭窗口"))],
    )?;
    let menu = Menu::with_items(&[&program, &edit, &window])?;
    menu.init_for_nsapp();
    window.set_as_windows_menu_for_nsapp();
    Ok(menu)
}
