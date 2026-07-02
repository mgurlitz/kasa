#[derive(Debug, Clone, Copy)]
pub struct FrontendAsset {
    pub path: &'static str,
    pub content_type: &'static str,
    pub bytes: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/frontend_assets.rs"));

pub fn asset(path: &str) -> Option<FrontendAsset> {
    FRONTEND_ASSETS.iter().copied().find(|asset| asset.path == path)
}

/// Best-effort content type for runtime-served dist files (used only when a
/// local `frontend/dist` exists at runtime instead of the embedded assets).
pub fn content_type_for_path(path: &str) -> &'static str {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("");
    match ext {
        "css" => "text/css; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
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
