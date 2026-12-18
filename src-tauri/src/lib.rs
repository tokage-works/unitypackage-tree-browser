mod commands;
mod log;
mod messages;
mod recent;
mod settings;
mod shell;
mod shell_menu;
mod update;
mod win;
mod window_state;

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::webview::PageLoadEvent;
use tauri::window::Color;
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::commands::AppState;
use crate::settings::Loaded;

/// 画面の地の色（style.css の --bg と同じ）。読み込み前の白い画面を見せないため
const BACKGROUND: Color = Color(0xf3, 0xf3, 0xf3, 0xff);
pub(crate) const TITLE: &str = "UnityPackage Tree Browser";

/// Velopack の起動時の処理。main の最初に呼ぶ（インストール・アンインストールのときはここで終わる）
pub fn handle_installer() {
    update::handle_startup();
}

pub fn run() {
    // 複数起動できる（起動のたびに新しいウィンドウ。引数で渡したパッケージはそのウィンドウで開く）
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::get_context,
            commands::save_settings,
            commands::open_package,
            commands::open_inner,
            commands::cancel_job,
            commands::extract,
            commands::start_drag,
            commands::open_item,
            commands::reveal,
            commands::open_link,
            commands::preview,
            commands::preview_model,
            commands::preview_scene,
            commands::scan_code,
            commands::file_kinds,
            commands::pick_package,
            commands::pick_dest,
            commands::apply_update,
            commands::shell_menu_status,
            commands::set_shell_menu,
            commands::copy_text,
            commands::quit,
        ])
        .setup(|app| {
            let dirs = Dirs::new(app)?;
            log::setup(&dirs.log);
            log::event("app.start");
            install_crash_log(dirs.log.clone());

            let config_path = dirs.config.join("settings.json");
            let window_path = dirs.config.join("window.json");
            let mut notices = Vec::new();
            let mut writable = true;
            let loaded = match settings::load(&config_path, &log::now_stamp()) {
                Loaded::Ok(value) => value,
                Loaded::Missing => settings::Settings::default(),
                Loaded::Broken(aside) => {
                    log::failure("settings.load", "broken");
                    notices.push(match aside {
                        Some(path) => format!(
                            "設定ファイルが壊れていたため、{} に退避して初期値で始めました",
                            path.display()
                        ),
                        None => "設定ファイルが壊れていたため、初期値で始めました".into(),
                    });
                    settings::Settings::default()
                }
                Loaded::Unreadable => {
                    log::failure("settings.load", "unreadable");
                    writable = false;
                    notices.push(
                        "設定ファイルを読めませんでした。初期値で始め、設定は保存しません".into(),
                    );
                    settings::Settings::default()
                }
            };
            let cwd = std::env::current_dir().unwrap_or_default();
            let args: Vec<String> = std::env::args().collect();
            let running = win::instance_pids();
            let temp_dir = prepare_temp(&dirs.temp, &running);
            // 前回ダウンロードしたままの新しい版があれば、ここで入れて起動し直す（ウィンドウを作る前）。
            // ほかのウィンドウが開いているときは入れない（入れ替えでそのウィンドウも閉じられるため）
            let updater = Arc::new(update::Updater::new());
            if running.len() <= 1 {
                updater.apply_pending_on_startup();
            }
            app.manage(AppState {
                recent_path: dirs.config.join("recent.json"),
                window_path: window_path.clone(),
                config_path,
                settings: Mutex::new(loaded),
                settings_writable: writable,
                notices: Mutex::new(notices),
                startup_path: Mutex::new(commands::path_from_args(&args, &cwd)),
                package: Mutex::new(None),
                job: Mutex::new(None),
                temp_dir,
                next_id: AtomicU64::new(1),
                kinds: Mutex::new(HashMap::new()),
                preview_job: Mutex::new(None),
                scan_jobs: Mutex::new(Vec::new()),
                previews: Mutex::new(Default::default()),
                updater: updater.clone(),
            });
            update::Updater::spawn_checks(app.handle().clone(), updater);

            // 前に閉じたときの位置と大きさ。ほかのウィンドウが開いていれば、重ならないようにずらす
            let placement = window_state::load(&window_path)
                .map(|p| window_state::cascade(p, running.len().saturating_sub(1)));
            let maximized = placement.is_some_and(|p| p.maximized);
            let shown = Arc::new(AtomicBool::new(false));
            let shown_by_load = shown.clone();
            let mut builder =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()));
            if let Some(dir) = dirs.webview {
                builder = builder.data_directory(dir);
            }
            let window = shell::restrict(builder)
                .title(TITLE)
                .inner_size(1000.0, 680.0)
                .min_inner_size(640.0, 400.0)
                .visible(false)
                .background_color(BACKGROUND)
                .on_page_load(move |w, payload| {
                    if payload.event() == PageLoadEvent::Finished
                        && !shown_by_load.swap(true, Ordering::SeqCst)
                    {
                        let _ = w.show();
                        if maximized {
                            let _ = w.maximize();
                        }
                        let _ = w.set_focus();
                    }
                })
                .build()?;
            shell::harden(&window);
            if let (Some(p), Ok(hwnd)) = (placement, window.hwnd()) {
                win::set_window_placement(windows::Win32::Foundation::HWND(hwnd.0), &p);
            }
            let handle = app.handle().clone();
            window.on_window_event(move |event| {
                if let WindowEvent::CloseRequested { .. } = event {
                    remember_window(&handle);
                }
            });
            // 読み込みの知らせが来なくても、3秒後には表示する。
            // 30秒たっても読み込めなければ、WebView2 ランタイムが無いか壊れている
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(3));
                if !window.is_visible().unwrap_or(true) {
                    let _ = window.show();
                    if maximized {
                        let _ = window.maximize();
                    }
                }
                std::thread::sleep(Duration::from_secs(27));
                if !shown.load(Ordering::SeqCst) {
                    log::failure("app.start", "webview_timeout");
                    fatal(
                        "画面を表示できませんでした。Microsoft Edge WebView2 ランタイムが入っているか確かめてください。",
                    );
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|_, event| {
            if let RunEvent::Exit = event {
                log::event("app.exit");
            }
        }),
        Err(_) => {
            log::failure("app.start", "build");
            fatal(
                "起動できませんでした。Microsoft Edge WebView2 ランタイムが入っているか確かめてください。",
            );
        }
    }
}

/// 閉じる前に、ウィンドウの位置と大きさを覚える（閉じるボタン・メニューの「終了」・Esc・更新のための終了）
pub(crate) fn remember_window(app: &AppHandle) {
    let (Some(window), Some(state)) = (app.get_webview_window("main"), app.try_state::<AppState>())
    else {
        return;
    };
    if let Ok(hwnd) = window.hwnd()
        && let Some(p) = win::window_placement(windows::Win32::Foundation::HWND(hwnd.0))
    {
        window_state::save(&state.window_path, &p);
    }
}

/// 一時フォルダを用意する。前に起動したときの残り（もう動いていないプロセスの番号のフォルダ）は消す。
/// 動いているほかのウィンドウのぶんは残す。エクスプローラーがドロップのあとでコピーを続けることがあるので、
/// 自分のぶんは終了時に消さない
fn prepare_temp(root: &std::path::Path, running: &[u32]) -> PathBuf {
    let mine = root.join(std::process::id().to_string());
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let alive = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
                .is_some_and(|pid| running.contains(&pid));
            if !alive {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    mine
}

/// 続けられない失敗を知らせて終わる（release にはコンソールが無いので、メッセージボックスで出す）
fn fatal(message: &str) -> ! {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let text = windows_core::HSTRING::from(message);
    let title = windows_core::HSTRING::from(TITLE);
    // SAFETY: 2つの文字列は呼び出しの間生きている
    unsafe {
        MessageBoxW(None, &text, &title, MB_OK | MB_ICONERROR);
    }
    std::process::exit(1)
}

/// 設定・ログ・一時ファイル・WebView のデータの置き場
struct Dirs {
    config: PathBuf,
    log: PathBuf,
    temp: PathBuf,
    /// None なら Tauri の既定
    webview: Option<PathBuf>,
}

impl Dirs {
    fn new(app: &tauri::App) -> tauri::Result<Self> {
        // 開発版だけ、確認用に環境変数で一時フォルダへまとめて向けられる。
        // Tauri はこれらを Windows の既知のフォルダから決め、APPDATA・LOCALAPPDATA を見ないため
        if cfg!(debug_assertions)
            && let Some(dir) = std::env::var_os("UPTB_PROFILE")
        {
            let dir = PathBuf::from(dir);
            return Ok(Self {
                config: dir.join("config"),
                log: dir.join("logs"),
                temp: dir.join("temp"),
                webview: Some(dir.join("webview")),
            });
        }
        let path = app.path();
        Ok(Self {
            config: path.app_config_dir()?,
            log: path.app_log_dir()?,
            temp: std::env::temp_dir().join("unitypackage-tree-browser"),
            webview: None,
        })
    }
}

/// 想定外の失敗（panic）を、ログのフォルダの crash.log に書き足す
fn install_crash_log(dir: PathBuf) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("crash.log"))
        {
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("?");
            let _ = writeln!(
                file,
                "{} {} [{name}] {info}\r\n{}",
                log::now_stamp(),
                env!("CARGO_PKG_VERSION"),
                std::backtrace::Backtrace::force_capture()
            );
        }
        default(info);
    }));
}
