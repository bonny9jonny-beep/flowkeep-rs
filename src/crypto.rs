use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use rand::RngCore;
use zeroize::Zeroizing;

use crate::error::AppError;

const NONCE_LEN: usize = 12;

/// Формат результата: nonce (12 байт) || ciphertext || tag.
pub fn encrypt(master_key: &[u8; 32], plaintext: &str) -> Result<Vec<u8>, AppError> {
    let cipher = Aes256Gcm::new_from_slice(master_key).map_err(|_| AppError::Crypto)?;

    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);

    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext.as_bytes())
        .map_err(|_| AppError::Crypto)?;

    let mut out = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

pub fn decrypt(master_key: &[u8; 32], blob: &[u8]) -> Result<Zeroizing<String>, AppError> {
    if blob.len() <= NONCE_LEN {
        return Err(AppError::Crypto);
    }
    let (nonce_bytes, ciphertext) = blob.split_at(NONCE_LEN);
    let cipher = Aes256Gcm::new_from_slice(master_key).map_err(|_| AppError::Crypto)?;

    let plain = cipher
        .decrypt(Nonce::from_slice(nonce_bytes), ciphertext)
        .map_err(|_| AppError::Crypto)?;

    let text = String::from_utf8(plain).map_err(|_| AppError::Crypto)?;
    Ok(Zeroizing::new(text))
}
