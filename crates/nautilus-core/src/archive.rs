use anyhow::{Context, Result};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use ruzstd::decoding::StreamingDecoder;
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tar::{Archive, Builder};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    Tar,
    TarGz,
    TarZst,
    TarXz,
}

impl ArchiveFormat {
    pub fn detect(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".zip") {
            Some(Self::Zip)
        } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            Some(Self::TarGz)
        } else if name.ends_with(".tar.zst") || name.ends_with(".tzst") {
            Some(Self::TarZst)
        } else if name.ends_with(".tar.xz") || name.ends_with(".txz") {
            Some(Self::TarXz)
        } else if name.ends_with(".tar") {
            Some(Self::Tar)
        } else {
            None
        }
    }

    pub fn strip_extension(path: &Path) -> String {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "extracted".to_string());
        for suffix in [".tar.gz", ".tar.zst", ".tar.xz", ".tgz", ".tzst", ".txz", ".zip", ".tar"] {
            if name.to_ascii_lowercase().ends_with(suffix) {
                return name[..name.len() - suffix.len()].to_string();
            }
        }
        format!("{name}_extracted")
    }
}

pub fn extract_archive(
    archive_path: &Path,
    dest_parent: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    extract_archive_with_password(archive_path, dest_parent, None, cancel)
}

pub fn extract_archive_with_password(
    archive_path: &Path,
    dest_parent: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let fmt = ArchiveFormat::detect(archive_path)
        .with_context(|| format!("Unsupported archive format: {:?}", archive_path))?;

    let folder_name = ArchiveFormat::strip_extension(archive_path);
    let mut dest_dir = dest_parent.join(&folder_name);
    if fs::symlink_metadata(&dest_dir).is_ok() {
        dest_dir = crate::ops::unique_copy_path(&dest_dir);
    }
    fs::create_dir_all(&dest_dir)?;

    let file = File::open(archive_path)?;
    let reader = BufReader::new(file);

    let res = match fmt {
        ArchiveFormat::Zip => extract_zip(reader, &dest_dir, password, cancel),
        ArchiveFormat::Tar => extract_tar(reader, &dest_dir, cancel),
        ArchiveFormat::TarGz => extract_tar(GzDecoder::new(reader), &dest_dir, cancel),
        ArchiveFormat::TarZst => {
            let dec = StreamingDecoder::new(reader).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            extract_tar(dec, &dest_dir, cancel)
        }
        ArchiveFormat::TarXz => with_xz_stream(reader, |xz_reader| {
            extract_tar(xz_reader, &dest_dir, cancel)
        }),
    };

    if res.is_err() {
        let _ = fs::remove_dir_all(&dest_dir);
    }
    res?;
    Ok(dest_dir)
}

pub fn create_archive(
    sources: &[PathBuf],
    dest_archive: &Path,
    format: ArchiveFormat,
    cancel: &AtomicBool,
) -> Result<()> {
    create_archive_with_password(sources, dest_archive, format, None, cancel)
}

pub fn create_archive_with_password(
    sources: &[PathBuf],
    dest_archive: &Path,
    format: ArchiveFormat,
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<()> {
    match format {
        ArchiveFormat::Zip => create_zip(sources, dest_archive, password, cancel),
        ArchiveFormat::Tar => {
            let f = File::create(dest_archive)?;
            create_tar(sources, f, cancel)
        }
        ArchiveFormat::TarGz => {
            let f = File::create(dest_archive)?;
            let enc = GzEncoder::new(f, Compression::default());
            create_tar(sources, enc, cancel)
        }
        ArchiveFormat::TarZst | ArchiveFormat::TarXz => {
            anyhow::bail!("Creating .tar.zst/.tar.xz is not enabled in V1; use .zip or .tar.gz")
        }
    }
}

pub fn list_archive_entries(archive_path: &Path, limit: usize) -> Result<Vec<(String, u64)>> {
    let fmt = ArchiveFormat::detect(archive_path)
        .with_context(|| format!("Unsupported archive format: {:?}", archive_path))?;
    let file = File::open(archive_path)?;
    let reader = BufReader::new(file);
    let mut out = Vec::new();
    match fmt {
        ArchiveFormat::Zip => {
            let mut zip = ZipArchive::new(reader)?;
            for i in 0..zip.len().min(limit) {
                let entry = zip.by_index_raw(i)?;
                out.push((entry.name().to_string(), entry.size()));
            }
        }
        ArchiveFormat::Tar => {
            let mut arch = Archive::new(reader);
            for entry in arch.entries()?.take(limit) {
                let entry = entry?;
                out.push((entry.path()?.to_string_lossy().into_owned(), entry.size()));
            }
        }
        ArchiveFormat::TarGz => {
            let mut arch = Archive::new(GzDecoder::new(reader));
            for entry in arch.entries()?.take(limit) {
                let entry = entry?;
                out.push((entry.path()?.to_string_lossy().into_owned(), entry.size()));
            }
        }
        ArchiveFormat::TarZst => {
            let dec = StreamingDecoder::new(reader).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            let mut arch = Archive::new(dec);
            for entry in arch.entries()?.take(limit) {
                let entry = entry?;
                out.push((entry.path()?.to_string_lossy().into_owned(), entry.size()));
            }
        }
        ArchiveFormat::TarXz => {
            with_xz_stream(reader, |xz_reader| {
                let mut arch = Archive::new(xz_reader);
                for entry in arch.entries()?.take(limit) {
                    let entry = entry?;
                    out.push((entry.path()?.to_string_lossy().into_owned(), entry.size()));
                }
                Ok(())
            })?;
        }
    }
    Ok(out)
}

fn with_xz_stream<R, T, F>(mut reader: R, f: F) -> Result<T>
where
    R: Read + Send + 'static,
    F: FnOnce(ChannelReader) -> Result<T>,
{
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Vec<u8>, String>>(8);
    let handle = std::thread::spawn(move || {
        struct ChannelWriter {
            tx: std::sync::mpsc::SyncSender<Result<Vec<u8>, String>>,
            buf: Vec<u8>,
        }
        impl Write for ChannelWriter {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.buf.extend_from_slice(data);
                if self.buf.len() >= 64 * 1024 {
                    let chunk = std::mem::replace(&mut self.buf, Vec::with_capacity(64 * 1024));
                    if self.tx.send(Ok(chunk)).is_err() {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::BrokenPipe,
                            "XZ consumer dropped",
                        ));
                    }
                }
                Ok(data.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                if !self.buf.is_empty() {
                    let chunk = std::mem::take(&mut self.buf);
                    let _ = self.tx.send(Ok(chunk));
                }
                Ok(())
            }
        }
        let mut writer = ChannelWriter {
            tx: tx.clone(),
            buf: Vec::with_capacity(64 * 1024),
        };
        let mut buf_reader = BufReader::new(&mut reader);
        let res = lzma_rs::xz_decompress(&mut buf_reader, &mut writer);
        let _ = writer.flush();
        if let Err(e) = res {
            let _ = tx.send(Err(format!("XZ decompress failed: {e}")));
        }
    });

    let out = f(ChannelReader {
        rx,
        cur: std::io::Cursor::new(Vec::new()),
    });
    let _ = handle.join();
    out
}

struct ChannelReader {
    rx: std::sync::mpsc::Receiver<Result<Vec<u8>, String>>,
    cur: std::io::Cursor<Vec<u8>>,
}

impl Read for ChannelReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let n = self.cur.read(buf)?;
            if n > 0 {
                return Ok(n);
            }
            match self.rx.recv() {
                Ok(Ok(chunk)) => {
                    self.cur = std::io::Cursor::new(chunk);
                }
                Ok(Err(msg)) => {
                    return Err(std::io::Error::other(msg));
                }
                Err(_) => return Ok(0),
            }
        }
    }
}

fn safe_join(base: &Path, rel: &Path) -> Option<PathBuf> {
    let mut out = base.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => out.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

fn is_link_target_safe(dest_dir: &Path, link_location: &Path, target: &Path) -> bool {
    if target.is_absolute() {
        return false;
    }
    let parent = link_location.parent().unwrap_or(dest_dir);
    let mut depth: isize = 0;
    if let Ok(rel_parent) = parent.strip_prefix(dest_dir) {
        for c in rel_parent.components() {
            if matches!(c, Component::Normal(_)) {
                depth += 1;
            }
        }
    }
    for c in target.components() {
        match c {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

fn extract_zip<R: Read + std::io::Seek>(
    reader: R,
    dest_dir: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut zip = ZipArchive::new(reader)?;
    for i in 0..zip.len() {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Extraction cancelled");
        }
        let mut entry = match password.filter(|p| !p.is_empty()) {
            Some(pw) => zip.by_index_decrypt(i, pw.as_bytes())?,
            None => zip.by_index(i)?,
        };
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out_path = dest_dir.join(rel);
        let unix_mode = entry.unix_mode();
        if entry.is_symlink() {
            let mut target_str = String::new();
            entry.read_to_string(&mut target_str)?;
            let target = Path::new(target_str.trim_end_matches('\0'));
            if is_link_target_safe(dest_dir, &out_path, target) {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                if fs::symlink_metadata(&out_path).is_ok() {
                    let _ = fs::remove_file(&out_path);
                }
                std::os::unix::fs::symlink(target, &out_path)?;
            }
            continue;
        }
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out)?;
        }
        if let Some(mode) = unix_mode {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(mode & 0o777));
        }
    }
    Ok(())
}

fn extract_tar<R: Read>(reader: R, dest_dir: &Path, cancel: &AtomicBool) -> Result<()> {
    let mut archive = Archive::new(reader);
    for entry in archive.entries()? {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Extraction cancelled");
        }
        let mut entry = entry?;
        let rel = entry.path()?.into_owned();
        let Some(out_path) = safe_join(dest_dir, &rel) else {
            continue;
        };
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            let Some(link_target) = entry.link_name()? else {
                continue;
            };
            if !is_link_target_safe(dest_dir, &out_path, link_target.as_ref()) {
                continue;
            }
        }
        if entry_type.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            entry.unpack(&out_path)?;
        }
    }
    Ok(())
}

fn create_zip(
    sources: &[PathBuf],
    dest_archive: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<()> {
    let file = File::create(dest_archive)?;
    let mut zip = ZipWriter::new(file);
    let mut opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    if let Some(pw) = password.filter(|p| !p.is_empty()) {
        opts = opts.with_aes_encryption(zip::AesMode::Aes256, pw);
    }

    for src in sources {
        let base_name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "item".to_string());
        append_zip_recursive(&mut zip, src, Path::new(&base_name), opts, cancel)?;
    }

    zip.finish()?;
    Ok(())
}

fn append_zip_recursive<'a, W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    src: &Path,
    rel: &Path,
    opts: zip::write::FileOptions<'a, ()>,
    cancel: &AtomicBool,
) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        anyhow::bail!("Compression cancelled");
    }
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(src)?;
        zip.add_symlink(
            rel.to_string_lossy(),
            target.to_string_lossy(),
            opts,
        )?;
    } else if meta.is_dir() {
        use std::os::unix::fs::PermissionsExt;
        let dir_opts = opts.unix_permissions(meta.permissions().mode() & 0o777);
        zip.add_directory(rel.to_string_lossy(), dir_opts)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            append_zip_recursive(
                zip,
                &entry.path(),
                &rel.join(entry.file_name()),
                opts,
                cancel,
            )?;
        }
    } else if meta.is_file() {
        use std::os::unix::fs::PermissionsExt;
        let file_opts = opts.unix_permissions(meta.permissions().mode() & 0o777);
        zip.start_file(rel.to_string_lossy(), file_opts)?;
        let mut f = File::open(src)?;
        std::io::copy(&mut f, zip)?;
    }
    Ok(())
}

fn create_tar<W: Write>(sources: &[PathBuf], writer: W, cancel: &AtomicBool) -> Result<()> {
    let mut builder = Builder::new(writer);
    builder.follow_symlinks(false);
    for src in sources {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Compression cancelled");
        }
        let name = src.file_name().context("Source has no filename")?;
        let meta = fs::symlink_metadata(src)?;
        if meta.is_dir() {
            builder.append_dir_all(name, src)?;
        } else {
            builder.append_path_with_name(src, name)?;
        }
    }
    builder.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_and_targz_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("payload");
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(src_dir.join("hello.txt"), "pure rust archive").unwrap();

        let cancel = AtomicBool::new(false);

        let zip_path = tmp.path().join("payload.zip");
        create_archive(std::slice::from_ref(&src_dir), &zip_path, ArchiveFormat::Zip, &cancel).unwrap();
        let zip_out = extract_archive(&zip_path, tmp.path(), &cancel).unwrap();
        assert_eq!(
            fs::read_to_string(zip_out.join("payload/hello.txt")).unwrap(),
            "pure rust archive"
        );

        let tgz_path = tmp.path().join("payload.tar.gz");
        create_archive(&[src_dir], &tgz_path, ArchiveFormat::TarGz, &cancel).unwrap();
        let tgz_out = extract_archive(&tgz_path, tmp.path(), &cancel).unwrap();
        assert_eq!(
            fs::read_to_string(tgz_out.join("payload/hello.txt")).unwrap(),
            "pure rust archive"
        );
    }

    #[test]
    fn encrypted_zip_extract_and_tar_symlink_guard() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("enc_src");
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(src_dir.join("secret.txt"), "aes256 zip").unwrap();

        let cancel = AtomicBool::new(false);
        let zip_path = tmp.path().join("enc.zip");
        create_archive_with_password(
            &[src_dir],
            &zip_path,
            ArchiveFormat::Zip,
            Some("pw123"),
            &cancel,
        )
        .unwrap();
        assert!(extract_archive_with_password(&zip_path, tmp.path(), Some("wrong"), &cancel).is_err());
        let out = extract_archive_with_password(&zip_path, tmp.path(), Some("pw123"), &cancel).unwrap();
        assert_eq!(fs::read_to_string(out.join("enc_src/secret.txt")).unwrap(), "aes256 zip");

        assert!(!is_link_target_safe(tmp.path(), &tmp.path().join("a/link"), Path::new("/etc/passwd")));
        assert!(!is_link_target_safe(tmp.path(), &tmp.path().join("a/link"), Path::new("../../escape")));
        assert!(is_link_target_safe(tmp.path(), &tmp.path().join("a/link"), Path::new("../ok.txt")));
    }
}
