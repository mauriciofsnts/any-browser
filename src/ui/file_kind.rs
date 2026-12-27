//! Icon and description of a file, from its name.

use crate::ui::theme::icon;
use eframe::egui::Color32;

pub fn file_glyph(name: &str) -> (&'static str, Option<Color32>) {
    let ext = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "heic" | "tiff" => {
            (icon::FILE_IMAGE, Some(Color32::from_rgb(52, 170, 220)))
        }
        "mp4" | "mkv" | "mov" | "webm" | "avi" => (icon::FILE_VIDEO, Some(Color32::from_rgb(175, 82, 222))),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => {
            (icon::FILE_AUDIO, Some(Color32::from_rgb(255, 45, 85)))
        }
        "zip" | "gz" | "tar" | "7z" | "rar" | "zst" | "bz2" | "xz" | "tgz" => {
            (icon::FILE_ZIP, Some(Color32::from_rgb(162, 132, 94)))
        }
        "pdf" => (icon::FILE_PDF, Some(Color32::from_rgb(255, 59, 48))),
        "rs" | "js" | "ts" | "tsx" | "jsx" | "py" | "go" | "java" | "c" | "cpp" | "h" | "cs" | "rb"
        | "php" | "sh" | "html" | "css" | "sql" | "wasm" => (icon::FILE_CODE, None),
        "txt" | "md" | "log" | "csv" | "json" | "xml" | "yml" | "yaml" | "toml" | "ini" => {
            (icon::FILE_TEXT, None)
        }
        _ => (icon::FILE, None),
    }
}

pub fn kind_label(name: &str, is_dir: bool) -> String {
    if is_dir {
        return "Pasta".into();
    }
    let ext = match name.rsplit_once('.') {
        Some((_, e)) if !e.is_empty() && e.len() <= 8 => e.to_ascii_lowercase(),
        _ => return "Documento".into(),
    };
    let known = match ext.as_str() {
        "png" => "Imagem PNG",
        "jpg" | "jpeg" => "Imagem JPEG",
        "gif" => "Imagem GIF",
        "webp" => "Imagem WebP",
        "svg" => "Imagem SVG",
        "pdf" => "Documento PDF",
        "txt" => "Texto simples",
        "md" => "Markdown",
        "json" => "JSON",
        "csv" => "CSV",
        "html" | "htm" => "Página HTML",
        "zip" => "Arquivo ZIP",
        "gz" | "tgz" => "Arquivo gzip",
        "mp4" => "Vídeo MPEG-4",
        "mov" => "Vídeo QuickTime",
        "mp3" => "Áudio MP3",
        "wav" => "Áudio WAV",
        _ => "",
    };
    if known.is_empty() {
        format!("Documento {}", ext.to_uppercase())
    } else {
        known.into()
    }
}
