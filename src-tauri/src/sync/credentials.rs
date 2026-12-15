use super::Result;
use crate::backup;
use ring::{aead, digest, hkdf};
use serde::{Deserialize, Serialize};
use std::path::Path;
use zeroize::{Zeroize, Zeroizing};

#[derive(Serialize, Deserialize)]
pub(super) struct SyncKey {
    pub salt: [u8; 16],
    bytes: [u8; 32],
}

impl SyncKey {
    pub fn derive(password: &str, salt: [u8; 16]) -> Result<Self> {
        if password.chars().count() < 16 {
            return Err("同步密码至少需要 16 个字符".into());
        }
        Ok(Self {
            salt,
            bytes: *backup::derive_key(password, &salt),
        })
    }

    pub fn unlock(&self, salt: &[u8; 16]) -> Result<aead::LessSafeKey> {
        if &self.salt != salt {
            return Err("已保存的密钥与远端不匹配，请重新输入同步密码".into());
        }
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, &self.bytes)
            .map_err(|_| "无法初始化同步加密")?;
        Ok(aead::LessSafeKey::new(key))
    }

    pub fn private_key(&self) -> Result<aead::LessSafeKey> {
        let root = hkdf::Prk::new_less_safe(hkdf::HKDF_SHA256, &self.bytes);
        let material = root
            .expand(&[b"reqly/private-variables/v1"], &aead::AES_256_GCM)
            .map_err(|_| "无法派生私密变量密钥")?;
        Ok(aead::LessSafeKey::new(material.into()))
    }
}

impl Drop for SyncKey {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Credentials {
    pub token: String,
    pub key: Option<SyncKey>,
}

impl Drop for Credentials {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

pub(super) fn scope(repo: &str, branch: &str) -> String {
    format!(
        "github-sync:{}:{}",
        repo.trim().to_ascii_lowercase(),
        branch.trim()
    )
}

pub(super) struct Store<'a> {
    root: &'a Path,
    account: String,
}

impl<'a> Store<'a> {
    pub fn new(root: &'a Path, scope: &str) -> Self {
        let hash = digest::digest(&digest::SHA256, scope.as_bytes());
        let account = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        Self { root, account }
    }

    pub fn load(&self) -> Result<Credentials> {
        let Some(bytes) = platform::read(self.root, &self.account)? else {
            return Ok(Credentials::default());
        };
        serde_json::from_slice(&bytes).map_err(|_| "本机凭据损坏，请清除后重新填写".into())
    }

    pub fn save(&self, data: &Credentials) -> Result<()> {
        let bytes = Zeroizing::new(serde_json::to_vec(data).map_err(|_| "无法编码本机凭据")?);
        platform::write(self.root, &self.account, &bytes)
    }

    pub fn forget(&self) -> Result<()> {
        platform::forget(self.root, &self.account)
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::{
        fs,
        io::{ErrorKind, Write},
        path::PathBuf,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };

    fn path(root: &Path, account: &str) -> PathBuf {
        root.join("sync-credentials")
            .join(format!("{account}.dpapi"))
    }

    fn protect(input: &[u8], account: &str, encrypt: bool) -> Result<Zeroizing<Vec<u8>>> {
        let data = CRYPT_INTEGER_BLOB {
            cbData: input.len().try_into().map_err(|_| "凭据过大")?,
            pbData: input.as_ptr().cast_mut(),
        };
        let entropy = CRYPT_INTEGER_BLOB {
            cbData: account.len() as u32,
            pbData: account.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // DPAPI reads both input buffers synchronously and allocates the output with LocalAlloc.
        unsafe {
            let ok = if encrypt {
                CryptProtectData(
                    &data,
                    null(),
                    &entropy,
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &data,
                    null_mut(),
                    &entropy,
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            };
            if ok == 0 {
                return Err("Windows 无法保护或解锁凭据，请检查当前系统账户".into());
            }
            if output.pbData.is_null() {
                return Err("Windows 返回的凭据为空".into());
            }
            let buffer = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
            let result = Zeroizing::new(buffer.to_vec());
            buffer.zeroize();
            LocalFree(output.pbData.cast());
            Ok(result)
        }
    }

    pub fn read(root: &Path, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        match fs::read(path(root, account)) {
            Ok(blob) => protect(&blob, account, false).map(Some),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(_) => Err("无法读取本机凭据".into()),
        }
    }

    pub fn write(root: &Path, account: &str, data: &[u8]) -> Result<()> {
        let encrypted = protect(data, account, true)?;
        let dir = root.join("sync-credentials");
        fs::create_dir_all(&dir).map_err(|_| "无法创建凭据目录")?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| "无法创建凭据文件")?;
        file.write_all(&encrypted)
            .and_then(|_| file.as_file().sync_all())
            .map_err(|_| "无法写入本机凭据")?;
        file.persist(path(root, account))
            .map_err(|_| "无法保存本机凭据")?;
        Ok(())
    }

    pub fn forget(root: &Path, account: &str) -> Result<()> {
        match fs::remove_file(path(root, account)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(_) => Err("无法清除本机凭据".into()),
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod platform {
    use super::*;

    fn entry(account: &str) -> Result<keyring::Entry> {
        keyring::Entry::new("com.wms.reqly.github-sync", account)
            .map_err(|_| "系统凭据服务不可用".into())
    }

    pub fn read(_: &Path, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        match entry(account)?.get_secret() {
            Ok(data) => Ok(Some(Zeroizing::new(data))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("无法读取系统凭据，请解锁系统钥匙串".into()),
        }
    }

    pub fn write(_: &Path, account: &str, data: &[u8]) -> Result<()> {
        entry(account)?
            .set_secret(data)
            .map_err(|_| "无法保存凭据，请解锁系统钥匙串".into())
    }

    pub fn forget(_: &Path, account: &str) -> Result<()> {
        match entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("无法清除系统凭据".into()),
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
mod platform {
    use super::*;
    pub fn read(_: &Path, _: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        Ok(None)
    }
    pub fn write(_: &Path, _: &str, _: &[u8]) -> Result<()> {
        Err("此系统不支持保存凭据".into())
    }
    pub fn forget(_: &Path, _: &str) -> Result<()> {
        Ok(())
    }
}
