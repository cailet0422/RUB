//! Build-time only. No encoder or developer tooling ships with the stub.
use rub_launcher::{MAGIC, Manifest, Record, invalid, private_metadata};
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

fn collect(base: &Path, prefix: &str, files: &mut BTreeMap<String, PathBuf>) -> io::Result<()> {
    for item in fs::read_dir(base)? {
        let path = item?.path();
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| invalid("File name is not UTF-8"))?;
        let meta = private_metadata(&path)?;
        if meta.is_file() {
            files.insert(format!("{prefix}{name}"), path);
        } else if meta.is_dir() && prefix.is_empty() && matches!(name, "plugins" | "licenses") {
            collect(&path, &format!("{name}/"), files)?;
        } else {
            return Err(invalid(format!("Unexpected path {}", path.display())));
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [staging, payload, manifest] = args.as_slice() else {
        return Err(invalid("Usage: rub-pack STAGING PAYLOAD MANIFEST"));
    };
    let mut files = BTreeMap::new();
    collect(staging, "", &mut files)?;
    let mut encoder = zstd::stream::Encoder::new(File::create_new(payload)?, 15)?;
    encoder.include_checksum(true)?;
    // Bound decompression memory independently of the complete payload size.
    encoder.window_log(23)?;
    let mut index = String::new();
    let mut size = 0;
    for (name, path) in &files {
        let record = Record::copy(File::open(path)?, &mut encoder)?;
        size += record.size;
        index.push_str(&format!("{name} {} {}\n", record.hash, record.size));
    }
    encoder.finish()?.sync_all()?;
    let archive = Record::read(File::open(payload)?)?;
    let text = format!("{MAGIC} {} {}\n{index}", archive.hash, archive.size);
    let parsed = Manifest::parse(&text)?;
    File::create_new(manifest)?.write_all(text.as_bytes())?;
    println!(
        "Packed {} files, {size} bytes into {} bytes. Runtime {}",
        files.len(),
        archive.size,
        parsed.digest
    );
    Ok(())
}
