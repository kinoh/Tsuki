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
            WebviewWindowBuilder::from_config(app, &window)?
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
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run Tsuki");
}
