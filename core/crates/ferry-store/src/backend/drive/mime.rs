//! Media types: Drive's own, and a guess for what Ferry uploads.

/// A Drive folder.
pub(crate) const FOLDER: &str = "application/vnd.google-apps.folder";
/// A Drive shortcut: a pointer to another file (SPEC §8.5: a link).
pub(crate) const SHORTCUT: &str = "application/vnd.google-apps.shortcut";
/// The prefix of every type that lives only inside Google's editors and
/// has no bytes to download: Docs, Sheets, Slides, Forms, Drawings, Sites.
pub(crate) const NATIVE_PREFIX: &str = "application/vnd.google-apps.";
/// What a file is when nothing better is known.
pub(crate) const BINARY: &str = "application/octet-stream";

/// The media type to give a new file, from its extension.
///
/// Drive uses the type to choose an icon and a previewer, so a photo
/// uploaded as `application/octet-stream` opens as nothing in Drive's own
/// apps. The list is short on purpose: the types a phone is full of. For
/// anything else Ferry says nothing and Drive works it out for itself.
pub(crate) fn guess(name: &str) -> Option<&'static str> {
    let (_, extension) = name.rsplit_once('.')?;
    let extension = extension.to_ascii_lowercase();
    Some(match extension.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "tif" | "tiff" => "image/tiff",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "dng" => "image/x-adobe-dng",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "pdf" => "application/pdf",
        "txt" | "text" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "htm" | "html" => "text/html",
        "css" => "text/css",
        "json" => "application/json",
        "xml" => "application/xml",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "7z" => "application/x-7z-compressed",
        "epub" => "application/epub+zip",
        "rtf" => "application/rtf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_by_extension_whatever_its_case() {
        assert_eq!(guess("IMG_0001.JPG"), Some("image/jpeg"));
        assert_eq!(guess("a.b.pdf"), Some("application/pdf"));
        assert_eq!(guess("notes.md"), Some("text/markdown"));
        assert_eq!(guess("Makefile"), None);
        assert_eq!(guess("archive.ferry-unknown"), None);
        assert_eq!(guess(".hidden"), None);
    }

    #[test]
    fn no_guess_is_a_google_type() {
        // Uploading with a Google type would ask Drive to convert the file.
        for name in ["a.doc", "a.docx", "a.xlsx", "a.pptx", "a.csv", "a.txt"] {
            assert!(!guess(name).is_some_and(|mime| mime.starts_with(NATIVE_PREFIX)));
        }
    }
}
