use anyhow::{Context, Result};
use argon2::Argon2;
use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::KeyInit;
use chacha20poly1305::aead::stream::{DecryptorBE32, EncryptorBE32};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use rand::RngCore;
use rustix::fs::{XattrFlags, lgetxattr, lremovexattr, lsetxattr};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use tar::{Archive, Builder};
use zeroize::Zeroizing;

pub const VAULT_FILE_NAME: &str = ".nautilus-vault.nlk";
pub const LOCK_XATTR_NAME: &str = "user.nautilus.locked";
const MAGIC_V2: &[u8; 4] = b"NLK2";
const MAGIC_V3: &[u8; 4] = b"NLK3";
const CHUNK_PLAINTEXT_LEN: usize = 64 * 1024;
const AEAD_TAG_LEN: usize = 16;

static LOCK_REGISTRY_MUTEX: Mutex<()> = Mutex::new(());

fn registry_path() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|d| d.join("nautilus-rs/locked_dirs.txt"))
}

fn encode_path_line(path: &Path) -> String {
    let bytes = path.as_os_str().as_bytes();
    let mut out = String::from("pct:");
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn decode_path_line(line: &str) -> PathBuf {
    let Some(rest) = line.strip_prefix("pct:") else {
        return PathBuf::from(line);
    };
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

fn registry_contains(path: &Path) -> bool {
    let _g = LOCK_REGISTRY_MUTEX.lock().ok();
    let Some(reg) = registry_path() else {
        return false;
    };
    let Ok(raw) = fs::read_to_string(reg) else {
        return false;
    };
    let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    raw.lines().any(|l| decode_path_line(l.trim()) == canon)
}

fn registry_set(path: &Path, locked: bool) {
    let _g = LOCK_REGISTRY_MUTEX.lock().ok();
    let Some(reg) = registry_path() else {
        return;
    };
    let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut set: HashSet<PathBuf> = fs::read_to_string(&reg)
        .map(|raw| raw.lines().filter(|l| !l.trim().is_empty()).map(|l| decode_path_line(l.trim())).collect())
        .unwrap_or_default();
    if locked {
        set.insert(canon);
    } else {
        set.remove(&canon);
    }
    if let Some(parent) = reg.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut lines: Vec<String> = set.into_iter().map(|p| encode_path_line(&p)).collect();
    lines.sort();
    let _ = fs::write(reg, lines.join("\n"));
}

pub fn is_folder_locked(path: &Path) -> bool {
    let mut buf = [0u8; 8];
    if let Ok(len) = lgetxattr(path, LOCK_XATTR_NAME, &mut buf)
        && len > 0
        && &buf[..len] == b"1"
    {
        return true;
    }
    if path.join(VAULT_FILE_NAME).is_file() {
        return true;
    }
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.is_dir()
        && (meta.permissions().mode() & 0o777) == 0
    {
        return registry_contains(path);
    }
    false
}

pub fn lock_folder(path: &Path, password: &str) -> Result<()> {
    anyhow::ensure!(!password.is_empty(), "Password cannot be empty");
    let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    anyhow::ensure!(canon.is_dir(), "Target is not a directory");
    anyhow::ensure!(canon != Path::new("/"), "Cannot lock root directory");
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        anyhow::ensure!(canon != home, "Cannot lock home directory");
    }
    anyhow::ensure!(!is_folder_locked(&canon), "Folder is already locked");

    let orig_mode = fs::symlink_metadata(&canon)?.permissions().mode() & 0o777;
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 19];
    rand::thread_rng().fill_bytes(&mut salt);
    rand::thread_rng().fill_bytes(&mut nonce);

    let key = derive_key(password, &salt)?;

    // Stream tar -> gzip -> XChaCha20-Poly1305 directly to disk with zero plaintext temp files
    let vault_tmp = canon.join(".nautilus-vault.nlk.tmp");
    let vault_final = canon.join(VAULT_FILE_NAME);

    let pack_res = (|| -> Result<Vec<PathBuf>> {
        let mut children = Vec::new();
        for entry in fs::read_dir(&canon)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == ".nautilus-vault.nlk.tmp" || name == VAULT_FILE_NAME {
                continue;
            }
            children.push(entry.path());
        }

        let mut writer = BufWriter::new(File::create(&vault_tmp)?);
        writer.write_all(MAGIC_V3)?;
        writer.write_all(&orig_mode.to_le_bytes())?;
        writer.write_all(&salt)?;
        writer.write_all(&nonce)?;

        let cipher = XChaCha20Poly1305::new(key.as_ref().into());
        let stream = EncryptorBE32::from_aead(cipher, (&nonce).into());
        let enc_writer = ChunkEncryptWriter {
            inner: writer,
            stream: Some(stream),
            buf: Vec::with_capacity(CHUNK_PLAINTEXT_LEN),
        };
        let gz = GzEncoder::new(enc_writer, Compression::fast());
        let mut builder = Builder::new(gz);
        builder.follow_symlinks(false);
        for child in &children {
            let rel = child.file_name().context("Invalid child name")?;
            let meta = fs::symlink_metadata(child)?;
            if meta.is_dir() {
                builder.append_dir_all(rel, child)?;
            } else {
                builder.append_path_with_name(child, rel)?;
            }
        }
        let gz = builder.into_inner()?;
        let enc_writer = gz.finish()?;
        let mut inner = enc_writer.finish()?;
        inner.flush()?;
        Ok(children)
    })();

    let children = match pack_res {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_file(&vault_tmp);
            return Err(e);
        }
    };

    fs::rename(&vault_tmp, &vault_final)?;
    for child in children {
        let _ = make_writable_and_remove(&child);
    }

    let _ = lsetxattr(&canon, LOCK_XATTR_NAME, b"1", XattrFlags::empty());
    registry_set(&canon, true);
    fs::set_permissions(&canon, fs::Permissions::from_mode(0o000))
        .context("Failed to chmod 000 locked directory")?;

    Ok(())
}

fn make_writable_and_remove(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
        if let Ok(rd) = fs::read_dir(path) {
            for e in rd.flatten() {
                let _ = make_writable_and_remove(&e.path());
            }
        }
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}

struct ChunkEncryptWriter<W: Write> {
    inner: W,
    stream: Option<EncryptorBE32<XChaCha20Poly1305>>,
    buf: Vec<u8>,
}

impl<W: Write> ChunkEncryptWriter<W> {
    fn flush_chunk(&mut self, final_chunk: bool) -> std::io::Result<()> {
        let Some(ref mut stream) = self.stream else {
            return Err(std::io::Error::other("Encrypt stream already finalized"));
        };
        let ct = if final_chunk {
            let stream = self.stream.take().ok_or_else(|| std::io::Error::other("Missing stream"))?;
            stream
                .encrypt_last(self.buf.as_slice())
                .map_err(|_| std::io::Error::other("Encryption failed"))?
        } else {
            stream
                .encrypt_next(self.buf.as_slice())
                .map_err(|_| std::io::Error::other("Encryption failed"))?
        };
        self.buf.clear();
        let len = (ct.len() as u32).to_le_bytes();
        self.inner.write_all(&len)?;
        self.inner.write_all(&ct)?;
        Ok(())
    }

    fn finish(mut self) -> std::io::Result<W> {
        self.flush_chunk(true)?;
        Ok(self.inner)
    }
}

impl<W: Write> Write for ChunkEncryptWriter<W> {
    fn write(&mut self, mut data: &[u8]) -> std::io::Result<usize> {
        let total = data.len();
        while !data.is_empty() {
            let space = CHUNK_PLAINTEXT_LEN - self.buf.len();
            let take = space.min(data.len());
            self.buf.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.buf.len() == CHUNK_PLAINTEXT_LEN {
                self.flush_chunk(false)?;
            }
        }
        Ok(total)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

struct ChunkDecryptReader<R: BufRead> {
    inner: R,
    stream: Option<DecryptorBE32<XChaCha20Poly1305>>,
    plain: std::io::Cursor<Vec<u8>>,
    done: bool,
}

impl<R: BufRead> Read for ChunkDecryptReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let n = self.plain.read(buf)?;
            if n > 0 {
                return Ok(n);
            }
            if self.done {
                return Ok(0);
            }
            let mut len_buf = [0u8; 4];
            match self.inner.read_exact(&mut len_buf) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    self.done = true;
                    return Ok(0);
                }
                Err(e) => return Err(e),
            }
            let ct_len = u32::from_le_bytes(len_buf) as usize;
            if ct_len > CHUNK_PLAINTEXT_LEN + AEAD_TAG_LEN + 64 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Corrupted chunk length",
                ));
            }
            let mut ct = vec![0u8; ct_len];
            self.inner.read_exact(&mut ct)?;
            let is_last = self.inner.fill_buf()?.is_empty();
            let pt = if is_last {
                self.done = true;
                let dec = self
                    .stream
                    .take()
                    .ok_or_else(|| std::io::Error::other("Stream already finalized"))?;
                dec.decrypt_last(ct.as_slice())
                    .map_err(|_| std::io::Error::other("Incorrect password or corrupted vault"))?
            } else {
                let dec = self
                    .stream
                    .as_mut()
                    .ok_or_else(|| std::io::Error::other("Stream missing"))?;
                dec.decrypt_next(ct.as_slice())
                    .map_err(|_| std::io::Error::other("Incorrect password or corrupted vault"))?
            };
            self.plain = std::io::Cursor::new(pt);
        }
    }
}

pub fn unlock_folder(path: &Path, password: &str) -> Result<()> {
    anyhow::ensure!(!password.is_empty(), "Password cannot be empty");
    let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    anyhow::ensure!(canon.is_dir(), "Target is not a directory");

    // Temporarily restore 0o700 so we can read the encrypted container
    fs::set_permissions(&canon, fs::Permissions::from_mode(0o700))
        .context("Failed to temporarily unlock directory permissions")?;

    let res = unlock_inner(&canon, password);
    if res.is_err() {
        // Re-lock directory mode immediately on wrong password or failure
        let _ = fs::set_permissions(&canon, fs::Permissions::from_mode(0o000));
    }
    res
}

fn unlock_inner(canon: &Path, password: &str) -> Result<()> {
    let vault_path = canon.join(VAULT_FILE_NAME);
    anyhow::ensure!(vault_path.is_file(), "Directory does not contain a lock vault");

    let mut reader = BufReader::new(File::open(&vault_path)?);
    let mut magic = [0u8; 4];
    reader.read_exact(&mut magic)?;
    let restored_mode = if &magic == MAGIC_V3 {
        let mut mode_buf = [0u8; 4];
        reader.read_exact(&mut mode_buf)?;
        u32::from_le_bytes(mode_buf) & 0o777
    } else if &magic == MAGIC_V2 {
        0o755
    } else {
        anyhow::bail!("Invalid vault header");
    };
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 19];
    reader.read_exact(&mut salt)?;
    reader.read_exact(&mut nonce)?;

    let key = derive_key(password, &salt)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    let dec_reader = ChunkDecryptReader {
        inner: reader,
        stream: Some(DecryptorBE32::from_aead(cipher, (&nonce).into())),
        plain: std::io::Cursor::new(Vec::new()),
        done: false,
    };

    // Track unpacked top-level entries so we can clean up on wrong password / partial failure
    let mut created_entries = Vec::new();
    let gz = GzDecoder::new(dec_reader);
    let mut archive = Archive::new(gz);
    archive.set_preserve_permissions(true);
    archive.set_preserve_mtime(true);
    let unpack_res = (|| -> Result<()> {
        for entry in archive.entries()? {
            let mut entry = entry?;
            let rel = entry.path()?.into_owned();
            if !is_safe_rel(&rel) {
                continue;
            }
            if let Some(Component::Normal(top)) = rel.components().next() {
                let top_path = canon.join(top);
                if !created_entries.contains(&top_path) && fs::symlink_metadata(&top_path).is_err() {
                    created_entries.push(top_path);
                }
            }
            entry.unpack_in(canon)?;
        }
        Ok(())
    })();

    if let Err(e) = unpack_res {
        for p in created_entries {
            let _ = make_writable_and_remove(&p);
        }
        return Err(e);
    }

    let _ = fs::remove_file(&vault_path);
    let _ = lremovexattr(canon, LOCK_XATTR_NAME);
    registry_set(canon, false);
    fs::set_permissions(canon, fs::Permissions::from_mode(restored_mode.max(0o700)))?;
    Ok(())
}

fn derive_key(password: &str, salt: &[u8; 16]) -> Result<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::default()
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|e| anyhow::anyhow!("Key derivation failed: {e}"))?;
    Ok(key)
}

fn is_safe_rel(rel: &Path) -> bool {
    rel.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_unlock_roundtrip_and_wrong_password_rejection() {
        let tmp = tempfile::tempdir().unwrap();
        let secret_dir = tmp.path().join("vault_test");
        fs::create_dir_all(secret_dir.join("sub")).unwrap();
        fs::write(secret_dir.join("secret.txt"), "top secret payload").unwrap();
        fs::write(secret_dir.join("sub/nested.txt"), "nested secret").unwrap();

        lock_folder(&secret_dir, "hunter2").unwrap();
        assert!(is_folder_locked(&secret_dir));

        let mode = fs::symlink_metadata(&secret_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o000);

        // Wrong password must fail and keep mode 0o000 + locked state
        assert!(unlock_folder(&secret_dir, "wrongpass").is_err());
        assert!(is_folder_locked(&secret_dir));
        let mode_after_fail = fs::symlink_metadata(&secret_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode_after_fail, 0o000);

        // Correct password restores contents cleanly
        unlock_folder(&secret_dir, "hunter2").unwrap();
        assert!(!is_folder_locked(&secret_dir));
        assert_eq!(
            fs::read_to_string(secret_dir.join("secret.txt")).unwrap(),
            "top secret payload"
        );
        assert_eq!(
            fs::read_to_string(secret_dir.join("sub/nested.txt")).unwrap(),
            "nested secret"
        );
    }
}
