use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

use crate::base::bus::{AppEvent, EventSender, TrayCommand};

pub struct SystemTray {
    _icon: TrayIcon,
}

#[derive(Debug, thiserror::Error)]
pub enum SystemTrayError {
    #[error("failed to create tray menu: {0}")]
    Menu(String),
    #[error(transparent)]
    IconData(#[from] tray_icon::BadIcon),
    #[error(transparent)]
    Tray(#[from] tray_icon::Error),
}

impl SystemTray {
    pub fn initialize(events: EventSender) -> Result<Self, SystemTrayError> {
        let show_window = MenuItem::new("显示/隐藏主窗口", true, None);
        let toggle_playback = MenuItem::new("播放/暂停", true, None);
        let previous_track = MenuItem::new("上一首", true, None);
        let next_track = MenuItem::new("下一首", true, None);
        let quit = MenuItem::new("退出应用", true, None);

        let menu = Menu::new();
        menu.append_items(&[
            &show_window,
            &toggle_playback,
            &previous_track,
            &next_track,
            &quit,
        ])
        .map_err(|error| SystemTrayError::Menu(error.to_string()))?;

        let icon = placeholder_icon()?;
        let tray_icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_icon(icon)
            .with_tooltip("Sonvel")
            .with_menu_on_left_click(false)
            .build()?;

        let menu_commands = [
            (show_window.id().clone(), TrayCommand::ToggleWindow),
            (toggle_playback.id().clone(), TrayCommand::TogglePlayback),
            (previous_track.id().clone(), TrayCommand::PreviousTrack),
            (next_track.id().clone(), TrayCommand::NextTrack),
            (quit.id().clone(), TrayCommand::Quit),
        ];
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some((_, command)) = menu_commands.iter().find(|(id, _)| id == event.id()) {
                if let Err(error) = events.send(AppEvent::TrayCommand(*command)) {
                    tracing::error!(
                        error = %error,
                        "failed to forward system tray command"
                    );
                }
            }
        }));

        Ok(Self { _icon: tray_icon })
    }
}

fn placeholder_icon() -> Result<Icon, tray_icon::BadIcon> {
    const SIZE: u32 = 16;
    let mut rgba = vec![0; (SIZE * SIZE * 4) as usize];

    for y in 3..12 {
        set_pixel(&mut rgba, 10, y, [100, 220, 180, 255]);
    }
    for x in 10..14 {
        for y in 3..5 {
            set_pixel(&mut rgba, x, y, [100, 220, 180, 255]);
        }
    }
    for y in 10..15 {
        for x in 4..10 {
            let dx = x as i32 - 7;
            let dy = y as i32 - 12;
            if dx * dx + dy * dy <= 9 {
                set_pixel(&mut rgba, x, y, [100, 220, 180, 255]);
            }
        }
    }

    Icon::from_rgba(rgba, SIZE, SIZE)
}

fn set_pixel(rgba: &mut [u8], x: u32, y: u32, color: [u8; 4]) {
    let offset = ((y * 16 + x) * 4) as usize;
    rgba[offset..offset + 4].copy_from_slice(&color);
}
