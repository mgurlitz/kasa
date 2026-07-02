use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-env-changed=KASA_FRONTEND_DIST");
    println!("cargo:rerun-if-changed=frontend/dist");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let generated_path = out_dir.join("frontend_assets.rs");
    let dist_dir = env::var_os("KASA_FRONTEND_DIST")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("frontend/dist"));

    let mut assets = Vec::new();
    if dist_dir.is_dir() {
        let dist_dir = fs::canonicalize(dist_dir)?;
        collect_assets(&dist_dir, &dist_dir, &mut assets)?;
    }
    assets.sort_by(|left, right| left.0.cmp(&right.0));

    let mut generated = String::from("pub static FRONTEND_ASSETS: &[FrontendAsset] = &[\n");
    for (asset_path, fs_path) in assets {
        let content_type = content_type_for(&asset_path);
        generated.push_str("    FrontendAsset { path: ");
        generated.push_str(&format!("{asset_path:?}"));
        generated.push_str(", content_type: ");
        generated.push_str(&format!("{content_type:?}"));
        generated.push_str(", bytes: include_bytes!(");
        generated.push_str(&format!("{:?}", fs_path.display().to_string()));
        generated.push_str(") },\n");
    }
    generated.push_str("];\n");
    fs::write(generated_path, generated)
}

fn collect_assets(root: &Path, dir: &Path, assets: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_assets(root, &path, assets)?;
        } else if file_type.is_file() {
            let relative = path
                .strip_prefix(root)
                .expect("asset path is under frontend dist")
                .components()
                .map(|component| component.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            assets.push((relative, path));
        }
    }
    Ok(())
}

fn content_type_for(path: &str) -> &'static str {
    match Path::new(path).extension().and_then(|extension| extension.to_str()).unwrap_or("") {
        "css" => "text/css; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "map" => "application/json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}
