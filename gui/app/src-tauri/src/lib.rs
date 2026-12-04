#[cfg(desktop)]
use std::{error::Error, num::NonZeroU16};
use tauri::{webview::NewWindowResponse, Manager, Url, WebviewUrl, WebviewWindowBuilder};

#[cfg(not(target_os = "android"))]
fn chat_url() -> Result<Url, Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let port = if let Some(value) = args
        .iter()
        .find_map(|arg| arg.strip_prefix("--local-port="))
    {
        value
            .parse::<NonZeroU16>()
            .map_err(|e| format!("invalid --local-port: {e}"))?
    } else if cfg!(debug_assertions) && args.iter().any(|arg| arg == "--local") {
        #[derive(serde::Deserialize)]
        struct Config {
            port: NonZeroU16,
        }
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config.json");
        let file = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_reader::<_, Config>(file)?.port
    } else {
        return Ok(Url::parse("https://TSUKI_HOST/gui")?);
    };
    Ok(Url::parse(&format!("http://127.0.0.1:{port}/gui"))?)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            #[cfg(target_os = "android")]
            let chat = Url::parse(if cfg!(debug_assertions) {
                "http://127.0.0.1:4310/gui"
            } else {
                "https://TSUKI_HOST/gui"
            })?;
            #[cfg(not(target_os = "android"))]
            let chat = chat_url()?;
            let origin = chat.origin();
            let login = Url::parse("https://AUTH_HOST")?.origin();
            let production = chat.scheme() == "https";
            #[cfg(desktop)]
            app.add_capability(
                tauri::ipc::CapabilityBuilder::new("chat-window")
                    .window("main")
                    .remote(chat.to_string())
                    .permission("core:window:allow-start-dragging"),
            )?;
            let mut window = app.config().app.windows[0].clone();
            window.url = WebviewUrl::External(chat);
            #[cfg(desktop)]
            {
                // 位置を決めてから表示し、別の場所に一瞬出ないようにする。
                window.visible = false;
            }
            let webview = WebviewWindowBuilder::from_config(app, &window)?
                .on_navigation(move |url| {
                    let allowed = url.origin() == origin || (production && url.origin() == login);
                    if !allowed {
                        eprintln!(
                            "Blocked navigation to {}",
                            url.origin().ascii_serialization()
                        );
                    }
                    allowed
                })
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()?;
            #[cfg(desktop)]
            placement::attach(&webview, app.path().app_config_dir()?.join("window-position.json"))?;
            #[cfg(not(desktop))]
            let _ = webview;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run Tsuki");
}

/// デスクトップでは、主さまが動かした位置を覚えて次回もそこに出す。
/// 覚えた位置が無いか、どのモニタの作業領域にも収まらなくなったら、主モニタの作業領域の右下に置く。
#[cfg(desktop)]
mod placement {
    use std::{
        error::Error,
        path::PathBuf,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };
    use tauri::{PhysicalPosition, PhysicalSize, WebviewWindow, WindowEvent};

    /// 画面の端から空ける幅（論理ピクセル）
    const MARGIN: f64 = 16.0;
    /// ドラッグ中に保存する間隔
    const SAVE_INTERVAL: Duration = Duration::from_secs(1);

    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    struct Saved {
        x: i32,
        y: i32,
    }

    pub fn attach(window: &WebviewWindow, path: PathBuf) -> Result<(), Box<dyn Error>> {
        let size = window.outer_size()?;
        let position = match load(&path) {
            Some(saved) if fits(window, saved, size)? => {
                eprintln!("Placing window at the saved position ({}, {})", saved.x, saved.y);
                PhysicalPosition::new(saved.x, saved.y)
            }
            Some(saved) => {
                eprintln!("Saved window position ({}, {}) is outside every monitor; placing it at the bottom right", saved.x, saved.y);
                bottom_right(window, size)?
            }
            None => bottom_right(window, size)?,
        };
        window.set_position(position)?;
        window.show()?;

        let last = Arc::new(Mutex::new((Instant::now(), Saved { x: position.x, y: position.y })));
        let handle = window.clone();
        window.on_window_event(move |event| {
            let mut last = last.lock().expect("window position lock poisoned");
            match event {
                WindowEvent::Moved(moved) => {
                    last.1 = Saved { x: moved.x, y: moved.y };
                    if last.0.elapsed() >= SAVE_INTERVAL {
                        last.0 = Instant::now();
                        save(&path, last.1);
                    }
                }
                WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed => {
                    // 最後のドラッグの位置を確定させる。
                    if let Ok(position) = handle.outer_position() {
                        last.1 = Saved { x: position.x, y: position.y };
                    }
                    save(&path, last.1);
                }
                _ => {}
            }
        });
        Ok(())
    }

    fn load(path: &PathBuf) -> Option<Saved> {
        match std::fs::read(path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(saved) => Some(saved),
                Err(error) => {
                    eprintln!("Ignoring unreadable window position {}: {error}", path.display());
                    None
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                eprintln!("Could not read window position {}: {error}", path.display());
                None
            }
        }
    }

    fn save(path: &PathBuf, saved: Saved) {
        let result = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|_| std::fs::write(path, serde_json::to_vec(&saved).expect("position serializes")));
        if let Err(error) = result {
            eprintln!("Could not save window position {}: {error}", path.display());
        }
    }

    /// ウィンドウ全体がいずれかのモニタの作業領域に収まるか
    fn fits(window: &WebviewWindow, saved: Saved, size: PhysicalSize<u32>) -> tauri::Result<bool> {
        Ok(window.available_monitors()?.iter().any(|monitor| {
            let area = monitor.work_area();
            saved.x >= area.position.x
                && saved.y >= area.position.y
                && saved.x + size.width as i32 <= area.position.x + area.size.width as i32
                && saved.y + size.height as i32 <= area.position.y + area.size.height as i32
        }))
    }

    fn bottom_right(window: &WebviewWindow, size: PhysicalSize<u32>) -> Result<PhysicalPosition<i32>, Box<dyn Error>> {
        let monitor = window
            .primary_monitor()?
            .or(window.current_monitor()?)
            .ok_or("no monitor is available to place the window")?;
        let area = monitor.work_area();
        let margin = (MARGIN * monitor.scale_factor()).round() as i32;
        Ok(PhysicalPosition::new(
            area.position.x + area.size.width as i32 - size.width as i32 - margin,
            area.position.y + area.size.height as i32 - size.height as i32 - margin,
        ))
    }
}
