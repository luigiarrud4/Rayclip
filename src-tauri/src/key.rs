//! Chave do banco.
//!
//! O SQLCipher recebe uma chave de 32 bytes; ela é guardada em `rayclip.key`
//! cifrada com DPAPI (`CryptProtectData`), então só o usuário do Windows que a
//! criou consegue abri-la — outro usuário da máquina (ou o arquivo copiado para
//! outro PC) não decifra nem a chave, muito menos o banco.
//!
//! **Política fail-closed (v0.1.26).** Não existe mais chave "de reserva":
//!
//! * sem `BCryptGenRandom`, não se inventa uma chave a partir de tempo e
//!   endereço de memória (isso não é CSPRNG e deixaria o banco previsível) —
//!   a função devolve `None` e o banco simplesmente não abre;
//! * sem DPAPI, não se grava a chave crua no arquivo: `None` também. É melhor
//!   o histórico não abrir do que abrir com a chave legível ao lado do banco;
//! * o app continua rodando (só em memória, `Store::degraded`), para o usuário
//!   ver a explicação em Configurações em vez de um app que não abre;
//! * uma chave **antiga** gravada sem DPAPI (builds pré-0.1.26) só é aceita se
//!   abrir o banco existente; a re-proteção não destrói a chave original em
//!   caso de falha.

use std::io::{self, Write};
use std::path::Path;
use std::ptr::null_mut;
use zeroize::{Zeroize, Zeroizing};

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, CryptProtectData, CryptUnprotectData, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

const KEY_FILE: &str = "rayclip.key";
const KEY_LEN: usize = 32;

/// Resultado de abrir/criar a chave: a chave, ou o motivo de não haver chave.
pub type Chave = Result<Zeroizing<Vec<u8>>, String>;

/// Carrega (ou cria) a chave do banco em `dir`.
///
/// `Err(motivo)` significa "não dá para abrir o banco com segurança" — o
/// chamador segue em memória e mostra o motivo na interface.
pub fn load_or_create(dir: &Path) -> Chave {
    let path = dir.join(KEY_FILE);
    if let Ok(blob) = std::fs::read(&path).map(Zeroizing::new) {
        if let Some(key) = unprotect(&blob).map(Zeroizing::new) {
            if key.len() == KEY_LEN {
                return Ok(key);
            }
            crate::log("key: rayclip.key abriu mas o tamanho nao e 32 bytes");
            return Err("the key file is damaged (wrong length)".into());
        }
        // Chave de uma build antiga gravada **sem** DPAPI (quando o DPAPI
        // falhava o código antigo escrevia os 32 bytes crus). Só aceita depois
        // que o SQLCipher autenticar o banco; depois re-protege sem perder a fonte.
        if blob.len() == KEY_LEN && legacy_key_opens_database(dir, &blob) {
            crate::log("key: chave antiga sem DPAPI - re-protegendo");
            match protect(&blob) {
                Some(stored) if replace_atomically(&path, &stored).is_ok() => {
                    hide_file(&path);
                    return Ok(Zeroizing::new(blob.to_vec()));
                }
                _ => {
                    return Err(
                        "the key file is stored without Windows protection and could not be re-protected"
                            .into(),
                    )
                }
            }
        }
        // Nunca sobrescreve uma chave existente: se o DPAPI não abrir (outro
        // usuário, perfil diferente, backup restaurado), o banco fica fechado
        // em vez de ser trocado por um novo — nada é perdido no disco.
        crate::log("key: nao foi possivel abrir rayclip.key (DPAPI) - banco nao sera aberto");
        if blob.len() == KEY_LEN {
            crate::log(
                "key: chave antiga de 32 bytes nao validou contra o banco; arquivo preservado",
            );
            return Err("the legacy key could not be validated against the existing database; the original key file was preserved".into());
        }
        return Err(
            "the key file belongs to another Windows user or profile (DPAPI could not open it)"
                .into(),
        );
    }

    // Arquivo novo: exige CSPRNG e DPAPI. Sem qualquer um dos dois, não grava.
    let Some(key) = random_bytes(KEY_LEN).map(Zeroizing::new) else {
        crate::log("key: BCryptGenRandom falhou - sem chave, banco nao sera criado");
        return Err("the system random number generator failed".into());
    };
    let Some(stored) = protect(&key) else {
        crate::log("key: DPAPI indisponivel - sem chave, banco nao sera criado");
        return Err("Windows DPAPI is not available for this user".into());
    };
    if let Err(e) = write_new(&path, &stored) {
        crate::log(&format!("key: falha ao gravar {e}"));
        return Err(format!("could not write the key file ({e})"));
    }
    hide_file(&path);
    Ok(key)
}

/// Só reconhece uma chave legada em claro quando ela autentica e abre o banco
/// SQLCipher existente. A validação não exige tabelas específicas: isso preserva
/// bancos antigos/incompletos que o bootstrap ainda pode reparar sem perder dados.
fn legacy_key_opens_database(dir: &Path, key: &[u8]) -> bool {
    let db_path = dir.join(crate::store::DB_FILE);
    let Ok(meta) = std::fs::metadata(&db_path) else {
        return false;
    };
    if !meta.is_file() || meta.len() == 0 {
        return false;
    }
    crate::sqlite::Db::open(&db_path, key).is_ok()
}

/// Cria um arquivo novo sem substituir um arquivo que apareceu em paralelo.
fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Substitui um arquivo existente via temporário no mesmo volume. Se qualquer
/// etapa falhar, o arquivo original permanece intacto.
fn replace_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let temp = parent.join(format!(".rayclip-key-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        crate::update::replace_path_atomic(&temp, path).map_err(io::Error::other)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

fn blob_of(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    }
}

fn take_blob(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    let bytes = if out.pbData.is_null() || out.cbData == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() }
    };
    if !out.pbData.is_null() {
        unsafe {
            // CryptUnprotectData devolve a chave em memória alocada pelo Windows.
            // Apaga a região original antes de liberar, além da cópia Zeroizing.
            std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize).zeroize();
            LocalFree(out.pbData as *mut std::ffi::c_void);
        }
    }
    bytes
}

fn protect(key: &[u8]) -> Option<Vec<u8>> {
    let input = blob_of(key);
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(take_blob(output))
}

fn unprotect(blob: &[u8]) -> Option<Vec<u8>> {
    if blob.len() < 16 {
        return None;
    }
    let input = blob_of(blob);
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(take_blob(output))
}

/// 32 bytes do CSPRNG do sistema. `None` quando a API falha — sem alternativa
/// "criativa": chave previsível não é chave.
fn random_bytes(n: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; n];
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            buf.as_mut_ptr(),
            n as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        buf.zeroize();
        return None;
    }
    Some(buf)
}

/// Deixa o arquivo da chave oculto (não é segurança, é higiene).
fn hide_file(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    unsafe {
        SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um blob que não é DPAPI e não tem 32 bytes nunca vira chave.
    #[test]
    fn blob_estranho_nao_vira_chave() {
        assert!(unprotect(b"curto").is_none());
        assert!(unprotect(&[0u8; 64]).is_none());
    }

    /// A chave gerada é aleatória de verdade (duas chamadas não coincidem).
    #[test]
    fn chave_nova_sai_do_csprng() {
        let a = random_bytes(KEY_LEN).expect("BCryptGenRandom no Windows");
        let b = random_bytes(KEY_LEN).expect("BCryptGenRandom no Windows");
        assert_eq!(a.len(), KEY_LEN);
        assert_ne!(a, b);
    }

    /// Chave crua antiga só é aceita quando abre o banco existente.
    #[test]
    fn chave_antiga_sem_dpapi_e_reprotegida() {
        let dir = std::env::temp_dir().join(format!("rayclip_key_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(KEY_FILE);
        let crua = random_bytes(KEY_LEN).unwrap();
        let db = crate::sqlite::Db::open(&dir.join(crate::store::DB_FILE), &crua).unwrap();
        // Mesmo um esquema antigo/incompleto deve ser autenticado sem exigir
        // tabelas específicas; o bootstrap cria o que estiver faltando.
        db.exec("CREATE TABLE entries(id TEXT);").unwrap();
        drop(db);
        std::fs::write(&path, &crua).unwrap();

        let chave = load_or_create(&dir).expect("deveria aceitar a chave antiga");
        assert_eq!(&*chave, &crua);

        let gravado = std::fs::read(&path).unwrap();
        assert_ne!(gravado, crua, "a chave crua deveria ter sido substituida");
        assert_eq!(
            unprotect(&gravado).unwrap(),
            crua,
            "DPAPI deveria abrir a nova"
        );
        let db = crate::sqlite::Db::open(&dir.join(crate::store::DB_FILE), &chave).unwrap();
        assert_eq!(
            db.query(
                "SELECT count(*) FROM sqlite_master WHERE name='entries'",
                &[]
            )
            .unwrap()[0][0]
                .int(),
            1
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Chave ilegível (outro usuário) não é sobrescrita nem substituída.
    #[test]
    fn chave_ilegivel_nao_e_sobrescrita() {
        let dir = std::env::temp_dir().join(format!("rayclip_key_bad_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(KEY_FILE);
        let lixo = vec![7u8; 64];
        std::fs::write(&path, &lixo).unwrap();

        assert!(load_or_create(&dir).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), lixo, "arquivo intacto");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chave_crua_sem_banco_nao_e_convertida_nem_descartada() {
        let dir = std::env::temp_dir().join(format!("rayclip_key_raw_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(KEY_FILE);
        let raw = random_bytes(KEY_LEN).unwrap();
        std::fs::write(&path, &raw).unwrap();

        assert!(load_or_create(&dir).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), raw);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chave_crua_incorreta_com_banco_preserva_arquivo_original() {
        let dir = std::env::temp_dir().join(format!("rayclip_key_wrong_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join(crate::store::DB_FILE);
        let correta = random_bytes(KEY_LEN).unwrap();
        let db = crate::sqlite::Db::open(&db_path, &correta).unwrap();
        db.exec("CREATE TABLE entries(id TEXT);").unwrap();
        drop(db);

        let incorreta = random_bytes(KEY_LEN).unwrap();
        let path = dir.join(KEY_FILE);
        std::fs::write(&path, &incorreta).unwrap();
        assert!(load_or_create(&dir).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), incorreta);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
