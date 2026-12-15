use super::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{
    aead, digest,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Serialize, de::DeserializeOwned};
use zeroize::Zeroizing;

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "无法生成加密参数")?;
    Ok(bytes)
}

pub fn hash(value: &impl Serialize) -> Result<String> {
    let mut value = serde_json::to_value(value).map_err(|e| e.to_string())?;
    value.sort_all_objects();
    let bytes = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
    Ok(STANDARD.encode(digest::digest(&digest::SHA256, &bytes)))
}

// This is the object ID used by Git. Authentication is provided by AES-GCM.
pub fn blob_id(content: &str) -> String {
    let mut ctx = digest::Context::new(&digest::SHA1_FOR_LEGACY_USE_ONLY);
    ctx.update(format!("blob {}\0", content.len()).as_bytes());
    ctx.update(content.as_bytes());
    ctx.finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn seal(key: &aead::LessSafeKey, path: &str, data: &impl Serialize) -> Result<String> {
    let nonce = random()?;
    let mut bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
    key.seal_in_place_append_tag(
        aead::Nonce::assume_unique_for_key(nonce),
        aead::Aad::from(path),
        &mut bytes,
    )
    .map_err(|_| "同步加密失败")?;
    Ok(format!(
        "{}.{}",
        STANDARD.encode(nonce),
        STANDARD.encode(bytes)
    ))
}

pub fn open<T: DeserializeOwned>(key: &aead::LessSafeKey, path: &str, text: &str) -> Result<T> {
    let (nonce, data) = text.split_once('.').ok_or("同步文件格式无效")?;
    let nonce = STANDARD.decode(nonce).map_err(|_| "同步文件头无效")?;
    let mut bytes = Zeroizing::new(STANDARD.decode(data).map_err(|_| "同步文件编码无效")?);
    let plain = key
        .open_in_place(
            aead::Nonce::try_assume_unique_for_key(&nonce).map_err(|_| "同步文件头无效")?,
            aead::Aad::from(path),
            &mut bytes,
        )
        .map_err(|_| "同步密码错误或远程数据已损坏")?;
    serde_json::from_slice(plain).map_err(|_| "同步文件数据格式无效".into())
}
