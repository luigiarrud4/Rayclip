//! Configurações do app: atalhos, comportamento de colagem, histórico e
//! integrações com o Windows (Win+V, iniciar com o Windows).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Versão atual do arquivo de configuração (ver `Settings::migrate`).
const SCHEMA: u32 = 3;

// A file written before schema versioning has no `schema` key. Do not let the
// struct-level serde default fill it with the CURRENT version, or migrations
// for old preferences would be skipped forever.
fn legacy_schema() -> u32 {
    0
}

/// Atalhos usados dentro da janela (não globais). Formato: "Ctrl+K".
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InAppKeys {
    pub paste: String,
    pub paste_keep_open: String,
    pub actions: String,
    pub pin: String,
    pub delete: String,
    pub clear_all: String,
    pub copy_text: String,
    pub rename: String,
    pub open_link: String,
    pub settings: String,
}

impl Default for InAppKeys {
    fn default() -> Self {
        InAppKeys {
            paste: "Enter".into(),
            paste_keep_open: "Ctrl+Enter".into(),
            actions: "Ctrl+K".into(),
            pin: "Ctrl+P".into(),
            delete: "Delete".into(),
            clear_all: "Ctrl+Shift+Delete".into(),
            copy_text: "Ctrl+T".into(),
            rename: "Ctrl+E".into(),
            open_link: "Ctrl+O".into(),
            settings: "Ctrl+,".into(),
        }
    }
}

impl InAppKeys {
    fn sanitized(mut self) -> Self {
        let def = InAppKeys::default();
        for (slot, fallback) in [
            (&mut self.paste, &def.paste),
            (&mut self.paste_keep_open, &def.paste_keep_open),
            (&mut self.actions, &def.actions),
            (&mut self.pin, &def.pin),
            (&mut self.delete, &def.delete),
            (&mut self.clear_all, &def.clear_all),
            (&mut self.copy_text, &def.copy_text),
            (&mut self.rename, &def.rename),
            (&mut self.open_link, &def.open_link),
            (&mut self.settings, &def.settings),
        ] {
            if slot.trim().is_empty() {
                *slot = fallback.clone();
            }
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Atalho global que abre/fecha o histórico.
    pub show_hotkey: String,
    /// Segundo atalho global (mesma função).
    pub paste_hotkey: String,
    /// Colar sempre sem formatação.
    pub paste_plain_default: bool,
    /// Manter a janela aberta depois de colar.
    pub keep_open_after_paste: bool,
    /// Quantas entradas guardar.
    pub max_entries: usize,
    /// Dias de retenção (0 = ilimitado).
    pub retention_days: u32,
    /// Desativar o Win+V nativo e registrar Win+V para abrir o Rayclip.
    pub replace_win_v: bool,
    /// Ignorar conteúdo vindo de gerenciadores de senha.
    pub ignore_password_managers: bool,
    /// Executáveis que nunca devem ser registrados, independentemente de
    /// `capture_sensitive`. Armazena nomes normalizados no formato `app.exe`.
    pub excluded_apps: Vec<String>,
    /// Guardar **também** o que os apps pedem para não guardar (gerenciadores
    /// de senha, abas anônimas/protegidas do navegador, cópias marcadas como
    /// sigilosas). Desligado por padrão: o padrão seguro é não guardar.
    pub capture_sensitive: bool,
    /// Indexar texto de imagens (OCR).
    pub ocr_enabled: bool,
    /// Buscar título/favicon/capa dos links.
    pub link_previews: bool,
    /// Abrir junto com o Windows.
    pub launch_at_login: bool,
    /// 100% offline: não faz nenhuma requisição de rede (links ficam sem capa).
    pub offline_mode: bool,
    /// Mostrar o conteúdo da entrada ao passar o mouse (sem clicar).
    /// Padrão **desligado**: a lista "pulando" sozinha a cada passada do mouse
    /// atrapalha mais do que ajuda; quem gosta liga nas Preferências.
    pub hover_preview: bool,
    /// Tema pronto: "dark", "light", "midnight", "nord", "rose".
    pub theme: String,
    /// Cor de destaque (hex, ex.: "#4FA3F8").
    pub accent: String,
    /// Cor do painel de ações (`#RRGGBB` ou `#AARRGGBB`); vazio = tema.
    pub menu_color: String,
    /// Paleta do tema personalizado.
    pub panel_color: String,
    pub text_color: String,
    pub border_color: String,
    /// Fundo translúcido (Mica do Windows 11) — dá para ver o que está atrás.
    pub translucent: bool,
    /// Cor de fundo escolhida à mão (`#RRGGBB`). Vazio = a do tema.
    pub bg_color: String,
    /// Opacidade do fundo da janela: 1.0 = sólido, 0.35 = quase transparente.
    pub bg_opacity: f64,
    /// Atalhos internos configuráveis.
    pub in_app_keys: InAppKeys,
    /// Idioma da interface: "en" (padrão) ou "pt-BR".
    pub language: String,
    /// Procurar atualização sozinho (15 s depois de abrir e a cada 6 h).
    /// Nunca baixa sozinho: só avisa.
    pub auto_update_check: bool,
    /// Versão do arquivo de configuração. Serve para **mudar um padrão** em
    /// quem já tem o arquivo salvo: sem isto, `hover_preview: true` gravado
    /// numa versão antiga continuaria valendo para sempre.
    #[serde(default = "legacy_schema")]
    pub schema: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            show_hotkey: "Super+V".into(),
            paste_hotkey: "Alt+Space".into(),
            paste_plain_default: false,
            keep_open_after_paste: false,
            max_entries: crate::store::MAX_ENTRIES,
            retention_days: 0,
            replace_win_v: true,
            ignore_password_managers: true,
            excluded_apps: Vec::new(),
            capture_sensitive: false,
            ocr_enabled: true,
            link_previews: true,
            // **Padrão ligado** desde a v0.1.60: é um painel de histórico, tem de
            // estar esperando no logon — é o que o Raycast faz. O instalador
            // também liga (gancho `POSTINSTALL`), então quem instala já sai com
            // isso valendo; quem não quiser desliga em Configurações > Sistema.
            launch_at_login: true,
            offline_mode: false,
            hover_preview: false,
            theme: "dark".into(),
            accent: "#4FA3F8".into(),
            menu_color: String::new(),
            panel_color: String::new(),
            text_color: String::new(),
            border_color: String::new(),
            translucent: true,
            bg_color: String::new(),
            bg_opacity: 0.55,
            in_app_keys: InAppKeys::default(),
            language: "en".into(),
            auto_update_check: true,
            schema: SCHEMA,
        }
    }
}

impl Settings {
    fn load_file(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(raw) => match serde_json::from_str::<Settings>(&raw) {
                Ok(mut cfg) => {
                    cfg.migrate();
                    cfg.sanitized()
                }
                Err(error) => {
                    crate::log(&format!(
                        "settings: arquivo invalido em {} ({error}); usando padroes",
                        path.display()
                    ));
                    Settings::default()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(error) => {
                crate::log(&format!(
                    "settings: leitura falhou em {} ({error}); usando padroes",
                    path.display()
                ));
                Settings::default()
            }
        }
    }

    fn write_file_atomic(path: &Path, raw: &str) -> Result<(), String> {
        use std::io::Write;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("settings.json");
        let temp = path.with_file_name(format!(".{name}.{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
                .map_err(|e| e.to_string())?;
            file.write_all(raw.as_bytes()).map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
            drop(file);
            crate::update::replace_path_atomic(&temp, path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        result
    }

    /// Corrige atalhos antigos salvos (o Backspace apagava entradas enquanto o
    /// usuário apagava o texto da busca).
    /// Normaliza o que veio do arquivo/da interface: cor só em `#RRGGBB` (ou
    /// vazio, que significa "a do tema") e opacidade presa entre 35% e 100% —
    /// abaixo disso o app ficaria ilegível e não há como voltar pela interface.
    pub fn sane(&mut self) {
        let cor = self.bg_color.trim().to_string();
        let valida = cor.is_empty()
            || (cor.len() == 7
                && cor.starts_with('#')
                && cor[1..].chars().all(|c| c.is_ascii_hexdigit()));
        self.bg_color = if valida { cor } else { String::new() };
        if !self.bg_opacity.is_finite() {
            self.bg_opacity = 0.55;
        }
        self.bg_opacity = self.bg_opacity.clamp(0.35, 1.0);
    }

    fn migrate(&mut self) {
        // v1 (0.1.41): "preview on hover" passou a nascer desligado.
        if self.schema < 1 {
            self.hover_preview = false;
            self.schema = 1;
        }
        // v2 (0.1.47): o fundo passou a nascer em 55% de opacidade — com o
        // desfoque consertado, 100% deixa a janela opaca e "sem" translúcido.
        // Quem já tem o arquivo salvo com 1.0 ficaria preso no sólido.
        if self.schema < 2 {
            self.bg_opacity = 0.55;
            self.schema = 2;
        }
        // v3: lista de processos excluídos configurável pelo usuário.
        // Campo ausente em settings antigos recebe Vec::new() via serde default.
        if self.schema < 3 {
            self.schema = 3;
        }
        if self
            .in_app_keys
            .delete
            .eq_ignore_ascii_case("ctrl+backspace")
        {
            self.in_app_keys.delete = "Delete".into();
        }
        if self
            .in_app_keys
            .clear_all
            .eq_ignore_ascii_case("ctrl+shift+backspace")
        {
            self.in_app_keys.clear_all = "Ctrl+Shift+Delete".into();
        }
    }

    pub fn path(app: &tauri::AppHandle) -> Option<PathBuf> {
        use tauri::Manager;
        let dir = app.path().app_data_dir().ok()?;
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir.join("settings.json"))
    }

    /// Caminho do `settings.json` **sem** `AppHandle`.
    ///
    /// Serve para os argumentos de instalação (`--iniciar-com-windows`), que rodam
    /// antes de o Tauri existir. É o mesmo diretório que `app_data_dir()` resolve:
    /// `%APPDATA%\com.rayclip.app`.
    pub fn path_sem_app() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        let dir = PathBuf::from(appdata).join("com.rayclip.app");
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir.join("settings.json"))
    }

    /// Lê o `settings.json` sem `AppHandle` (ver `path_sem_app`).
    pub fn load_sem_app() -> Self {
        let Some(path) = Self::path_sem_app() else {
            return Settings::default();
        };
        Self::load_file(&path)
    }

    /// Grava o `settings.json` sem `AppHandle`.
    pub fn save_sem_app(&self) -> Result<(), String> {
        let path = Self::path_sem_app().ok_or("sem diretório de dados")?;
        let raw = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        Self::write_file_atomic(&path, &raw)
    }

    pub fn load(app: &tauri::AppHandle) -> Self {
        let Some(path) = Self::path(app) else {
            return Settings::default();
        };
        Self::load_file(&path)
    }

    pub fn save(&self, app: &tauri::AppHandle) -> Result<(), String> {
        let path = Self::path(app).ok_or("sem diretório de dados")?;
        let raw = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        Self::write_file_atomic(&path, &raw)
    }

    /// Normaliza valores vindos da UI (evita atalho vazio, número absurdo…).
    pub fn sanitized(mut self) -> Self {
        let def = Settings::default();
        // `language` fica em branco só quando o campo é novo (settings.json
        // antigo): serde(default) preenche "en" de qualquer forma.
        if self.show_hotkey.trim().is_empty() {
            self.show_hotkey = def.show_hotkey;
        }
        if self.paste_hotkey.trim().is_empty() {
            self.paste_hotkey = def.paste_hotkey;
        }
        self.max_entries = self.max_entries.clamp(50, 20_000);
        self.retention_days = self.retention_days.min(3650);
        let mut vistos = std::collections::HashSet::new();
        self.excluded_apps = self
            .excluded_apps
            .into_iter()
            .filter_map(|name| normalize_excluded_app(&name))
            .filter(|name| vistos.insert(name.clone()))
            .take(128)
            .collect();
        self.in_app_keys = self.in_app_keys.sanitized();
        const THEMES: [&str; 6] = ["dark", "light", "midnight", "nord", "rose", "custom"];
        if !THEMES.contains(&self.theme.as_str()) {
            self.theme = def.theme;
        }
        let a = self.accent.trim().to_string();
        let valid = (a.len() == 7 || a.len() == 9)
            && a.starts_with('#')
            && a[1..].chars().all(|c| c.is_ascii_hexdigit());
        self.accent = if valid { a } else { def.accent };
        let menu = self.menu_color.trim().to_string();
        let menu_valid = menu.is_empty()
            || ((menu.len() == 7 || menu.len() == 9)
                && menu.starts_with('#')
                && menu[1..].chars().all(|c| c.is_ascii_hexdigit()));
        self.menu_color = if menu_valid { menu } else { String::new() };
        for color in [
            &mut self.panel_color,
            &mut self.text_color,
            &mut self.border_color,
        ] {
            let value = color.trim().to_string();
            *color = if value.len() == 7
                && value.starts_with('#')
                && value[1..].chars().all(|c| c.is_ascii_hexdigit())
            {
                value
            } else {
                String::new()
            };
        }
        const LANGS: [&str; 2] = ["en", "pt-BR"];
        if !LANGS.contains(&self.language.as_str()) {
            self.language = def.language;
        }
        // Cor/opacidade do fundo: o saneamento vale tanto para o arquivo quanto
        // para o que chega da interface (o slider não pode entregar 0.0 e deixar
        // o app invisível sem caminho de volta).
        self.sane();
        self
    }
}

/// Canonicaliza um nome de executável informado nas preferências. Aceita
/// `app`, `app.exe` ou um caminho completo, mas armazena apenas o basename.
/// Não aceita curingas nem caracteres de caminho depois da extração.
pub fn normalize_excluded_app(value: &str) -> Option<String> {
    let value = value.trim().trim_matches('"').trim();
    let base = value.rsplit(['\\', '/']).next()?.trim();
    if base.is_empty() || base == "." || base == ".." {
        return None;
    }
    let mut name = base.to_lowercase();
    if !name
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' '))
    {
        return None;
    }
    if !name.ends_with(".exe") {
        name.push_str(".exe");
    }
    (name.len() <= 128 && name != ".exe").then_some(name)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn atalhos_padrao_nao_apagam_com_backspace() {
        let k = InAppKeys::default();
        assert_eq!(k.delete, "Delete");
        assert_eq!(k.clear_all, "Ctrl+Shift+Delete");
        assert!(!k.delete.to_lowercase().contains("backspace"));
        assert!(!k.clear_all.to_lowercase().contains("backspace"));
    }

    #[test]
    fn inicia_com_o_windows_por_padrao() {
        // Pedido do usuário (v0.1.61): instalação nova já vem ligada, e o
        // `POSTINSTALL` do NSIS também liga por `--iniciar-com-windows`.
        assert!(Settings::default().launch_at_login);
    }

    #[test]
    fn assume_win_v_por_padrao_sem_remover_atalho_alternativo() {
        let cfg = Settings::default();
        assert!(cfg.replace_win_v);
        assert_eq!(cfg.show_hotkey, "Super+V");
        assert_eq!(cfg.paste_hotkey, "Alt+Space");
        // Confirma que o parser real do plugin Tauri aceita Win como Super.
        let atalho = tauri_plugin_global_shortcut::Shortcut::try_from(cfg.show_hotkey.as_str());
        assert!(atalho.is_ok(), "Super+V precisa ser um atalho registrável");
    }

    #[test]
    fn fundo_personalizado_e_saneado() {
        let mut cfg = Settings::default();
        assert_eq!(cfg.bg_color, "");
        assert!((cfg.bg_opacity - 0.55).abs() < f64::EPSILON);
        cfg.bg_color = "  #1a1a1a ".into();
        cfg.bg_opacity = 0.0;
        cfg = cfg.sanitized();
        assert_eq!(cfg.bg_color, "#1a1a1a");
        assert!((cfg.bg_opacity - 0.35).abs() < f64::EPSILON);
        // cor inválida volta para "a do tema" em vez de quebrar o CSS
        let ruim = Settings {
            bg_color: "red; background: url(x)".into(),
            bg_opacity: 9.0,
            ..Settings::default()
        };
        let ruim = ruim.sanitized();
        assert_eq!(ruim.bg_color, "");
        assert!((ruim.bg_opacity - 1.0).abs() < f64::EPSILON);

        // settings.json antigo (opacidade 1.0 gravada) migra para 55%: era o
        // valor que deixava a janela opaca depois do conserto do desfoque.
        let mut velho = Settings {
            bg_opacity: 1.0,
            schema: 1,
            ..Settings::default()
        };
        velho.migrate();
        assert!((velho.bg_opacity - 0.55).abs() < f64::EPSILON);
        assert_eq!(velho.schema, 3);
    }

    #[test]
    fn cor_de_destaque_aceita_hex_rgb_e_argb() {
        let rgb = Settings {
            accent: "#12AB34".into(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(rgb.accent, "#12AB34");
        let argb = Settings {
            accent: "#8012AB34".into(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(argb.accent, "#8012AB34");
        let invalid = Settings {
            accent: "#GG12AB34".into(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(invalid.accent, Settings::default().accent);
        let menu = Settings {
            menu_color: "#CC102030".into(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(menu.menu_color, "#CC102030");
        let invalid_menu = Settings {
            menu_color: "red; background:url(x)".into(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(invalid_menu.menu_color, "");

        let custom = Settings {
            theme: "custom".into(),
            panel_color: "#18202A".into(),
            text_color: "#EAF0F8".into(),
            border_color: "#64748B".into(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(custom.theme, "custom");
        assert_eq!(custom.panel_color, "#18202A");
        assert_eq!(custom.text_color, "#EAF0F8");
        assert_eq!(custom.border_color, "#64748B");
        let invalid_custom = Settings {
            panel_color: "red; background:url(x)".into(),
            text_color: "#GGGGGG".into(),
            border_color: "#12345".into(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(invalid_custom.panel_color, "");
        assert_eq!(invalid_custom.text_color, "");
        assert_eq!(invalid_custom.border_color, "");
    }

    #[test]
    fn captura_sigilosa_vem_desligada_e_aceita_settings_antigo() {
        assert!(!Settings::default().capture_sensitive);
        assert!(Settings::default().excluded_apps.is_empty());
        // settings.json gravado antes deste campo existir continua valendo.
        let antigo = r#"{"showHotkey":"Alt+Space","maxEntries":500}"#;
        let cfg: Settings = serde_json::from_str(antigo).unwrap();
        assert!(!cfg.capture_sensitive);
        assert!(cfg.excluded_apps.is_empty());
    }

    #[test]
    fn schema_dois_migra_para_lista_de_exclusoes_vazia() {
        let mut cfg: Settings = serde_json::from_str(r#"{"schema":2,"maxEntries":500}"#).unwrap();
        cfg.migrate();
        let cfg = cfg.sanitized();
        assert_eq!(cfg.schema, 3);
        assert!(cfg.excluded_apps.is_empty());
    }

    #[test]
    fn exclusoes_de_apps_sao_normalizadas_deduplicadas_e_validadas() {
        let cfg = Settings {
            excluded_apps: vec![
                r#" C:\Program Files\Editor\EDITOR.EXE "#.into(),
                "editor".into(),
                "notepad.exe".into(),
                "bad*.exe".into(),
                "".into(),
                "x".repeat(129),
            ],
            ..Settings::default()
        }
        .sanitized();

        assert_eq!(cfg.excluded_apps, ["editor.exe", "notepad.exe"]);
        assert_eq!(
            normalize_excluded_app("C:/Apps/Code.EXE"),
            Some("code.exe".into())
        );
        assert_eq!(normalize_excluded_app("chrome"), Some("chrome.exe".into()));
        assert_eq!(
            normalize_excluded_app("C:/Apps/Éditor.exe"),
            Some("éditor.exe".into())
        );
        assert_eq!(normalize_excluded_app("chrome*"), None);
    }

    #[test]
    fn lista_de_apps_excluidos_tem_limite_de_128_itens() {
        let cfg = Settings {
            excluded_apps: (0..140).map(|i| format!("app{i}.exe")).collect(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(cfg.excluded_apps.len(), 128);
    }

    #[test]
    fn grava_settings_com_substituicao_atomica() {
        let dir = std::env::temp_dir().join(format!("rayclip-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, "versao anterior").unwrap();

        Settings::write_file_atomic(&path, "{\"maxEntries\":500}").unwrap();

        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(saved, "{\"maxEntries\":500}");
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            1,
            "o temporario precisa ser removido depois da troca"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migra_atalhos_antigos_de_backspace() {
        let mut cfg = Settings::default();
        cfg.in_app_keys.delete = "Ctrl+Backspace".into();
        cfg.in_app_keys.clear_all = "Ctrl+Shift+Backspace".into();
        cfg.migrate();
        assert_eq!(cfg.in_app_keys.delete, "Delete");
        assert_eq!(cfg.in_app_keys.clear_all, "Ctrl+Shift+Delete");
    }

    #[test]
    fn migra_so_o_que_e_antigo() {
        let mut cfg = Settings::default();
        cfg.in_app_keys.delete = "Ctrl+D".into();
        cfg.migrate();
        assert_eq!(cfg.in_app_keys.delete, "Ctrl+D");
    }

    #[test]
    fn arquivo_sem_schema_recebe_migracoes_e_saneamento() {
        let dir =
            std::env::temp_dir().join(format!("rayclip-settings-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            r##"{"hoverPreview":true,"bgOpacity":1.0,"maxEntries":999999,"theme":"not-a-theme"}"##,
        )
        .unwrap();

        let cfg = Settings::load_file(&path);
        assert!(!cfg.hover_preview);
        assert_eq!(cfg.bg_opacity, 0.55);
        assert_eq!(cfg.max_entries, 20_000);
        assert_eq!(cfg.theme, Settings::default().theme);
        assert_eq!(cfg.schema, SCHEMA);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
