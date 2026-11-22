use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub struct Wire {
    reader: BufReader<TcpStream>,
    expires: Instant,
}

impl Wire {
    pub fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        Ok(Self {
            reader: BufReader::new(stream),
            expires: Instant::now() + Duration::from_secs(60),
        })
    }

    pub fn reply(&mut self, reply: &str) -> io::Result<()> {
        self.reader.get_mut().write_all(reply.as_bytes())
    }

    pub fn deadline(&self, seconds: u64) -> Instant {
        self.expires
            .min(Instant::now() + Duration::from_secs(seconds))
    }

    pub fn line(&mut self, limit: usize, deadline: Instant) -> io::Result<Vec<u8>> {
        let mut line = Vec::new();
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))?;
            self.reader.get_mut().set_read_timeout(Some(remaining))?;
            let buffer = self.reader.fill_buf()?;
            if buffer.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let count = buffer
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(buffer.len(), |end| end + 1);
            if line.len() + count > limit {
                return Err(io::ErrorKind::InvalidData.into());
            }
            line.extend_from_slice(&buffer[..count]);
            self.reader.consume(count);
            if line.ends_with(b"\n") {
                break;
            }
        }
        if !line.ends_with(b"\r\n") || line[..line.len() - 2].contains(&b'\r') {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(line)
    }
}
