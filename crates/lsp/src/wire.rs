//! `Content-Length` framing from the LSP base protocol.
use std::io;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt as _, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _,
};

const MAX_HEADER: u64 = 4096;
const MAX_MESSAGE: usize = 64 * 1024 * 1024;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Returns `None` when the stream ends between messages.
pub(crate) async fn read(reader: &mut (impl AsyncBufRead + Unpin)) -> io::Result<Option<Vec<u8>>> {
    let mut length = None;
    let mut line = Vec::new();
    let mut first = true;
    loop {
        line.clear();
        let n = (&mut *reader)
            .take(MAX_HEADER)
            .read_until(b'\n', &mut line)
            .await?;
        if n == 0 && first {
            return Ok(None);
        }
        first = false;
        if line.pop() != Some(b'\n') {
            return Err(invalid("Incomplete or oversized message header"));
        }
        let header = std::str::from_utf8(&line)
            .map_err(|_| invalid("Unreadable message header"))?
            .trim_end();
        if header.is_empty() {
            break;
        }
        // A wrapper script that prints a banner to stdout also ends up here.
        let (name, value) = header
            .split_once(':')
            .ok_or_else(|| invalid("Unexpected output instead of a message header"))?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| invalid("Invalid message length"))?,
            );
        }
    }
    let length = length.ok_or_else(|| invalid("Missing message length"))?;
    if length > MAX_MESSAGE {
        return Err(invalid("Message exceeds 64 MiB"));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).await?;
    Ok(Some(body))
}

pub(crate) async fn write(writer: &mut (impl AsyncWrite + Unpin), body: &[u8]) -> io::Result<()> {
    writer
        .write_all(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes())
        .await?;
    writer.write_all(body).await?;
    writer.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::BufReader;

    async fn parse(bytes: &[u8]) -> io::Result<Option<Vec<u8>>> {
        // One byte at a time covers every possible split between reads.
        read(&mut BufReader::with_capacity(1, bytes)).await
    }

    #[tokio::test]
    async fn frames_survive_split_reads_and_extra_headers() {
        let mut bytes = Vec::new();
        write(&mut bytes, "{\"é\":1}".as_bytes()).await.unwrap();
        write(&mut bytes, b"{}").await.unwrap();
        let mut reader = BufReader::with_capacity(1, bytes.as_slice());
        assert_eq!(
            read(&mut reader).await.unwrap().unwrap(),
            "{\"é\":1}".as_bytes()
        );
        assert_eq!(read(&mut reader).await.unwrap().unwrap(), b"{}");
        assert!(read(&mut reader).await.unwrap().is_none());
        let typed = b"content-type: x\r\ncontent-length:2\r\n\r\n[]";
        assert_eq!(parse(typed).await.unwrap().unwrap(), b"[]");
    }

    #[tokio::test]
    async fn malformed_and_oversized_frames_are_errors() {
        for bytes in [
            &b"hello from a wrapper script\n"[..],
            b"Content-Length: 5\r\n\r\nabc",
            b"Content-Length: -1\r\n\r\n",
            b"Content-Length: 99999999999\r\n\r\n",
            b"Content-Type: x\r\n\r\n{}",
            b"Content-Length: 2",
            &[b'a'; MAX_HEADER as usize + 1],
        ] {
            assert!(parse(bytes).await.is_err());
        }
    }
}
