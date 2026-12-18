//! 画面から呼ぶコマンド。時間のかかるものは UI スレッドの外で動かし（`async`）、失敗は日本語の文で返す。
//! 画面から来た値は信用せず、ここで確かめる。
//!
//! 時間のかかる処理（開く・展開・ドラッグ前の書き出し）は同時に1つだけ（[`Job`]）。
//! 進み具合は [`EVENT_PROGRESS`] で知らせ、[`cancel_job`] で中止できる。

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use uptb_core::extract::{self, Options};
use uptb_core::session::{self, OpenOptions, Session};
use uptb_core::tree::{self, Kind, Origin};
use uptb_core::unity;

use crate::messages::{describe_io, extract_message, inner_message, open_message};
use crate::settings::{self, Settings};
use crate::update::Updater;
use crate::{log, recent, win};

pub const EVENT_PROGRESS: &str = "job-progress";

/// 開いているもの（unitypackage か zip）。中の unitypackage を開くたびに、同じ番号で差し替える
pub struct Package {
    pub id: u64,
    pub path: PathBuf,
    pub session: Session,
}

impl std::ops::Deref for Package {
    type Target = Session;
    fn deref(&self) -> &Session {
        &self.session
    }
}

pub struct AppState {
    pub config_path: PathBuf,
    /// 最近開いたファイル（recent.rs）
    pub recent_path: PathBuf,
    /// ウィンドウの位置と大きさ（window_state.rs）
    pub window_path: PathBuf,
    pub settings: Mutex<Settings>,
    /// 設定ファイルを読めなかった（ロック・権限）ときは false。上書きで消さないため
    pub settings_writable: bool,
    pub notices: Mutex<Vec<String>>,
    /// 起動の引数で渡されたパッケージ（画面が1回だけ取りに来る）
    pub startup_path: Mutex<Option<String>>,
    pub package: Mutex<Option<Arc<Package>>>,
    /// 動いている処理の中止の印
    pub job: Mutex<Option<Arc<AtomicBool>>>,
    /// ドラッグや「開く」のために書き出す一時フォルダ（このプロセス専用）
    pub temp_dir: PathBuf,
    pub next_id: AtomicU64,
    /// 拡張子ごとのアイコンと種類名
    pub kinds: Mutex<HashMap<String, FileKindDto>>,
    /// 読んでいるプレビューの中止の印（次の依頼で中止する）
    pub preview_job: Mutex<Option<Arc<AtomicBool>>>,
    /// 動いている .cs の調べの中止の印（パッケージの番号、印）
    pub scan_jobs: Mutex<Vec<(u64, Arc<AtomicBool>)>>,
    /// 読んだプレビュー（パッケージの番号、項目の番号、中身）
    pub previews: Mutex<VecDeque<(u64, usize, PreviewDto)>>,
    pub updater: Arc<Updater>,
}

/// ロックを取る。どの値も1文で差し替えるだけなので、途中で壊れることはない。毒化しても使い続ける
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 想定外の失敗（panic）も、固定の文にして画面へ返す
fn guard<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err("想定外のエラーが起きました。アプリを開き直してください。".into()))
}

/// 動いている処理の印。Drop で外す
struct Job<'a> {
    state: &'a AppState,
    cancel: Arc<AtomicBool>,
}

impl<'a> Job<'a> {
    fn begin(state: &'a AppState) -> Result<Self, String> {
        let mut slot = lock(&state.job);
        if slot.is_some() {
            return Err("ほかの処理が終わるまでお待ちください".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *slot = Some(cancel.clone());
        Ok(Self { state, cancel })
    }
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        *lock(&self.state.job) = None;
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProgressDto {
    read: u64,
    total: u64,
    done: u64,
    planned: u64,
}

/// 進み具合を 100ms ごとに知らせる
struct Progress<'a> {
    app: &'a AppHandle,
    last: Option<Instant>,
}

impl<'a> Progress<'a> {
    fn new(app: &'a AppHandle) -> Self {
        Self { app, last: None }
    }

    fn send(&mut self, p: ProgressDto, force: bool) {
        if !force
            && self
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_millis(100))
        {
            return;
        }
        self.last = Some(Instant::now());
        let _ = self.app.emit(EVENT_PROGRESS, p);
    }
}

/// 画面に出すビルドの情報。scripts/build.mjs が JSON にして、build.rs が埋め込む
#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfo {
    version: String,
    /// ビルドした日時（UNIX 時刻のミリ秒）
    built_at: u64,
    /// コミットの短いハッシュ（7桁）
    commit: String,
    /// 未コミットの変更を含むか
    dirty: bool,
}

fn parse_build_info(json: &str) -> Option<BuildInfo> {
    serde_json::from_str(json).ok()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Context {
    version: String,
    /// 配布用のビルドの情報。無ければ開発中のビルド
    build: Option<BuildInfo>,
    settings: Settings,
    /// 画面に出すお知らせ（設定を退避した、など）
    notices: Vec<String>,
    startup_path: Option<String>,
    /// ダウンロードまで済んだ新しい版（画面が知らせを受ける前に済んでいた場合）
    update: Option<String>,
    /// 最近開いたファイル（新しい順）
    recent: Vec<String>,
}

#[tauri::command(async)]
pub fn get_context(state: State<'_, AppState>, app: AppHandle) -> Result<Context, String> {
    guard(|| {
        let build = parse_build_info(env!("UPTB_BUILD_INFO"));
        Ok(Context {
            version: build
                .as_ref()
                .map(|b| b.version.clone())
                .unwrap_or_else(|| app.package_info().version.to_string()),
            build,
            settings: lock(&state.settings).clone(),
            notices: std::mem::take(&mut *lock(&state.notices)),
            startup_path: lock(&state.startup_path).take(),
            update: state.updater.ready_version(),
            recent: recent::load(&state.recent_path),
        })
    })
}

#[tauri::command(async)]
pub fn save_settings(state: State<'_, AppState>, settings: Settings) -> Result<(), String> {
    guard(|| {
        let next = settings.sanitized();
        *lock(&state.settings) = next.clone();
        if !state.settings_writable {
            return Ok(());
        }
        settings::save(&state.config_path, &next).map_err(|e| {
            log::failure("settings.save", "io");
            format!("設定を保存できませんでした（{}）", describe_io(&e))
        })
    })
}

/// 起動の引数から、開くパッケージを1つ選ぶ（最初のファイル）
pub fn path_from_args(args: &[String], cwd: &Path) -> Option<String> {
    args.iter()
        .skip(1)
        .filter(|a| !a.starts_with('-'))
        .map(|a| {
            let p = Path::new(a);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                cwd.join(p)
            }
        })
        .find(|p| p.is_file())
        .map(|p| p.display().to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeDto {
    /// 親の番号。根は -1
    parent: i64,
    name: String,
    dir: bool,
    size: u64,
    files: u64,
    /// GUID（パッケージに項目の無い途中のフォルダは空）
    guid: String,
    meta: bool,
    preview: bool,
    /// 更新日時（UNIX 時刻の秒。無ければ 0）
    mtime: u64,
    /// zip の中の unitypackage（dir は true。中へ入ると開く）
    package: bool,
    /// package のとき、中を開いてある
    loaded: bool,
    /// zip のパスワード付きの項目
    encrypted: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssuesDto {
    unsafe_paths: u64,
    duplicates: u64,
    no_pathname: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageDto {
    id: u64,
    path: String,
    name: String,
    size: u64,
    /// 番号の順。0 が根（開いたファイルそのもの）
    nodes: Vec<NodeDto>,
    issues: IssuesDto,
    /// 開いたものが zip
    zip: bool,
    /// 画面に出すお知らせ（zip の中の unitypackage を開けなかった、など）
    notices: Vec<NoticeDto>,
    /// 開いたあとの、最近開いたファイル
    recent: Vec<String>,
}

#[derive(Serialize)]
pub struct NoticeDto {
    /// "info" か "error"
    kind: &'static str,
    text: String,
}

fn node_dto(s: &Session, id: usize) -> NodeDto {
    let n = &s.tree.nodes[id];
    let asset = s.asset(id).map(|(_, a)| a);
    let entry = s.entry(id).and_then(|(z, i)| z.entries.get(i));
    NodeDto {
        parent: n.parent.map_or(-1, |x| x as i64),
        name: n.name.clone(),
        dir: n.kind != Kind::File,
        size: n.size,
        files: n.files,
        guid: asset.map(|a| a.guid.clone()).unwrap_or_default(),
        meta: asset.is_some_and(|a| a.has_meta),
        preview: asset.is_some_and(|a| a.has_preview),
        mtime: asset
            .and_then(|a| a.mtime)
            .or_else(|| entry.and_then(|e| e.mtime))
            .unwrap_or(0),
        package: n.kind == Kind::Package,
        loaded: n.kind == Kind::Package && s.package_of(id).is_some(),
        encrypted: entry.is_some_and(|e| e.encrypted),
    }
}

fn issues_dto(i: &tree::Issues) -> IssuesDto {
    IssuesDto {
        unsafe_paths: i.unsafe_paths,
        duplicates: i.duplicates,
        no_pathname: i.no_pathname,
    }
}

fn package_dto(p: &Package, size: u64, notices: Vec<NoticeDto>) -> PackageDto {
    PackageDto {
        id: p.id,
        path: p.path.display().to_string(),
        name: p.tree.nodes[tree::ROOT].name.clone(),
        size,
        nodes: (0..p.tree.nodes.len()).map(|i| node_dto(p, i)).collect(),
        issues: issues_dto(&p.tree.issues),
        zip: p.zip.is_some(),
        notices,
        recent: Vec::new(),
    }
}

/// 解いた tar を書く一時ファイルのパスを1つ作る
fn temp_tar(state: &AppState) -> uptb_core::error::Result<PathBuf> {
    Ok(fresh_temp_io(state, "packages")?.join("package.tar"))
}

/// 大きい unitypackage を書き写すか。一時フォルダの空きが、元の大きさの4倍＋1GB あるときだけ
fn copy_at(state: &AppState, size: u64) -> Option<u64> {
    let need = size.saturating_mul(4).saturating_add(1 << 30);
    (size >= session::COPY_AT && win::free_space(&state.temp_dir).is_some_and(|free| free >= need))
        .then_some(session::COPY_AT)
}

/// 進み具合を画面へ送る関数（開く・中を開くとき）
fn open_progress<'a>(progress: &'a mut Progress) -> impl FnMut(u64, u64) + 'a {
    move |read, total| {
        progress.send(
            ProgressDto {
                read,
                total,
                done: 0,
                planned: 0,
            },
            false,
        )
    }
}

/// unitypackage か zip を開く（1回通して読み、ツリーを作る）。
/// zip の中の unitypackage が1つだけなら、それも開く
#[tauri::command(async)]
pub fn open_package(
    state: State<'_, AppState>,
    app: AppHandle,
    path: String,
) -> Result<PackageDto, String> {
    guard(|| {
        let path = PathBuf::from(path);
        if !path.is_absolute() {
            return Err("パッケージのパスが正しくありません".into());
        }
        let job = Job::begin(&state)?;
        let size = std::fs::metadata(&path)
            .map_err(|e| format!("パッケージを開けませんでした（{}）", describe_io(&e)))?
            .len();
        let mut progress = Progress::new(&app);
        let mut temp_file = || temp_tar(&state);
        let mut options = OpenOptions {
            copy_at: copy_at(&state, size),
            utc_offset: win::utc_offset(),
            temp_file: &mut temp_file,
        };
        let (session, failed) = Session::open(
            &path,
            &mut options,
            &job.cancel,
            &mut open_progress(&mut progress),
        )
        .map_err(|e| {
            log::failure("open", e.kind());
            open_message(&e)
        })?;
        let mut notices = Vec::new();
        if let Some(e) = failed {
            log::failure("open.inner", e.kind());
            notices.push(NoticeDto {
                kind: "error",
                text: inner_message(&e),
            });
        }
        if session.zip.is_some() && session.package_nodes().is_empty() {
            notices.push(NoticeDto {
                kind: "info",
                text: "この zip には unitypackage が入っていません".into(),
            });
        }
        let name = session.tree.nodes[tree::ROOT].name.clone();
        let package = Package {
            id: state.next_id.fetch_add(1, Ordering::Relaxed),
            path,
            session,
        };
        let mut dto = package_dto(&package, size, notices);
        dto.recent = recent::push(&state.recent_path, &dto.path);
        *lock(&state.package) = Some(Arc::new(package));
        // 前のパッケージの .cs の調べかけは要らなくなる（次のパッケージに .cs が無ければ、調べの依頼は来ない）
        for (_, cancel) in lock(&state.scan_jobs).drain(..) {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.set_title(&format!("{name} - {}", crate::TITLE));
        }
        log::event(if dto.zip { "open.zip" } else { "open" });
        Ok(dto)
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InnerDto {
    /// 開いた Package のノード
    node: usize,
    /// 足したノード（番号は `start` から続く）
    start: usize,
    nodes: Vec<NodeDto>,
    /// 入れられなかったものの数（この unitypackage のぶん）
    issues: IssuesDto,
}

/// zip の中の unitypackage（ノード `id`）を開き、中のノードをつなぐ
#[tauri::command(async)]
pub fn open_inner(
    state: State<'_, AppState>,
    app: AppHandle,
    package_id: u64,
    id: usize,
) -> Result<InnerDto, String> {
    guard(|| {
        let package = current(&state, package_id)?;
        if package.tree.nodes.get(id).map(|n| n.kind) != Some(Kind::Package) {
            return Err("unitypackage が見つかりません".into());
        }
        let job = Job::begin(&state)?;
        let mut progress = Progress::new(&app);
        let mut temp_file = || temp_tar(&state);
        let mut options = OpenOptions {
            copy_at: None,
            utc_offset: win::utc_offset(),
            temp_file: &mut temp_file,
        };
        let (session, start, issues) = package
            .load(
                id,
                &mut options,
                &job.cancel,
                &mut open_progress(&mut progress),
            )
            .map_err(|e| {
                log::failure("open.inner", e.kind());
                inner_message(&e)
            })?;
        let nodes = (start..session.tree.nodes.len())
            .map(|i| node_dto(&session, i))
            .collect();
        let next = Arc::new(Package {
            id: package.id,
            path: package.path.clone(),
            session,
        });
        {
            let mut slot = lock(&state.package);
            // 読んでいる間に別のものを開いていたら、差し替えない
            if slot.as_ref().map(|p| p.id) != Some(package_id) {
                return Err("パッケージを開き直してください".into());
            }
            *slot = Some(next);
        }
        log::event("open.inner");
        Ok(InnerDto {
            node: id,
            start,
            nodes,
            issues: issues_dto(&issues),
        })
    })
}
/// 動いている処理を中止する（無ければ何もしない）
#[tauri::command]
pub fn cancel_job(state: State<'_, AppState>) {
    if let Some(cancel) = lock(&state.job).as_ref() {
        cancel.store(true, Ordering::Relaxed);
    }
}

/// 画面が見ているパッケージ（番号が違えば、もう閉じたもの）
fn current(state: &AppState, id: u64) -> Result<Arc<Package>, String> {
    lock(&state.package)
        .as_ref()
        .filter(|p| p.id == id)
        .cloned()
        .ok_or_else(|| "パッケージを開き直してください".into())
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OnConflict {
    /// 既にあるファイルがあれば、展開せずに知らせる
    Ask,
    Overwrite,
    Skip,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractRequest {
    package_id: u64,
    /// どのフォルダから見た相対パスで出すか（ツリーの番号）
    base: usize,
    /// 選んだ項目（ツリーの番号）
    ids: Vec<usize>,
    dest: String,
    include_meta: bool,
    /// 展開先の下にパッケージ名のフォルダを作り、その中へ展開する
    #[serde(default)]
    package_folder: bool,
    on_conflict: OnConflict,
    /// Unity のプロジェクトの中へ .meta なしで出すことを、確かめ済み
    #[serde(default)]
    unity_checked: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum ExtractOutcome {
    /// 既にあるファイルがある（`on_conflict` が Ask のとき）
    Conflicts { count: usize, samples: Vec<String> },
    /// 展開先が Unity のプロジェクトの中で、.meta を出さない設定（`unity_checked` が false のとき）
    UnityProject { root: String },
    Done {
        written: u64,
        skipped: u64,
        missing: u64,
        dest: String,
    },
}

#[tauri::command(async)]
pub fn extract(
    state: State<'_, AppState>,
    app: AppHandle,
    request: ExtractRequest,
) -> Result<ExtractOutcome, String> {
    guard(|| {
        let dest = PathBuf::from(request.dest.trim());
        if request.dest.trim().is_empty() {
            return Err("展開先を指定してください".into());
        }
        if !dest.is_absolute() || request.dest.chars().any(char::is_control) {
            return Err("展開先は C:\\ から始まる形のフォルダで指定してください".into());
        }
        let package = current(&state, request.package_id)?;
        let dest = if request.package_folder {
            dest.join(folder_name_for(&package, request.base))
        } else {
            dest
        };
        let items = extract::plan(&package.tree, request.base, &request.ids);
        if items.is_empty() {
            return Err("展開するものを選んでください".into());
        }
        // .meta を出さずに Unity のプロジェクトへ入れると、GUID が振り直されてつながりが切れる
        if !request.include_meta
            && !request.unity_checked
            && items
                .iter()
                .any(|i| matches!(i.origin, Origin::Asset { .. }))
            && let Some(root) = unity::project_of(&dest)
        {
            return Ok(ExtractOutcome::UnityProject {
                root: root.display().to_string(),
            });
        }
        if request.on_conflict == OnConflict::Ask {
            let found = extract::conflicts(&items, &package, &dest, request.include_meta);
            if !found.is_empty() {
                return Ok(ExtractOutcome::Conflicts {
                    count: found.len(),
                    samples: found
                        .iter()
                        .take(5)
                        .map(|p| p.strip_prefix(&dest).unwrap_or(p).display().to_string())
                        .collect(),
                });
            }
        }
        let job = Job::begin(&state)?;
        std::fs::create_dir_all(&dest)
            .map_err(|e| format!("展開先のフォルダを作れませんでした（{}）", describe_io(&e)))?;
        let options = Options {
            include_meta: request.include_meta,
            overwrite: request.on_conflict == OnConflict::Overwrite,
        };
        let mut progress = Progress::new(&app);
        let summary = extract::extract(&package, &items, &dest, options, &job.cancel, &mut |p| {
            progress.send(
                ProgressDto {
                    read: p.read,
                    total: p.total,
                    done: p.done,
                    planned: p.planned,
                },
                false,
            )
        })
        .map_err(|e| {
            log::failure("extract", e.kind());
            extract_message(&e)
        })?;
        log::event("extract");
        Ok(ExtractOutcome::Done {
            written: summary.written,
            skipped: summary.skipped,
            missing: summary.missing,
            dest: dest.display().to_string(),
        })
    })
}

/// 一時フォルダの下に、使っていない番号のフォルダを作る
fn fresh_temp_io(state: &AppState, kind: &str) -> std::io::Result<PathBuf> {
    let n = state.next_id.fetch_add(1, Ordering::Relaxed);
    let dir = state.temp_dir.join(kind).join(n.to_string());
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn fresh_temp(state: &AppState, kind: &str) -> Result<PathBuf, String> {
    fresh_temp_io(state, kind)
        .map_err(|e| format!("一時フォルダを作れませんでした（{}）", describe_io(&e)))
}

/// `base` を含むパッケージ（zip の中なら、その unitypackage。無ければ開いたファイル）の名前のフォルダ
fn folder_name_for(package: &Package, base: usize) -> String {
    let root = package
        .tree
        .package_root(base.min(package.tree.nodes.len().saturating_sub(1)));
    package_folder_name(&package.tree.nodes[root].name)
}

/// パッケージ名のフォルダの名前。ファイル名から拡張子を除き、Windows で使えない文字を置き換える
pub fn package_folder_name(file_name: &str) -> String {
    let stem = Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    match uptb_core::sanitize::components(&stem) {
        Some(parts) if parts.len() == 1 => parts.into_iter().next().unwrap_or_default(),
        _ => "package".into(),
    }
}

/// 一時フォルダへ書き出すもの
struct Pick<'a> {
    base: usize,
    ids: &'a [usize],
    include_meta: bool,
    /// パッケージ名のフォルダを作り、その中へ書き出す（そのフォルダを一番上の項目として返す）
    package_folder: bool,
    /// 一時フォルダの種類（drag・open）。ログの名前にも使う
    kind: &'static str,
}

/// 選んだ項目を一時フォルダに書き出し、その一番上の項目のパスを返す
fn extract_to_temp(
    state: &AppState,
    app: &AppHandle,
    job: &Job,
    package: &Package,
    pick: Pick,
) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let Pick {
        base,
        ids,
        include_meta,
        package_folder,
        kind,
    } = pick;
    let items = extract::plan(&package.tree, base, ids);
    if items.is_empty() {
        return Err("展開するものを選んでください".into());
    }
    let dir = fresh_temp(state, kind)?;
    let out = if package_folder {
        dir.join(folder_name_for(package, base))
    } else {
        dir.clone()
    };
    let options = Options {
        include_meta,
        overwrite: true,
    };
    let mut progress = Progress::new(app);
    extract::extract(package, &items, &out, options, &job.cancel, &mut |p| {
        progress.send(
            ProgressDto {
                read: p.read,
                total: p.total,
                done: p.done,
                planned: p.planned,
            },
            false,
        )
    })
    .map_err(|e| {
        log::failure(kind, e.kind());
        extract_message(&e)
    })?;
    if package_folder {
        return Ok((dir, vec![out]));
    }
    // 一番上の項目（選んだものそのもの）。.meta を出したなら、それも並べる
    let mut tops = Vec::new();
    for item in items.iter().filter(|i| i.rel.len() == 1) {
        tops.push(item.path_in(&dir));
        let meta = item.meta_path_in(&dir);
        if include_meta && meta.exists() {
            tops.push(meta);
        }
    }
    Ok((dir, tops))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DragRequest {
    package_id: u64,
    base: usize,
    ids: Vec<usize>,
    include_meta: bool,
    /// パッケージ名のフォルダに入れてドラッグする（ツリーの一番上をつかんだとき）
    #[serde(default)]
    package_folder: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DragOutcome {
    /// どこかへ落とされた
    dropped: bool,
    /// 書き出している間にボタンが離されたので、ドラッグを始めなかった
    released: bool,
}

/// 選んだ項目を一時フォルダに書き出してから、エクスプローラーへのドラッグを始める
#[tauri::command(async)]
pub fn start_drag(
    state: State<'_, AppState>,
    app: AppHandle,
    request: DragRequest,
) -> Result<DragOutcome, String> {
    guard(|| {
        let package = current(&state, request.package_id)?;
        let (dir, tops) = {
            let job = Job::begin(&state)?;
            extract_to_temp(
                &state,
                &app,
                &job,
                &package,
                Pick {
                    base: request.base,
                    ids: &request.ids,
                    include_meta: request.include_meta,
                    package_folder: request.package_folder,
                    kind: "drag",
                },
            )?
        };
        // 書き出している間にボタンを離していたら、始めない（離した場所へ勝手に落とさないため）
        if !win::primary_button_down() {
            return Ok(DragOutcome {
                dropped: false,
                released: true,
            });
        }
        let window = app
            .get_webview_window("main")
            .ok_or("ウィンドウが見つかりません")?;
        let hwnd = window.hwnd().map_err(|_| "ウィンドウが見つかりません")?.0 as isize;
        let (tx, rx) = std::sync::mpsc::channel();
        app.run_on_main_thread(move || {
            let refs: Vec<&Path> = tops.iter().map(PathBuf::as_path).collect();
            let hwnd = windows::Win32::Foundation::HWND(hwnd as *mut _);
            let _ = tx.send(win::drag_out(hwnd, &dir, &refs).map_err(|e| e.code().0));
        })
        .map_err(|_| "ドラッグを始められませんでした")?;
        match rx.recv() {
            Ok(Ok(dropped)) => {
                log::event(if dropped {
                    "drag.dropped"
                } else {
                    "drag.cancelled"
                });
                Ok(DragOutcome {
                    dropped,
                    released: false,
                })
            }
            Ok(Err(code)) => {
                log::failure("drag", &format!("{code:#010x}"));
                Err("ドラッグを始められませんでした".into())
            }
            Err(_) => Err("ドラッグを始められませんでした".into()),
        }
    })
}

/// ファイルを一時フォルダに書き出し、関連付けで開く
#[tauri::command(async)]
pub fn open_item(
    state: State<'_, AppState>,
    app: AppHandle,
    package_id: u64,
    id: usize,
) -> Result<(), String> {
    guard(|| {
        let package = current(&state, package_id)?;
        let node = package.tree.nodes.get(id).ok_or("項目が見つかりません")?;
        if node.kind != Kind::File {
            return Err("開けるのはファイルだけです".into());
        }
        let parent = node.parent.unwrap_or(tree::ROOT);
        let (_, tops) = {
            let job = Job::begin(&state)?;
            let pick = Pick {
                base: parent,
                ids: &[id],
                include_meta: false,
                package_folder: false,
                kind: "open",
            };
            extract_to_temp(&state, &app, &job, &package, pick)?
        };
        let file = tops.first().ok_or("開けませんでした")?;
        if win::shell_open(file) {
            Ok(())
        } else {
            Err("このファイルを開くアプリが見つかりませんでした".into())
        }
    })
}

/// 展開先のフォルダをエクスプローラーで開く
#[tauri::command(async)]
pub fn reveal(path: String) -> Result<(), String> {
    guard(|| {
        let p = PathBuf::from(&path);
        if !p.is_absolute() || !p.is_dir() {
            return Err("フォルダが見つかりません".into());
        }
        if win::shell_open(&p) {
            Ok(())
        } else {
            Err("フォルダを開けませんでした".into())
        }
    })
}

/// バージョン情報から開くリンク。行き先はここで決め、画面からは種類だけを受け取る
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Link {
    Site,
    Github,
    X,
    Booth,
}

impl Link {
    fn url(self) -> &'static str {
        match self {
            Link::Site => "https://tokage-lab.com/",
            Link::Github => "https://github.com/tokage-works/unitypackage-tree-browser",
            Link::X => "https://x.com/vrctokage",
            Link::Booth => "https://tokageworks.booth.pm/",
        }
    }
}

/// 既定のブラウザでリンクを開く
#[tauri::command(async)]
pub fn open_link(link: Link) -> Result<(), String> {
    guard(|| {
        if win::shell_open(Path::new(link.url())) {
            Ok(())
        } else {
            Err("ブラウザで開けませんでした".into())
        }
    })
}

/// プレビューの中身
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum PreviewDto {
    #[serde(rename_all = "camelCase")]
    Image {
        /// data URL
        url: String,
        width: Option<u32>,
        height: Option<u32>,
        /// ファイルそのものではなく、Unity が作ったプレビュー（preview.png）
        unity: bool,
    },
    Text {
        text: String,
        /// 先頭だけを読んだ
        truncated: bool,
    },
    /// シーン・Prefab の構成と、テキスト
    #[serde(rename_all = "camelCase")]
    Outline {
        rows: Vec<OutlineRowDto>,
        /// 行を上限で切った
        rows_truncated: bool,
        text: String,
        /// テキストを先頭で切った
        truncated: bool,
        /// 3D で見せる形を持つものの数。0 なら 3D では見せない
        shapes: usize,
    },
    /// 画面で描く 3D モデル（"fbx"・"obj"）。中身は preview_model で渡す
    Model { format: String },
    /// 見せられないときの理由
    Message { text: String },
}

/// 構成の1行（GameObject か、入れ子の Prefab）
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OutlineRowDto {
    depth: u32,
    name: String,
    components: Vec<String>,
    active: bool,
    prefab: bool,
    /// 入れ子の Prefab の元のファイル名。パッケージに無ければ None
    source: Option<String>,
}

impl PreviewDto {
    /// 覚えておくときの大きさの目安
    fn weight(&self) -> usize {
        match self {
            PreviewDto::Image { url, .. } => url.len(),
            PreviewDto::Text { text, .. } => text.len(),
            PreviewDto::Outline { rows, text, .. } => {
                text.len()
                    + rows
                        .iter()
                        .map(|r| {
                            64 + r.name.len()
                                + r.components.iter().map(|c| 24 + c.len()).sum::<usize>()
                        })
                        .sum::<usize>()
            }
            PreviewDto::Model { format } => format.len(),
            PreviewDto::Message { text } => text.len(),
        }
    }
}

/// 覚えておくプレビューの数と、1つの大きさの上限
const PREVIEW_CACHE: usize = 16;
const PREVIEW_CACHE_ITEM: usize = 8 * 1024 * 1024;

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn limit_text(limit: u64) -> String {
    format!(
        "大きすぎるため表示していません（{} MB まで）",
        limit / 1024 / 1024
    )
}

/// 読んだ中身を画面へ渡す形にする。見せられないときは、その理由
fn content_dto(content: uptb_core::preview::Content) -> Result<PreviewDto, String> {
    use uptb_core::preview::Content;
    Ok(match content {
        Content::Image { mime, bytes, size } => PreviewDto::Image {
            url: data_url(mime, &bytes),
            width: size.map(|s| s.0),
            height: size.map(|s| s.1),
            unity: false,
        },
        Content::Text { text, truncated } => PreviewDto::Text { text, truncated },
        Content::Outline {
            outline,
            text,
            truncated,
            shapes,
        } => PreviewDto::Outline {
            rows: outline
                .rows
                .into_iter()
                .map(|r| OutlineRowDto {
                    depth: r.depth,
                    name: r.name,
                    components: r.components,
                    active: r.active,
                    prefab: r.prefab,
                    source: r.source,
                })
                .collect(),
            rows_truncated: outline.truncated,
            text,
            truncated,
            shapes,
        },
        Content::Model { format } => PreviewDto::Model {
            format: format.to_owned(),
        },
        Content::Binary => return Err("バイナリのファイルのため、中を表示できません".into()),
        Content::Unsupported => return Err("この種類のファイルは、中を表示できません".into()),
        Content::TooLarge { limit } => return Err(limit_text(limit)),
        Content::Broken => return Err("画像を読み込めませんでした".into()),
        Content::Missing => return Err("パッケージの中に見つかりませんでした".into()),
    })
}

/// 選んだファイルの中身を、プレビュー向けに読む。
/// 次の依頼が来たら、読みかけのものは中止する（展開などの処理とは別に動く）
#[tauri::command(async)]
pub fn preview(
    state: State<'_, AppState>,
    package_id: u64,
    id: usize,
) -> Result<PreviewDto, String> {
    guard(|| {
        let package = current(&state, package_id)?;
        let node = package.tree.nodes.get(id).ok_or("項目が見つかりません")?;
        if node.kind != Kind::File {
            return Err("ファイルを選んでください".into());
        }
        if let Some(hit) = lock(&state.previews)
            .iter()
            .find(|(p, i, _)| *p == package_id && *i == id)
        {
            return Ok(hit.2.clone());
        }
        // zip の中のファイル：画像とテキストだけを見せる
        if let Some((zip, index)) = package.entry(id) {
            if zip.entries.get(index).is_some_and(|e| e.encrypted) {
                return Ok(PreviewDto::Message {
                    text: "パスワード付きのため、中を表示できません".into(),
                });
            }
            let cancel = fresh_preview_job(&state);
            let loaded = uptb_core::preview::load_plain(
                &mut |limit| uptb_core::archive::read(&zip.path, index, limit, &cancel).map(Some),
                &node.name,
                node.size,
            );
            let dto = match loaded {
                Ok(content) => match content_dto(content) {
                    Ok(dto) => dto,
                    Err(text) => PreviewDto::Message { text },
                },
                Err(uptb_core::Error::Cancelled) => return Err("中止しました".into()),
                Err(e) => {
                    log::failure("preview.zip", e.kind());
                    PreviewDto::Message {
                        text: "読み込めませんでした".into(),
                    }
                }
            };
            return Ok(remember(&state, package_id, id, dto));
        }
        let (loaded_pkg, asset) = package.asset(id).ok_or("項目が見つかりません")?;
        let pkg = package.tree.nodes[id].asset().map_or(0, |(p, _)| p);
        let cancel = fresh_preview_job(&state);
        // GUID → パッケージの中のファイル名（シーン・Prefab の中のスクリプトの名前に使う）
        let files = file_index(&package, pkg);
        let name_of = |g: &str| files.get(g).map(|(n, _)| (*n).to_owned());
        let loaded = uptb_core::preview::load(
            loaded_pkg.source(),
            &asset.guid,
            &node.name,
            node.size,
            &cancel,
            &name_of,
        );
        let reason = match loaded {
            Ok(content) => match content_dto(content) {
                Ok(dto) => return Ok(remember(&state, package_id, id, dto)),
                Err(reason) => reason,
            },
            Err(uptb_core::Error::Cancelled) => return Err("中止しました".into()),
            Err(e) => {
                log::failure("preview", e.kind());
                "読み込めませんでした".to_string()
            }
        }; // 中を見せられないときは、Unity が作ったプレビューがあればそれを見せる
        let dto = match asset.preview.as_ref() {
            Some(png) => PreviewDto::Image {
                url: data_url("image/png", png),
                width: None,
                height: None,
                unity: true,
            },
            None => PreviewDto::Message { text: reason },
        };
        Ok(remember(&state, package_id, id, dto))
    })
}

/// パッケージ `pkg` の、GUID → ファイル名と大きさ
fn file_index(package: &Package, pkg: usize) -> HashMap<&str, (&str, u64)> {
    package
        .tree
        .nodes
        .iter()
        .filter(|n| n.kind == Kind::File)
        .filter_map(|n| {
            let (p, index) = n.asset()?;
            (p == pkg).then_some(())?;
            Some((
                package.packages.get(p)?.assets.get(index)?.guid.as_str(),
                (n.name.as_str(), n.size),
            ))
        })
        .collect()
}

/// 3D の組み立てに使う、パッケージ（1つ）の中の引き方
struct SceneIndex<'a> {
    package: &'a Package,
    /// パッケージの番号
    pkg: usize,
    /// GUID → ノードの番号
    files: HashMap<&'a str, usize>,
    /// .mat のファイル名（拡張子を除く）→ ノードの番号
    materials: HashMap<&'a str, Vec<usize>>,
}

impl<'a> SceneIndex<'a> {
    fn new(package: &'a Package, pkg: usize) -> Self {
        let mut files = HashMap::new();
        let mut materials: HashMap<&str, Vec<usize>> = HashMap::new();
        let Some(loaded) = package.packages.get(pkg) else {
            return Self {
                package,
                pkg,
                files,
                materials,
            };
        };
        for (i, n) in package.tree.nodes.iter().enumerate() {
            if n.kind != Kind::File {
                continue;
            }
            let Some((p, a)) = n.asset() else {
                continue;
            };
            if p != pkg {
                continue;
            }
            let Some(asset) = loaded.assets.get(a) else {
                continue;
            };
            files.insert(asset.guid.as_str(), i);
            let len = n.name.len();
            if len > 4
                && n.name.is_char_boundary(len - 4)
                && n.name[len - 4..].eq_ignore_ascii_case(".mat")
            {
                materials.entry(&n.name[..len - 4]).or_default().push(i);
            }
        }
        Self {
            package,
            pkg,
            files,
            materials,
        }
    }

    /// 根元からのフォルダの並び
    fn ancestors(&self, mut i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        while let Some(p) = self.package.tree.nodes[i].parent {
            out.push(p);
            i = p;
        }
        out.reverse();
        out
    }
}

impl uptb_core::scene::Index for SceneIndex<'_> {
    fn file(&self, guid: &str) -> Option<(String, u64)> {
        let n = &self.package.tree.nodes[*self.files.get(guid)?];
        Some((n.name.clone(), n.size))
    }

    fn material_named(&self, name: &str, near: &str) -> Option<String> {
        let candidates = self.materials.get(name)?;
        let near = self
            .files
            .get(near)
            .map(|&i| self.ancestors(i))
            .unwrap_or_default();
        // 同じフォルダの並びを長く共有するもの（モデルに近いもの）を選ぶ
        let best = candidates.iter().max_by_key(|&&c| {
            let a = self.ancestors(c);
            let shared = a.iter().zip(&near).take_while(|(x, y)| x == y).count();
            (shared, std::cmp::Reverse(a.len()))
        })?;
        let (p, a) = self.package.tree.nodes[*best].asset()?;
        (p == self.pkg).then_some(())?;
        Some(self.package.packages.get(p)?.assets.get(a)?.guid.clone())
    }
}

/// 次のプレビューの依頼で中止する印を立て直す（読みかけのものは中止する）
fn fresh_preview_job(state: &AppState) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    if let Some(old) = lock(&state.preview_job).replace(cancel.clone()) {
        old.store(true, Ordering::Relaxed);
    }
    cancel
}

/// 調べた .cs の1つ（画面の `CodeFileDto`）
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeFileDto {
    /// ツリーの番号
    id: usize,
    hits: Vec<CodeHitDto>,
    /// 件数の上限を超えて、残りを出していない
    more: bool,
    /// 調べなかったときの理由（画面にそのまま出せる文）
    skipped: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeHitDto {
    /// 1から数える
    line: u32,
    /// 種類（`Rule::key`）
    rule: String,
    text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeScanDto {
    files: Vec<CodeFileDto>,
}

/// 動いている調べの印。Drop で自分の分を外す
struct ScanJob<'a> {
    state: &'a AppState,
    cancel: Arc<AtomicBool>,
}

impl<'a> ScanJob<'a> {
    /// 別のパッケージの調べかけは中止して外し、自分の印を足す
    fn start(state: &'a AppState, package_id: u64) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut jobs = lock(&state.scan_jobs);
        jobs.retain(|(p, c)| {
            if *p != package_id {
                c.store(true, Ordering::Relaxed);
            }
            *p == package_id
        });
        jobs.push((package_id, cancel.clone()));
        Self { state, cancel }
    }
}

impl Drop for ScanJob<'_> {
    fn drop(&mut self) {
        lock(&self.state.scan_jobs).retain(|(_, c)| !Arc::ptr_eq(c, &self.cancel));
    }
}

const SCAN_TOO_LARGE: &str = "大きすぎるため調べていません";
const SCAN_ENCRYPTED: &str = "パスワード付きのため調べていません";
const SCAN_FAILED: &str = "読めませんでした";

/// `root` の下（`root` 自身も含む）の .cs の、決まった書き方を探す。
/// 読むだけなので Job は取らず、展開と同時に動いてよい。別のパッケージの依頼が来たら中止する
#[tauri::command(async)]
pub fn scan_code(
    state: State<'_, AppState>,
    package_id: u64,
    root: usize,
) -> Result<CodeScanDto, String> {
    guard(|| {
        let package = current(&state, package_id)?;
        if root >= package.tree.nodes.len() {
            return Err("項目が見つかりません".into());
        }
        let job = ScanJob::start(&state, package_id);
        let cancel: &AtomicBool = &job.cancel;
        // .cs のファイルを、ツリーの順に集める
        let mut targets = Vec::new();
        let mut stack = vec![root];
        while let Some(i) = stack.pop() {
            let n = &package.tree.nodes[i];
            stack.extend(n.children.iter().rev());
            if n.kind == Kind::File && n.name.to_ascii_lowercase().ends_with(".cs") {
                targets.push(i);
            }
        }
        let mut skipped: HashMap<usize, &'static str> = HashMap::new();
        let mut scans: HashMap<usize, uptb_core::codescan::FileScan> = HashMap::new();
        // パッケージごとに、GUID → 読む対象のノード
        let mut by_pkg: HashMap<usize, Vec<(usize, &str)>> = HashMap::new();
        let mut entries: Vec<(usize, usize)> = Vec::new();
        for &id in &targets {
            let node = &package.tree.nodes[id];
            if node.size > uptb_core::codescan::SCAN_LIMIT {
                skipped.insert(id, SCAN_TOO_LARGE);
            } else if let Some((pkg, index)) = node.asset() {
                match package.packages.get(pkg).and_then(|l| l.assets.get(index)) {
                    Some(a) => by_pkg.entry(pkg).or_default().push((id, a.guid.as_str())),
                    None => {
                        skipped.insert(id, SCAN_FAILED);
                    }
                }
            } else if let Some((zip, index)) = package.entry(id) {
                if zip.entries.get(index).is_some_and(|e| e.encrypted) {
                    skipped.insert(id, SCAN_ENCRYPTED);
                } else {
                    entries.push((id, index));
                }
            } else {
                skipped.insert(id, SCAN_FAILED);
            }
        }
        let mut record = |id: usize, bytes: Option<&[u8]>| match bytes
            .and_then(uptb_core::codescan::scan_bytes)
        {
            Some(s) => {
                scans.insert(id, s);
            }
            None => {
                skipped.insert(id, SCAN_FAILED);
            }
        };
        for (pkg, nodes) in &by_pkg {
            let loaded = &package.packages[*pkg];
            let wants: HashMap<String, u64> = nodes
                .iter()
                .map(|(_, g)| ((*g).to_owned(), uptb_core::codescan::SCAN_LIMIT))
                .collect();
            match uptb_core::preview::read_parts(loaded.source(), &wants, cancel) {
                Ok(parts) => {
                    for &(id, guid) in nodes {
                        record(id, parts.get(guid).and_then(|p| p.asset.as_deref()));
                    }
                }
                Err(uptb_core::Error::Cancelled) => return Err("中止しました".into()),
                Err(e) => {
                    log::failure("scan", e.kind());
                    for &(id, _) in nodes {
                        record(id, None);
                    }
                }
            }
        }
        if let (false, Some(zip)) = (entries.is_empty(), package.zip.as_ref()) {
            let indices: Vec<usize> = entries.iter().map(|&(_, i)| i).collect();
            match uptb_core::archive::read_many(
                &zip.path,
                &indices,
                uptb_core::codescan::SCAN_LIMIT,
                cancel,
            ) {
                Ok(read) => {
                    let read: HashMap<usize, Vec<u8>> = read.into_iter().collect();
                    for &(id, index) in &entries {
                        record(id, read.get(&index).map(Vec::as_slice));
                    }
                }
                Err(uptb_core::Error::Cancelled) => return Err("中止しました".into()),
                Err(e) => {
                    log::failure("scan", e.kind());
                    for &(id, _) in &entries {
                        record(id, None);
                    }
                }
            }
        } else {
            for &(id, _) in &entries {
                record(id, None);
            }
        }
        let files = targets
            .into_iter()
            .map(|id| match scans.remove(&id) {
                Some(s) => CodeFileDto {
                    id,
                    hits: s
                        .hits
                        .into_iter()
                        .map(|h| CodeHitDto {
                            line: h.line,
                            rule: h.rule.key().to_owned(),
                            text: h.text,
                        })
                        .collect(),
                    more: s.more,
                    skipped: None,
                },
                None => CodeFileDto {
                    id,
                    hits: Vec::new(),
                    more: false,
                    skipped: Some(skipped.get(&id).copied().unwrap_or(SCAN_FAILED).to_owned()),
                },
            })
            .collect();
        Ok(CodeScanDto { files })
    })
}

/// 3D で組み立てたシーンの1つのオブジェクト（画面の src/ui/scene3d.ts が読む）
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SceneNodeDto {
    /// 親の番号。いちばん上は -1
    parent: i64,
    /// 親のモデルの中の、この名前のオブジェクトの下に付ける
    bone: Option<String>,
    /// Unity の座標での位置（3）・向き（四元数 4）・大きさ（3）
    t: [f32; 10],
    shape: Option<SceneShapeDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
enum SceneShapeDto {
    /// `materials` は材質の番号（スロットの順。null は分からないもの）
    Builtin {
        name: &'static str,
        materials: Vec<Option<usize>>,
    },
    Mesh {
        asset: usize,
        names: Vec<String>,
        materials: Vec<Option<usize>>,
    },
    Model {
        asset: usize,
        hidden: Vec<String>,
        overrides: Vec<SceneOverrideDto>,
        renderers: Vec<SceneRendererDto>,
        single: Vec<Option<usize>>,
    },
}

#[derive(Serialize)]
struct SceneOverrideDto {
    name: String,
    path: String,
    value: f32,
}

#[derive(Serialize)]
struct SceneRendererDto {
    name: String,
    materials: Vec<Option<usize>>,
}

#[derive(Serialize)]
struct SceneNamedDto {
    name: String,
    material: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SceneAssetDto {
    format: &'static str,
    /// 見出しのあとの、中身の位置と長さ
    offset: usize,
    length: usize,
    use_file_scale: bool,
    global_scale: f32,
    /// モデルの中の材質の名前 → 材質の番号
    materials: Vec<SceneNamedDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SceneMaterialDto {
    /// sRGB の r g b a
    color: [f32; 4],
    texture: Option<usize>,
    /// 繰り返し x y、ずらし x y
    tiling: [f32; 4],
    /// "opaque"・"cutout"・"blend"
    alpha: &'static str,
    cutoff: f32,
    /// "front"・"back"・"double"
    side: &'static str,
}

#[derive(Serialize)]
struct SceneTextureDto {
    mime: &'static str,
    offset: usize,
    length: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SceneHeaderDto {
    nodes: Vec<SceneNodeDto>,
    assets: Vec<SceneAssetDto>,
    materials: Vec<SceneMaterialDto>,
    textures: Vec<SceneTextureDto>,
    missing: u32,
    missing_textures: u32,
}

/// 組み立てたシーンを、画面へ渡す1つのバイト列にする。
/// 見出し（JSON）の長さ（u32 リトルエンディアン）、見出し、モデルの中身、テクスチャの中身を順に並べる
fn encode_scene(scene: uptb_core::scene::Scene) -> Vec<u8> {
    use uptb_core::material::{Alpha, Side};
    use uptb_core::scene::OutShape;
    let mut offset = 0;
    let assets = scene
        .assets
        .iter()
        .map(|a| {
            let dto = SceneAssetDto {
                format: a.format,
                offset,
                length: a.bytes.len(),
                use_file_scale: a.use_file_scale,
                global_scale: a.global_scale,
                materials: a
                    .materials
                    .iter()
                    .map(|(name, material)| SceneNamedDto {
                        name: name.clone(),
                        material: *material,
                    })
                    .collect(),
            };
            offset += a.bytes.len();
            dto
        })
        .collect();
    let textures = scene
        .textures
        .iter()
        .map(|t| {
            let dto = SceneTextureDto {
                mime: t.mime,
                offset,
                length: t.bytes.len(),
            };
            offset += t.bytes.len();
            dto
        })
        .collect();
    let materials = scene
        .materials
        .iter()
        .map(|m| SceneMaterialDto {
            color: m.color,
            texture: m.texture,
            tiling: m.tiling,
            alpha: match m.alpha {
                Alpha::Opaque => "opaque",
                Alpha::Cutout => "cutout",
                Alpha::Blend => "blend",
            },
            cutoff: m.cutoff,
            side: match m.side {
                Side::Front => "front",
                Side::Back => "back",
                Side::Double => "double",
            },
        })
        .collect();
    let nodes = scene
        .nodes
        .into_iter()
        .map(|n| {
            let (p, r, s) = (n.local.position, n.local.rotation, n.local.scale);
            SceneNodeDto {
                parent: n.parent.map_or(-1, |p| p as i64),
                bone: n.bone,
                t: [p[0], p[1], p[2], r[0], r[1], r[2], r[3], s[0], s[1], s[2]],
                shape: n.shape.map(|s| match s {
                    OutShape::Builtin { name, materials } => {
                        SceneShapeDto::Builtin { name, materials }
                    }
                    OutShape::Mesh {
                        asset,
                        names,
                        materials,
                    } => SceneShapeDto::Mesh {
                        asset,
                        names,
                        materials,
                    },
                    OutShape::Model {
                        asset,
                        hidden,
                        overrides,
                        renderers,
                        single,
                    } => SceneShapeDto::Model {
                        asset,
                        hidden,
                        overrides: overrides
                            .into_iter()
                            .map(|(name, path, value)| SceneOverrideDto { name, path, value })
                            .collect(),
                        renderers: renderers
                            .into_iter()
                            .map(|(name, materials)| SceneRendererDto { name, materials })
                            .collect(),
                        single,
                    },
                }),
            }
        })
        .collect();
    let header = serde_json::to_vec(&SceneHeaderDto {
        nodes,
        assets,
        materials,
        textures,
        missing: scene.missing,
        missing_textures: scene.missing_textures,
    })
    .unwrap_or_default();
    let mut out = Vec::with_capacity(4 + header.len() + offset);
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(&header);
    for a in scene.assets {
        out.extend_from_slice(&a.bytes);
    }
    for t in scene.textures {
        out.extend_from_slice(&t.bytes);
    }
    out
}

/// シーン・Prefab を 3D で見せるために、形の置き場所と、使う fbx・obj の中身をまとめて渡す。
/// プレビューと同じく、次の依頼が来たら読みかけのものは中止する
#[tauri::command(async)]
pub fn preview_scene(
    state: State<'_, AppState>,
    package_id: u64,
    id: usize,
) -> Result<tauri::ipc::Response, String> {
    guard(|| {
        let package = current(&state, package_id)?;
        let node = package.tree.nodes.get(id).ok_or("項目が見つかりません")?;
        let (loaded, asset) = package
            .asset(id)
            .filter(|_| node.kind == Kind::File)
            .ok_or("項目が見つかりません")?;
        let pkg = node.asset().map_or(0, |(p, _)| p);
        if uptb_core::preview::plan(&node.name) != uptb_core::preview::Plan::Outline
            || node.size > uptb_core::preview::OUTLINE_LIMIT
        {
            return Err("この種類のファイルは、3D で表示できません".into());
        }
        let cancel = fresh_preview_job(&state);
        let index = SceneIndex::new(&package, pkg);
        match uptb_core::scene::assemble(loaded.source(), &asset.guid, &index, &cancel) {
            Ok(Some(scene)) if !scene.nodes.is_empty() => {
                Ok(tauri::ipc::Response::new(encode_scene(scene)))
            }
            Ok(_) => Err("3D で表示できる形がありません".into()),
            Err(uptb_core::Error::Cancelled) => Err("中止しました".into()),
            Err(e) => {
                log::failure("preview_scene", e.kind());
                Err("読み込めませんでした".into())
            }
        }
    })
}

/// 3D モデルを、それ1つを置いたシーンとして画面へ渡す（preview が Model を返したあとに呼ばれる）。
/// 色は、モデルの中の材質と同じ名前の .mat から取る。
/// プレビューと同じく、次の依頼が来たら読みかけのものは中止する
#[tauri::command(async)]
pub fn preview_model(
    state: State<'_, AppState>,
    package_id: u64,
    id: usize,
) -> Result<tauri::ipc::Response, String> {
    guard(|| {
        let package = current(&state, package_id)?;
        let node = package.tree.nodes.get(id).ok_or("項目が見つかりません")?;
        let (loaded, asset) = package
            .asset(id)
            .filter(|_| node.kind == Kind::File)
            .ok_or("項目が見つかりません")?;
        let pkg = node.asset().map_or(0, |(p, _)| p);
        if !matches!(
            uptb_core::preview::plan(&node.name),
            uptb_core::preview::Plan::Model(_)
        ) || node.size > uptb_core::preview::MODEL_LIMIT
        {
            return Err("この種類のファイルは、中を表示できません".into());
        }
        let cancel = fresh_preview_job(&state);
        let index = SceneIndex::new(&package, pkg);
        match uptb_core::scene::assemble_model(loaded.source(), &asset.guid, &index, &cancel) {
            Ok(scene) if !scene.assets.is_empty() => {
                Ok(tauri::ipc::Response::new(encode_scene(scene)))
            }
            Ok(_) => Err("パッケージの中に見つかりませんでした".into()),
            Err(uptb_core::Error::Cancelled) => Err("中止しました".into()),
            Err(e) => {
                log::failure("preview_model", e.kind());
                Err("読み込めませんでした".into())
            }
        }
    })
}

/// 読んだプレビューを覚える（古いものから捨てる）
fn remember(state: &AppState, package_id: u64, id: usize, dto: PreviewDto) -> PreviewDto {
    if dto.weight() <= PREVIEW_CACHE_ITEM {
        let mut cache = lock(&state.previews);
        cache.retain(|(p, _, _)| *p == package_id);
        if cache.len() >= PREVIEW_CACHE {
            cache.pop_front();
        }
        cache.push_back((package_id, id, dto.clone()));
    }
    dto
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FileKindDto {
    /// `.png` の形（小文字）。フォルダは空
    ext: String,
    /// アイコン（PNG の data URL）。取れなければ None
    icon: Option<String>,
    type_name: String,
}

/// 拡張子ごとのアイコンと種類名。`exts` の空文字はフォルダ
#[tauri::command(async)]
pub fn file_kinds(
    state: State<'_, AppState>,
    exts: Vec<String>,
) -> Result<Vec<FileKindDto>, String> {
    guard(|| {
        let mut out = Vec::new();
        for ext in exts.into_iter().take(1000) {
            let ext = ext.to_lowercase();
            // 拡張子は `.` ＋ 記号を含まない短い文字列だけ受ける
            let valid = ext.is_empty()
                || (ext.starts_with('.')
                    && ext.len() <= 32
                    && ext[1..]
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == '-'));
            if !valid {
                continue;
            }
            if let Some(k) = lock(&state.kinds).get(&ext) {
                out.push(k.clone());
                continue;
            }
            let kind = win::file_kind((!ext.is_empty()).then_some(ext.as_str()));
            let dto = FileKindDto {
                ext: ext.clone(),
                icon: kind.png.map(|b| {
                    format!(
                        "data:image/png;base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(b)
                    )
                }),
                type_name: kind.type_name,
            };
            lock(&state.kinds).insert(ext, dto.clone());
            out.push(dto);
        }
        Ok(out)
    })
}

#[tauri::command(async)]
pub fn pick_package(app: AppHandle) -> Result<Option<String>, String> {
    guard(|| {
        let mut dialog = app
            .dialog()
            .file()
            .set_title("unitypackage・zip を開く")
            .add_filter("unitypackage・zip", &["unitypackage", "zip"])
            .add_filter("unitypackage", &["unitypackage"])
            .add_filter("zip", &["zip"])
            .add_filter("すべてのファイル", &["*"]);
        if let Some(w) = app.get_webview_window("main") {
            dialog = dialog.set_parent(&w);
        }
        Ok(dialog
            .blocking_pick_file()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.display().to_string()))
    })
}

#[tauri::command(async)]
pub fn pick_dest(app: AppHandle, current: String) -> Result<Option<String>, String> {
    guard(|| {
        let mut dialog = app.dialog().file().set_title("展開先のフォルダを選ぶ");
        let cur = PathBuf::from(current.trim());
        if cur.is_absolute() && cur.is_dir() {
            dialog = dialog.set_directory(cur);
        }
        if let Some(w) = app.get_webview_window("main") {
            dialog = dialog.set_parent(&w);
        }
        Ok(dialog
            .blocking_pick_folder()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.display().to_string()))
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellMenuItemDto {
    /// 登録されている exe。無ければ None
    registered: Option<String>,
    /// 登録が、この exe を指している
    points_here: bool,
    this_exe: String,
}

impl From<crate::shell_menu::Status> for ShellMenuItemDto {
    fn from(s: crate::shell_menu::Status) -> Self {
        Self {
            points_here: s.points_here(),
            registered: s.registered,
            this_exe: s.this_exe,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellMenuDto {
    unitypackage: ShellMenuItemDto,
    zip: ShellMenuItemDto,
}

fn shell_menu_dto() -> ShellMenuDto {
    use crate::shell_menu::{Target, status};
    ShellMenuDto {
        unitypackage: status(Target::Unitypackage).into(),
        zip: status(Target::Zip).into(),
    }
}

/// エクスプローラーの右クリックのメニューへの登録の状態（.unitypackage と .zip）
#[tauri::command(async)]
pub fn shell_menu_status() -> Result<ShellMenuDto, String> {
    guard(|| Ok(shell_menu_dto()))
}

/// `target` の右クリックのメニューに、この exe を登録する（enabled が false なら消す）
#[tauri::command(async)]
pub fn set_shell_menu(
    target: crate::shell_menu::Target,
    enabled: bool,
) -> Result<ShellMenuDto, String> {
    guard(|| {
        let result = if enabled {
            crate::shell_menu::register(target)
        } else {
            crate::shell_menu::unregister(target)
        };
        log::event(match (target, enabled) {
            (crate::shell_menu::Target::Zip, true) => "shell_menu.zip.register",
            (crate::shell_menu::Target::Zip, false) => "shell_menu.zip.unregister",
            (_, true) => "shell_menu.register",
            (_, false) => "shell_menu.unregister",
        });
        result.map(|_| shell_menu_dto())
    })
}

/// ダウンロードした新しい版を、終了したあとに入れて起動し直す
#[tauri::command(async)]
pub fn apply_update(state: State<'_, AppState>, app: AppHandle) -> Result<(), String> {
    // 入れ替えのときに、ほかのウィンドウも閉じられてしまうため
    if win::instance_pids().len() > 1 {
        return Err("ほかのウィンドウを閉じてから、もう一度押してください".into());
    }
    state.updater.apply_after_exit()?;
    crate::remember_window(&app);
    app.exit(0);
    Ok(())
}

/// 文字列をクリップボードに入れる（右クリックメニューの「名前をコピー」など）
#[tauri::command(async)]
pub fn copy_text(text: String) -> Result<(), String> {
    if text.len() > 64 * 1024 {
        return Err("コピーするには長すぎます".into());
    }
    if win::set_clipboard_text(&text) {
        Ok(())
    } else {
        Err("クリップボードに入れられませんでした。もう一度お試しください".into())
    }
}

/// アプリを終える（ESC・メニューの「終了」）
#[tauri::command]
pub fn quit(app: AppHandle) {
    crate::remember_window(&app);
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_folder_name_is_the_file_name_without_extension() {
        let name =
            |p: &str| package_folder_name(Path::new(p).file_name().unwrap().to_str().unwrap());
        assert_eq!(name(r"C:\p\package-xxx.unitypackage"), "package-xxx");
        assert_eq!(name(r"C:\p\Avatar 1.0.2.unitypackage"), "Avatar 1.0.2");
        // Windows で作れない名前は置き換える
        assert_eq!(name(r"C:\p\con.unitypackage"), "_con");
        assert_eq!(name(r"C:\p\trail .unitypackage"), "trail_");
        assert_eq!(name(r"C:\p\..unitypackage"), "package");
    }

    #[test]
    fn リンクは決めた行き先だけを開く() {
        let url = |s: &str| serde_json::from_str::<Link>(s).map(Link::url).ok();
        assert_eq!(url(r#""booth""#), Some("https://tokageworks.booth.pm/"));
        assert_eq!(url(r#""x""#), Some("https://x.com/vrctokage"));
        assert_eq!(url(r#""site""#), Some("https://tokage-lab.com/"));
        assert_eq!(
            url(r#""github""#),
            Some("https://github.com/tokage-works/unitypackage-tree-browser")
        );
        // URL そのものは受け取らない
        assert_eq!(url(r#""https://example.com/""#), None);
    }

    #[test]
    fn ビルドの情報を読む() {
        let info = parse_build_info(
            r#"{"version":"0.1.0","builtAt":1765700000000,"commit":"abc1234","dirty":true}"#,
        )
        .unwrap();
        assert_eq!(info.commit, "abc1234");
        assert!(info.dirty);
        assert_eq!(parse_build_info(""), None);
    }

    #[test]
    fn 引数からパッケージを選ぶ() {
        let dir = std::env::temp_dir().join(format!("uptb-args-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.unitypackage");
        std::fs::write(&file, b"x").unwrap();
        let args = vec!["app.exe".into(), "--flag".into(), "a.unitypackage".into()];
        assert_eq!(
            path_from_args(&args, &dir),
            Some(file.display().to_string())
        );
        let args = vec!["app.exe".into(), "missing.unitypackage".into()];
        assert_eq!(path_from_args(&args, &dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
