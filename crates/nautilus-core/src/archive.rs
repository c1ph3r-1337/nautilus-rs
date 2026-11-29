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
    let fmt = ArchiveFormat::detect(archive_path)
        .with_context(|| format!("Unsupported archive format: {:?}", archive_path))?;

    let folder_name = ArchiveFormat::strip_extension(archive_path);
    let mut dest_dir = dest_parent.join(&folder_name);
    if dest_dir.exists() {
        dest_dir = crate::ops::unique_copy_path(&dest_dir);
    }
    fs::create_dir_all(&dest_dir)?;

    let file = File::open(archive_path)?;
    let reader = BufReader::new(file);

    let res = match fmt {
        ArchiveFormat::Zip => extract_zip(reader, &dest_dir, cancel),
        ArchiveFormat::Tar => extract_tar(reader, &dest_dir, cancel),
        ArchiveFormat::TarGz => extract_tar(GzDecoder::new(reader), &dest_dir, cancel),
        ArchiveFormat::TarZst => {
            let dec = StreamingDecoder::new(reader).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            extract_tar(dec, &dest_dir, cancel)
        }
        ArchiveFormat::TarXz => {
            let mut decompressed = Vec::new();
            let mut buf_reader = reader;
            lzma_rs::xz_decompress(&mut buf_reader, &mut decompressed)
                .map_err(|e| anyhow::anyhow!("XZ decompress failed: {e}"))?;
            extract_tar(std::io::Cursor::new(decompressed), &dest_dir, cancel)
        }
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
            let mut decompressed = Vec::new();
            let mut buf_reader = reader;
            lzma_rs::xz_decompress(&mut buf_reader, &mut decompressed)
                .map_err(|e| anyhow::anyhow!("XZ decompress failed: {e}"))?;
            let mut arch = Archive::new(std::io::Cursor::new(decompressed));
            for entry in arch.entries()?.take(limit) {
                let entry = entry?;
                out.push((entry.path()?.to_string_lossy().into_owned(), entry.size()));
            }
        }
    }
    Ok(out)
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

fn extract_zip<R: Read + std::io::Seek>(
    reader: R,
    dest_dir: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut zip = ZipArchive::new(reader)?;
    for i in 0..zip.len() {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Extraction cancelled");
        }
        let mut entry = zip.by_index(i)?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out_path = dest_dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out)?;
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
        if entry.header().entry_type().is_dir() {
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
    if meta.is_dir() {
        zip.add_directory(rel.to_string_lossy(), opts)?;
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
        zip.start_file(rel.to_string_lossy(), opts)?;
        let mut f = File::open(src)?;
        std::io::copy(&mut f, zip)?;
    }
    Ok(())
}

fn create_tar<W: Write>(sources: &[PathBuf], writer: W, cancel: &AtomicBool) -> Result<()> {
    let mut builder = Builder::new(writer);
    for src in sources {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Compression cancelled");
        }
        let name = src.file_name().context("Source has no filename")?;
        if src.is_dir() {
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
}
