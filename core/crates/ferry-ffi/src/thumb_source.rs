//! What a thumbnail of a file that is not on this device is made *from*
//! (SPEC §9.6).
//!
//! The app makes thumbnails: it has the system's decoders. For a file on
//! the device it is handed the file. For a file on a server it used to be
//! handed nothing, and the row showed a type icon. This module fetches a
//! **bounded** piece of such a file for it:
//!
//! 1. **A JPEG's own thumbnail.** Cameras and phones store a small
//!    preview inside the picture (EXIF, in the first few tens of
//!    kilobytes). One ranged read of the head of the file, at most
//!    [`HEAD`], finds it, however large the picture is. It is used for
//!    the small size only: it is about 160 pixels wide.
//! 2. **The whole file, when it is small.** A picture of at most
//!    [`WHOLE_LIMIT`] is fetched once.
//! 3. **Otherwise nothing.** A 40 MB photograph with no embedded preview,
//!    or a video, is not downloaded to draw a 256-pixel square.
//!
//! The bytes reach the app as an ordinary file path (a temporary file in
//! the caches, removed when the thumbnail is made) for a plain remote
//! location. For a file inside a vault nothing is written anywhere: they
//! are handed over in memory (SPEC §10.5), and the thumbnail made from
//! them is kept in memory only, as it always was.

use std::path::{Path, PathBuf};

use ferry_store::{ByteRange, RelPath, Store, StoreExt};

/// How much of the head of a JPEG is read to look for its own thumbnail.
pub(crate) const HEAD: u64 = 128 * 1024;

/// The largest file fetched whole to make a thumbnail from.
pub(crate) const WHOLE_LIMIT: u64 = 4 * 1024 * 1024;

/// The smallest embedded thumbnail worth using: anything less is a
/// placeholder some software writes.
const SMALLEST_EMBEDDED: usize = 512;

/// The picture types the system's decoders read from bytes alone.
const PICTURES: [&str; 10] = [
    "jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "bmp", "tif", "tiff",
];

/// The bytes to make a thumbnail from, and what kind of picture they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Source {
    pub(crate) bytes: Vec<u8>,
    /// The extension to give them, without a dot.
    pub(crate) extension: String,
    /// They are the picture's own embedded preview, not the picture.
    pub(crate) embedded: bool,
}

fn extension_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => extension.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Whether a thumbnail of this file can be made from a bounded fetch.
pub(crate) fn is_picture(path: &str) -> bool {
    PICTURES.contains(&extension_of(path).as_str())
}

/// Fetches what a thumbnail of a remote picture is made from, or `None`
/// when that would take more than the bounds allow.
///
/// `small`: the 256-pixel size is wanted, which an embedded preview
/// serves. `size`: the file's size from its row, when the row had one.
pub(crate) async fn fetch(
    store: &dyn Store,
    path: &RelPath,
    size: Option<u64>,
    small: bool,
) -> ferry_store::Result<Option<Source>> {
    let extension = extension_of(path.as_str());
    if !PICTURES.contains(&extension.as_str()) {
        return Ok(None);
    }
    let size = match size {
        Some(size) => size,
        None => match store.stat(path).await?.size {
            Some(size) => size,
            None => return Ok(None),
        },
    };
    if size == 0 {
        return Ok(None);
    }
    let jpeg = matches!(extension.as_str(), "jpg" | "jpeg");
    if size <= WHOLE_LIMIT && !(jpeg && small && size > HEAD) {
        // Small enough to take whole, and no larger than the head that
        // would be read anyway.
        let bytes = store.read_all(path).await?;
        return Ok(Some(Source {
            bytes: bytes.to_vec(),
            extension,
            embedded: false,
        }));
    }
    if jpeg && small {
        let head = store
            .read_range(
                path,
                ByteRange {
                    offset: 0,
                    length: Some(HEAD.min(size)),
                },
            )
            .await?;
        if let Some(bytes) = embedded_thumbnail(&head) {
            return Ok(Some(Source {
                bytes,
                extension,
                embedded: true,
            }));
        }
    }
    if size <= WHOLE_LIMIT {
        let bytes = store.read_all(path).await?;
        return Ok(Some(Source {
            bytes: bytes.to_vec(),
            extension,
            embedded: false,
        }));
    }
    Ok(None)
}

/// A temporary file holding a thumbnail's source, removed when dropped:
/// when the thumbnail is made, and when the request is abandoned.
#[derive(Debug)]
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    /// Writes `source` to a new file in `dir`.
    pub(crate) async fn write(dir: &Path, name: u64, source: &Source) -> std::io::Result<Self> {
        tokio::fs::create_dir_all(dir).await?;
        let path = dir.join(format!("{name:016x}.{}", source.extension));
        // Made before it is written, so that a call dropped part-way
        // still removes what it left.
        let scratch = Self(path);
        tokio::fs::write(&scratch.0, &source.bytes).await?;
        Ok(scratch)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Removes whatever an earlier process left in the scratch folder.
pub(crate) fn clear_scratch(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

// ------------------------------------------------------------------ EXIF

fn u16_at(bytes: &[u8], at: usize, little: bool) -> Option<u16> {
    let pair: [u8; 2] = bytes.get(at..at + 2)?.try_into().ok()?;
    Some(if little {
        u16::from_le_bytes(pair)
    } else {
        u16::from_be_bytes(pair)
    })
}

fn u32_at(bytes: &[u8], at: usize, little: bool) -> Option<u32> {
    let quad: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
    Some(if little {
        u32::from_le_bytes(quad)
    } else {
        u32::from_be_bytes(quad)
    })
}

/// The entries of one image file directory: `(tag, value field offset)`,
/// and where the next directory is.
fn directory(tiff: &[u8], at: usize, little: bool) -> Option<(Vec<(u16, usize)>, usize)> {
    let count = usize::from(u16_at(tiff, at, little)?);
    // A directory of a real picture has a few dozen entries.
    if count > 512 {
        return None;
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let entry = at + 2 + index * 12;
        entries.push((u16_at(tiff, entry, little)?, entry + 8));
    }
    let next = u32_at(tiff, at + 2 + count * 12, little)? as usize;
    Some((entries, next))
}

/// The EXIF block of a JPEG: the TIFF structure inside its APP1 segment.
fn exif_of(jpeg: &[u8]) -> Option<&[u8]> {
    if jpeg.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut at = 2;
    loop {
        if *jpeg.get(at)? != 0xFF {
            return None;
        }
        let marker = *jpeg.get(at + 1)?;
        // The picture's own data: no metadata comes after it.
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }
        let length = usize::from(u16::from_be_bytes([*jpeg.get(at + 2)?, *jpeg.get(at + 3)?]));
        if length < 2 {
            return None;
        }
        let body = jpeg.get(at + 4..at + 2 + length);
        if marker == 0xE1
            && let Some(body) = body
            && body.starts_with(b"Exif\0\0")
        {
            return body.get(6..);
        }
        // A segment that runs past what was read ends the search.
        body?;
        at += 2 + length;
    }
}

/// The orientation a JPEG says it has (1 to 8), when it says. The tests
/// read back what [`turned`] wrote with it.
#[cfg(test)]
pub(crate) fn orientation(jpeg: &[u8]) -> Option<u16> {
    let tiff = exif_of(jpeg)?;
    let little = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let (entries, _) = directory(tiff, u32_at(tiff, 4, little)? as usize, little)?;
    let (_, value) = entries.into_iter().find(|(tag, _)| *tag == 0x0112)?;
    u16_at(tiff, value, little).filter(|found| (1..=8).contains(found))
}

/// The preview a JPEG carries inside itself, as a JPEG of its own that
/// turns the way the picture does. `head` is the beginning of the file;
/// `None` when it holds no usable preview.
pub(crate) fn embedded_thumbnail(head: &[u8]) -> Option<Vec<u8>> {
    let tiff = exif_of(head)?;
    let little = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    if u16_at(tiff, 2, little)? != 42 {
        return None;
    }
    let (first, second) = directory(tiff, u32_at(tiff, 4, little)? as usize, little)?;
    if second == 0 {
        return None;
    }
    let turn = first
        .iter()
        .find(|(tag, _)| *tag == 0x0112)
        .and_then(|(_, value)| u16_at(tiff, *value, little))
        .filter(|found| (2..=8).contains(found));
    let (entries, _) = directory(tiff, second, little)?;
    let field = |tag: u16| {
        entries
            .iter()
            .find(|(found, _)| *found == tag)
            .and_then(|(_, value)| u32_at(tiff, *value, little))
            .map(|found| found as usize)
    };
    let (offset, length) = (field(0x0201)?, field(0x0202)?);
    let preview = tiff.get(offset..offset.checked_add(length)?)?;
    if length < SMALLEST_EMBEDDED || !preview.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    Some(match turn {
        Some(turn) => turned(preview, turn),
        None => preview.to_vec(),
    })
}

/// A JPEG with an orientation written into it: the preview inside a
/// picture has none of its own, and must turn as the picture does.
fn turned(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let [high, low] = orientation.to_be_bytes();
    #[rustfmt::skip]
    let segment: [u8; 36] = [
        0xFF, 0xE1, 0x00, 0x22,              // APP1, 34 bytes follow the marker
        b'E', b'x', b'i', b'f', 0, 0,
        b'M', b'M', 0x00, 0x2A,              // big-endian TIFF
        0x00, 0x00, 0x00, 0x08,              // the directory is next
        0x00, 0x01,                          // one entry
        0x01, 0x12, 0x00, 0x03,              // Orientation, a SHORT
        0x00, 0x00, 0x00, 0x01,              // one of them
        high, low, 0x00, 0x00,               // its value
        0x00, 0x00, 0x00, 0x00,              // no directory after this one
    ];
    // After the start marker, and after a JFIF header when there is one,
    // which by its own rule comes first.
    let mut at = 2;
    if jpeg.get(2..4) == Some(&[0xFF, 0xE0])
        && let (Some(high), Some(low)) = (jpeg.get(4), jpeg.get(5))
    {
        let end = 4 + usize::from(u16::from_be_bytes([*high, *low]));
        if end <= jpeg.len() {
            at = end;
        }
    }
    let mut out = Vec::with_capacity(jpeg.len() + segment.len());
    out.extend_from_slice(&jpeg[..at]);
    out.extend_from_slice(&segment);
    out.extend_from_slice(&jpeg[at..]);
    out
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A stand-in for a small JPEG: the markers of one, and filler.
    pub(crate) fn preview(jfif: bool) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8];
        if jfif {
            out.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]);
            out.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        }
        out.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x04, 1, 2]);
        out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02]);
        out.extend(std::iter::repeat_n(0x5A, 900));
        out.extend_from_slice(&[0xFF, 0xD9]);
        out
    }

    /// A camera's JPEG: EXIF with an orientation and an embedded preview,
    /// then `tail` bytes of picture.
    pub(crate) fn photo(little: bool, orientation: u16, embedded: &[u8], tail: usize) -> Vec<u8> {
        let w16 = |v: u16| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        let w32 = |v: u32| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        let mut tiff = Vec::new();
        tiff.extend_from_slice(if little { b"II" } else { b"MM" });
        tiff.extend_from_slice(&w16(42));
        tiff.extend_from_slice(&w32(8));
        // IFD0 at 8: a make (ignored) and the orientation.
        tiff.extend_from_slice(&w16(2));
        tiff.extend_from_slice(&w16(0x010F));
        tiff.extend_from_slice(&w16(2));
        tiff.extend_from_slice(&w32(4));
        tiff.extend_from_slice(b"abc\0");
        tiff.extend_from_slice(&w16(0x0112));
        tiff.extend_from_slice(&w16(3));
        tiff.extend_from_slice(&w32(1));
        tiff.extend_from_slice(&w16(orientation));
        tiff.extend_from_slice(&[0, 0]);
        let ifd1 = 8 + 2 + 24 + 4;
        tiff.extend_from_slice(&w32(ifd1));
        // IFD1: where the preview is and how long.
        let data = ifd1 + 2 + 24 + 4;
        tiff.extend_from_slice(&w16(2));
        tiff.extend_from_slice(&w16(0x0201));
        tiff.extend_from_slice(&w16(4));
        tiff.extend_from_slice(&w32(1));
        tiff.extend_from_slice(&w32(data));
        tiff.extend_from_slice(&w16(0x0202));
        tiff.extend_from_slice(&w16(4));
        tiff.extend_from_slice(&w32(1));
        tiff.extend_from_slice(&w32(u32::try_from(embedded.len()).unwrap()));
        tiff.extend_from_slice(&w32(0));
        tiff.extend_from_slice(embedded);

        let mut out = vec![0xFF, 0xD8];
        // A JFIF header first, as many files have.
        out.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]);
        out.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&u16::try_from(tiff.len() + 8).unwrap().to_be_bytes());
        out.extend_from_slice(b"Exif\0\0");
        out.extend_from_slice(&tiff);
        out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02]);
        out.extend(std::iter::repeat_n(0xA5, tail));
        out.extend_from_slice(&[0xFF, 0xD9]);
        out
    }

    #[test]
    fn a_cameras_preview_is_found_in_either_byte_order_and_turns_as_the_picture_does() {
        for little in [true, false] {
            for jfif in [true, false] {
                let inside = preview(jfif);
                let file = photo(little, 6, &inside, 50_000);
                assert_eq!(orientation(&file), Some(6));
                let found = embedded_thumbnail(&file).unwrap();
                // It is the preview, whole, with the turn written in.
                assert_eq!(found.len(), inside.len() + 36);
                assert!(found.starts_with(&[0xFF, 0xD8]));
                assert!(found.ends_with(&[0xFF, 0xD9]));
                assert_eq!(orientation(&found), Some(6), "little {little} jfif {jfif}");
                let without: Vec<u8> = {
                    let at = found.windows(6).position(|w| w == b"Exif\0\0").unwrap() - 4;
                    [&found[..at], &found[at + 36..]].concat()
                };
                assert_eq!(without, inside);
                // The head of the file is enough: the picture is not read.
                let head = &file[..inside.len() + 200];
                assert_eq!(embedded_thumbnail(head), Some(found));
            }
        }
        // Upright: the preview exactly as it was stored.
        let inside = preview(false);
        assert_eq!(
            embedded_thumbnail(&photo(true, 1, &inside, 10)),
            Some(inside)
        );
    }

    #[test]
    fn what_is_not_a_usable_preview_is_refused_not_guessed_at() {
        let inside = preview(false);
        let file = photo(true, 6, &inside, 100);
        // Cut short before the preview ends: none, never a torn one.
        for cut in [0, 1, 2, 3, 10, 40, 80, 120, inside.len()] {
            assert_eq!(embedded_thumbnail(&file[..cut]), None, "cut at {cut}");
            let _ = orientation(&file[..cut]);
        }
        // Not a JPEG; a JPEG with no EXIF; a preview too small to be one;
        // a preview that is not a JPEG.
        assert_eq!(embedded_thumbnail(b"\x89PNG\r\n\x1a\n...."), None);
        assert_eq!(embedded_thumbnail(&preview(true)), None);
        assert_eq!(orientation(&preview(true)), None);
        assert_eq!(
            embedded_thumbnail(&photo(true, 6, &[0xFF, 0xD8, 0xFF, 0xD9], 10)),
            None
        );
        assert_eq!(
            embedded_thumbnail(&photo(true, 6, &vec![0x11; 900], 10)),
            None
        );
        // Every byte flipped in turn: it may find nothing, it never panics.
        for at in 0..file.len().min(400) {
            let mut bad = file.clone();
            bad[at] ^= 0xFF;
            let _ = embedded_thumbnail(&bad);
            let _ = orientation(&bad);
        }
        // Offsets that point far outside what was read.
        let mut wild = file.clone();
        let exif = wild.windows(6).position(|w| w == b"Exif\0\0").unwrap() + 6;
        wild[exif + 4..exif + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(embedded_thumbnail(&wild), None);
    }

    #[test]
    fn pictures_are_told_by_their_extension() {
        for yes in ["a.jpg", "A.JPEG", "x/y/z.heic", "p.png", "dir.d/w.WebP"] {
            assert!(is_picture(yes), "{yes}");
        }
        for no in ["a.txt", "film.mkv", "jpg", ".jpg", "a.jpg/b", "noext", ""] {
            assert!(!is_picture(no), "{no}");
        }
    }
}
