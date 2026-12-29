#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Quadro — браузер на Rust. Движок системный: WebView2 на Windows, WebKitGTK на Linux.

mod app;
mod app_ext;
mod assets;
mod ext;
mod instance;
mod net;
mod plat;
mod store;
mod theme;
mod update;
mod vpn;

use app::{App, Ev};
use tao::{event::Event, event_loop::EventLoopBuilder};

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut urls, mut private, mut profile, mut again) = (vec![], false, None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--incognito" => private = true,
            "--profile" => profile = args.next().map(Into::into),
            // Перезапуск самого себя: ждём старый процесс и возвращаем вкладки.
            "--again" => again = true,
            "--version" => return println!("Quadro {}", env!("CARGO_PKG_VERSION")),
            "--help" => {
                return println!("quadro [--incognito] [--profile ПАПКА] [адрес…]");
            }
            _ => urls.push(a),
        }
    }
    let dir = profile.unwrap_or_else(|| dirs::data_local_dir().or_else(dirs::home_dir).unwrap_or_default().join("Quadro"));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("Не получилось открыть профиль {}: {e}", dir.display());
        std::process::exit(1);
    }
    // Если программа упадёт, причина останется в профиле.
    let log = dir.join("crash.log");
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        let _ = std::fs::write(&log, format!("Quadro {}\n{i}\n{}", env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture()));
        default(i);
    }));
    if again {
        instance::wait_gone(&dir);
    }
    // Второй запуск передаёт адреса уже открытому браузеру.
    if instance::forward(&dir, private, &urls) {
        return;
    }
    plat::init();
    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    instance::listen(&dir, proxy.clone());
    {
        let proxy = proxy.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            if proxy.send_event(Ev::Tick).is_err() {
                return;
            }
        });
    }
    let mut app = App::new(dir, proxy, &event_loop);
    app.start(&event_loop, urls, private, again);
    event_loop.run(move |event, target, flow| {
        *flow = tao::event_loop::ControlFlow::Wait;
        match event {
            Event::UserEvent(ev) => app.on_event(target, ev),
            Event::WindowEvent { window_id, event, .. } => app.on_window(window_id, event),
            // Одно обновление интерфейса на пачку событий, а не на каждое.
            Event::MainEventsCleared => app.push_all(),
            Event::LoopDestroyed => {
                app.vpn.disconnect();
                app.store.flush();
            }
            _ => {}
        }
        if app.quit {
            app.vpn.disconnect();
            app.store.flush();
            app.update_on_exit();
            *flow = tao::event_loop::ControlFlow::Exit;
        }
    });
}
