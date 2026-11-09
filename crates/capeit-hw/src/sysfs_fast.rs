use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Reusable sysfs reader holding an open file descriptor.
/// Avoids repeated open/close syscalls when querying sysfs attributes continuously.
#[derive(Debug)]
pub struct FastSysfsReader {
    path: PathBuf,
    file: Option<File>,
}

impl FastSysfsReader {
    /// Creates a new reader for the given sysfs path. File is lazily opened.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            file: None,
        }
    }

    /// Returns the path associated with this reader.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Ensures the file is opened and returns a mutable reference to it.
    pub fn ensure_open(&mut self) -> io::Result<&mut File> {
        if self.file.is_none() {
            let f = File::open(&self.path)?;
            self.file = Some(f);
        }
        Ok(self.file.as_mut().expect("file was just initialized"))
    }

    /// Rewinds file to offset 0, reads content into the provided buffer, and returns trimmed UTF-8 str.
    pub fn read_trimmed<'a>(&mut self, buf: &'a mut [u8]) -> io::Result<&'a str> {
        let file = self.ensure_open()?;
        file.seek(SeekFrom::Start(0))?;
        let bytes_read = file.read(buf)?;
        let slice = &buf[..bytes_read];
        let text = std::str::from_utf8(slice)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Ok(text.trim())
    }

    /// Reads and parses an unsigned 64-bit integer using a fixed 64-byte stack buffer.
    pub fn read_u64(&mut self) -> io::Result<u64> {
        let mut buf = [0u8; 64];
        let s = self.read_trimmed(&mut buf)?;
        s.parse::<u64>()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// Reads and parses an unsigned 32-bit integer using a fixed 64-byte stack buffer.
    pub fn read_u32(&mut self) -> io::Result<u32> {
        let mut buf = [0u8; 64];
        let s = self.read_trimmed(&mut buf)?;
        s.parse::<u32>()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// Reads and parses a 32-bit floating point number using a fixed 64-byte stack buffer.
    pub fn read_f32(&mut self) -> io::Result<f32> {
        let mut buf = [0u8; 64];
        let s = self.read_trimmed(&mut buf)?;
        s.parse::<f32>()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// Reads content and returns an owned trimmed String.
    pub fn read_string(&mut self) -> io::Result<String> {
        let mut buf = [0u8; 256];
        let s = self.read_trimmed(&mut buf)?;
        Ok(s.to_string())
    }

    /// Fast one-shot helper reading trimmed UTF-8 string into stack buffer without reusable FD.
    pub fn read_trimmed_from(path: impl AsRef<Path>, buf: &mut [u8]) -> io::Result<&str> {
        let mut file = File::open(path)?;
        let bytes_read = file.read(buf)?;
        let slice = &buf[..bytes_read];
        let text = std::str::from_utf8(slice)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Ok(text.trim())
    }

    /// Fast one-shot helper reading an integer from a sysfs path.
    pub fn read_u64_from(path: impl AsRef<Path>) -> io::Result<u64> {
        let mut buf = [0u8; 64];
        let s = Self::read_trimmed_from(path, &mut buf)?;
        s.parse::<u64>()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// Fast one-shot helper reading an integer from a sysfs path.
    pub fn read_u32_from(path: impl AsRef<Path>) -> io::Result<u32> {
        let mut buf = [0u8; 64];
        let s = Self::read_trimmed_from(path, &mut buf)?;
        s.parse::<u32>()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// Fast one-shot helper reading a float from a sysfs path.
    pub fn read_f32_from(path: impl AsRef<Path>) -> io::Result<f32> {
        let mut buf = [0u8; 64];
        let s = Self::read_trimmed_from(path, &mut buf)?;
        s.parse::<f32>()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}
