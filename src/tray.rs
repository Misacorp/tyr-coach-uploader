//! The icon next to the clock, its menu and the few questions it asks.

use std::ptr::{null, null_mut};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder};
use tyr_coach_uploader::invite::Invite;
use tyr_coach_uploader::settings;
use tyr_coach_uploader::uploader::Event;
use tyr_coach_uploader::worker::{self, News, Status};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING,
    MB_SETFOREGROUND, MB_YESNO, MESSAGEBOX_STYLE, MSG, MessageBoxW, SetTimer, TranslateMessage,
};

const NAME: &str = "Tyr Coach Uploader";
const WELCOME: &str = "This program sends your Tyr replays to a Tyr Coach server.\n\n\
    1. Copy the invite you got. It looks like https://server/#key\n\
    2. Right-click the green icon next to the clock. It may be behind the ^ arrow.\n\
    3. Choose \"Connect with copied invite\".\n\n\
    Nothing is sent before that.";
const NO_INVITE: &str = "There is no invite on the clipboard.\n\n\
    Copy the whole invite and try again. It looks like https://server/#key";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn ask(text: &str, style: MESSAGEBOX_STYLE) -> i32 {
    let (text, title) = (wide(text), wide(NAME));
    // SAFETY: both texts end with a zero and outlive the call.
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            style | MB_SETFOREGROUND,
        )
    }
}

/// True for the first one. Windows forgets the name when the program ends.
fn only_one() -> bool {
    let name = wide("Local\\TyrCoachUploader");
    // SAFETY: the name ends with a zero. The handle stays open on purpose.
    unsafe {
        let handle = CreateMutexW(null(), 0, name.as_ptr());
        !handle.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

fn connect(invites: &Sender<Option<Invite>>) {
    let copied = arboard::Clipboard::new().and_then(|mut board| board.get_text());
    let Some(invite) = copied.ok().and_then(|text| Invite::parse(&text)) else {
        ask(NO_INVITE, MB_ICONWARNING);
        return;
    };
    let question = format!(
        "Send every Tyr replay on this computer to this server, now and after each match?\n\n\
        {}\n\n\
        A replay holds the names and account numbers of all players in the match.",
        invite.host()
    );
    if ask(&question, MB_YESNO | MB_ICONQUESTION) != IDYES {
        return;
    }
    if settings::save(&settings::file(), &invite).is_err() {
        ask(
            "Could not save the invite. It works until this program closes.",
            MB_ICONWARNING,
        );
    }
    let _ = invites.send(Some(invite));
}

fn describe(status: &Status, uploaded: u32, refused: u32) -> String {
    match status {
        Status::NotConnected => "Not connected".into(),
        Status::KeyRefused => "The server does not know this key. Ask for a new invite.".into(),
        Status::NoFolder => "No replays yet. In Tyr: Settings > Game > Enable Replays".into(),
        Status::Waiting(delay) => {
            format!("Server not reached. Next try in {} s", delay.as_secs())
        }
        Status::Watching => {
            let mut text = match uploaded {
                0 => "Waiting for the next match".into(),
                1 => "1 replay uploaded".into(),
                count => format!("{count} replays uploaded"),
            };
            if refused > 0 {
                text += &format!(", {refused} not accepted");
            }
            text
        }
    }
}

pub fn main() {
    if !only_one() {
        ask(
            "Already running. Look for the green icon next to the clock.",
            MB_ICONINFORMATION,
        );
        return;
    }
    let (invites, inbox) = channel();
    let (out, news) = channel();
    thread::spawn(move || {
        worker::run(settings::replays(), Duration::from_secs(5), inbox, |item| {
            let _ = out.send(item);
        });
    });

    let title = MenuItem::new(
        concat!("Tyr Coach Uploader ", env!("CARGO_PKG_VERSION")),
        false,
        None,
    );
    let state = MenuItem::new("Starting", false, None);
    let connect_item = MenuItem::new("&Connect with copied invite", true, None);
    let disconnect_item = MenuItem::new("&Disconnect", false, None);
    let quit_item = MenuItem::new("&Quit", true, None);
    let menu = Menu::with_items(&[
        &title,
        &state,
        &PredefinedMenuItem::separator(),
        &connect_item,
        &disconnect_item,
        &PredefinedMenuItem::separator(),
        &quit_item,
    ])
    .expect("a menu");
    let mut icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(NAME);
    // The icon that build.rs puts into this program.
    if let Ok(image) = Icon::from_resource(1, None) {
        icon = icon.with_icon(image);
    }
    let icon = icon.build().expect("a tray icon");

    match settings::load(&settings::file()) {
        Some(invite) => drop(invites.send(Some(invite))),
        None => drop(ask(WELCOME, MB_ICONINFORMATION)),
    }

    let (mut uploaded, mut refused) = (0, 0);
    // SAFETY: a plain message loop on the thread that made the icon. The timer
    // wakes it, so news from the other thread shows within half a second.
    unsafe {
        SetTimer(null_mut(), 0, 500, None);
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                if event.id == connect_item.id() {
                    connect(&invites);
                } else if event.id == disconnect_item.id() {
                    if settings::forget(&settings::file()).is_err() {
                        ask("Could not delete the saved invite.", MB_ICONWARNING);
                    }
                    (uploaded, refused) = (0, 0);
                    let _ = invites.send(None);
                } else if event.id == quit_item.id() {
                    return;
                }
            }
            while let Ok(item) = news.try_recv() {
                match item {
                    News::Event(Event::Uploaded(_)) => uploaded += 1,
                    News::Event(Event::NotAccepted(..)) => refused += 1,
                    News::Event(_) => {}
                    News::Status(status) => {
                        let text = describe(&status, uploaded, refused);
                        state.set_text(&text);
                        disconnect_item.set_enabled(status != Status::NotConnected);
                        let _ = icon.set_tooltip(Some(format!("{NAME}\n{text}")));
                    }
                }
            }
        }
    }
}
