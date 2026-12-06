//! Cache de mídia cifrado em repouso. A chave é derivada da chave SQLCipher
//! (já protegida pelo DPAPI); cada arquivo usa AES-256-GCM e nonce aleatório.

use aes_gcm::{
    aead::{Aead, AeadCore, KeyInit, OsRng},
    Aes256Gcm, Nonce,
};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const MAGIC: &[u8; 4] = b"RCM1";
const NONCE_LEN: usize = 12;

fn cache_key(media: &Path) -> Option<Zeroizing<[u8; 32]>> {
    let data_dir = media.parent()?;
    let db_key = crate::key::load_or_create(data_dir).ok()?;
    // A chave mestra já é aleatória de 256 bits; SHA-256 com rótulo de domínio
    // separa a chave de mídia da chave SQLCipher sem reutilizar o mesmo valor.
    let mut hash = Sha256::new();
    hash.update(b"rayclip/media-cache/aes-256-gcm/v1\0");
    hash.update(db_key.as_slice());
    Some(Zeroizing::new(hash.finalize().into()))
}

fn path(media: &Path, namespace: &str, id: &str) -> PathBuf {
    let mut hash = Sha256::new();
    hash.update(namespace.as_bytes());
    hash.update([0]);
    hash.update(id.as_bytes());
    let name = hash
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    media.join(namespace).join(format!("{name}.rcm"))
}

fn encrypt_bytes(key: &[u8; 32], namespace: &str, id: &str, plaintext: &[u8]) -> Option<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let encrypted = cipher
        .encrypt(
            &nonce,
            aes_gcm::aead::Payload {
                msg: plaintext,
                aad: &aad(namespace, id),
            },
        )
        .ok()?;
    let mut bytes = Vec::with_capacity(4 + NONCE_LEN + encrypted.len());
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(nonce.as_slice());
    bytes.extend_from_slice(&encrypted);
    Some(bytes)
}

fn decrypt_bytes(key: &[u8; 32], namespace: &str, id: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(MAGIC) || bytes.len() < 4 + NONCE_LEN + 16 {
        return None;
    }
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let nonce = Nonce::from_slice(&bytes[4..4 + NONCE_LEN]);
    cipher
        .decrypt(
            nonce,
            aes_gcm::aead::Payload {
                msg: &bytes[4 + NONCE_LEN..],
                aad: &aad(namespace, id),
            },
        )
        .ok()
}

fn aad(namespace: &str, id: &str) -> Vec<u8> {
    let mut out = b"rayclip-media-v1\0".to_vec();
    out.extend_from_slice(namespace.as_bytes());
    out.push(0);
    out.extend_from_slice(id.as_bytes());
    out
}

pub fn write(media: &Path, namespace: &str, id: &str, plaintext: &[u8]) -> bool {
    let Some(key) = cache_key(media) else {
        return false;
    };
    let Some(bytes) = encrypt_bytes(&key, namespace, id, plaintext) else {
        return false;
    };
    let target = path(media, namespace, id);
    let Some(parent) = target.parent() else {
        return false;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return false;
    }
    let temp = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        crate::update::replace_path_atomic(&temp, &target).map_err(std::io::Error::other)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.is_ok()
}

/// Lê o formato cifrado; se existir um cache antigo em claro, migra-o de forma
/// atômica e só então remove a cópia legada.
pub fn read(media: &Path, namespace: &str, id: &str, legacy: Option<&Path>) -> Option<Vec<u8>> {
    let target = path(media, namespace, id);
    if let Ok(bytes) = std::fs::read(&target) {
        if bytes.starts_with(MAGIC) {
            let key = cache_key(media)?;
            return decrypt_bytes(&key, namespace, id, &bytes);
        }
        // Arquivo desconhecido/corrompido: não o interpreta como conteúdo.
        return None;
    }
    let old = legacy?;
    let plaintext = std::fs::read(old).ok()?;
    if !write(media, namespace, id, &plaintext) {
        return None;
    }
    let _ = std::fs::remove_file(old);
    Some(plaintext)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_gcm_cifra_autentica_e_oculta_o_host() {
        let key = [0x42; 32];
        let plaintext = b"favicon bytes with a recognizable domain example.com";
        let encrypted = encrypt_bytes(&key, "fav", "example.com", plaintext).unwrap();
        assert!(encrypted.starts_with(MAGIC));
        assert!(!encrypted.windows(11).any(|w| w == b"example.com"));
        assert_eq!(
            decrypt_bytes(&key, "fav", "example.com", &encrypted).unwrap(),
            plaintext
        );
        assert!(decrypt_bytes(&key, "fav", "other.example", &encrypted).is_none());
        let mut tampered = encrypted;
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(decrypt_bytes(&key, "fav", "example.com", &tampered).is_none());
    }

    #[test]
    fn nome_do_cache_e_hash_sem_dominio() {
        let media = Path::new("C:/cache/media");
        let p = path(media, "fav", "hypetvbr.com");
        assert!(!p.to_string_lossy().contains("hypetvbr.com"));
        assert!(p.extension().is_some_and(|e| e == "rcm"));
    }
}
