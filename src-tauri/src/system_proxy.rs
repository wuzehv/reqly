#[cfg(target_os = "windows")]
mod platform {
    use std::{mem::size_of, ptr::null};
    use windows_sys::Win32::{Foundation::GlobalFree, Networking::WinInet::*};

    #[derive(Debug, Eq, PartialEq)]
    struct Settings {
        flags: u32,
        server: Vec<u16>,
        bypass: Vec<u16>,
        pac: Vec<u16>,
    }

    impl Settings {
        fn local(port: u16) -> Self {
            Self {
                flags: PROXY_TYPE_DIRECT | PROXY_TYPE_PROXY,
                server: format!("127.0.0.1:{port}").encode_utf16().collect(),
                bypass: Vec::new(),
                pac: Vec::new(),
            }
        }

        fn matches_proxy(&self, port: u16) -> bool {
            let requested = Self::local(port);
            self.server == requested.server
                && self.bypass.is_empty()
                && self.flags
                    & (PROXY_TYPE_PROXY | PROXY_TYPE_AUTO_PROXY_URL | PROXY_TYPE_AUTO_DETECT)
                    == PROXY_TYPE_PROXY
        }

        fn points_to(&self, port: u16) -> bool {
            if self.flags & PROXY_TYPE_PROXY == 0 {
                return false;
            }
            let server = String::from_utf16_lossy(&self.server);
            let local = |address: &str| {
                let address = address.trim();
                let url = if address.contains("://") {
                    address.to_owned()
                } else {
                    format!("http://{address}")
                };
                url::Url::parse(&url).is_ok_and(|url| {
                    url.scheme() == "http"
                        && url.port_or_known_default() == Some(port)
                        && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
                        && url.username().is_empty()
                        && url.password().is_none()
                        && url.path() == "/"
                        && url.query().is_none()
                        && url.fragment().is_none()
                })
            };
            if !server.contains('=') {
                return local(&server);
            }
            let mut http = false;
            let mut https = false;
            for part in server.split(';') {
                if let Some((kind, address)) = part.split_once('=') {
                    match kind.trim().to_ascii_lowercase().as_str() {
                        "http" => http = local(address),
                        "https" => https = local(address),
                        _ => {}
                    }
                }
            }
            http && https
        }
    }

    fn option_list(options: &mut [INTERNET_PER_CONN_OPTIONW]) -> INTERNET_PER_CONN_OPTION_LISTW {
        INTERNET_PER_CONN_OPTION_LISTW {
            dwSize: size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
            dwOptionCount: options.len() as u32,
            pOptions: options.as_mut_ptr(),
            ..Default::default()
        }
    }

    fn checked(result: i32) -> Result<(), String> {
        if result == 0 {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(())
        }
    }

    fn read_settings() -> Result<Settings, String> {
        let mut options = [
            INTERNET_PER_CONN_FLAGS,
            INTERNET_PER_CONN_PROXY_SERVER,
            INTERNET_PER_CONN_PROXY_BYPASS,
            INTERNET_PER_CONN_AUTOCONFIG_URL,
        ]
        .map(|dw_option| INTERNET_PER_CONN_OPTIONW {
            dwOption: dw_option,
            ..Default::default()
        });
        let mut list = option_list(&mut options);
        let mut size = list.dwSize;
        // A null connection name selects the current user's LAN proxy settings.
        let result = checked(unsafe {
            InternetQueryOptionW(
                null(),
                INTERNET_OPTION_PER_CONNECTION_OPTION,
                (&mut list as *mut INTERNET_PER_CONN_OPTION_LISTW).cast(),
                &mut size,
            )
        });
        let read_string = |index: usize| unsafe {
            let pointer = options[index].Value.pszValue;
            if pointer.is_null() {
                return Vec::new();
            }
            let len = (0..).find(|offset| *pointer.add(*offset) == 0).unwrap();
            let text = std::slice::from_raw_parts(pointer, len).to_vec();
            GlobalFree(pointer.cast());
            text
        };
        let server = read_string(1);
        let bypass = read_string(2);
        let pac = read_string(3);
        result?;
        Ok(Settings {
            flags: unsafe { options[0].Value.dwValue },
            server,
            bypass,
            pac,
        })
    }

    fn write_settings(value: &Settings) -> Result<(), String> {
        let string = |value: &[u16]| value.iter().copied().chain([0]).collect::<Vec<_>>();
        let mut server = string(&value.server);
        let mut bypass = string(&value.bypass);
        let mut pac = string(&value.pac);
        let mut options = [
            INTERNET_PER_CONN_OPTIONW {
                dwOption: INTERNET_PER_CONN_FLAGS,
                Value: INTERNET_PER_CONN_OPTIONW_0 {
                    dwValue: value.flags,
                },
            },
            INTERNET_PER_CONN_OPTIONW {
                dwOption: INTERNET_PER_CONN_PROXY_SERVER,
                Value: INTERNET_PER_CONN_OPTIONW_0 {
                    pszValue: server.as_mut_ptr(),
                },
            },
            INTERNET_PER_CONN_OPTIONW {
                dwOption: INTERNET_PER_CONN_PROXY_BYPASS,
                Value: INTERNET_PER_CONN_OPTIONW_0 {
                    pszValue: bypass.as_mut_ptr(),
                },
            },
            INTERNET_PER_CONN_OPTIONW {
                dwOption: INTERNET_PER_CONN_AUTOCONFIG_URL,
                Value: INTERNET_PER_CONN_OPTIONW_0 {
                    pszValue: pac.as_mut_ptr(),
                },
            },
        ];
        let list = option_list(&mut options);
        unsafe {
            checked(InternetSetOptionW(
                null(),
                INTERNET_OPTION_PER_CONNECTION_OPTION,
                (&list as *const INTERNET_PER_CONN_OPTION_LISTW).cast(),
                list.dwSize,
            ))?;
            checked(InternetSetOptionW(
                null(),
                INTERNET_OPTION_PROXY_SETTINGS_CHANGED,
                null(),
                0,
            ))?;
            checked(InternetSetOptionW(
                null(),
                INTERNET_OPTION_SETTINGS_CHANGED,
                null(),
                0,
            ))?;
            checked(InternetSetOptionW(
                null(),
                INTERNET_OPTION_REFRESH,
                null(),
                0,
            ))?;
        }
        Ok(())
    }

    pub fn enabled(port: u16) -> Result<bool, String> {
        Ok(read_settings()?.points_to(port))
    }

    pub fn enable(port: u16) -> Result<(), String> {
        write_settings(&Settings::local(port))?;
        if !read_settings()?.matches_proxy(port) {
            return Err("Windows 系统代理未指向当前监听端口".into());
        }
        Ok(())
    }

    pub fn clear(port: u16) -> Result<(), String> {
        if !enabled(port)? {
            return Ok(());
        }
        let direct = Settings {
            flags: PROXY_TYPE_DIRECT,
            server: vec![],
            bypass: vec![],
            pac: vec![],
        };
        write_settings(&direct)?;
        if read_settings()?.flags
            & (PROXY_TYPE_PROXY | PROXY_TYPE_AUTO_PROXY_URL | PROXY_TYPE_AUTO_DETECT)
            != 0
        {
            return Err("Windows 系统代理未关闭".into());
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn reads_windows_proxy_settings_and_recognizes_owned_port() {
            read_settings().unwrap();
            assert!(Settings::local(8888).matches_proxy(8888));
            assert!(!Settings::local(8889).matches_proxy(8888));
            let mut settings = Settings::local(8888);
            settings.server = "http=localhost:8888;https=127.0.0.1:8888"
                .encode_utf16()
                .collect();
            settings.bypass = "<local>".encode_utf16().collect();
            assert!(settings.points_to(8888));
            assert!(!settings.points_to(8889));
            settings.server = "192.0.2.1:8888".encode_utf16().collect();
            assert!(!settings.points_to(8888));
            settings.server = "127.0.0.1:8888".encode_utf16().collect();
            settings.flags = PROXY_TYPE_DIRECT;
            assert!(!settings.points_to(8888));
        }
    }
}

#[cfg(target_os = "windows")]
pub use platform::{clear, enable, enabled};

pub const SUPPORTED: bool = cfg!(target_os = "windows");

#[cfg(not(target_os = "windows"))]
pub fn enable(_: u16) -> Result<(), String> {
    Err("此平台暂不支持设置系统代理".into())
}

#[cfg(not(target_os = "windows"))]
pub fn enabled(_: u16) -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(target_os = "windows"))]
pub fn clear(_: u16) -> Result<(), String> {
    Ok(())
}
