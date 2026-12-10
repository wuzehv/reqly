#[cfg(target_os = "macos")]
use std::process::Command;
#[cfg(any(target_os = "windows", target_os = "macos"))]
use {
    ring::digest,
    std::io::Write,
    tokio_rustls::rustls::pki_types::{CertificateDer, pem::PemObject},
};

#[cfg(target_os = "windows")]
pub const STORE: Option<&str> = Some("本地计算机 · 受信任的根证书颁发机构");
#[cfg(target_os = "macos")]
pub const STORE: Option<&str> = Some("系统钥匙串");
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub const STORE: Option<&str> = None;

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn certificate_der(certificate: &str) -> Result<CertificateDer<'static>, String> {
    CertificateDer::from_pem_slice(certificate.as_bytes())
        .map_err(|error| format!("读取本地根证书失败：{error}"))
}

#[cfg(target_os = "macos")]
fn fingerprint(algorithm: &'static digest::Algorithm, der: &[u8]) -> String {
    digest::digest(algorithm, der)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect()
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn certificate_file(der: &[u8]) -> Result<tempfile::NamedTempFile, String> {
    let mut file = tempfile::Builder::new()
        .prefix("reqly-debug-ca-")
        .suffix(".cer")
        .tempfile()
        .map_err(|error| error.to_string())?;
    file.write_all(der).map_err(|error| error.to_string())?;
    Ok(file)
}

#[cfg(target_os = "windows")]
mod windows {
    use std::{
        ffi::{OsStr, OsString},
        io,
        mem::size_of,
        os::windows::ffi::OsStrExt,
        path::PathBuf,
        ptr::null,
    };
    use windows_sys::{
        Win32::{
            Foundation::{
                CRYPT_E_NOT_FOUND, CloseHandle, E_ACCESSDENIED, ERROR_ACCESS_DENIED,
                ERROR_CANCELLED, ERROR_PRIVILEGE_NOT_HELD, WAIT_OBJECT_0,
            },
            Security::Cryptography::*,
            System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
            UI::{
                Shell::{
                    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
                },
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
        core::w,
    };

    pub(super) struct Store(HCERTSTORE);

    impl Drop for Store {
        fn drop(&mut self) {
            unsafe {
                CertCloseStore(self.0, 0);
            }
        }
    }

    impl Store {
        pub(super) fn machine_root(read_only: bool) -> io::Result<Self> {
            let mut flags = CERT_SYSTEM_STORE_LOCAL_MACHINE | CERT_STORE_OPEN_EXISTING_FLAG;
            if read_only {
                flags |= CERT_STORE_READONLY_FLAG;
            }
            let handle =
                unsafe { CertOpenStore(CERT_STORE_PROV_SYSTEM_W, 0, 0, flags, w!("Root").cast()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(handle))
        }

        pub(super) fn contains(&self, der: &[u8]) -> io::Result<bool> {
            let mut sha1 = super::digest::digest(&super::digest::SHA1_FOR_LEGACY_USE_ONLY, der)
                .as_ref()
                .to_vec();
            let hash = CRYPT_INTEGER_BLOB {
                cbData: sha1.len() as u32,
                pbData: sha1.as_mut_ptr(),
            };
            let found = unsafe {
                CertFindCertificateInStore(
                    self.0,
                    X509_ASN_ENCODING,
                    0,
                    CERT_FIND_SHA1_HASH,
                    (&hash as *const CRYPT_INTEGER_BLOB).cast(),
                    null(),
                )
            };
            if found.is_null() {
                let error = io::Error::last_os_error();
                return if error.raw_os_error() == Some(CRYPT_E_NOT_FOUND) {
                    Ok(false)
                } else {
                    Err(error)
                };
            }
            let exact = unsafe {
                let context = &*found;
                let exact = std::slice::from_raw_parts(
                    context.pbCertEncoded,
                    context.cbCertEncoded as usize,
                ) == der;
                CertFreeCertificateContext(found);
                exact
            };
            Ok(exact)
        }

        pub(super) fn add(&self, der: &[u8]) -> io::Result<()> {
            let ok = unsafe {
                CertAddEncodedCertificateToStore(
                    self.0,
                    X509_ASN_ENCODING,
                    der.as_ptr(),
                    der.len() as u32,
                    CERT_STORE_ADD_USE_EXISTING,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        }

        #[cfg(test)]
        pub(super) fn memory() -> Self {
            let handle = unsafe { CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, null()) };
            assert!(!handle.is_null());
            Self(handle)
        }
    }

    pub(super) fn install(der: &[u8]) -> Result<(), String> {
        match Store::machine_root(false).and_then(|store| store.add(der)) {
            Ok(()) => return Ok(()),
            Err(error)
                if error.raw_os_error().is_some_and(|code| {
                    code == ERROR_ACCESS_DENIED as i32
                        || code == E_ACCESSDENIED
                        || code == ERROR_PRIVILEGE_NOT_HELD as i32
                }) => {}
            Err(error) => return Err(format!("写入 Windows 本地计算机根证书存储失败：{error}")),
        }
        let file = super::certificate_file(der)?.into_temp_path();
        let certutil = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .ok_or("找不到 Windows 系统目录")?
            .join("System32")
            .join("certutil.exe");
        let mut arguments = OsString::from("-f -addstore Root \"");
        arguments.push(file.as_os_str());
        arguments.push("\"");
        let wide = |text: &OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
        let program = wide(certutil.as_os_str());
        let arguments = wide(&arguments);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: w!("runas"),
            lpFile: program.as_ptr(),
            lpParameters: arguments.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        let launched = unsafe { ShellExecuteExW(&mut info) };
        if launched == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_CANCELLED as i32) {
                return Err("已取消 Windows 管理员授权".into());
            }
            return Err(format!("启动 Windows 根证书安装失败：{error}"));
        }
        if info.hProcess.is_null() {
            return Err("Windows 未返回证书安装进程".into());
        }
        let mut code = 0;
        let result = unsafe {
            let ok = WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0
                && GetExitCodeProcess(info.hProcess, &mut code) != 0;
            let result = if ok {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            };
            CloseHandle(info.hProcess);
            result
        };
        result.map_err(|error| format!("读取 Windows 根证书安装结果失败：{error}"))?;
        if code != 0 {
            return Err(format!(
                "Windows 根证书安装失败（0x{code:08X}）：{}",
                io::Error::from_raw_os_error(code as i32)
            ));
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub fn installed(certificate: &str) -> Result<bool, String> {
    let der = certificate_der(certificate)?;
    windows::Store::machine_root(true)
        .and_then(|store| store.contains(der.as_ref()))
        .map_err(|error| format!("检查 Windows 本地计算机根证书存储失败：{error}"))
}

#[cfg(target_os = "windows")]
fn install_in_store(der: &[u8]) -> Result<(), String> {
    windows::install(der)
}

#[cfg(target_os = "macos")]
const SYSTEM_KEYCHAIN: &str = "/Library/Keychains/System.keychain";

#[cfg(target_os = "macos")]
pub fn installed(certificate: &str) -> Result<bool, String> {
    let der = certificate_der(certificate)?;
    let sha256 = fingerprint(&digest::SHA256, der.as_ref());
    let output = Command::new("/usr/bin/security")
        .args([
            "find-certificate",
            "-a",
            "-Z",
            "-c",
            "Reqly Local Debug CA",
            SYSTEM_KEYCHAIN,
        ])
        .env("LC_ALL", "C")
        .output()
        .map_err(|error| error.to_string())?;
    // Check the exact certificate in the system keychain, then verify system trust.
    let found = String::from_utf8_lossy(&output.stdout).lines().any(|line| {
        line.trim()
            .strip_prefix("SHA-256 hash:")
            .is_some_and(|hash| hash.trim().eq_ignore_ascii_case(&sha256))
    });
    if !found {
        return Ok(false);
    }
    let file = certificate_file(der.as_ref())?;
    let status = Command::new("/usr/bin/security")
        .args(["verify-cert", "-p", "basic", "-c"])
        .arg(file.path())
        .output()
        .map_err(|error| error.to_string())?
        .status;
    Ok(status.success())
}

#[cfg(target_os = "macos")]
fn install_in_store(der: &[u8]) -> Result<(), String> {
    let file = certificate_file(der)?;
    let script = format!(
        "on run argv\n\
         do shell script \"/usr/bin/security add-trusted-cert -d -r trustRoot -k {SYSTEM_KEYCHAIN} \" & quoted form of item 1 of argv with administrator privileges\n\
         end run"
    );
    let output = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .arg(file.path())
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "系统钥匙串安装失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn install(certificate: &str) -> Result<(), String> {
    if !installed(certificate)? {
        let der = certificate_der(certificate)?;
        install_in_store(der.as_ref())?;
        if !installed(certificate)? {
            return Err("系统未信任本地根证书，安装未完成".into());
        }
    }
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn installed(_certificate: &str) -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn install(_certificate: &str) -> Result<(), String> {
    Err("此系统暂不支持从 Reqly 安装根证书".into())
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn a_new_certificate_is_absent_from_windows_machine_root() {
        let ca = crate::debug_proxy_server::CertificateAuthority::generate().unwrap();
        assert!(!installed(&ca.certificate).unwrap());
    }

    #[test]
    fn windows_cryptoapi_imports_and_matches_the_exact_certificate() {
        let ca = crate::debug_proxy_server::CertificateAuthority::generate().unwrap();
        let other = crate::debug_proxy_server::CertificateAuthority::generate().unwrap();
        let ca = certificate_der(&ca.certificate).unwrap();
        let other = certificate_der(&other.certificate).unwrap();
        let store = windows::Store::memory();
        assert!(!store.contains(ca.as_ref()).unwrap());
        store.add(ca.as_ref()).unwrap();
        store.add(ca.as_ref()).unwrap();
        assert!(store.contains(ca.as_ref()).unwrap());
        assert!(!store.contains(other.as_ref()).unwrap());
    }
}
