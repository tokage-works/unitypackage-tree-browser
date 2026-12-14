fn main() {
    // tauri-build は tauri.conf.json と capabilities/ しか見ないので、アイコンの変更も拾う
    println!("cargo:rerun-if-changed=icons");
    // 画面に出すビルドの情報（scripts/build.mjs が JSON で渡す）。無ければ空で、画面は「開発中」と出す。
    // 値が変わると作り直す
    println!("cargo:rerun-if-env-changed=UPTB_BUILD_INFO");
    let info = std::env::var("UPTB_BUILD_INFO").unwrap_or_default();
    println!("cargo:rustc-env=UPTB_BUILD_INFO={info}");
    tauri_build::build()
}
