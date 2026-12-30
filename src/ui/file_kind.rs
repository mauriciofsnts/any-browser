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
        return tr!("Folder", "Pasta").into();
    }
    let ext = match name.rsplit_once('.') {
        Some((_, e)) if !e.is_empty() && e.len() <= 8 => e.to_ascii_lowercase(),
        _ => return tr!("Document", "Documento").into(),
    };
    let known = match ext.as_str() {
        "png" => tr!("PNG image", "Imagem PNG"),
        "jpg" | "jpeg" => tr!("JPEG image", "Imagem JPEG"),
        "gif" => tr!("GIF image", "Imagem GIF"),
        "webp" => tr!("WebP image", "Imagem WebP"),
        "svg" => tr!("SVG image", "Imagem SVG"),
        "pdf" => tr!("PDF document", "Documento PDF"),
        "txt" => tr!("Plain text", "Texto simples"),
        "md" => "Markdown",
        "json" => "JSON",
        "csv" => "CSV",
        "html" | "htm" => tr!("HTML page", "Página HTML"),
        "zip" => tr!("ZIP archive", "Arquivo ZIP"),
        "gz" | "tgz" => tr!("gzip archive", "Arquivo gzip"),
        "mp4" => tr!("MPEG-4 video", "Vídeo MPEG-4"),
        "mov" => tr!("QuickTime video", "Vídeo QuickTime"),
        "mp3" => tr!("MP3 audio", "Áudio MP3"),
        "wav" => tr!("WAV audio", "Áudio WAV"),
        _ => "",
    };
    if known.is_empty() {
        trf!("{} document", "Documento {}", ext.to_uppercase())
    } else {
        known.into()
    }
}
