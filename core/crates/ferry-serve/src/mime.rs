//! The content type of a file, from its name (SPEC §12.3).
//!
//! The system players choose a decoder from the type, and some refuse a
//! file whose type they do not recognise, so the table leans towards media.
//! Nothing here looks inside a file.

/// The type sent when the name says nothing.
pub(crate) const OCTET_STREAM: &str = "application/octet-stream";

/// The content type for a file name. Letter case in the extension is
/// ignored; an unknown or missing extension is `application/octet-stream`.
#[must_use]
pub fn content_type_for(name: &str) -> &'static str {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return OCTET_STREAM;
    };
    if stem.is_empty() || extension.len() > 8 {
        return OCTET_STREAM;
    }
    let mut lower = [0_u8; 8];
    let lower = &mut lower[..extension.len()];
    lower.copy_from_slice(extension.as_bytes());
    lower.make_ascii_lowercase();
    match &*lower {
        // Video.
        b"mp4" | b"m4v" => "video/mp4",
        b"mov" | b"qt" => "video/quicktime",
        b"mkv" => "video/x-matroska",
        b"webm" => "video/webm",
        b"avi" => "video/x-msvideo",
        b"mpg" | b"mpeg" | b"mpe" => "video/mpeg",
        b"ts" | b"m2ts" | b"mts" => "video/mp2t",
        b"3gp" => "video/3gpp",
        b"3g2" => "video/3gpp2",
        b"wmv" => "video/x-ms-wmv",
        b"flv" => "video/x-flv",
        b"ogv" => "video/ogg",
        // Audio.
        b"mp3" => "audio/mpeg",
        b"m4a" | b"m4b" | b"m4r" => "audio/mp4",
        b"aac" => "audio/aac",
        b"flac" => "audio/flac",
        b"wav" => "audio/wav",
        b"aif" | b"aiff" => "audio/aiff",
        b"caf" => "audio/x-caf",
        b"ogg" | b"oga" => "audio/ogg",
        b"opus" => "audio/opus",
        b"weba" => "audio/webm",
        b"mka" => "audio/x-matroska",
        b"wma" => "audio/x-ms-wma",
        b"mid" | b"midi" => "audio/midi",
        b"amr" => "audio/amr",
        b"ac3" => "audio/ac3",
        // Playlists and subtitles.
        b"m3u8" => "application/vnd.apple.mpegurl",
        b"m3u" => "audio/x-mpegurl",
        b"mpd" => "application/dash+xml",
        b"vtt" => "text/vtt; charset=utf-8",
        b"srt" => "application/x-subrip",
        // Images.
        b"jpg" | b"jpeg" => "image/jpeg",
        b"png" => "image/png",
        b"gif" => "image/gif",
        b"webp" => "image/webp",
        b"heic" => "image/heic",
        b"heif" => "image/heif",
        b"avif" => "image/avif",
        b"bmp" => "image/bmp",
        b"tif" | b"tiff" => "image/tiff",
        b"ico" => "image/x-icon",
        b"svg" => "image/svg+xml",
        // Documents and the web, for the shares of SPEC §12.
        b"pdf" => "application/pdf",
        b"txt" | b"log" => "text/plain; charset=utf-8",
        b"md" => "text/markdown; charset=utf-8",
        b"csv" => "text/csv; charset=utf-8",
        b"htm" | b"html" => "text/html; charset=utf-8",
        b"css" => "text/css; charset=utf-8",
        b"js" | b"mjs" => "text/javascript; charset=utf-8",
        b"json" => "application/json",
        b"xml" => "application/xml",
        b"wasm" => "application/wasm",
        b"woff" => "font/woff",
        b"woff2" => "font/woff2",
        b"ttf" => "font/ttf",
        b"otf" => "font/otf",
        b"zip" => "application/zip",
        b"gz" => "application/gzip",
        b"epub" => "application/epub+zip",
        _ => OCTET_STREAM,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_types_come_from_the_extension() {
        assert_eq!(content_type_for("film.mp4"), "video/mp4");
        assert_eq!(content_type_for("FILM.MOV"), "video/quicktime");
        assert_eq!(content_type_for("a.b.Mkv"), "video/x-matroska");
        assert_eq!(content_type_for("song.m4a"), "audio/mp4");
        assert_eq!(content_type_for("song.flac"), "audio/flac");
        assert_eq!(content_type_for("notes.txt"), "text/plain; charset=utf-8");
    }

    #[test]
    fn unknown_names_are_plain_bytes() {
        for name in [
            "",
            "noextension",
            ".mp4",
            "file.",
            "file.unknownextension",
            "file.x-y",
            "файл.данные",
        ] {
            assert_eq!(content_type_for(name), OCTET_STREAM, "{name:?}");
        }
    }
}
