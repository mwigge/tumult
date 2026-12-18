//! The input of the stdio transport, read on a thread of its own.
//!
//! A read of the stdin of Tokio cannot be cancelled, and the runtime waits
//! for it as it shuts down. A server whose client keeps its input open then
//! does not end on a signal. `rmcp` avoids that only for a pipe on Linux, so
//! on macOS, and for a socket or a terminal anywhere, the server hung. A
//! plain thread is not waited for: the process ends while it still reads.

use std::io::{Cursor, ErrorKind, Read};

use tokio::io::AsyncRead;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::io::StreamReader;

/// The most bytes one read takes.
const READ_SIZE: usize = 64 * 1024;

/// How many reads wait for the server before the thread waits as well.
const WAITING_READS: usize = 16;

/// The standard input of the process.
pub(crate) fn stdin() -> std::io::Result<impl AsyncRead + Send + Unpin + 'static> {
    reader_of(std::io::stdin())
}

/// `input`, read on a thread of its own. The reader ends where `input`
/// ends, and gives the error that ends it.
fn reader_of(
    mut input: impl Read + Send + 'static,
) -> std::io::Result<impl AsyncRead + Send + Unpin + 'static> {
    let (sender, receiver) = mpsc::channel::<std::io::Result<Cursor<Vec<u8>>>>(WAITING_READS);
    std::thread::Builder::new()
        .name("mcp-stdin".into())
        .spawn(move || {
            let mut buffer = vec![0_u8; READ_SIZE];
            loop {
                match input.read(&mut buffer) {
                    Ok(0) => return,
                    Ok(read) => {
                        let chunk = Cursor::new(buffer[..read].to_vec());
                        if sender.blocking_send(Ok(chunk)).is_err() {
                            return;
                        }
                    }
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    Err(error) => {
                        // A server that no longer reads has nothing to learn.
                        sender.blocking_send(Err(error)).ok();
                        return;
                    }
                }
            }
        })?;
    Ok(StreamReader::new(ReceiverStream::new(receiver)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::AsyncReadExt;

    /// How long a test waits for the reader to end.
    const END: Duration = Duration::from_secs(5);

    /// A source that gives `parts` one read at a time, then `end` for every
    /// read after: an error that does not end the reader keeps it reading.
    struct Parts {
        parts: Vec<std::io::Result<&'static [u8]>>,
        end: Option<ErrorKind>,
    }

    impl Read for Parts {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if self.parts.is_empty() {
                return match self.end {
                    Some(kind) => Err(kind.into()),
                    None => Ok(0),
                };
            }
            let part = self.parts.remove(0)?;
            buffer[..part.len()].copy_from_slice(part);
            Ok(part.len())
        }
    }

    /// All `input` gives, or the error that ends it.
    async fn read_all(input: Parts) -> std::io::Result<Vec<u8>> {
        let mut read = Vec::new();
        let mut reader = reader_of(input).unwrap();
        tokio::time::timeout(END, reader.read_to_end(&mut read))
            .await
            .expect("the reader ends")?;
        Ok(read)
    }

    #[tokio::test]
    async fn the_reader_gives_every_byte_in_order_and_then_ends() {
        let input = Parts {
            parts: vec![Ok(b"{\"a\":"), Ok(b"1}\n"), Ok(b"{\"b\":2}\n")],
            end: None,
        };
        let read = read_all(input).await.unwrap();
        assert_eq!(read, b"{\"a\":1}\n{\"b\":2}\n");
    }

    #[tokio::test]
    async fn the_reader_gives_the_error_that_ends_the_input() {
        let input = Parts {
            parts: vec![Ok(b"first")],
            end: Some(ErrorKind::BrokenPipe),
        };
        let error = read_all(input).await.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BrokenPipe);
    }

    #[tokio::test]
    async fn an_interrupted_read_is_tried_again() {
        let input = Parts {
            parts: vec![
                Ok(b"before "),
                Err(ErrorKind::Interrupted.into()),
                Ok(b"after"),
            ],
            end: None,
        };
        let read = read_all(input).await.unwrap();
        assert_eq!(read, b"before after");
    }
}
