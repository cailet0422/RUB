//! Portable bundle format. File names, lengths and SHA-256 digests are embedded
//! in the stub at build time. The compressed overlay has no path metadata.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::path::Path;

pub mod cache;
pub mod launch;

pub const ENGINE: &str = "rub-engine.exe";
pub const SCANNER: &str = "gst-plugin-scanner.exe";
pub const MAGIC: &str = "RUB-runtime-v1";
const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_FILES: usize = 512;
pub const MAX_MANIFEST: usize = 128 * 1024;
const BLOCK: usize = 256 * 1024;

fn hex(data: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(2 * data.len());
    for byte in data {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}

pub fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub fn private_metadata(path: &Path) -> io::Result<Metadata> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid("Reparse point in RUB runtime"));
        }
    }
    if meta.is_symlink() {
        return Err(invalid("Symbolic link in RUB runtime"));
    }
    Ok(meta)
}

// The flat DLL directory and the two subdirectories are part of the format.
// No absolute components, drive prefixes, device names, ADS or parent paths.
fn allowed(path: &str) -> bool {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let valid = match parent {
        "" if !path.contains('/') => {
            matches!(name, ENGINE | SCANNER) || name.ends_with(".dll") || name == "NOTICE.txt"
        }
        "plugins" => name.starts_with("gst") && name.ends_with(".dll"),
        "licenses" => name.ends_with(".txt"),
        _ => false,
    };
    if !valid
        || name.len() > 96
        || name.starts_with('.')
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"+.-_".contains(&c))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Record {
    pub size: u64,
    pub hash: String,
}

impl Record {
    fn parse(hash: &str, size: &str) -> io::Result<Self> {
        let size = size
            .parse::<u64>()
            .map_err(|_| invalid("Bad file length"))?;
        if !(1..=MAX_BYTES).contains(&size)
            || hash.len() != 64
            || !hash
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return Err(invalid("Bad file digest or length"));
        }
        Ok(Self {
            size,
            hash: hash.to_owned(),
        })
    }

    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::copy(input, io::sink())
    }

    pub fn copy(input: impl Read, destination: impl Write) -> io::Result<Self> {
        Self::copy_buffered(input, destination, &mut vec![0; BLOCK])
    }

    fn copy_buffered(
        mut input: impl Read,
        mut destination: impl Write,
        buffer: &mut [u8],
    ) -> io::Result<Self> {
        let mut digest = Sha256::new();
        let mut size = 0;
        loop {
            let n = input.read(buffer)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            if size > MAX_BYTES {
                return Err(invalid("RUB archive is too large"));
            }
            digest.update(&buffer[..n]);
            destination.write_all(&buffer[..n])?;
        }
        Ok(Self {
            size,
            hash: hex(&digest.finalize()),
        })
    }
}

pub struct Manifest<'a> {
    text: &'a str,
    pub digest: String,
    pub payload: Record,
    pub files: BTreeMap<&'a str, Record>,
}

impl<'a> Manifest<'a> {
    pub fn parse(text: &'a str) -> io::Result<Self> {
        if text.len() > MAX_MANIFEST || !text.is_ascii() {
            return Err(invalid("Invalid RUB manifest"));
        }
        let mut lines = text.lines();
        let parse = |line: &'a str| -> io::Result<(&'a str, Record)> {
            let mut fields = line.split(' ');
            let (Some(name), Some(hash), Some(size), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(invalid("Malformed RUB manifest"));
            };
            Ok((name, Record::parse(hash, size)?))
        };
        let (magic, payload) = parse(lines.next().unwrap_or_default())?;
        if magic != MAGIC {
            return Err(invalid("Unsupported RUB bundle format"));
        }
        let mut files = BTreeMap::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut total = 0;
        for line in lines {
            let (name, file) = parse(line)?;
            total += file.size;
            if !allowed(name)
                || !seen.insert(name.to_ascii_lowercase())
                || files.len() >= MAX_FILES
                || total > MAX_BYTES
            {
                return Err(invalid("Invalid or duplicate RUB runtime file"));
            }
            files.insert(name, file);
        }
        for name in [ENGINE, SCANNER, "libEGL.dll", "libGLESv2.dll", "NOTICE.txt"] {
            if !files.contains_key(name) {
                return Err(invalid(format!("Missing {name}")));
            }
        }
        if !files.keys().any(|n| n.starts_with("plugins/")) {
            return Err(invalid("Missing media plugins"));
        }
        Ok(Self {
            digest: hex(&Sha256::digest(text.as_bytes())),
            text,
            payload,
            files,
        })
    }

    fn verify_file(&self, path: &Path, entry: &Record, buffer: &mut [u8]) -> io::Result<bool> {
        let mut options = File::options();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_SEQUENTIAL_SCAN,
            };
            options.custom_flags(FILE_FLAG_SEQUENTIAL_SCAN | FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let file = options.read(true).open(path)?;
        if file.metadata()?.len() != entry.size {
            return Ok(false);
        }
        Ok(Record::copy_buffered(file, io::sink(), buffer)? == *entry)
    }
}
