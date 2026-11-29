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
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use tar::{Archive, Builder};
use zeroize::Zeroizing;

pub const VAULT_FILE_NAME: &str = ".nautilus-vault.nlk";
pub const LOCK_XATTR_NAME: &str = "user.nautilus.locked";
const MAGIC: &[u8; 4] = b"NLK2";
const CHUNK_PLAINTEXT_LEN: usize = 64 * 1024;
const AEAD_TAG_LEN: usize = 16;

static LOCK_REGISTRY_MUTEX: Mutex<()> = Mutex::new(());

fn registry_path() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|d| d.join("nautilus-rs/locked_dirs.txt"))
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
    raw.lines().any(|l| Path::new(l.trim()) == canon)
}

fn registry_set(path: &Path, locked: bool) {
    let _g = LOCK_REGISTRY_MUTEX.lock().ok();
    let Some(reg) = registry_path() else {
        return;
    };
    let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut set: HashSet<PathBuf> = fs::read_to_string(&reg)
        .map(|raw| raw.lines().filter(|l| !l.trim().is_empty()).map(PathBuf::from).collect())
        .unwrap_or_default();
    if locked {
        set.insert(canon);
    } else {
        set.remove(&canon);
    }
    if let Some(parent) = reg.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut lines: Vec<String> = set.into_iter().map(|p| p.to_string_lossy().into_owned()).collect();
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

    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 19];
    rand::thread_rng().fill_bytes(&mut salt);
    rand::thread_rng().fill_bytes(&mut nonce);

    let key = derive_key(password, &salt)?;

    // Build tar.gz into a temporary file, then stream-encrypt into VAULT_FILE_NAME.tmp
    let tar_tmp = canon.join(".nautilus-pack.tar.gz.tmp");
    let vault_tmp = canon.join(".nautilus-vault.nlk.tmp");
    let vault_final = canon.join(VAULT_FILE_NAME);

    let pack_res = (|| -> Result<Vec<PathBuf>> {
        let mut children = Vec::new();
        for entry in fs::read_dir(&canon)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == ".nautilus-pack.tar.gz.tmp"
                || name == ".nautilus-vault.nlk.tmp"
                || name == VAULT_FILE_NAME
            {
                continue;
            }
            children.push(entry.path());
        }

        {
            let f = File::create(&tar_tmp)?;
            let enc = GzEncoder::new(BufWriter::new(f), Compression::fast());
            let mut builder = Builder::new(enc);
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
            let enc = builder.into_inner()?;
            enc.finish()?;
        }

        // Stream-encrypt tar_tmp -> vault_tmp
        {
            let mut reader = BufReader::new(File::open(&tar_tmp)?);
            let mut writer = BufWriter::new(File::create(&vault_tmp)?);
            writer.write_all(MAGIC)?;
            writer.write_all(&salt)?;
            writer.write_all(&nonce)?;

            let cipher = XChaCha20Poly1305::new(key.as_ref().into());
            let mut stream = EncryptorBE32::from_aead(cipher, (&nonce).into());

            let mut buf = vec![0u8; CHUNK_PLAINTEXT_LEN];
            loop {
                let n = read_full_or_eof(&mut reader, &mut buf)?;
                if n < CHUNK_PLAINTEXT_LEN {
                    let ct = stream
                        .encrypt_last(&buf[..n])
                        .map_err(|_| anyhow::anyhow!("Encryption failed"))?;
                    let len = (ct.len() as u32).to_le_bytes();
                    writer.write_all(&len)?;
                    writer.write_all(&ct)?;
                    break;
                } else {
                    let ct = stream
                        .encrypt_next(&buf[..n])
                        .map_err(|_| anyhow::anyhow!("Encryption failed"))?;
                    let len = (ct.len() as u32).to_le_bytes();
                    writer.write_all(&len)?;
                    writer.write_all(&ct)?;
                }
            }
            writer.flush()?;
        }

        Ok(children)
    })();

    let _ = fs::remove_file(&tar_tmp);

    let children = match pack_res {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_file(&vault_tmp);
            return Err(e);
        }
    };

    fs::rename(&vault_tmp, &vault_final)?;
    for child in children {
        let meta = fs::symlink_metadata(&child)?;
        if meta.is_dir() {
            fs::remove_dir_all(&child)?;
        } else {
            fs::remove_file(&child)?;
        }
    }

    let _ = lsetxattr(&canon, LOCK_XATTR_NAME, b"1", XattrFlags::empty());
    registry_set(&canon, true);
    fs::set_permissions(&canon, fs::Permissions::from_mode(0o000))
        .context("Failed to chmod 000 locked directory")?;

    Ok(())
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
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 19];
    reader.read_exact(&mut magic)?;
    anyhow::ensure!(&magic == MAGIC, "Invalid vault header");
    reader.read_exact(&mut salt)?;
    reader.read_exact(&mut nonce)?;

    let key = derive_key(password, &salt)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    let mut stream = Some(DecryptorBE32::from_aead(cipher, (&nonce).into()));

    let tar_tmp = canon.join(".nautilus-unpack.tar.gz.tmp");
    let decrypt_res = (|| -> Result<()> {
        let mut writer = BufWriter::new(File::create(&tar_tmp)?);
        let mut len_buf = [0u8; 4];
        loop {
            match reader.read_exact(&mut len_buf) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(e.into()),
            }
            let ct_len = u32::from_le_bytes(len_buf) as usize;
            anyhow::ensure!(
                ct_len <= CHUNK_PLAINTEXT_LEN + AEAD_TAG_LEN + 64,
                "Corrupted chunk length"
            );
            let mut ct = vec![0u8; ct_len];
            reader.read_exact(&mut ct)?;

            // Peek whether more data follows
            let is_last = reader.fill_buf()?.is_empty();
            if is_last {
                let dec = stream.take().context("Stream already finalized")?;
                let pt = dec
                    .decrypt_last(ct.as_slice())
                    .map_err(|_| anyhow::anyhow!("Incorrect password or corrupted vault"))?;
                writer.write_all(&pt)?;
                break;
            } else {
                let dec = stream.as_mut().context("Stream missing")?;
                let pt = dec
                    .decrypt_next(ct.as_slice())
                    .map_err(|_| anyhow::anyhow!("Incorrect password or corrupted vault"))?;
                writer.write_all(&pt)?;
            }
        }
        writer.flush()?;
        Ok(())
    })();

    if let Err(e) = decrypt_res {
        let _ = fs::remove_file(&tar_tmp);
        return Err(e);
    }

    // Extract safely into canon
    let unpack_res = (|| -> Result<()> {
        let gz = GzDecoder::new(BufReader::new(File::open(&tar_tmp)?));
        let mut archive = Archive::new(gz);
        archive.set_preserve_permissions(true);
        archive.set_preserve_mtime(true);
        for entry in archive.entries()? {
            let mut entry = entry?;
            let rel = entry.path()?.into_owned();
            if !is_safe_rel(&rel) {
                continue;
            }
            entry.unpack_in(canon)?;
        }
        Ok(())
    })();

    let _ = fs::remove_file(&tar_tmp);
    unpack_res?;

    let _ = fs::remove_file(&vault_path);
    let _ = lremovexattr(canon, LOCK_XATTR_NAME);
    registry_set(canon, false);
    fs::set_permissions(canon, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

fn derive_key(password: &str, salt: &[u8; 16]) -> Result<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::default()
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|e| anyhow::anyhow!("Key derivation failed: {e}"))?;
    Ok(key)
}

fn read_full_or_eof<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<usize> {
    let mut total = 0;
    while total < buf.len() {
        let n = r.read(&mut buf[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(total)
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
