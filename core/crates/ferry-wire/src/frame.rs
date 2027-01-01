//! Frames: four bytes of length, the most significant first, then that many
//! bytes of JSON.
//!
//! What arrives is not trusted. A length beyond [`MAX_FRAME`] is refused
//! before anything is set aside for it, and an error never quotes what was
//! in a frame, because a frame may hold a password.

use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

/// The largest frame, its length not counted.
pub const MAX_FRAME: usize = 1 << 20;

/// The most bytes of output or input put into one frame: with base64 and
/// the JSON around them they stay well below [`MAX_FRAME`].
pub const PIECE: usize = 256 * 1024;

/// What can go wrong between the two ends.
#[derive(Debug, thiserror::Error)]
pub enum WireError {
    /// The socket failed.
    #[error("the socket failed: {0}")]
    Io(#[from] std::io::Error),
    /// The other end went away in the middle of a frame.
    #[error("the other end went away in the middle of a message")]
    CutShort,
    /// A frame is larger than is allowed, or empty.
    #[error("a message of {0} bytes is not allowed")]
    Size(usize),
    /// A frame is not a message this version knows. What it held is not
    /// said.
    #[error("a message is not one this version of ferry knows")]
    Unknown,
}

/// Reads one message. `None` when the other end closed between two.
///
/// # Errors
///
/// [`WireError`]. After one the connection is of no more use.
pub async fn read<R, T>(from: &mut R) -> Result<Option<T>, WireError>
where
    R: AsyncRead + Unpin,
    T: DeserializeOwned,
{
    let mut length = [0_u8; 4];
    let mut have = 0;
    while have < length.len() {
        match from.read(&mut length[have..]).await? {
            0 if have == 0 => return Ok(None),
            0 => return Err(WireError::CutShort),
            read => have += read,
        }
    }
    let length = usize::try_from(u32::from_be_bytes(length)).unwrap_or(usize::MAX);
    if length == 0 || length > MAX_FRAME {
        return Err(WireError::Size(length));
    }
    let mut body = Zeroizing::new(vec![0_u8; length]);
    from.read_exact(&mut body)
        .await
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::UnexpectedEof => WireError::CutShort,
            _ => WireError::Io(error),
        })?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|_| WireError::Unknown)
}

/// Writes one message.
///
/// # Errors
///
/// [`WireError::Size`] when it does not fit a frame, with nothing written;
/// otherwise whatever the socket says.
pub async fn write<W, T>(to: &mut W, message: &T) -> Result<(), WireError>
where
    W: AsyncWrite + Unpin,
    T: Serialize + Sync,
{
    let mut framed = Zeroizing::new(vec![0_u8; 4]);
    serde_json::to_writer(&mut *framed, message).map_err(|_| WireError::Unknown)?;
    let length = framed.len() - 4;
    let Some(header) = u32::try_from(length)
        .ok()
        .filter(|_| length <= MAX_FRAME)
        .map(u32::to_be_bytes)
    else {
        return Err(WireError::Size(length));
    };
    framed[..4].copy_from_slice(&header);
    to.write_all(&framed).await?;
    to.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn read_from(bytes: &[u8]) -> Result<Option<Vec<u32>>, WireError> {
        let mut from = bytes;
        read(&mut from).await
    }

    #[tokio::test]
    async fn a_message_goes_there_and_back() {
        let mut wire = Vec::new();
        write(&mut wire, &vec![1_u32, 2]).await.unwrap();
        write(&mut wire, &vec![3_u32]).await.unwrap();
        let mut from = wire.as_slice();
        let first: Option<Vec<u32>> = read(&mut from).await.unwrap();
        let second: Option<Vec<u32>> = read(&mut from).await.unwrap();
        let end: Option<Vec<u32>> = read(&mut from).await.unwrap();
        assert_eq!(
            (first, second, end),
            (Some(vec![1, 2]), Some(vec![3]), None)
        );
    }

    #[tokio::test]
    async fn a_length_that_is_not_allowed_is_refused_before_it_is_believed() {
        for length in [0_u32, 1 + u32::try_from(MAX_FRAME).unwrap(), u32::MAX] {
            let found = read_from(&length.to_be_bytes()).await;
            assert!(matches!(found, Err(WireError::Size(_))), "{length}");
        }
        let large = "x".repeat(MAX_FRAME);
        let mut wire = Vec::new();
        assert!(matches!(
            write(&mut wire, &large).await,
            Err(WireError::Size(_))
        ));
        assert!(wire.is_empty(), "nothing of it was sent");
    }

    #[tokio::test]
    async fn what_is_cut_short_or_is_not_a_message_is_an_error_that_quotes_nothing() {
        assert!(matches!(read_from(&[0, 0]).await, Err(WireError::CutShort)));
        assert!(matches!(
            read_from(&[0, 0, 0, 9, b'[']).await,
            Err(WireError::CutShort)
        ));
        let mut wire = 9_u32.to_be_bytes().to_vec();
        wire.extend_from_slice(b"\"hunter2\"");
        let error = read_from(&wire).await.unwrap_err();
        assert!(matches!(error, WireError::Unknown));
        assert!(!format!("{error} {error:?}").contains("hunter2"));
    }
}
