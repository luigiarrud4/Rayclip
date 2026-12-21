//! Busca e ordenação **no Rust** (§8.44).
//!
//! Antes a página recebia todas as entradas (1,8 MB, ~33 ms de serialização) e
//! filtrava em JS. Aqui o filtro e a ordem acontecem antes de responder, então
//! o IPC leva só o que vai aparecer.
//!
//! As regras são as mesmas que estavam em `src/lib/format.ts`:
//!
//! 1. texto/vínculo antes de imagem que só casou pelo OCR;
//! 2. dentro do tipo, fixados primeiro;
//! 3. casamento exato, depois início, depois começo de palavra, depois meio;
//! 4. recência (a lista de origem já vem da mais recente).
//!
//! O teste `ordem_igual_a_antiga` guarda a paridade com a versão em JS.

use crate::store::Entry;

/// Minúsculas e sem acento: "Café São Paulo" casa com "cafe sao".
///
/// O JS usa `normalize("NFD")`; aqui a tabela cobre Latin-1 + Latin Extended-A,
/// que é o que aparece em texto de clipboard (português, espanhol, francês,
/// alemão, escandinavo, polonês, tcheco…).
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let t = match c {
            'À'..='Å' | 'à'..='å' | 'Ā' | 'ā' | 'Ă' | 'ă' | 'Ą' | 'ą' => 'a',
            'Ç' | 'ç' | 'Ć' | 'ć' | 'Ĉ' | 'ĉ' | 'Ċ' | 'ċ' | 'Č' | 'č' => 'c',
            'Ď' | 'ď' | 'Đ' | 'đ' => 'd',
            'È'..='Ë' | 'è'..='ë' | 'Ē' | 'ē' | 'Ĕ' | 'ĕ' | 'Ė' | 'ė' | 'Ę' | 'ę' | 'Ě' | 'ě' => {
                'e'
            }
            'Ĝ' | 'ĝ' | 'Ğ' | 'ğ' | 'Ġ' | 'ġ' | 'Ģ' | 'ģ' => 'g',
            'Ĥ' | 'ĥ' | 'Ħ' | 'ħ' => 'h',
            'Ì'..='Ï' | 'ì'..='ï' | 'Ĩ' | 'ĩ' | 'Ī' | 'ī' | 'Ĭ' | 'ĭ' | 'Į' | 'į' | 'İ' | 'ı' => {
                'i'
            }
            'Ĵ' | 'ĵ' => 'j',
            'Ķ' | 'ķ' => 'k',
            'Ĺ' | 'ĺ' | 'Ļ' | 'ļ' | 'Ľ' | 'ľ' | 'Ŀ' | 'ŀ' | 'Ł' | 'ł' => 'l',
            'Ñ' | 'ñ' | 'Ń' | 'ń' | 'Ņ' | 'ņ' | 'Ň' | 'ň' => 'n',
            'Ò'..='Ö' | 'ò'..='ö' | 'Ō' | 'ō' | 'Ŏ' | 'ŏ' | 'Ő' | 'ő' => 'o',
            'Ŕ' | 'ŕ' | 'Ŗ' | 'ŗ' | 'Ř' | 'ř' => 'r',
            'Ś' | 'ś' | 'Ŝ' | 'ŝ' | 'Ş' | 'ş' | 'Š' | 'š' => 's',
            'Ţ' | 'ţ' | 'Ť' | 'ť' | 'Ŧ' | 'ŧ' => 't',
            'Ù'..='Ü'
            | 'ù'..='ü'
            | 'Ũ'
            | 'ũ'
            | 'Ū'
            | 'ū'
            | 'Ŭ'
            | 'ŭ'
            | 'Ů'
            | 'ů'
            | 'Ű'
            | 'ű'
            | 'Ų'
            | 'ų' => 'u',
            'Ŵ' | 'ŵ' => 'w',
            'Ý' | 'ý' | 'ÿ' | 'Ŷ' | 'ŷ' | 'Ÿ' => 'y',
            'Ź' | 'ź' | 'Ż' | 'ż' | 'Ž' | 'ž' => 'z',
            'ß' => 's',
            _ => c.to_ascii_lowercase(),
        };
        out.push(t);
    }
    out
}

/// Filtro das "chips" de tipo da barra superior.
pub fn matches_filter(e: &Entry, filter: &str) -> bool {
    match filter {
        "text" => e.kind == "text",
        "image" => e.kind == "image",
        // Link cuja capa é o loop mp4/webm da página de GIF (Klipy, Tenor,
        // Giphy) **é** vídeo para o filtro: é animado, toca como vídeo e o
        // usuário o trata como vídeo.
        "video" => e.kind == "video" || e.link.as_ref().is_some_and(|l| l.cover_video),
        "file" => matches!(
            e.kind.as_str(),
            "file" | "files" | "pdf" | "video" | "audio" | "archive"
        ),
        "link" => e.kind == "link",
        "email" => e.kind == "email",
        "color" => e.kind == "color",
        _ => true,
    }
}

/// Limite de memória para os campos normalizados mantidos em cache. Conteúdos
/// maiores continuam pesquisáveis, mas são normalizados sob demanda em vez de
/// duplicarem indefinidamente a memória do processo.
const CACHE_MAX_BYTES: usize = 32 * 1024 * 1024;
const CACHE_MAX_ENTRIES: usize = 6000;
const CACHE_WARM_MAX_ENTRY_BYTES: usize = 64 * 1024;

/// Campos já dobrados (minúsculos, sem acento) de uma entrada.
///
/// A normalização fica em cache dentro de um orçamento global de memória; campos
/// grandes continuam pesquisáveis sem exigir uma segunda cópia permanente.
struct Campos {
    /// Assinatura de todos os campos usados na busca. Renomear ou concluir OCR
    /// não altera necessariamente `created_at`/`hash` do conteúdo.
    stamp: u64,
    visiveis: [String; 4],
    ocr: Option<String>,
}

fn dobra_campo(txt: &str) -> String {
    fold(txt)
}

fn monta_campos(e: &Entry) -> Campos {
    let stamp = stamp_campos(e);
    Campos {
        stamp,
        visiveis: [
            // O título sintético das imagens ("Image (data)") **não** entra: ele
            // muda com o idioma e procurar "image" casando com toda imagem era
            // ruído.
            dobra_campo(&e.title),
            dobra_campo(e.text.as_deref().unwrap_or("")),
            dobra_campo(&e.paths.join(" ")),
            dobra_campo(e.source.as_deref().unwrap_or("")),
        ],
        ocr: e.ocr_text.as_deref().map(dobra_campo),
    }
}

fn stamp_campos(e: &Entry) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    e.title.hash(&mut h);
    e.text.hash(&mut h);
    e.paths.hash(&mut h);
    e.source.hash(&mut h);
    e.ocr_text.hash(&mut h);
    h.finish()
}

struct CacheBusca {
    mapa: std::collections::HashMap<String, std::sync::Arc<Campos>>,
    bytes: usize,
}

fn cache() -> &'static std::sync::Mutex<CacheBusca> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<CacheBusca>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        std::sync::Mutex::new(CacheBusca {
            mapa: std::collections::HashMap::new(),
            bytes: 0,
        })
    })
}

fn tamanho_campos(c: &Campos) -> usize {
    c.visiveis.iter().map(String::len).sum::<usize>() + c.ocr.as_ref().map_or(0, String::len)
}

/// Campos dobrados da entrada, do cache quando possível.
fn campos(e: &Entry) -> std::sync::Arc<Campos> {
    let stamp = stamp_campos(e);
    if let Ok(cache) = cache().lock() {
        if let Some(c) = cache.mapa.get(&e.id) {
            if c.stamp == stamp {
                return c.clone();
            }
        }
    }
    let novo = std::sync::Arc::new(monta_campos(e));
    let bytes = tamanho_campos(&novo);
    // Um documento individual maior que o orçamento não entra no cache. Ele
    // ainda é pesquisado integralmente nesta consulta, sem cópia persistente.
    if bytes > CACHE_MAX_BYTES {
        if let Ok(mut cache) = cache().lock() {
            if let Some(anterior) = cache.mapa.remove(&e.id) {
                cache.bytes = cache.bytes.saturating_sub(tamanho_campos(&anterior));
            }
        }
        return novo;
    }
    if let Ok(mut mapa) = cache().lock() {
        if let Some(c) = mapa.mapa.get(&e.id) {
            if c.stamp == stamp {
                return c.clone();
            }
        }
        if let Some(anterior) = mapa.mapa.remove(&e.id) {
            mapa.bytes = mapa.bytes.saturating_sub(tamanho_campos(&anterior));
        }
        // Não expulsar todo o cache quando o orçamento acabar: preservar os
        // documentos já aquecidos evita thrashing a cada tecla.
        if mapa.mapa.len() >= CACHE_MAX_ENTRIES
            || mapa.bytes.saturating_add(bytes) > CACHE_MAX_BYTES
        {
            return novo;
        }
        mapa.bytes = mapa.bytes.saturating_add(bytes);
        mapa.mapa.insert(e.id.clone(), novo.clone());
    }
    novo
}

/// Aquece o cache (chamado numa thread de fundo ao abrir o histórico): a
/// primeira tecla digitada não paga a dobra de tudo.
pub fn aquecer(entries: &[Entry]) {
    crate::win32::thread_below_normal();
    for e in entries {
        let bytes = e.title.len()
            + e.text.as_deref().map_or(0, str::len)
            + e.paths.iter().map(String::len).sum::<usize>()
            + e.source.as_deref().map_or(0, str::len)
            + e.ocr_text.as_deref().map_or(0, str::len);
        // Não fazer uma segunda leitura/dobra de documentos grandes na
        // inicialização. Eles serão normalizados sob demanda quando pesquisados.
        if bytes <= CACHE_WARM_MAX_ENTRY_BYTES {
            let _ = campos(e);
        }
    }
}

/// Divide a consulta em termos independentes. Como no Everything, a ordem dos
/// termos não importa e todos precisam aparecer em algum campo pesquisável.
fn termos_busca(q: &str) -> Vec<&str> {
    q.split_whitespace()
        .filter(|termo| !termo.is_empty())
        .collect()
}

/// Melhor posição de um termo nos campos visíveis ou no OCR. O booleano indica
/// que o termo só foi encontrado no OCR (e, portanto, deve ficar atrás).
fn rank_termo(c: &Campos, termo: &str) -> Option<(u8, bool)> {
    let visivel = c
        .visiveis
        .iter()
        .map(|f| hit_rank(f, termo))
        .min()
        .unwrap_or(9);
    if visivel != 9 {
        return Some((visivel, false));
    }
    let ocr = hit_rank(c.ocr.as_deref().unwrap_or(""), termo);
    (ocr != 9).then_some((ocr, true))
}

fn casa(c: &Campos, q: &str) -> bool {
    let termos = termos_busca(q);
    !termos.is_empty() && termos.iter().all(|termo| rank_termo(c, termo).is_some())
}

#[cfg(test)]
pub fn matches_query(e: &Entry, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    casa(&campos(e), q)
}

/// True quando a busca só casou com o texto lido de dentro da imagem.
#[cfg(test)]
pub fn matched_only_in_ocr(e: &Entry, q: &str) -> bool {
    let c = campos(e);
    if q.is_empty() {
        return false;
    }
    let Some(ocr) = c.ocr.as_deref() else {
        return false;
    };
    let termos = termos_busca(q);
    !termos.is_empty()
        && termos
            .iter()
            .all(|termo| c.visiveis.iter().all(|f| hit_rank(f, termo) == 9) && ocr.contains(termo))
}

/// Posição do casamento dentro de um campo:
/// 0 = igual, 1 = começa com, 2 = começa uma palavra, 3 = no meio, 9 = não achou.
fn hit_rank(hay: &str, q: &str) -> u8 {
    if hay.is_empty() {
        return 9;
    }
    let Some(i) = hay.find(q) else { return 9 };
    if i == 0 {
        return if hay.len() == q.len() { 0 } else { 1 };
    }
    // `char_indices` para não cortar no meio de um acento.
    let antes = hay[..i].chars().next_back().unwrap_or(' ');
    if " \t\n-_/\\.,;:()[]{}'\"<>@#$%&*+=!?|~^`".contains(antes) {
        2
    } else {
        3
    }
}

fn score(e: &Entry, c: &Campos, q: &str) -> u32 {
    let termos = termos_busca(q);
    let mut soma_rank = 0u32;
    let mut maior_rank = 0u32;
    let mut termos_ocr = 0u32;
    for termo in termos {
        let Some((rank, so_ocr)) = rank_termo(c, termo) else {
            return u32::MAX;
        };
        soma_rank += rank as u32;
        maior_rank = maior_rank.max(rank as u32);
        termos_ocr += u32::from(so_ocr);
    }

    // A frase na ordem digitada é a correspondência mais forte; em seguida vêm
    // os mesmos termos encontrados em qualquer ordem. Termos via OCR ficam por
    // último, preservando a preferência por texto/título/URL visíveis.
    let frase = c.visiveis.iter().any(|f| f.contains(q));
    termos_ocr * 10_000
        + if e.pinned { 0 } else { 1_000 }
        + if frase { 0 } else { 100 }
        + soma_rank * 10
        + maior_rank
}

/// Aplica filtro + busca + ordem e recorta a página pedida.
///
/// Devolve `(itens da página, total de casados)`. A ordem é **estável**, então
/// empate mantém a recência que veio do banco.
pub fn filtrar<'a>(
    todos: &[&'a Entry],
    query: &str,
    filter: &str,
    offset: usize,
    limit: usize,
) -> (Vec<&'a Entry>, usize) {
    let q = fold(query.trim());
    let tem_busca = !termos_busca(&q).is_empty();
    let mut casados: Vec<(u32, &'a Entry)> = Vec::new();
    for &e in todos {
        if !matches_filter(&e, filter) {
            continue;
        }
        if !tem_busca {
            casados.push((0, e));
            continue;
        }
        let c = campos(e);
        if !casa(&c, &q) {
            continue;
        }
        let nota = score(e, &c, &q);
        casados.push((nota, e));
    }
    if tem_busca {
        // `sort_by_key` é estável: empate mantém a recência que veio do banco.
        casados.sort_by_key(|(nota, _)| *nota);
    }
    let total = casados.len();
    let itens = casados
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|(_, e)| e)
        .collect();
    (itens, total)
}

#[cfg(test)]
mod testes {
    use super::*;

    fn e(id: &str, kind: &str, title: &str, text: &str, ts: i64) -> Entry {
        Entry {
            id: id.to_string(),
            kind: kind.to_string(),
            title: title.to_string(),
            text: Some(text.to_string()),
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
            size_bytes: 0,
            created_at: ts,
            pinned: false,
            pin_order: 0,
            hash: String::new(),
        }
    }

    #[test]
    fn fold_tira_acento_e_caixa() {
        assert_eq!(fold("Café São Paulo ÀÉÎÕÜ Ç"), "cafe sao paulo aeiou c");
    }

    #[test]
    fn busca_casa_com_acento_nos_dois_sentidos() {
        let x = e("1", "text", "", "coração de mãe", 1);
        assert!(matches_query(&x, &fold("coracao")));
        let y = e("2", "text", "", "coracao de mae", 1);
        assert!(matches_query(&y, &fold("coração")));
    }

    #[test]
    fn busca_termos_em_qualquer_ordem_e_com_prefixos_parciais() {
        let item = e(
            "github-kitlugia",
            "link",
            "https://github.com/lugiarrud4/KitLugia",
            "Repositório do projeto",
            1,
        );
        assert!(matches_query(&item, "kitlu github"));
        assert!(matches_query(&item, &fold("GITHUB kitlugia")));
        assert!(!matches_query(&item, "github projeto inexistente"));
        let refs = vec![&item];
        let (itens, total) = filtrar(&refs, "GITHUB kitlugia", "all", 0, 10);
        assert_eq!(total, 1);
        assert_eq!(itens[0].id, "github-kitlugia");
    }

    #[test]
    fn termos_da_busca_podem_aparecer_em_campos_diferentes() {
        let item = e(
            "campos-separados",
            "link",
            "https://github.com/exemplo",
            "Projeto KitLugia",
            1,
        );
        assert!(matches_query(&item, "kitlugia github"));
    }

    #[test]
    fn frase_na_ordem_digitada_tem_preferencia_sobre_termos_soltos() {
        let frase = e("frase", "link", "github kitlugia projeto", "", 1);
        let soltos = e("soltos", "link", "kitlugia projeto", "github.com", 2);
        let todos = vec![soltos, frase];
        let refs: Vec<&Entry> = todos.iter().collect();
        let (itens, total) = filtrar(&refs, "github kitlugia", "all", 0, 10);
        assert_eq!(total, 2);
        assert_eq!(itens[0].id, "frase");
    }

    #[test]
    fn resultados_visiveis_ficam_antes_dos_que_dependem_de_ocr() {
        let visivel = e("visivel", "link", "https://github.com/kitlugia", "", 1);
        let mut ocr = e("ocr", "image", "captura", "", 2);
        ocr.ocr_text = Some("github kitlugia".into());
        let todos = vec![ocr, visivel];
        let refs: Vec<&Entry> = todos.iter().collect();

        let (itens, total) = filtrar(&refs, "github kitlugia", "all", 0, 10);
        assert_eq!(total, 2);
        assert_eq!(itens[0].id, "visivel");
        assert_eq!(itens[1].id, "ocr");
    }

    #[test]
    fn filtro_por_tipo() {
        let img = e("1", "image", "", "", 1);
        let link = e("2", "link", "https://x", "", 1);
        let pdf = e("3", "pdf", "a.pdf", "", 1);
        assert!(!matches_filter(&img, "text"));
        assert!(matches_filter(&img, "image"));
        assert!(matches_filter(&link, "link"));
        let video = e("4", "video", "a.mp4", "", 1);
        assert!(matches_filter(&video, "video"));
        assert!(!matches_filter(&video, "image"));
        assert!(matches_filter(&pdf, "file"));
        assert!(matches_filter(&pdf, "all"));
    }

    #[test]
    fn ordem_igual_a_antiga() {
        // Mesmo conjunto do teste em JS: exato > prefixo > começo de palavra >
        // meio, e texto antes de OCR.
        let exato = e("exato", "text", "nota", "nota", 10);
        let prefixo = e("prefixo", "text", "nota fiscal", "", 20);
        let palavra = e("palavra", "text", "minha nota fiscal", "", 30);
        let meio = e("meio", "text", "annotar", "", 40);
        let mut ocr = e("ocr", "image", "", "", 50);
        ocr.ocr_text = Some("nota".to_string());
        let todos = vec![meio, palavra, ocr, prefixo, exato]; // ordem por recência
        let refs: Vec<&Entry> = todos.iter().collect();
        let (itens, total) = filtrar(&refs, "nota", "all", 0, 50);
        assert_eq!(total, 5);
        let ids: Vec<&str> = itens.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, vec!["exato", "prefixo", "palavra", "meio", "ocr"]);
    }

    #[test]
    fn fixado_sobe_dentro_do_mesmo_tipo() {
        let mut a = e("a", "text", "nota a", "", 99);
        a.pinned = true;
        let b = e("b", "text", "nota b", "", 100);
        let todos = vec![b, a];
        let refs: Vec<&Entry> = todos.iter().collect();
        let (itens, _) = filtrar(&refs, "nota", "all", 0, 10);
        assert_eq!(itens[0].id, "a");
    }

    #[test]
    fn paginacao_devolve_total_e_recorta() {
        let todos: Vec<Entry> = (0..10)
            .map(|i| e(&format!("e{i}"), "text", "abc", "", 100 - i as i64))
            .collect();
        let refs: Vec<&Entry> = todos.iter().collect();
        let (p0, total) = filtrar(&refs, "abc", "all", 0, 4);
        assert_eq!((p0.len(), total), (4, 10));
        let (p2, _) = filtrar(&refs, "abc", "all", 8, 4);
        assert_eq!(p2.len(), 2);
    }

    #[test]
    fn busca_encontra_texto_depois_de_quatro_kib() {
        let mut item = e("texto-longo", "text", "documento", &"x".repeat(4096), 1);
        item.text = Some(format!("{} AlvoFinal-Texto", "x".repeat(4096)));
        assert!(matches_query(&item, "alvofinal-texto"));
    }

    #[test]
    fn busca_encontra_ocr_depois_de_quatro_kib_com_unicode() {
        let mut item = e("ocr-longo", "image", "captura", "", 1);
        item.ocr_text = Some(format!("{} Palavra-chave", "🙂é".repeat(1400)));
        assert!(matches_query(&item, "palavra-chave"));
    }

    #[test]
    fn filtragem_retorna_a_entrada_completa_para_projecao_posterior() {
        let texto = format!("{} termo-final", "x".repeat(4096));
        let item = e("texto-completo", "text", "documento", &texto, 1);
        let todos = vec![item];
        let refs: Vec<&Entry> = todos.iter().collect();
        let (itens, total) = filtrar(&refs, "termo-final", "all", 0, 10);

        assert_eq!(total, 1);
        assert_eq!(itens[0].text.as_deref(), Some(texto.as_str()));
    }

    #[test]
    fn so_ocr_marca_a_entrada() {
        let mut img = e("i", "image", "foto", "", 1);
        img.ocr_text = Some("recibo do mercado".to_string());
        assert!(matched_only_in_ocr(&img, "mercado"));
        // "foto" aparece no título, então não é "só OCR".
        assert!(!matched_only_in_ocr(&img, "foto"));
    }

    #[test]
    fn alteracoes_em_campos_pesquisaveis_invalidam_cache() {
        let mut item = e(
            "cache-fields-mutation",
            "text",
            "titulo antigo",
            "texto antigo",
            1,
        );
        assert!(matches_query(&item, "titulo antigo"));
        assert!(!matches_query(&item, "titulo novo"));
        item.title = "titulo novo".into();
        assert!(matches_query(&item, "titulo novo"));

        assert!(!matches_query(&item, "ocr novo"));
        item.ocr_text = Some("texto ocr novo".into());
        assert!(matches_query(&item, "ocr novo"));
    }
}
