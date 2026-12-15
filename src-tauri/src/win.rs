//! Windows の API を呼ぶ所（unsafe はこのファイルと shell.rs・lib.rs の fatal だけに置く）。
//!
//! - ファイルの種類ごとのアイコンと種類名（SHGetFileInfoW）
//! - エクスプローラーへのドラッグ（SHCreateDataObject ＋ SHDoDragDrop）
//! - ファイルを関連付けで開く・フォルダを開く（ShellExecuteW）
//! - 空き容量（GetDiskFreeSpaceExW）・タイムゾーン（GetTimeZoneInformation）
//! - クリップボード（SetClipboardData）・ウィンドウの置き場（Get/SetWindowPlacement）

use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, HBITMAP,
    HGDIOBJ, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, GetDiskFreeSpaceExW,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize, IDataObject,
};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY};
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ILFindLastID, ILFree, SHCreateDataObject, SHDoDragDrop, SHFILEINFOW, SHGFI_ICON,
    SHGFI_SMALLICON, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SHParseDisplayName,
    ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, GetSystemMetrics, ICONINFO, SM_SWAPBUTTON, SW_SHOWNORMAL,
};
use windows_core::{HSTRING, PCWSTR, w};

/// COM を STA で初めて、抜けるときに閉じる（初めたときだけ）
struct ComGuard(bool);

impl ComGuard {
    fn new() -> Self {
        // SAFETY: 引数は定数。結果が成功（S_OK・S_FALSE）のときだけ、Drop で閉じる
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        Self(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: 同じスレッドで成功した CoInitializeEx と対にする
            unsafe { CoUninitialize() };
        }
    }
}

/// 種類ごとのアイコン（PNG）と種類名
pub struct FileKind {
    pub png: Option<Vec<u8>>,
    pub type_name: String,
}

/// 拡張子（`.png` の形。フォルダなら None）のアイコンと種類名を取る。
/// ファイルが実在しなくてよい（SHGFI_USEFILEATTRIBUTES）
pub fn file_kind(ext: Option<&str>) -> FileKind {
    let _com = ComGuard::new();
    let (name, attr) = match ext {
        Some(e) => (HSTRING::from(format!("x{e}")), FILE_ATTRIBUTE_NORMAL),
        None => (HSTRING::from("folder"), FILE_ATTRIBUTE_DIRECTORY),
    };
    let mut info = SHFILEINFOW::default();
    // SAFETY: info は呼び出しの間生きていて、大きさを正しく渡している
    let ok = unsafe {
        SHGetFileInfoW(
            &name,
            attr,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_USEFILEATTRIBUTES | SHGFI_ICON | SHGFI_SMALLICON | SHGFI_TYPENAME,
        )
    };
    let type_name = utf16_until_nul(&info.szTypeName);
    if ok == 0 || info.hIcon.is_invalid() {
        return FileKind {
            png: None,
            type_name,
        };
    }
    let png = icon_png(info.hIcon);
    // SAFETY: SHGetFileInfoW が返したアイコンは、呼んだ側が破棄する
    unsafe {
        let _ = DestroyIcon(info.hIcon);
    }
    FileKind { png, type_name }
}

fn utf16_until_nul(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// ビットマップを持ち、Drop で消す
struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: GetIconInfo が作ったビットマップは、呼んだ側が消す
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.0.0));
            }
        }
    }
}

/// ビットマップの画素を、上から下への BGRA で読む
fn bitmap_bgra(bmp: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    // SAFETY: 画面の DC は読み終えたら返す。bmi と buf は呼び出しの間生きている
    unsafe {
        let dc = GetDC(None);
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        // 1回目で大きさを知る
        if GetDIBits(dc, bmp, 0, 0, None, &mut bmi, DIB_RGB_COLORS) == 0 {
            ReleaseDC(None, dc);
            return None;
        }
        let w = bmi.bmiHeader.biWidth.unsigned_abs();
        let h = bmi.bmiHeader.biHeight.unsigned_abs();
        if w == 0 || h == 0 || w > 256 || h > 256 {
            ReleaseDC(None, dc);
            return None;
        }
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;
        bmi.bmiHeader.biHeight = -(h as i32);
        bmi.bmiHeader.biSizeImage = 0;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(
            dc,
            bmp,
            0,
            h,
            Some(buf.as_mut_ptr().cast()),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        (lines as u32 == h).then_some((w, h, buf))
    }
}

/// アイコンを PNG にする。透明度を持たない古いアイコンは、マスクから透明度を作る
fn icon_png(icon: windows::Win32::UI::WindowsAndMessaging::HICON) -> Option<Vec<u8>> {
    let mut ii = ICONINFO::default();
    // SAFETY: ii は呼び出しの間生きている。中のビットマップは Bitmap が消す
    unsafe { GetIconInfo(icon, &mut ii) }.ok()?;
    let color = Bitmap(ii.hbmColor);
    let mask = Bitmap(ii.hbmMask);
    let (w, h, mut px) = bitmap_bgra(color.0)?;
    if px.chunks(4).all(|p| p[3] == 0) {
        let (mw, mh, m) = bitmap_bgra(mask.0)?;
        if (mw, mh) != (w, h) {
            return None;
        }
        for (p, q) in px.chunks_mut(4).zip(m.chunks(4)) {
            p[3] = if q[0] == 0 { 255 } else { 0 };
        }
    }
    for p in px.chunks_mut(4) {
        p.swap(0, 2);
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&px).ok()?;
    }
    Some(out)
}

/// マウスの主ボタン（左利きの設定なら右）が今押されているか
pub fn primary_button_down() -> bool {
    // SAFETY: 引数のない取得・定数の引数だけ
    unsafe {
        let key = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        (GetAsyncKeyState(key.0 as i32) as u16 & 0x8000) != 0
    }
}

/// PIDL を持ち、Drop で解放する
struct Pidl(*mut ITEMIDLIST);

impl Drop for Pidl {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: SHParseDisplayName が割り当てたもの
            unsafe { ILFree(Some(self.0)) };
        }
    }
}

fn parse(path: &Path) -> windows_core::Result<Pidl> {
    let name = HSTRING::from(path.as_os_str());
    let mut pidl = std::ptr::null_mut();
    // SAFETY: name は呼び出しの間生きている。返った PIDL は Pidl が解放する
    unsafe { SHParseDisplayName(&name, None, &mut pidl, 0, None)? };
    Ok(Pidl(pidl))
}

/// 同じフォルダ `parent` にあるファイル・フォルダ `items` を、エクスプローラーへドラッグする。
/// メインスレッド（OLE を初めた UI スレッド）から呼ぶ。終わるまで戻らない。
/// 落とされたら true（コピーだけを許す）
pub fn drag_out(hwnd: HWND, parent: &Path, items: &[&Path]) -> windows_core::Result<bool> {
    let folder = parse(parent)?;
    let children: Vec<Pidl> = items.iter().map(|p| parse(p)).collect::<Result<_, _>>()?;
    // SAFETY: 子の PIDL の最後の部品は、それぞれの Pidl が生きている間有効
    let relative: Vec<*const ITEMIDLIST> = children
        .iter()
        .map(|c| unsafe { ILFindLastID(c.0) } as *const ITEMIDLIST)
        .collect();
    // SAFETY: PIDL はすべて呼び出しの間生きている
    let data: IDataObject = unsafe { SHCreateDataObject(Some(folder.0), Some(&relative), None)? };
    // SAFETY: data は呼び出しの間生きている。ドロップ元は Shell の既定のものを使う
    let effect: DROPEFFECT = unsafe { SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY)? };
    Ok(effect.0 & DROPEFFECT_COPY.0 != 0)
}

/// 関連付けで開く（フォルダならエクスプローラーで開く）
pub fn shell_open(path: &Path) -> bool {
    let _com = ComGuard::new();
    let file = HSTRING::from(path.as_os_str());
    // SAFETY: 文字列は呼び出しの間生きている
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &file,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    r.0 as isize > 32
}

/// 同じ exe で動いているプロセスの番号（自分を含む）。読めないプロセスは数えない。
/// 複数起動したときに、ほかのウィンドウの一時フォルダを消さない・更新で巻き込まないために使う
pub fn instance_pids() -> Vec<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::K32EnumProcesses;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };

    let Ok(me) = std::env::current_exe() else {
        return vec![std::process::id()];
    };
    let mut pids = vec![0u32; 4096];
    let mut needed = 0u32;
    let bytes = (pids.len() * std::mem::size_of::<u32>()) as u32;
    // SAFETY: pids は bytes の大きさがあり、呼び出しの間生きている
    if !unsafe { K32EnumProcesses(pids.as_mut_ptr(), bytes, &mut needed) }.as_bool() {
        return vec![std::process::id()];
    }
    pids.truncate(needed as usize / std::mem::size_of::<u32>());
    let mut found = Vec::new();
    for pid in pids {
        if pid == 0 {
            continue;
        }
        // SAFETY: 引数は値だけ。失敗（権限が無い、終わった）なら飛ばす
        let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
        else {
            continue;
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        // SAFETY: buf は len の長さがあり、handle は上で開いたもの
        let ok = unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                windows_core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        }
        .is_ok();
        // SAFETY: 上で開いたハンドルを1回だけ閉じる
        let _ = unsafe { CloseHandle(handle) };
        if ok
            && std::path::Path::new(&String::from_utf16_lossy(&buf[..len as usize]))
                .as_os_str()
                .eq_ignore_ascii_case(me.as_os_str())
        {
            found.push(pid);
        }
    }
    if !found.contains(&std::process::id()) {
        found.push(std::process::id());
    }
    found
}

/// HKEY_CURRENT_USER の下に文字列の値を書く（キーが無ければ作る）。name が None なら既定の値
pub fn reg_set_string(subkey: &str, name: Option<&str>, value: &str) -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    let data: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let name = name.map(HSTRING::from);
    let name = name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
    // SAFETY: 文字列は呼び出しの間生きていて、data の大きさ（終端の 0 を含むバイト数）を正しく渡している
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            name,
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            (data.len() * 2) as u32,
        )
    }
    .is_ok()
}

/// HKEY_CURRENT_USER の下の文字列の値を読む。無い・読めないときは None
pub fn reg_get_string(subkey: &str, name: Option<&str>) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let subkey = HSTRING::from(subkey);
    let name = name.map(HSTRING::from);
    let name = name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
    let mut buf = vec![0u16; 2048];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: buf は bytes の大きさがあり、呼び出しの間生きている
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &subkey,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    }
    .is_ok();
    if !ok {
        return None;
    }
    let len = (bytes as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// HKEY_CURRENT_USER の下のキーを、下の階層ごと消す。無かったときも true
pub fn reg_delete_tree(subkey: &str) -> bool {
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    // SAFETY: 文字列は呼び出しの間生きている
    let result = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(subkey)) };
    result.is_ok() || result == ERROR_FILE_NOT_FOUND
}

/// ファイルの関連付けを変えたことをエクスプローラーに知らせる（右クリックのメニューに反映させる）
pub fn notify_assoc_changed() {
    use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    // SAFETY: 引数は定数だけ
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// `path` のあるドライブの、このユーザーが使える空き容量（バイト）。分からなければ None
pub fn free_space(path: &Path) -> Option<u64> {
    let path = HSTRING::from(path.as_os_str());
    let mut free = 0u64;
    // SAFETY: path は NUL 終端の文字列で、呼び出しの間生きている。free は書き込める u64
    unsafe { GetDiskFreeSpaceExW(&path, Some(&mut free), None, None) }
        .ok()
        .map(|()| free)
}

/// この PC の、UTC からのずれ（秒。日本なら 32400）。夏時間の間はそれも含める
pub fn utc_offset() -> i64 {
    let mut tz = TIME_ZONE_INFORMATION::default();
    // SAFETY: tz は書き込める TIME_ZONE_INFORMATION
    let id = unsafe { GetTimeZoneInformation(&mut tz) };
    // GetTimeZoneInformation が夏時間の間に返す値（TIME_ZONE_ID_DAYLIGHT）
    const DAYLIGHT: u32 = 2;
    let mut bias = i64::from(tz.Bias);
    if id == DAYLIGHT {
        bias += i64::from(tz.DaylightBias);
    }
    // Bias は「UTC = 地域の時刻 + Bias（分）」
    -bias * 60
}

/// 文字列をクリップボードに入れる。ほかのアプリが開いていると失敗するので、少し待って数回やり直す
pub fn set_clipboard_text(text: &str) -> bool {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    for attempt in 0..10u64 {
        // SAFETY: 所有者のウィンドウなしで開く。開けたら必ず CloseClipboard で閉じる
        if unsafe { OpenClipboard(None) }.is_err() {
            std::thread::sleep(std::time::Duration::from_millis(20 + attempt * 10));
            continue;
        }
        // SAFETY: GlobalAlloc の領域は bytes の大きさで、wide をちょうど写す。
        // SetClipboardData が成功したら、領域の持ち主はシステムになるので解放しない
        let ok = unsafe {
            let _ = EmptyClipboard();
            match GlobalAlloc(GMEM_MOVEABLE, bytes) {
                Ok(mem) => {
                    let dst = GlobalLock(mem) as *mut u16;
                    if dst.is_null() {
                        let _ = GlobalFree(Some(mem));
                        false
                    } else {
                        std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                        let _ = GlobalUnlock(mem);
                        let set =
                            SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(mem.0)));
                        if set.is_err() {
                            let _ = GlobalFree(Some(mem));
                        }
                        set.is_ok()
                    }
                }
                Err(_) => false,
            }
        };
        // SAFETY: 上で開いたクリップボードを閉じる
        let _ = unsafe { CloseClipboard() };
        return ok;
    }
    false
}

/// ウィンドウの置き場（最大化する前の位置と大きさ。画面の座標の物理ピクセル）
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Placement {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub maximized: bool,
}

/// 今のウィンドウの置き場。最大化・最小化していても、元に戻したときの位置と大きさを返す
pub fn window_placement(hwnd: HWND) -> Option<Placement> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, SW_SHOWMAXIMIZED, WINDOWPLACEMENT,
    };
    let mut wp = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: wp は length を埋めた WINDOWPLACEMENT
    unsafe { GetWindowPlacement(hwnd, &mut wp) }.ok()?;
    let r = wp.rcNormalPosition;
    Some(Placement {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
        maximized: wp.showCmd == SW_SHOWMAXIMIZED.0 as u32,
    })
}

/// 隠したままのウィンドウを、覚えた位置と大きさに置く（最大化は表示するときに別に行う）。
/// 画面の外になるときは、Windows が見える所へ寄せる
pub fn set_window_placement(hwnd: HWND, p: &Placement) -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SetWindowPlacement, WINDOWPLACEMENT};
    let wp = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        showCmd: SW_HIDE.0 as u32,
        rcNormalPosition: RECT {
            left: p.left,
            top: p.top,
            right: p.right,
            bottom: p.bottom,
        },
        ..Default::default()
    };
    // SAFETY: wp は length を埋めた WINDOWPLACEMENT
    unsafe { SetWindowPlacement(hwnd, &wp) }.is_ok()
}
