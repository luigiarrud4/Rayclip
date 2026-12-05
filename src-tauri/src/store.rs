//! Histórico em banco SQLCipher (`rayclip.db`), com as imagens em BLOB.
//!
//! Nada do clipboard fica em arquivo aberto: texto, HTML/RTF e as imagens
//! (bytes PNG originais) vão para o banco cifrado. O `store.json` e a pasta
//! `images/` do formato antigo são migrados na primeira abertura e apagados.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::sqlite::{Db, Val};

pub const MAX_ENTRIES: usize = 300;
pub const DB_FILE: &str = "rayclip.db";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// `Default` existe para os testes montarem uma entrada mínima sem listar
// vinte campos; nada em produção usa entrada "vazia".
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    /// text | link | email | color | image | file | files
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
    /// Imagem guardada no banco (servida por `http://rayclip.localhost/img/<id>`).
    #[serde(default)]
    pub has_image: bool,
    #[serde(default)]
    pub image_width: Option<u32>,
    #[serde(default)]
    pub image_height: Option<u32>,
    #[serde(default)]
    pub source: Option<String>,
    /// PNG do ícone do app de origem (arquivo em `icons/`, não é conteúdo).
    #[serde(default)]
    pub source_icon: Option<String>,
    /// Texto reconhecido por OCR (apenas imagens).
    #[serde(default)]
    pub ocr_text: Option<String>,
    /// Miniatura (poster do GIF, capa de PDF/vídeo) guardada no banco.
    #[serde(default)]
    pub has_thumb: bool,
    /// A imagem é um GIF animado (precisa ser colado/salvo como GIF).
    #[serde(default)]
    pub gif: bool,
    /// Metadados do site quando a entrada é um link (título, favicon, capa).
    #[serde(default)]
    pub link: Option<crate::linkmeta::LinkMeta>,
    /// Formatos ricos originais (para colar como o Raycast: "every original format").
    #[serde(default)]
    pub html: Option<String>,
    #[serde(default)]
    pub rtf: Option<String>,
    #[serde(default)]
    pub size_bytes: u64,
    pub created_at: i64,
    #[serde(default)]
    pub pinned: bool,
    /// Posição dentro do grupo "Fixados" (0 = topo). O usuário reordena com
    /// "Move Up/Down in Pinned", como no Raycast.
    #[serde(default)]
    pub pin_order: i64,
    /// Content fingerprint used to drop consecutive duplicates.
    #[serde(default)]
    pub hash: String,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS entries (
  id           TEXT PRIMARY KEY,
  kind         TEXT NOT NULL,
  title        TEXT NOT NULL,
  text         TEXT,
  paths        TEXT NOT NULL DEFAULT '[]',
  has_image    INTEGER NOT NULL DEFAULT 0,
  image_w      INTEGER,
  image_h      INTEGER,
  source       TEXT,
  source_icon  TEXT,
  ocr_text     TEXT,
  has_thumb    INTEGER NOT NULL DEFAULT 0,
  gif          INTEGER NOT NULL DEFAULT 0,
  link         TEXT,
  html         TEXT,
  rtf          TEXT,
  size_bytes   INTEGER NOT NULL DEFAULT 0,
  created_at   INTEGER NOT NULL,
  pinned       INTEGER NOT NULL DEFAULT 0,
  pin_order    INTEGER NOT NULL DEFAULT 0,
  hash         TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS entries_created ON entries(created_at DESC);
CREATE INDEX IF NOT EXISTS entries_hash ON entries(hash);
CREATE TABLE IF NOT EXISTS blobs (
  id    TEXT NOT NULL,
  kind  TEXT NOT NULL,
  bytes BLOB NOT NULL,
  PRIMARY KEY (id, kind)
);
CREATE TABLE IF NOT EXISTS meta (
  k TEXT PRIMARY KEY,
  v TEXT
);
";

const UPSERT: &str = "
INSERT INTO entries (id, kind, title, text, paths, has_image, image_w, image_h,
                     source, source_icon, ocr_text, has_thumb, gif, link, html, rtf,
                     size_bytes, created_at, pinned, pin_order, hash)
VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)
ON CONFLICT(id) DO UPDATE SET
  kind=excluded.kind, title=excluded.title, text=excluded.text,
  paths=excluded.paths, has_image=excluded.has_image, image_w=excluded.image_w,
  image_h=excluded.image_h, source=excluded.source,
  source_icon=excluded.source_icon, ocr_text=excluded.ocr_text,
  has_thumb=excluded.has_thumb, gif=excluded.gif, link=excluded.link, html=excluded.html,
  rtf=excluded.rtf, size_bytes=excluded.size_bytes,
  created_at=excluded.created_at, pinned=excluded.pinned,
  pin_order=excluded.pin_order, hash=excluded.hash";

#[derive(Default)]
pub struct Store {
    pub entries: Vec<Entry>,
    /// Clipboard sequence number we produced ourselves (do not re-capture).
    pub ignore_sequence: u32,
    pub dir: PathBuf,
    /// Limite configurável de entradas (vem das configurações).
    pub max_entries: usize,
    db: Option<Db>,
    /// `true` se o banco abriu de verdade (sem ele nada é persistido).
    pub encrypted: bool,
    /// `true` quando o banco não abriu ou a leitura falhou: neste estado o
    /// histórico em memória está **incompleto**, então `save()` nunca apaga
    /// linhas do banco — senão uma falha de leitura zeraria o histórico.
    pub degraded: bool,
    /// Motivo pelo qual a chave/banco não abriu (aparece na interface).
    pub key_error: Option<String>,
}

impl Store {
    pub fn load(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        // Imagens cifradas precisam ser materializadas em claro para CF_HDROP.
        // Uma queda abrupta pode deixar esses arquivos em `drag/`; remova os
        // antigos na próxima abertura, mas preserve arquivos recentes para não
        // interromper outra instância que ainda esteja concluindo um drop.
        cleanup_drag_files_older_than(&dir, std::time::Duration::from_secs(24 * 60 * 60));
        // Fail-closed: sem chave segura (CSPRNG + DPAPI) o banco não abre. O app
        // continua em memória e o motivo aparece em Configurações.
        let chave = crate::key::load_or_create(&dir);
        let mut entries_ok: Vec<Entry> = Vec::new();
        let db_path = dir.join(DB_FILE);
        let mut chave_erro: Option<String> = None;
        let mut schema_error: Option<String> = None;
        let db = match chave {
            Ok(key) => match Db::open(&db_path, &key) {
                Ok(db) => {
                    if let Err(e) = db.exec(SCHEMA) {
                        crate::log(&format!("db: schema falhou: {e}"));
                        schema_error = Some(e);
                    }
                    // Banco de versão anterior: a coluna de ordem dos fixados entra
                    // depois. `ALTER TABLE` falha com "duplicate column" quando ela
                    // já existe e isso é esperado (por isso o erro é ignorado).
                    if let Err(e) = db.exec(
                        "ALTER TABLE entries ADD COLUMN pin_order INTEGER NOT NULL DEFAULT 0;",
                    ) {
                        if !e.to_ascii_lowercase().contains("duplicate column") {
                            crate::log(&format!("db: migracao pin_order falhou: {e}"));
                            schema_error.get_or_insert(e);
                        }
                    }
                    // CREATE TABLE IF NOT EXISTS não corrige uma tabela `blobs`
                    // preexistente com colunas erradas. Valide o contrato mínimo
                    // antes de declarar o histórico pronto para receber gravações.
                    if let Err(e) = db.query("SELECT id, kind, bytes FROM blobs LIMIT 0", &[]) {
                        crate::log(&format!("db: schema blobs invalido: {e}"));
                        schema_error.get_or_insert(e);
                    }
                    // `secure_delete` zera o conteúdo apagado (sem "lixo" recuperável).
                    for pragma in [
                        "PRAGMA secure_delete = ON;",
                        "PRAGMA journal_mode = DELETE;",
                        // O banco usa journal DELETE (não WAL). Nesse modo,
                        // NORMAL pode perder consistência após queda de energia;
                        // FULL preserva commits confirmados e é a escolha segura
                        // para o histórico pessoal do usuário.
                        "PRAGMA synchronous = FULL;",
                    ] {
                        if let Err(e) = db.exec(pragma) {
                            crate::log(&format!("db: {pragma} falhou: {e}"));
                        }
                    }
                    Some(db)
                }
                Err(e) => {
                    crate::log(&format!("db: nao abriu ({e}) - seguindo so em memoria"));
                    None
                }
            },
            Err(motivo) => {
                crate::log(&format!("db: sem chave ({motivo}) - somente memoria"));
                chave_erro = Some(motivo);
                None
            }
        };
        // Sem banco ou com leitura falhando, marcamos "degradado": nada de
        // reconciliar (reconciliar apagaria tudo o que não veio na leitura).
        let mut degraded = match db.as_ref() {
            None => true,
            Some(d) => match read_all_checked(d) {
                Ok(v) => {
                    entries_ok = v;
                    false
                }
                Err(e) => {
                    crate::log(&format!("db: leitura falhou ({e}) - modo degradado"));
                    true
                }
            },
        };
        if let Some(error) = schema_error {
            degraded = true;
            crate::log(&format!(
                "db: schema incompleto; modo de recuperacao ativado ({error})"
            ));
        }
        let mut entries = entries_ok;
        if entries.is_empty() && !degraded {
            if let Some(db) = db.as_ref() {
                let had_json = dir.join("store.json").exists();
                if had_json {
                    match migrate_legacy(db, &dir) {
                        Ok(()) => match read_all_checked(db) {
                            Ok(migrated) => entries = migrated,
                            Err(e) => {
                                degraded = true;
                                crate::log(&format!(
                                    "db: leitura apos migracao falhou; historico preservado ({e})"
                                ));
                            }
                        },
                        Err(e) => {
                            degraded = true;
                            crate::log(&format!(
                                "db: migracao antiga falhou; fonte preservada ({e})"
                            ));
                        }
                    }
                }
            }
        }
        // A migração confirma o SQLCipher antes de apagar a fonte em claro.
        // Se o processo cair entre esses dois passos, o DB já estará populado e
        // o bloco acima não será executado novamente. Esta limpeza idempotente
        // reconhece esse estado e só remove fontes cuja cópia cifrada foi
        // comprovadamente persistida.
        if !degraded {
            if let Some(db) = db.as_ref() {
                cleanup_legacy_sources_if_migrated(db, &dir, &entries);
            }
        }
        crate::log(&format!(
            "db: {} entradas (cifrado={}) em {}",
            entries.len(),
            db.is_some(),
            db_path.display()
        ));
        Store {
            entries,
            ignore_sequence: 0,
            dir,
            max_entries: MAX_ENTRIES,
            encrypted: db.is_some(),
            degraded,
            db,
            key_error: chave_erro,
        }
    }

    /// Handle clonável do banco (usado pela importação em lote).
    pub fn db(&self) -> Option<Db> {
        self.db.clone()
    }

    /// Caminho do arquivo do banco (para medir o tamanho antes/depois do VACUUM).
    pub fn db_file(&self) -> PathBuf {
        self.dir.join(DB_FILE)
    }

    /// Pasta de mídia derivada (favicon, capa de link, ícone de app). Não é
    /// conteúdo do clipboard — o conteúdo fica no banco.
    pub fn media_dir(&self) -> PathBuf {
        let d = self.dir.join("media");
        let _ = std::fs::create_dir_all(&d);
        d
    }

    pub fn set_max_entries(&mut self, n: usize) {
        self.max_entries = n.max(50);
        self.trim();
    }

    /// Remove entradas mais antigas que `days` (0 = não mexe). Preserva fixadas.
    pub fn purge_older_than(&mut self, days: u32) -> usize {
        if days == 0 {
            return 0;
        }
        let cutoff = now_ms() - (days as i64) * 86_400_000;
        let dropped: Vec<String> = self
            .entries
            .iter()
            .filter(|e| !e.pinned && e.created_at < cutoff)
            .map(|e| e.id.clone())
            .collect();
        match self.try_remove_many(&dropped) {
            Ok(removed) => removed,
            Err(error) => {
                crate::log(&format!("db: purge por idade falhou: {error}"));
                0
            }
        }
    }

    fn trim(&mut self) {
        let excess = self.entries.len().saturating_sub(self.max_entries.max(50));
        if excess == 0 {
            return;
        }
        let remove: Vec<String> = self
            .entries
            .iter()
            .rev()
            .filter(|entry| !entry.pinned)
            .take(excess)
            .map(|entry| entry.id.clone())
            .collect();
        if let Err(error) = self.try_remove_many(&remove) {
            crate::log(&format!("db: limite do historico nao aplicado: {error}"));
        }
    }

    /// Insere ou atualiza uma entrada duplicada. Retorna o ID efetivamente
    /// armazenado e se o conteúdo já existia; callers usam o ID para gravar blobs.
    pub fn add(&mut self, entry: Entry) -> (String, bool) {
        match self.try_add(entry.clone()) {
            Ok(result) => result,
            Err(error) => {
                crate::log(&format!("db: add {} falhou: {error}", entry.id));
                self.add_memory_only(entry)
            }
        }
    }

    /// Igual a `add`, mas só publica a mudança em memória depois de confirmar
    /// o UPSERT. Importação e captura usam esta variante para não anunciarem
    /// conteúdo que o banco recusou gravar.
    pub fn try_add(&mut self, entry: Entry) -> Result<(String, bool), String> {
        let mut entry = entry;
        // Hash vazio é legado/ausência de fingerprint, nunca uma identidade:
        // comparar hashes vazios faria conteúdos distintos colapsarem.
        if !entry.hash.is_empty() {
            // Drop exact duplicates already present anywhere in history.
            if let Some(pos) = self
                .entries
                .iter()
                .position(|e| !e.hash.is_empty() && e.hash == entry.hash)
            {
                let old = self.entries[pos].clone();
                // Mesmo conteúdo recopiado: **mantém o id** (bump para o topo sem
                // recriar a linha). Assim o pin, o OCR, os metadados do link e as
                // mídias continuam válidos e as URLs /img/<id> não mudam.
                entry.id = old.id;
                entry.pinned = old.pinned;
                // Recopiado continua na mesma posição dentro dos fixados.
                entry.pin_order = old.pin_order;
                // Recopiado: mantém o que já foi indexado (OCR, metadados do link).
                if entry.link.is_none() {
                    entry.link = old.link;
                }
                if entry.ocr_text.is_none() {
                    entry.ocr_text = old.ocr_text;
                }
                if entry.html.is_none() {
                    entry.html = old.html;
                }
                if entry.rtf.is_none() {
                    entry.rtf = old.rtf;
                }
                // Os blobs já estão gravados sob este id — não há nada a copiar.
                entry.has_image = entry.has_image || old.has_image;
                entry.has_thumb = entry.has_thumb || old.has_thumb;
                if let Some(db) = self.db.as_ref() {
                    Self::upsert_checked(db, &entry)?;
                }
                self.entries.remove(pos);
                self.entries.insert(0, entry.clone());
                // Não apaga a linha antiga: é a mesma (mesmo id), já regravada acima.
                let id = entry.id.clone();
                self.trim();
                return Ok((id, true));
            }
        }
        if let Some(db) = self.db.as_ref() {
            Self::upsert_checked(db, &entry)?;
        }
        self.entries.insert(0, entry.clone());
        // Trim unpinned overflow.
        self.trim();
        Ok((entry.id, false))
    }

    fn add_memory_only(&mut self, mut entry: Entry) -> (String, bool) {
        if !entry.hash.is_empty() {
            if let Some(pos) = self
                .entries
                .iter()
                .position(|e| !e.hash.is_empty() && e.hash == entry.hash)
            {
                let old = self.entries.remove(pos);
                entry.id = old.id;
                entry.pinned = old.pinned;
                entry.pin_order = old.pin_order;
                if entry.link.is_none() {
                    entry.link = old.link;
                }
                if entry.ocr_text.is_none() {
                    entry.ocr_text = old.ocr_text;
                }
                if entry.html.is_none() {
                    entry.html = old.html;
                }
                if entry.rtf.is_none() {
                    entry.rtf = old.rtf;
                }
                entry.has_image |= old.has_image;
                entry.has_thumb |= old.has_thumb;
                self.entries.insert(0, entry.clone());
                let id = entry.id.clone();
                self.trim();
                return (id, true);
            }
        }
        let id = entry.id.clone();
        self.entries.insert(0, entry);
        self.trim();
        (id, false)
    }

    /// Fixa/desfixa uma entrada. Quem é fixado agora vai para o **topo** do
    /// grupo fixado (ordem 0), como no Raycast.
    pub fn toggle_pin(&mut self, id: &str) -> Result<Option<bool>, String> {
        let Some(now_pinned) = self.entries.iter().find(|e| e.id == id).map(|e| !e.pinned) else {
            return Ok(None);
        };
        self.set_pinned_many(&[id.to_string()], now_pinned)?;
        Ok(Some(now_pinned))
    }

    /// Fixa ou desafixa várias entradas de uma vez. Novas entradas fixadas
    /// entram no topo na mesma ordem em que foram selecionadas.
    pub fn set_pinned_many(&mut self, ids: &[String], pinned: bool) -> Result<(), String> {
        let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let mut updates: HashMap<String, Entry> = HashMap::new();
        for entry in &self.entries {
            if wanted.contains(entry.id.as_str()) && entry.pinned != pinned {
                let mut updated = entry.clone();
                updated.pinned = pinned;
                updated.pin_order = if pinned { i64::MIN } else { 0 };
                updates.insert(updated.id.clone(), updated);
            }
        }

        let mut order = Vec::new();
        if pinned {
            let mut seen: HashSet<String> = HashSet::new();
            for id in ids {
                let is_pinned = updates
                    .get(id)
                    .map(|e| e.pinned)
                    .or_else(|| self.entries.iter().find(|e| e.id == *id).map(|e| e.pinned))
                    .unwrap_or(false);
                if is_pinned && seen.insert(id.clone()) {
                    order.push(id.clone());
                }
            }
            order.extend(
                self.pinned_ids()
                    .into_iter()
                    .filter(|id| !wanted.contains(id.as_str()) && seen.insert(id.clone())),
            );
        } else {
            order = self
                .pinned_ids()
                .into_iter()
                .filter(|id| !wanted.contains(id.as_str()))
                .collect();
        }

        for (index, id) in order.iter().enumerate() {
            let current_order = updates.get(id).map(|e| e.pin_order).or_else(|| {
                self.entries
                    .iter()
                    .find(|e| e.id == *id)
                    .map(|e| e.pin_order)
            });
            if current_order != Some(index as i64) {
                let mut updated = updates
                    .get(id)
                    .cloned()
                    .or_else(|| self.entries.iter().find(|e| e.id == *id).cloned());
                if let Some(ref mut entry) = updated {
                    entry.pin_order = index as i64;
                    updates.insert(id.clone(), entry.clone());
                }
            }
        }

        // Persiste todo o lote em uma única transação antes de publicar a nova
        // visão em memória. Falha de disco/SQL não deixa UI e banco divergentes.
        if let Some(db) = self.db.as_ref() {
            db.exec("BEGIN IMMEDIATE;")?;
            for entry in updates.values() {
                if let Err(error) = Self::upsert_checked(db, entry) {
                    let _ = db.exec("ROLLBACK;");
                    return Err(error);
                }
            }
            if let Err(error) = db.exec("COMMIT;") {
                let _ = db.exec("ROLLBACK;");
                return Err(error);
            }
        }
        for (id, updated) in updates {
            if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
                *entry = updated;
            }
        }
        Ok(())
    }

    /// Sobe/desce uma entrada fixada dentro do grupo "Fixados".
    pub fn move_pinned(&mut self, id: &str, up: bool) -> Result<bool, String> {
        let mut order = self.pinned_ids();
        let Some(pos) = order.iter().position(|x| x == id) else {
            return Ok(false);
        };
        let target = if up {
            pos.checked_sub(1)
        } else if pos + 1 < order.len() {
            Some(pos + 1)
        } else {
            None
        };
        let Some(target) = target else {
            return Ok(false);
        };
        order.swap(pos, target);
        let updates: Vec<Entry> = order
            .iter()
            .enumerate()
            .filter_map(|(index, id)| {
                let current = self.entries.iter().find(|entry| entry.id == *id)?;
                (current.pin_order != index as i64).then(|| {
                    let mut updated = current.clone();
                    updated.pin_order = index as i64;
                    updated
                })
            })
            .collect();
        if let Some(db) = self.db.as_ref() {
            db.exec("BEGIN IMMEDIATE;")?;
            for entry in &updates {
                if let Err(error) = Self::upsert_checked(db, entry) {
                    let _ = db.exec("ROLLBACK;");
                    return Err(error);
                }
            }
            if let Err(error) = db.exec("COMMIT;") {
                let _ = db.exec("ROLLBACK;");
                return Err(error);
            }
        }
        for updated in updates {
            if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == updated.id) {
                *entry = updated;
            }
        }
        Ok(true)
    }

    /// Ids fixados na ordem exibida (pin_order; empate = mais recente antes).
    fn pinned_ids(&self) -> Vec<String> {
        let mut rows: Vec<(&Entry, i64)> = self
            .entries
            .iter()
            .filter(|e| e.pinned)
            .map(|e| (e, e.pin_order))
            .collect();
        rows.sort_by(|a, b| a.1.cmp(&b.1).then(b.0.created_at.cmp(&a.0.created_at)));
        rows.into_iter().map(|(e, _)| e.id.clone()).collect()
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Grava a imagem (PNG) e a miniatura opcional de uma entrada.
    pub fn put_image(&mut self, id: &str, png: &[u8], thumb: Option<&[u8]>) {
        if let Err(error) = self.try_put_image(id, png, thumb) {
            crate::log(&format!("db: imagem {id} nao foi persistida: {error}"));
        }
    }

    pub fn try_put_image(
        &mut self,
        id: &str,
        png: &[u8],
        thumb: Option<&[u8]>,
    ) -> Result<(), String> {
        let db = self
            .db
            .as_ref()
            .ok_or_else(|| "encrypted database unavailable".to_string())?;
        let mut entry = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .cloned()
            .ok_or_else(|| "entry not found".to_string())?;
        entry.has_image = true;
        if thumb.is_some() {
            entry.has_thumb = true;
        }
        db.exec("SAVEPOINT rayclip_put_image;")?;
        let result = (|| {
            db.run(
                "INSERT INTO blobs (id, kind, bytes) VALUES (?1,'image',?2)
             ON CONFLICT(id,kind) DO UPDATE SET bytes=excluded.bytes",
                &[id.into(), png.into()],
            )?;
            if let Some(t) = thumb {
                db.run(
                    "INSERT INTO blobs (id, kind, bytes) VALUES (?1,'thumb',?2)
                 ON CONFLICT(id,kind) DO UPDATE SET bytes=excluded.bytes",
                    &[id.into(), t.into()],
                )?;
            }
            Self::upsert_checked(db, &entry)?;
            db.exec("RELEASE SAVEPOINT rayclip_put_image;")?;
            Ok::<(), String>(())
        })();
        if let Err(error) = result {
            let _ = db.exec("ROLLBACK TO SAVEPOINT rayclip_put_image;");
            let _ = db.exec("RELEASE SAVEPOINT rayclip_put_image;");
            return Err(error);
        }
        if let Some(current) = self.entries.iter_mut().find(|e| e.id == id) {
            *current = entry;
        }
        Ok(())
    }

    pub fn put_thumb(&mut self, id: &str, thumb: &[u8]) {
        if let Err(error) = self.try_put_thumb(id, thumb) {
            crate::log(&format!("db: miniatura {id} nao foi persistida: {error}"));
        }
    }

    pub fn try_put_thumb(&mut self, id: &str, thumb: &[u8]) -> Result<(), String> {
        let db = self
            .db
            .as_ref()
            .ok_or_else(|| "encrypted database unavailable".to_string())?;
        let mut entry = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .cloned()
            .ok_or_else(|| "entry not found".to_string())?;
        entry.has_thumb = true;
        db.exec("SAVEPOINT rayclip_put_thumb;")?;
        let result = (|| {
            db.run(
                "INSERT INTO blobs (id, kind, bytes) VALUES (?1,'thumb',?2)
             ON CONFLICT(id,kind) DO UPDATE SET bytes=excluded.bytes",
                &[id.into(), thumb.into()],
            )?;
            Self::upsert_checked(db, &entry)?;
            db.exec("RELEASE SAVEPOINT rayclip_put_thumb;")?;
            Ok::<(), String>(())
        })();
        if let Err(error) = result {
            let _ = db.exec("ROLLBACK TO SAVEPOINT rayclip_put_thumb;");
            let _ = db.exec("RELEASE SAVEPOINT rayclip_put_thumb;");
            return Err(error);
        }
        if let Some(current) = self.entries.iter_mut().find(|e| e.id == id) {
            *current = entry;
        }
        Ok(())
    }

    pub fn image_bytes(&self, id: &str) -> Option<Vec<u8>> {
        self.blob(id, "image")
    }

    pub fn thumb_bytes(&self, id: &str) -> Option<Vec<u8>> {
        self.blob(id, "thumb")
    }

    fn blob(&self, id: &str, kind: &str) -> Option<Vec<u8>> {
        let db = self.db.as_ref()?;
        let row = db
            .query_opt(
                "SELECT bytes FROM blobs WHERE id = ?1 AND kind = ?2",
                &[id.into(), kind.into()],
            )
            .ok()??;
        row[0].blob()
    }

    /// Atualiza uma entrada já existente (OCR, link, fixar, etc.).
    pub fn touch(&self, entry: &Entry) {
        if let Err(error) = self.try_touch(entry) {
            crate::log(&format!("db: touch {} falhou: {error}", entry.id));
        }
    }

    pub fn try_touch(&self, entry: &Entry) -> Result<(), String> {
        if let Some(db) = self.db.as_ref() {
            Self::upsert_checked(db, entry)?;
        }
        Ok(())
    }

    #[cfg(test)]
    fn upsert(&self, e: &Entry) {
        let Some(db) = self.db.as_ref() else { return };
        if let Err(err) = Self::upsert_checked(db, e) {
            crate::log(&format!("db: upsert {} falhou: {err}", e.id));
        }
    }

    fn upsert_checked(db: &Db, e: &Entry) -> Result<(), String> {
        let paths = serde_json::to_string(&e.paths).unwrap_or_else(|_| "[]".into());
        let link = e.link.as_ref().and_then(|l| serde_json::to_string(l).ok());
        let params = [
            Val::from(e.id.as_str()),
            Val::from(e.kind.as_str()),
            Val::from(e.title.as_str()),
            Val::from(e.text.clone()),
            Val::from(paths),
            Val::from(e.has_image),
            Val::from(e.image_width.map(i64::from)),
            Val::from(e.image_height.map(i64::from)),
            Val::from(e.source.clone()),
            Val::from(e.source_icon.clone()),
            Val::from(e.ocr_text.clone()),
            Val::from(e.has_thumb),
            Val::from(e.gif),
            Val::from(link),
            Val::from(e.html.clone()),
            Val::from(e.rtf.clone()),
            Val::from(e.size_bytes as i64),
            Val::from(e.created_at),
            Val::from(e.pinned),
            Val::from(e.pin_order),
            Val::from(e.hash.as_str()),
        ];
        db.run(UPSERT, &params).map(|_| ())
    }

    /// Remove uma entrada (e seus blobs).
    pub fn remove(&mut self, id: &str) {
        if let Err(error) = self.try_remove_many(&[id.to_string()]) {
            crate::log(&format!("db: remove {id} falhou: {error}"));
        }
    }

    pub fn clear(&mut self) {
        if let Err(error) = self.clear_keep_pinned(false) {
            crate::log(&format!("db: clear falhou: {error}"));
        }
    }

    /// Remove várias entradas de forma atômica. A lista em memória só muda
    /// depois que as linhas e blobs forem removidos do banco.
    pub fn try_remove_many(&mut self, ids: &[String]) -> Result<usize, String> {
        let unique: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
        if unique.is_empty() {
            return Ok(0);
        }
        if let Some(db) = self.db.as_ref() {
            db.exec("SAVEPOINT rayclip_remove_many;")?;
            let result = (|| {
                for id in &unique {
                    db.run("DELETE FROM entries WHERE id = ?1", &[(*id).into()])?;
                    db.run("DELETE FROM blobs WHERE id = ?1", &[(*id).into()])?;
                }
                db.exec("RELEASE SAVEPOINT rayclip_remove_many;")?;
                Ok::<(), String>(())
            })();
            if let Err(error) = result {
                let _ = db.exec("ROLLBACK TO SAVEPOINT rayclip_remove_many;");
                let _ = db.exec("RELEASE SAVEPOINT rayclip_remove_many;");
                return Err(error);
            }
        }
        let before = self.entries.len();
        self.entries
            .retain(|entry| !unique.contains(entry.id.as_str()));
        Ok(before - self.entries.len())
    }

    /// Limpa o histórico preservando os fixados quando solicitado. Em modo
    /// degradado, não apaga linhas desconhecidas do banco que não conseguimos ler.
    pub fn clear_keep_pinned(&mut self, keep_pinned: bool) -> Result<usize, String> {
        if self.db.is_some() && self.degraded {
            return Err("history database is in recovery mode; clearing is unavailable".into());
        }
        let removed_ids: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| !(keep_pinned && entry.pinned))
            .map(|entry| entry.id.clone())
            .collect();
        if let Some(db) = self.db.as_ref() {
            if !self.degraded {
                db.exec("SAVEPOINT rayclip_clear;")?;
                let result = (|| {
                    for id in &removed_ids {
                        db.run("DELETE FROM entries WHERE id = ?1", &[id.as_str().into()])?;
                        db.run("DELETE FROM blobs WHERE id = ?1", &[id.as_str().into()])?;
                    }
                    db.exec("RELEASE SAVEPOINT rayclip_clear;")?;
                    Ok::<(), String>(())
                })();
                if let Err(error) = result {
                    let _ = db.exec("ROLLBACK TO SAVEPOINT rayclip_clear;");
                    let _ = db.exec("RELEASE SAVEPOINT rayclip_clear;");
                    return Err(error);
                }
            }
        }
        let before = self.entries.len();
        self.entries.retain(|entry| keep_pinned && entry.pinned);
        Ok(before - self.entries.len())
    }
}

fn cleanup_drag_files_older_than(dir: &Path, max_age: std::time::Duration) {
    let drag = dir.join("drag");
    let Ok(read) = std::fs::read_dir(&drag) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for item in read.flatten() {
        let path = item.path();
        let Ok(meta) = item.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let stale = meta
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age >= max_age);
        if stale {
            if let Err(error) = std::fs::remove_file(&path) {
                crate::log(&format!(
                    "db: arquivo temporario de arrasto nao removido ({}): {error}",
                    path.display()
                ));
            }
        }
    }
    if std::fs::read_dir(&drag)
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(false)
    {
        let _ = std::fs::remove_dir(&drag);
    }
}

#[cfg(test)]
fn read_all(db: &Db) -> Vec<Entry> {
    read_all_checked(db).unwrap_or_default()
}

fn read_all_checked(db: &Db) -> Result<Vec<Entry>, String> {
    let rows = db.query(
        "SELECT id, kind, title, text, paths, has_image, image_w, image_h, source,
                source_icon, ocr_text, has_thumb, gif, link, html, rtf, size_bytes,
                created_at, pinned, pin_order, hash
         FROM entries ORDER BY created_at DESC",
        &[],
    )?;
    rows.into_iter()
        .map(|r| {
            let id = r[0]
                .text()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| "history row has an empty or invalid id".to_string())?;
            let kind = r[1]
                .text()
                .ok_or_else(|| format!("history entry {id} has an invalid kind"))?;
            let title = r[2]
                .text()
                .ok_or_else(|| format!("history entry {id} has an invalid title"))?;
            let paths_raw = r[4]
                .text()
                .ok_or_else(|| format!("history entry {id} has invalid paths data"))?;
            let paths = serde_json::from_str::<Vec<String>>(&paths_raw)
                .map_err(|e| format!("history entry {id} has corrupt paths data: {e}"))?;
            let link =
                match r[13].text() {
                    Some(raw) => Some(serde_json::from_str(&raw).map_err(|e| {
                        format!("history entry {id} has corrupt link metadata: {e}")
                    })?),
                    None => None,
                };
            Ok(Entry {
                id: id.to_string(),
                kind: kind.to_string(),
                title: title.to_string(),
                text: r[3].text(),
                paths,
                has_image: r[5].int() != 0,
                image_width: r[6].text().and_then(|v| v.parse().ok()),
                image_height: r[7].text().and_then(|v| v.parse().ok()),
                source: r[8].text(),
                source_icon: r[9].text(),
                ocr_text: r[10].text(),
                has_thumb: r[11].int() != 0,
                gif: r[12].int() != 0,
                link,
                html: r[14].text(),
                rtf: r[15].text(),
                size_bytes: r[16].int().max(0) as u64,
                created_at: r[17].int(),
                pinned: r[18].int() != 0,
                pin_order: r[19].int(),
                hash: r[20].text().unwrap_or_default(),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Migração do formato antigo (store.json + PNGs soltos em images/)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyEntry {
    id: String,
    kind: String,
    title: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    image_path: Option<String>,
    #[serde(default)]
    image_width: Option<u32>,
    #[serde(default)]
    image_height: Option<u32>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    source_icon: Option<String>,
    #[serde(default)]
    ocr_text: Option<String>,
    #[serde(default)]
    thumb: Option<String>,
    #[serde(default)]
    link: Option<crate::linkmeta::LinkMeta>,
    #[serde(default)]
    html: Option<String>,
    #[serde(default)]
    rtf: Option<String>,
    #[serde(default)]
    size_bytes: u64,
    created_at: i64,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    hash: String,
}

fn migrate_legacy(db: &Db, dir: &Path) -> Result<(), String> {
    let json_path = dir.join("store.json");
    let Ok(raw) = std::fs::read_to_string(&json_path) else {
        return Ok(());
    };
    let Ok(old): Result<Vec<LegacyEntry>, _> = serde_json::from_str(&raw) else {
        return Err("store.json antigo ilegivel".into());
    };
    let total = old.len();
    let mut with_image = 0usize;
    let mut arquivos_antigos = Vec::new();
    db.exec("BEGIN IMMEDIATE;")?;
    for o in old {
        // Uma falha de leitura nunca pode ser convertida em "imagem ausente":
        // a rotina apaga o JSON legado depois do commit e isso perderia o único
        // caminho para recuperar o conteúdo. Aborte e preserve a fonte inteira.
        let image = match read_legacy_blob(
            o.image_path.as_deref(),
            "imagem",
            &o.id,
            &dir.join("images"),
        ) {
            Ok(bytes) => bytes,
            Err(error) => {
                let _ = db.exec("ROLLBACK;");
                return Err(error);
            }
        };
        let thumb =
            match read_legacy_blob(o.thumb.as_deref(), "miniatura", &o.id, &dir.join("images")) {
                Ok(bytes) => bytes,
                Err(error) => {
                    let _ = db.exec("ROLLBACK;");
                    return Err(error);
                }
            };
        // Ícone de app e favicon/capa de link não são conteúdo: vão para media/.
        let source_icon = o.source_icon.as_ref().and_then(|p| move_media(dir, p));
        let link = o.link.map(|mut l| {
            l.image_path = l.image_path.and_then(|p| move_media(dir, &p));
            l
        });
        let entry = Entry {
            id: o.id,
            kind: o.kind,
            title: o.title,
            text: o.text,
            paths: o.paths,
            has_image: image.is_some(),
            image_width: o.image_width,
            image_height: o.image_height,
            source: o.source,
            source_icon,
            ocr_text: o.ocr_text,
            has_thumb: thumb.is_some(),
            gif: image.as_deref().is_some_and(|b| b.starts_with(b"GIF8")),
            link,
            html: o.html,
            rtf: o.rtf,
            size_bytes: o.size_bytes,
            created_at: o.created_at,
            pinned: o.pinned,
            pin_order: 0,
            hash: o.hash,
        };
        let paths = serde_json::to_string(&entry.paths).unwrap_or_else(|_| "[]".into());
        let link_json = entry
            .link
            .as_ref()
            .and_then(|l| serde_json::to_string(l).ok());
        let params = [
            Val::from(entry.id.as_str()),
            Val::from(entry.kind.as_str()),
            Val::from(entry.title.as_str()),
            Val::from(entry.text.clone()),
            Val::from(paths),
            Val::from(entry.has_image),
            Val::from(entry.image_width.map(i64::from)),
            Val::from(entry.image_height.map(i64::from)),
            Val::from(entry.source.clone()),
            Val::from(entry.source_icon.clone()),
            Val::from(entry.ocr_text.clone()),
            Val::from(entry.has_thumb),
            Val::from(entry.gif),
            Val::from(link_json),
            Val::from(entry.html.clone()),
            Val::from(entry.rtf.clone()),
            Val::from(entry.size_bytes as i64),
            Val::from(entry.created_at),
            Val::from(entry.pinned),
            Val::from(entry.pin_order),
            Val::from(entry.hash.as_str()),
        ];
        if let Err(error) = db.run(UPSERT, &params) {
            let _ = db.exec("ROLLBACK;");
            return Err(format!("entrada {}: {error}", entry.id));
        }
        if let Some(bytes) = image.as_ref() {
            if let Err(error) = db.run(
                "INSERT OR REPLACE INTO blobs (id, kind, bytes) VALUES (?1,'image',?2)",
                &[entry.id.as_str().into(), bytes.into()],
            ) {
                let _ = db.exec("ROLLBACK;");
                return Err(format!("imagem {}: {error}", entry.id));
            }
            with_image += 1;
            if let Some(p) = &o.image_path {
                arquivos_antigos.push(p.clone());
            }
        }
        if let Some(bytes) = thumb.as_ref() {
            if let Err(error) = db.run(
                "INSERT OR REPLACE INTO blobs (id, kind, bytes) VALUES (?1,'thumb',?2)",
                &[entry.id.as_str().into(), bytes.into()],
            ) {
                let _ = db.exec("ROLLBACK;");
                return Err(format!("miniatura {}: {error}", entry.id));
            }
            if let Some(p) = &o.thumb {
                arquivos_antigos.push(p.clone());
            }
        }
    }
    if let Err(error) = db.exec("COMMIT;") {
        let _ = db.exec("ROLLBACK;");
        return Err(format!("commit: {error}"));
    }
    // Nada de conteúdo em claro sobrando: o JSON (com todo o texto antigo) e
    // os PNGs soltos só são apagados depois de confirmar o commit cifrado.
    for path in arquivos_antigos {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_file(&json_path);
    crate::log(&format!(
        "db: migradas {total} entradas do formato antigo ({with_image} imagens)"
    ));
    Ok(())
}

fn read_legacy_blob(
    path: Option<&str>,
    kind: &str,
    id: &str,
    allowed_dir: &Path,
) -> Result<Option<Vec<u8>>, String> {
    let Some(path) = path else { return Ok(None) };
    let canonical_root = std::fs::canonicalize(allowed_dir)
        .map_err(|e| format!("pasta de mídia legada indisponível: {e}"))?;
    let canonical_path = std::fs::canonicalize(path)
        .map_err(|e| format!("{kind} legada da entrada {id} ({path}): {e}"))?;
    if !canonical_path.starts_with(&canonical_root) {
        return Err(format!(
            "{kind} legada da entrada {id} está fora da pasta de mídia: {path}"
        ));
    }
    let bytes = std::fs::read(&canonical_path)
        .map_err(|e| format!("{kind} legada da entrada {id} ({path}): {e}"))?;
    if bytes.is_empty() {
        return Err(format!("{kind} legada vazia para a entrada {id}: {path}"));
    }
    Ok(Some(bytes))
}

fn cleanup_legacy_sources_if_migrated(db: &Db, dir: &Path, entries: &[Entry]) {
    let json_path = dir.join("store.json");
    let raw = match std::fs::read_to_string(&json_path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            crate::log(&format!(
                "db: nao leu store.json para limpeza segura: {error}"
            ));
            return;
        }
    };
    let old: Vec<LegacyEntry> = match serde_json::from_str(&raw) {
        Ok(old) => old,
        Err(error) => {
            crate::log(&format!(
                "db: store.json legado preservado (JSON invalido): {error}"
            ));
            return;
        }
    };
    let mut sources = Vec::new();
    for legacy in &old {
        let Some(current) = entries.iter().find(|entry| entry.id == legacy.id) else {
            return;
        };
        for (path, kind, flag) in [
            (legacy.image_path.as_deref(), "image", current.has_image),
            (legacy.thumb.as_deref(), "thumb", current.has_thumb),
        ] {
            let Some(path) = path else { continue };
            if !Path::new(path).exists() {
                continue;
            }
            let canonical_root = match std::fs::canonicalize(dir.join("images")) {
                Ok(root) => root,
                Err(error) => {
                    crate::log(&format!("db: pasta images legada indisponivel: {error}"));
                    return;
                }
            };
            let canonical_path = match std::fs::canonicalize(path) {
                Ok(path) if path.starts_with(&canonical_root) => path,
                Ok(_) => {
                    crate::log(&format!("db: fonte fora de images preservada: {path}"));
                    continue;
                }
                Err(error) => {
                    crate::log(&format!("db: fonte legada preservada ({path}): {error}"));
                    return;
                }
            };
            if !flag {
                crate::log(&format!(
                    "db: fonte legada {} preservada; blob {kind} nao foi confirmado",
                    path
                ));
                return;
            }
            let blob = db.query_opt(
                "SELECT 1 FROM blobs WHERE id = ?1 AND kind = ?2",
                &[legacy.id.as_str().into(), kind.into()],
            );
            match blob {
                Ok(Some(_)) => sources.push(canonical_path.to_string_lossy().to_string()),
                Ok(None) => {
                    crate::log(&format!(
                        "db: fonte legada {} preservada; blob {kind} ausente",
                        path
                    ));
                    return;
                }
                Err(error) => {
                    crate::log(&format!("db: verificacao do blob legado falhou: {error}"));
                    return;
                }
            }
        }
    }
    for path in sources {
        if let Err(error) = std::fs::remove_file(&path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                crate::log(&format!("db: fonte legada nao removida ({path}): {error}"));
                return;
            }
        }
    }
    if let Err(error) = std::fs::remove_file(&json_path) {
        crate::log(&format!("db: store.json antigo nao removido: {error}"));
    } else {
        crate::log("db: fontes legadas em claro removidas apos verificacao do SQLCipher");
    }
}

/// Move um arquivo de mídia derivada para `media/` e devolve o novo caminho.
fn move_media(dir: &Path, path: &str) -> Option<String> {
    let src = Path::new(path);
    if !src.is_file() {
        return Some(path.to_string());
    }
    let root = std::fs::canonicalize(dir).ok()?;
    let canonical_src = std::fs::canonicalize(src).ok()?;
    if !canonical_src.starts_with(&root) {
        crate::log(&format!(
            "db: mídia legada fora da pasta do Rayclip recusada: {path}"
        ));
        return None;
    }
    let media = dir.join("media");
    std::fs::create_dir_all(&media).ok()?;
    let name = src.file_name()?.to_string_lossy().to_string();
    // Fontes diferentes podem ter o mesmo basename; nomes únicos impedem que
    // uma capa/ícone seja silenciosamente substituído por outro arquivo.
    let dst = media.join(format!("{}-{name}", uuid::Uuid::new_v4().simple()));
    // Copia durante a migração. O original só pode ser removido depois que a
    // transação do banco confirmar; um rename antecipado deixaria o JSON legado
    // apontando para um arquivo que já não existe se o commit falhasse.
    if std::fs::copy(&canonical_src, &dst).is_ok() {
        Some(dst.to_string_lossy().to_string())
    } else {
        Some(path.to_string())
    }
}

pub fn app_dir(base: &Path) -> PathBuf {
    let dir = base.join("clipboard");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, created_at: i64) -> Entry {
        Entry {
            id: id.to_string(),
            kind: "text".into(),
            title: id.to_string(),
            text: Some(id.to_string()),
            paths: vec![],
            has_image: false,
            image_width: None,
            image_height: None,
            source: None,
            source_icon: None,
            ocr_text: None,
            has_thumb: false,
            gif: false,
            link: None,
            html: None,
            rtf: None,
            size_bytes: 1,
            created_at,
            pinned: false,
            pin_order: 0,
            hash: id.to_string(),
        }
    }

    #[test]
    fn fixados_entram_no_topo_e_reordenam() {
        // Sem banco: `touch` não grava nada e a lógica de ordem é testável.
        let mut s = Store {
            entries: vec![entry("a", 3), entry("b", 2), entry("c", 1)],
            ..Store::default()
        };

        s.toggle_pin("a").unwrap();
        s.toggle_pin("c").unwrap();
        // O último fixado vai para o topo do grupo.
        assert_eq!(s.pinned_ids(), vec!["c".to_string(), "a".to_string()]);

        assert!(s.move_pinned("a", true).unwrap());
        assert_eq!(s.pinned_ids(), vec!["a".to_string(), "c".to_string()]);
        // Já está no topo: não mexe.
        assert!(!s.move_pinned("a", true).unwrap());
        assert!(s.move_pinned("a", false).unwrap());
        assert_eq!(s.pinned_ids(), vec!["c".to_string(), "a".to_string()]);
        // Entrada não fixada não entra na ordem.
        assert!(!s.move_pinned("b", true).unwrap());

        // Desfixar tira do grupo.
        s.toggle_pin("c").unwrap();
        assert_eq!(s.pinned_ids(), vec!["a".to_string()]);
        assert_eq!(s.entries.iter().find(|e| e.id == "c").unwrap().pin_order, 0);
    }

    #[test]
    fn duplicata_reutiliza_id_preserva_pin_e_metadados_e_sobe_ao_topo() {
        let mut old = entry("original", 10);
        old.hash = "mesmo-conteudo".into();
        old.pinned = true;
        old.pin_order = 3;
        old.ocr_text = Some("texto reconhecido".into());
        old.html = Some("<b>rico</b>".into());
        let mut store = Store {
            entries: vec![entry("outro", 20), old],
            ..Store::default()
        };

        let mut copied = entry("novo-id", 30);
        copied.hash = "mesmo-conteudo".into();
        let (id, duplicate) = store.add(copied);

        assert!(duplicate);
        assert_eq!(id, "original");
        assert_eq!(store.entries.len(), 2);
        assert_eq!(store.entries[0].id, "original");
        assert_eq!(store.entries[0].created_at, 30);
        assert!(store.entries[0].pinned);
        assert_eq!(store.entries[0].pin_order, 3);
        assert_eq!(
            store.entries[0].ocr_text.as_deref(),
            Some("texto reconhecido")
        );
        assert_eq!(store.entries[0].html.as_deref(), Some("<b>rico</b>"));
    }

    #[test]
    fn hash_vazio_nao_colapsa_entradas_sem_fingerprint() {
        let mut store = Store::default();
        let mut first = entry("primeiro", 1);
        first.hash.clear();
        let mut second = entry("segundo", 2);
        second.hash.clear();

        assert_eq!(store.add(first), ("primeiro".into(), false));
        assert_eq!(store.add(second), ("segundo".into(), false));
        assert_eq!(store.entries.len(), 2);
    }

    #[test]
    fn fixar_e_desafixar_varias_preserva_ordem_e_outros_fixados() {
        let mut s = Store {
            entries: vec![entry("a", 3), entry("b", 2), entry("c", 1)],
            ..Store::default()
        };
        s.toggle_pin("b").unwrap();

        s.set_pinned_many(&["a".into(), "c".into()], true).unwrap();
        assert_eq!(s.pinned_ids(), vec!["a", "c", "b"]);

        s.set_pinned_many(&["a".into(), "c".into()], false).unwrap();
        assert_eq!(s.pinned_ids(), vec!["b"]);
        assert!(!s.entries.iter().find(|e| e.id == "a").unwrap().pinned);
        assert!(!s.entries.iter().find(|e| e.id == "c").unwrap().pinned);
    }

    #[test]
    fn selecao_mista_fixa_todos_e_so_desafixa_quando_todos_estao_fixados() {
        let mut s = Store {
            entries: vec![entry("a", 3), entry("b", 2), entry("c", 1)],
            ..Store::default()
        };
        s.toggle_pin("b").unwrap();

        // Seleção mista: a ação Pin torna o conjunto inteiro fixado.
        s.set_pinned_many(&["a".into(), "b".into(), "c".into()], true)
            .unwrap();
        assert!(s.entries.iter().all(|entry| entry.pinned));
        assert_eq!(s.pinned_ids(), vec!["a", "b", "c"]);

        // Repetir Pin é idempotente e não duplica/reordena IDs.
        s.set_pinned_many(&["a".into(), "a".into(), "b".into()], true)
            .unwrap();
        assert_eq!(s.pinned_ids(), vec!["a", "b", "c"]);

        // Unpin explícito só afeta o lote informado.
        s.set_pinned_many(&["a".into(), "c".into()], false).unwrap();
        assert_eq!(s.pinned_ids(), vec!["b"]);
    }

    #[test]
    fn pin_em_lote_persiste_atomicamente_e_reverte_memoria_em_falha() {
        let dir = std::env::temp_dir().join(format!("rayclip_pin_atomic_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("pins.db"), &[7u8; 32]).unwrap();
        db.exec(SCHEMA).unwrap();
        let mut store = Store {
            entries: vec![entry("a", 3), entry("b", 2), entry("c", 1)],
            db: Some(db),
            dir: dir.clone(),
            encrypted: true,
            ..Store::default()
        };
        for e in &store.entries {
            store.upsert(e);
        }

        store
            .set_pinned_many(&["a".into(), "c".into()], true)
            .unwrap();
        assert_eq!(store.pinned_ids(), vec!["a", "c"]);
        let persisted = read_all(store.db.as_ref().unwrap());
        assert!(persisted.iter().find(|e| e.id == "a").unwrap().pinned);
        assert!(persisted.iter().find(|e| e.id == "c").unwrap().pinned);

        store
            .db
            .as_ref()
            .unwrap()
            .exec(
                "CREATE TRIGGER reject_pin BEFORE UPDATE OF pinned ON entries \
             BEGIN SELECT RAISE(ABORT, 'forced pin failure'); END;",
            )
            .unwrap();
        assert!(store.set_pinned_many(&["b".into()], true).is_err());
        assert!(!store.entries.iter().find(|e| e.id == "b").unwrap().pinned);
        let persisted = read_all(store.db.as_ref().unwrap());
        assert!(!persisted.iter().find(|e| e.id == "b").unwrap().pinned);
        assert!(persisted.iter().find(|e| e.id == "a").unwrap().pinned);
        assert!(persisted.iter().find(|e| e.id == "c").unwrap().pinned);

        store
            .db
            .as_ref()
            .unwrap()
            .exec(
                "CREATE TRIGGER reject_pin_order BEFORE UPDATE OF pin_order ON entries \
             BEGIN SELECT RAISE(ABORT, 'forced order failure'); END;",
            )
            .unwrap();
        assert!(store.move_pinned("a", false).is_err());
        assert_eq!(store.pinned_ids(), vec!["a", "c"]);
        let persisted = read_all(store.db.as_ref().unwrap());
        assert_eq!(
            persisted
                .iter()
                .filter(|e| e.pinned)
                .map(|e| (e.id.as_str(), e.pin_order))
                .collect::<Vec<_>>(),
            vec![("a", 0), ("c", 1)]
        );

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn blob_falho_nao_marca_imagem_como_persistida() {
        let dir = std::env::temp_dir().join(format!("rayclip_blob_atomic_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("blob.db"), &[6u8; 32]).unwrap();
        db.exec(SCHEMA).unwrap();
        let mut store = Store {
            db: Some(db),
            dir: dir.clone(),
            encrypted: true,
            ..Store::default()
        };
        let mut image = entry("image-1", 1);
        image.kind = "image".into();
        store.try_add(image).unwrap();
        store
            .db
            .as_ref()
            .unwrap()
            .exec(
                "CREATE TRIGGER reject_blob BEFORE INSERT ON blobs \
                 BEGIN SELECT RAISE(ABORT, 'forced blob failure'); END;",
            )
            .unwrap();

        assert!(store.try_put_image("image-1", b"png", None).is_err());
        assert!(!store.get("image-1").unwrap().has_image);
        assert!(store.image_bytes("image-1").is_none());
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn delecao_em_lote_nao_remove_da_memoria_se_o_banco_recusar() {
        let dir =
            std::env::temp_dir().join(format!("rayclip_delete_atomic_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("delete.db"), &[5u8; 32]).unwrap();
        db.exec(SCHEMA).unwrap();
        let mut store = Store {
            entries: vec![entry("keep", 2), entry("remove", 1)],
            db: Some(db),
            dir: dir.clone(),
            encrypted: true,
            ..Store::default()
        };
        for item in &store.entries {
            store.upsert(item);
        }
        store
            .db
            .as_ref()
            .unwrap()
            .exec(
                "CREATE TRIGGER reject_delete BEFORE DELETE ON entries \
                 BEGIN SELECT RAISE(ABORT, 'forced delete failure'); END;",
            )
            .unwrap();

        assert!(store.try_remove_many(&["remove".into()]).is_err());
        assert!(store.get("remove").is_some());
        assert!(read_all(store.db.as_ref().unwrap())
            .iter()
            .any(|item| item.id == "remove"));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migracao_legada_grava_pin_order_e_so_apaga_a_fonte_apos_commit() {
        let dir =
            std::env::temp_dir().join(format!("rayclip_legacy_migration_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let json = dir.join("store.json");
        std::fs::write(
            &json,
            r#"[{"id":"legacy-1","kind":"text","title":"hello","text":"hello","createdAt":123,"hash":"legacy-hash"}]"#,
        )
        .unwrap();
        let db = Db::open(&dir.join("history.db"), &[9u8; 32]).unwrap();
        db.exec(SCHEMA).unwrap();

        migrate_legacy(&db, &dir).unwrap();

        let entries = read_all_checked(&db).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "legacy-1");
        assert_eq!(entries[0].pin_order, 0);
        assert_eq!(entries[0].hash, "legacy-hash");
        assert!(!json.exists(), "a fonte só sai depois do commit confirmado");
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migracao_legada_preserva_json_quando_uma_linha_falha() {
        let dir =
            std::env::temp_dir().join(format!("rayclip_legacy_rollback_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let json = dir.join("store.json");
        std::fs::write(
            &json,
            r#"[{"id":"legacy-2","kind":"text","title":"keep","text":"keep","createdAt":123,"hash":"legacy-hash-2"}]"#,
        )
        .unwrap();
        let db = Db::open(&dir.join("history.db"), &[8u8; 32]).unwrap();
        db.exec(SCHEMA).unwrap();
        db.exec(
            "CREATE TRIGGER reject_legacy BEFORE INSERT ON entries \
             BEGIN SELECT RAISE(ABORT, 'forced migration failure'); END;",
        )
        .unwrap();

        assert!(migrate_legacy(&db, &dir).is_err());
        assert!(json.exists(), "a fonte precisa sobreviver a qualquer falha");
        assert!(read_all_checked(&db).unwrap().is_empty());
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migracao_legada_preserva_json_quando_imagem_referenciada_falha() {
        let dir = std::env::temp_dir().join(format!(
            "rayclip_legacy_missing_image_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let json = dir.join("store.json");
        let missing = dir.join("images").join("missing.png");
        std::fs::create_dir_all(missing.parent().unwrap()).unwrap();
        let missing_json = serde_json::to_string(&missing.to_string_lossy().to_string()).unwrap();
        std::fs::write(
            &json,
            format!(
                r#"[{{"id":"legacy-image","kind":"image","title":"image","createdAt":123,"imagePath":{missing_json}}}]"#
            ),
        )
        .unwrap();
        let db = Db::open(&dir.join("history.db"), &[4u8; 32]).unwrap();
        db.exec(SCHEMA).unwrap();

        assert!(migrate_legacy(&db, &dir).is_err());
        assert!(json.exists(), "JSON legado é a fonte de recuperação");
        assert!(read_all_checked(&db).unwrap().is_empty());
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn leitura_detecta_paths_corrompidos_em_vez_de_mascarar_perda() {
        let dir =
            std::env::temp_dir().join(format!("rayclip_corrupt_paths_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("history.db"), &[3u8; 32]).unwrap();
        db.exec(SCHEMA).unwrap();
        db.exec(
            "INSERT INTO entries (id, kind, title, paths, created_at) \
             VALUES ('corrupt', 'file', 'broken', '{', 1);",
        )
        .unwrap();

        assert!(read_all_checked(&db)
            .unwrap_err()
            .contains("corrupt paths data"));
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn limpeza_pos_migracao_remove_fonte_clara_apos_confirmar_blob() {
        let dir =
            std::env::temp_dir().join(format!("rayclip_legacy_cleanup_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let image_path = dir.join("images").join("legacy.png");
        std::fs::create_dir_all(image_path.parent().unwrap()).unwrap();
        std::fs::write(&image_path, b"legacy image bytes").unwrap();
        let json = dir.join("store.json");
        let image_json = serde_json::to_string(&image_path.to_string_lossy().to_string()).unwrap();
        std::fs::write(
            &json,
            format!(
                r#"[{{"id":"legacy-clean","kind":"image","title":"image","createdAt":123,"imagePath":{image_json}}}]"#
            ),
        )
        .unwrap();
        let db = Db::open(&dir.join("history.db"), &[2u8; 32]).unwrap();
        db.exec(SCHEMA).unwrap();
        let mut image = entry("legacy-clean", 123);
        image.kind = "image".into();
        image.has_image = true;
        let mut store = Store {
            db: Some(db),
            dir: dir.clone(),
            encrypted: true,
            ..Store::default()
        };
        store.try_add(image).unwrap();
        store
            .try_put_image("legacy-clean", b"encrypted image bytes", None)
            .unwrap();
        let db = store.db.as_ref().unwrap().clone();
        let entries = store.entries.clone();

        cleanup_legacy_sources_if_migrated(&db, &dir, &entries);

        assert!(!image_path.exists());
        assert!(!json.exists());
        drop(store);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn limpeza_de_arrasto_remove_arquivos_temporarios_antigos() {
        let dir = std::env::temp_dir().join(format!("rayclip_drag_cleanup_{}", std::process::id()));
        let drag = dir.join("drag");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&drag).unwrap();
        let file = drag.join("Rayclip image abc123.png");
        std::fs::write(&file, b"plaintext image").unwrap();

        cleanup_drag_files_older_than(&dir, std::time::Duration::ZERO);

        assert!(!file.exists());
        assert!(!drag.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
