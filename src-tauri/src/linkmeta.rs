//! Metadados de links, como o Raycast mostra: título do site, favicon e capa
//! (Open Graph). Busca uma única vez e guarda em cache no próprio registro.

use serde::{Deserialize, Serialize};

/// Favicon maior que isso é raro; acima do limite o ICO chega truncado.
const ICON_MAX: usize = 400_000;

/// Versão do buscador de metadados (ver `LinkMeta::fetch_v`).
pub const FETCH_VERSION: u32 = 8;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkMeta {
    pub title: Option<String>,
    pub description: Option<String>,
    pub site_name: Option<String>,
    /// Favicon em data URL (pequeno, cabe no JSON).
    pub icon: Option<String>,
    /// Capa (`og:image`) servida por `http://rayclip.localhost/cover/<hash>`.
    pub image_path: Option<String>,
    /// A capa é um **vídeo** (loop `.mp4`/`.webm`, o que Klipy/Tenor/Giphy
    /// usam por trás de uma página de GIF): a interface toca em
    /// `<video muted loop autoplay>` em vez de `<img>`. É o mesmo que o Discord
    /// faz — GIF de 20 MB vira um mp4 de 2 MB que toca sem gastar CPU.
    #[serde(default)]
    pub cover_video: bool,
    /// A capa é um **GIF de verdade** (imagem animada, não o loop mp4): a
    /// interface deixa clicar para rebobinar (GIF não tem seek de verdade).
    #[serde(default)]
    pub cover_gif: bool,
    pub url: Option<String>,
    /// Já tentamos buscar metadados e o site não entregou título (bloqueio de
    /// bot, página só de JS). Evita re-tentar a mesma URL a cada abertura.
    #[serde(default)]
    pub tried: bool,
    /// Versão do buscador que gravou isto. Quando o buscador melhora (mais
    /// cabeçalhos, plano B pelo curl), a versão sobe e as entradas sem título
    /// ganham **uma** nova tentativa, em vez de ficarem presas no fracasso.
    #[serde(default)]
    pub fetch_v: Option<u32>,
}

/// Destino aceitavel para uma requisicao automatica?
///
/// O Rayclip busca metadados de qualquer link copiado - inclusive um link que
/// outra pessoa escreveu. Sem esta barreira, copiar
/// `http://192.168.0.1/admin` (ou `http://localhost:8080`) faria o app bater
/// dentro da rede local: o classico SSRF. So passa **http/https** para um host
/// que resolva **exclusivamente** para enderecos publicos.
/// Teto para capa de **mídia direta**. GIFs maiores que os antigos 12 MB também
/// precisam ser aceitos; o limite continua explícito para manter memória finita.
const MIDIA_MAX: usize = 24 * 1024 * 1024;

/// Teto de capa de **página**. O teto antigo (900 KB) cortava o GIF no meio com
/// `read_to_end().take()`: o arquivo era gravado truncado e o cartão mostrava
/// um GIF parado, pela metade ou em branco — foi o "alguns GIFs não carregam
/// corretamente". Agora o download é o arquivo inteiro e, se passar do teto, a
/// capa é **recusada** (imagem nenhuma é melhor que meia imagem).
const CAPA_MAX: usize = 24 * 1024 * 1024;

/// Guarda os bytes da capa em `media/covers/<hash da URL>` e devolve a URL do
/// protocolo próprio. Bytes **crus**: um GIF animado continua animado (é o que
/// faz o link colado aparecer se mexendo, como no Discord).
fn guarda_capa(media: &std::path::Path, img_url: &str, bytes: &[u8]) -> Option<String> {
    let key = cover_key(img_url)?;
    if !crate::media_crypto::write(media, "covers", &key, bytes) {
        return None;
    }
    Some(format!("http://rayclip.localhost/cover/{key}"))
}

/// A URL é um arquivo de mídia direto (`.gif`, `.webp`, `.png`, `.mp4`…)?
///
/// Link colado que **é** a mídia, não uma página: um `.../gato.gif` do tenor.
/// A extensão é o sinal barato; o `Content-Type` confirma depois.
fn extensao_de_midia(url: &str) -> Option<&'static str> {
    let sem_query = url.split(['?', '#']).next().unwrap_or(url);
    let ext = sem_query.rsplit('.').next()?.to_lowercase();
    match ext.as_str() {
        "gif" | "webp" | "png" | "jpg" | "jpeg" | "avif" => Some("imagem"),
        "mp4" | "webm" | "mov" => Some("video"),
        _ => None,
    }
}

/// Baixa a primeira candidata que der certo e guarda como capa.
///
/// Devolve `(url local, é vídeo)`. Descarta download **truncado** (bateu no
/// teto) em vez de gravar meia imagem — era o defeito do teto de 900 KB.
pub fn baixar_capa(
    media: &std::path::Path,
    base: &str,
    candidatas: &[String],
) -> Option<(String, bool, bool)> {
    for bruta in candidatas {
        let alvo = resolve(base, bruta);
        if !url_permitida(&alvo) {
            continue;
        }
        let Some((ct, bytes)) = http_get(&alvo, CAPA_MAX) else {
            continue;
        };
        let video = capa_e_video(&bytes);
        let gif = !video && bytes.starts_with(b"GIF8");
        if !video && !gif && sniff_ext(&bytes, &ct).is_none() {
            continue;
        }
        if bytes.len() >= CAPA_MAX {
            continue; // veio pela metade
        }
        if let Some(url_capa) = guarda_capa(media, &alvo, &bytes) {
            return Some((url_capa, video, gif));
        }
    }
    None
}

pub fn url_permitida(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url.trim()) else {
        return false;
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return false;
    }
    // A URL vem do clipboard. Userinfo e parsing manual de autoridade
    // permitiam ambiguidades como `user@host` e barras invertidas.
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    parsed.host_str().is_some_and(host_publico)
}

fn host_publico(host: &str) -> bool {
    use std::net::{IpAddr, ToSocketAddrs};
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if h.is_empty() {
        return false;
    }
    for sufixo in [
        ".localhost",
        ".local",
        ".internal",
        ".lan",
        ".home.arpa",
        ".intranet",
    ] {
        if h == "localhost" || h.ends_with(sufixo) {
            return false;
        }
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return ip_publico(ip);
    }
    // Nome de maquina da rede local (sem dominio) ou forma numerica estranha
    // (`127.1`, `0x7f.0.0.1`) nao passam.
    if !h.contains('.') || h.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return false;
    }
    // Resolve agora: se **qualquer** endereco for interno, o host inteiro cai
    // (evita nome publico apontando para 127.0.0.1). Nao resolver = nao pedir.
    match (h.as_str(), 0u16).to_socket_addrs() {
        Ok(addrs) => {
            let mut vistos = 0;
            for a in addrs {
                vistos += 1;
                if !ip_publico(a.ip()) {
                    return false;
                }
            }
            vistos > 0
        }
        Err(_) => false,
    }
}

fn ip_publico(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr::{V4, V6};
    match ip {
        V4(v4) => {
            let o = v4.octets();
            !(o[0] == 0                                          // 0.0.0.0/8
                || o[0] == 10                                     // 10/8 privado
                || (o[0] == 100 && (64..128).contains(&o[1]))     // 100.64/10 CGNAT
                || o[0] == 127                                    // loopback
                || (o[0] == 169 && o[1] == 254)                   // link-local
                || (o[0] == 172 && (16..32).contains(&o[1]))      // 172.16/12
                || (o[0] == 192 && o[1] == 168)                   // 192.168/16
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)        // 192.0.0/24 IETF
                || (o[0] == 192 && o[1] == 0 && o[2] == 2)        // documentacao
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19))    // benchmark
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)     // documentacao
                || (o[0] == 203 && o[1] == 0 && o[2] == 113)      // documentacao
                || o[0] >= 224) // multicast/reservado
        }
        V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return ip_publico(V4(v4));
            }
            let s = v6.segments();
            (s[0] & 0xe000 == 0x2000)
                && !(v6.is_loopback()                        // ::1
                || v6.is_unspecified()                // ::
                || s[0] & 0xff00 == 0xff00            // ff00::/8 multicast
                || s[0] & 0xfe00 == 0xfc00            // fc00::/7 unique local
                || s[0] & 0xffc0 == 0xfe80            // fe80::/10 link local
                || s[0] & 0xffc0 == 0xfec0            // fec0::/10 site local
                || (s[0] == 0x2001 && s[1] == 0x0db8) // documentacao
                || (s[0] == 0x2001 && s[1] <= 0x01ff) // IETF special-purpose
                || s[0] == 0x2002                     // 6to4 (encapsula IPv4)
                || (s[0] == 0x2001 && s[1] == 0)      // Teredo
                || (s[0] == 0x0064 && s[1] == 0xff9b) // NAT64 well-known
                || (s[0] == 0x3fff && s[1] & 0xf000 == 0)) // documentacao RFC 9637
        }
    }
}

fn resolve_public(netloc: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
    use std::net::ToSocketAddrs;
    let addresses: Vec<std::net::SocketAddr> = netloc.to_socket_addrs()?.collect();
    if addresses.is_empty() || addresses.iter().any(|a| !ip_publico(a.ip())) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "link host resolved to a non-public address",
        ));
    }
    Ok(addresses)
}

/// GET/HEAD com a guarda aplicada **a cada salto**: o `Location` de um 3xx e
/// revalidado antes de ser seguido (um site publico pode redirecionar para
/// `http://127.0.0.1`). Devolve a URL efetiva e a resposta final.
fn pedir(url: &str, head: bool, html: bool) -> Option<(String, ureq::Response)> {
    const MAX_SALTOS: usize = 5;
    let mut atual = norm_url(url);
    for salto in 0..=MAX_SALTOS {
        if !url_permitida(&atual) {
            crate::log(&format!(
                "link: destino nao publico bloqueado ({} salto {})",
                host_of(&atual),
                salto
            ));
            return None;
        }
        let req = if head {
            agent().head(&atual)
        } else {
            agent().get(&atual)
        };
        let req = if html {
            req.set(
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            )
            .set("Accept-Language", "pt-BR,pt;q=0.9,en-US;q=0.8,en;q=0.7")
            .set("Upgrade-Insecure-Requests", "1")
        } else {
            req
        };
        let resp = req.call().ok()?;
        if !(300..400).contains(&resp.status()) {
            return Some((atual, resp));
        }
        let local = resp.header("location")?.to_string();
        atual = resolve(&atual, &local);
    }
    None
}

fn http_get(url: &str, max: usize) -> Option<(String, Vec<u8>)> {
    use std::io::Read;
    let (_, resp) = pedir(url, false, false)?;
    let ctype = resp.header("content-type").unwrap_or("").to_string();
    let mut buf: Vec<u8> = Vec::new();
    resp.into_reader()
        .take(max.saturating_add(1) as u64)
        .read_to_end(&mut buf)
        .ok()?;
    // Reading max+1 distinguishes a complete response from a truncated one.
    // A partial favicon must never enter the persistent cache as if valid.
    if buf.is_empty() || buf.len() > max {
        return None;
    }
    Some((ctype, buf))
}

/// Só o cabeçalho: evita baixar centenas de KB de um CDN só para descobrir
/// que o link não é uma página HTML.
fn head_ct(url: &str) -> Option<String> {
    let (_, resp) = pedir(url, true, false)?;
    Some(resp.header("content-type").unwrap_or("").to_string())
}

fn http_get_final(url: &str, max: usize) -> Option<(String, String, Vec<u8>)> {
    use std::io::Read;
    let (final_url, resp) = pedir(url, false, false)?;
    let ctype = resp.header("content-type").unwrap_or("").to_string();
    let mut buf: Vec<u8> = Vec::new();
    resp.into_reader()
        .take(max.saturating_add(1) as u64)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.is_empty() || buf.len() > max {
        return None;
    }
    Some((final_url, ctype, buf))
}

fn is_html(ctype: &str) -> bool {
    let c = ctype.to_ascii_lowercase();
    c.contains("text/html") || c.contains("application/xhtml")
}

/// "cdn.discordapp.com" -> "discordapp.com". Usa a Public Suffix List
/// completa (incluindo sufixos privados como github.io), não uma lista manual.
fn registrable(host: &str) -> String {
    psl::domain_str(host).unwrap_or(host).to_string()
}

/// Arquivo de favicon por host: `media/fav/<host>` (conteúdo cru, sem extensão).
fn fav_legacy_file(media: &std::path::Path, host: &str) -> Option<std::path::PathBuf> {
    let safe: String = host
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    if safe.is_empty() {
        return None;
    }
    let dir = media.join("fav");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join(safe))
}

/// Garante o favicon do site em disco e devolve a URL local servida pelo app.
/// Ordem: host -> domínio registrável -> www do registrável. Guarda em cache,
/// então cada site é baixado uma única vez (e o `offline & private` continua
/// valendo, porque a lista nunca busca nada na rede).
pub fn favicon_url(media: &std::path::Path, url: &str) -> Option<String> {
    let host = host_of(url);
    if host.is_empty() {
        return None;
    }
    let legacy = fav_legacy_file(media, &host)?;
    if let Some(bytes) = crate::media_crypto::read(media, "fav", &host, Some(&legacy)) {
        if !bytes.is_empty() && bytes.len() <= ICON_MAX && favicon_cache_valido(&bytes) {
            return Some(format!("http://rayclip.localhost/fav/{host}"));
        }
    }
    let root = registrable(&host);
    let mut candidates = vec![host.clone()];
    if root != host {
        candidates.push(root.clone());
        candidates.push(format!("www.{root}"));
    }
    // caminhos alternativos comuns quando /favicon.ico não existe
    let paths = ["favicon.ico", "favicon.png", "apple-touch-icon.png"];
    // Primeiro só cabeçalhos (HEAD); baixa o primeiro que existir de fato.
    let mut fallback: Option<String> = None;
    for c in &candidates {
        for p in paths {
            let u = format!("https://{c}/{p}");
            let Some(ct) = head_ct(&u) else { continue };
            if !ct.to_ascii_lowercase().starts_with("image/") {
                continue;
            }
            if let Some((ct2, bytes)) = http_get(&u, ICON_MAX) {
                if sniff_ext(&bytes, &ct2).is_some()
                    && crate::media_crypto::write(media, "fav", &host, &bytes)
                {
                    return Some(format!("http://rayclip.localhost/fav/{host}"));
                }
            }
            if fallback.is_none() {
                fallback = Some(u);
            }
        }
    }
    // Servidor que não responde a HEAD: tenta um GET direto no primeiro candidato.
    if let Some(u) = fallback {
        if let Some((ct, bytes)) = http_get(&u, ICON_MAX) {
            if sniff_ext(&bytes, &ct).is_some()
                && crate::media_crypto::write(media, "fav", &host, &bytes)
            {
                return Some(format!("http://rayclip.localhost/fav/{host}"));
            }
        }
    }
    // Sem /favicon.ico na raiz (ex.: cdn.discordapp.com não tem): lê a página
    // inicial do domínio e usa o `<link rel="icon">` que ela declara.
    for c in &candidates {
        let home = format!("https://{c}/");
        let Some((final_url, ct, body)) = http_get_final(&home, 300_000) else {
            continue;
        };
        if !is_html(&ct) {
            continue;
        }
        let html = String::from_utf8_lossy(&body);
        let Some(href) = find_icon(&html) else {
            continue;
        };
        let u = resolve(&final_url, &href);
        let Some((ct2, bytes)) = http_get(&u, ICON_MAX) else {
            continue;
        };
        if sniff_ext(&bytes, &ct2).is_some()
            && crate::media_crypto::write(media, "fav", &host, &bytes)
        {
            return Some(format!("http://rayclip.localhost/fav/{host}"));
        }
    }
    None
}

fn fnv64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Nome do arquivo de capa: hash da URL (estável, sem depender da entrada).
pub fn cover_key(url: &str) -> Option<String> {
    let u = url.trim();
    if u.is_empty() {
        return None;
    }
    Some(format!("{:016x}", fnv64(u)))
}

/// Agente HTTP único: UA de navegador **e** os cabeçalhos que os sites usam
/// para decidir se a requisição é de gente. Sem `Accept`/`Accept-Language`, a
/// Pichau (Cloudflare) respondia 403 e o título nunca chegava.
fn agent() -> &'static ureq::Agent {
    // Reutiliza o mesmo pool de conexões entre favicon, HTML e capas. Criar um
    // Agent por chamada descartava o keep-alive e abria novas conexões TLS para
    // cada HEAD/GET, embora o ureq mantenha um pool compartilhado no Agent.
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::builder()
            .user_agent(UA)
            .timeout(std::time::Duration::from_secs(8))
            // A validação DNS precisa acontecer no resolvedor usado pela conexão.
            // Validar antes e deixar o cliente resolver novamente abre uma janela
            // de DNS rebinding entre a checagem e o connect().
            .resolver(resolve_public)
            // Sem redirecionamento automatico: `pedir()` segue os saltos um a um,
            // validando o destino de cada um (anti-SSRF).
            .redirects(0)
            .build()
    })
}

/// Título de página de bloqueio/desafio (Cloudflare, WAF, manutenção) não é o
/// título do conteúdo — é melhor ficar sem título e mostrar a URL legível.
pub fn titulo_ruim(t: &str) -> bool {
    let s = t.trim().to_ascii_lowercase();
    if s.is_empty() {
        return true;
    }
    const RUINS: [&str; 8] = [
        "just a moment",
        "attention required",
        "access denied",
        "are you a robot",
        "site em manuten",
        "403 forbidden",
        "404 not found",
        "cloudflare",
    ];
    RUINS.iter().any(|r| s.contains(r))
}

/// Metadados mínimos quando a página não responde (bloqueio, timeout, 403):
/// host + favicon do domínio já bastam para a linha e o cartão não ficarem
/// genéricos — e a entrada deixa de ser re-tentada a cada abertura.
pub fn minimal(url: &str, media: &std::path::Path) -> LinkMeta {
    let url = norm_url(url.trim());
    LinkMeta {
        url: Some(url.clone()),
        site_name: Some(host_of(&url)),
        icon: resolve_icon(media, &url, None),
        tried: true,
        fetch_v: Some(FETCH_VERSION),
        ..Default::default()
    }
}

/// Ícone do link: guarda os bytes do `<link rel="icon">` no cache por host e
/// devolve a URL local; sem ícone declarado, cai no favicon do domínio.
pub fn resolve_icon(
    media: &std::path::Path,
    page_url: &str,
    href: Option<String>,
) -> Option<String> {
    let host = host_of(page_url);
    if let Some(h) = href.as_deref() {
        let legacy = fav_legacy_file(media, &host);
        let exists = legacy
            .as_deref()
            .and_then(|p| crate::media_crypto::read(media, "fav", &host, Some(p)))
            .is_some();
        if !exists {
            let u = resolve(page_url, h);
            if let Some((ct, bytes)) = http_get(&u, ICON_MAX) {
                if sniff_ext(&bytes, &ct).is_some() {
                    if crate::media_crypto::write(media, "fav", &host, &bytes) {
                        return Some(format!("http://rayclip.localhost/fav/{host}"));
                    }
                }
            }
        }
    }
    favicon_url(media, page_url)
}

fn norm_url(u: &str) -> String {
    if u.starts_with("http://") || u.starts_with("https://") {
        u.to_string()
    } else {
        format!("https://{u}")
    }
}

fn resolve(base: &str, href: &str) -> String {
    url::Url::parse(base)
        .and_then(|base| base.join(href.trim()))
        .map(|resolved| resolved.to_string())
        .unwrap_or_else(|_| href.trim().to_string())
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

fn attr_value(tag: &str, attr: &str) -> Option<String> {
    let b = tag.as_bytes();
    let needle = attr.as_bytes();
    if needle.is_empty() || b.len() < needle.len() {
        return None;
    }
    let mut start = None;
    for i in 0..=b.len() - needle.len() {
        if !b[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            continue;
        }
        // "data-content" nao e "content": exige limite de nome antes.
        if i > 0 {
            let p = b[i - 1];
            if p.is_ascii_alphanumeric() || p == b'-' || p == b'_' || p == b':' {
                continue;
            }
        }
        let mut j = i + needle.len();
        // `content = "x"` (espaco antes do =) e valido em HTML.
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if j < b.len() && b[j] == b'=' {
            start = Some(j + 1);
            break;
        }
    }
    let mut j = start?;
    while j < b.len() && b[j].is_ascii_whitespace() {
        j += 1;
    }
    if j >= b.len() {
        return None;
    }
    let q = b[j];
    if q == b'"' || q == b'\'' {
        let from = j + 1;
        let end = b[from..].iter().position(|c| *c == q)? + from;
        Some(String::from_utf8_lossy(&b[from..end]).into_owned())
    } else if q == b'>' {
        None
    } else {
        let end = b[j..]
            .iter()
            .position(|c| c.is_ascii_whitespace() || *c == b'>')
            .map(|d| j + d)
            .unwrap_or(b.len());
        Some(String::from_utf8_lossy(&b[j..end]).into_owned())
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';') else {
            out.push_str(rest);
            return out;
        };
        let entity = &rest[1..end];
        let ch = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16)
                .ok()
                .and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Lê metadados por nome exato, aceitando `property`, `name` e `itemprop`.
/// O parser antigo procurava a chave como substring e podia confundir
/// `og:image:width` com `og:image`, além de depender da ordem dos atributos.
fn meta_values(html: &str, keys: &[&str]) -> Vec<String> {
    let mut values = Vec::new();
    for key in keys {
        let mut from = 0usize;
        while from < html.len() {
            let Some(i) = find_ci(&html[from..], "<meta") else {
                break;
            };
            let start = from + i;
            let after = start + 5;
            if html
                .as_bytes()
                .get(after)
                .is_some_and(|c| !c.is_ascii_whitespace() && *c != b'>' && *c != b'/')
            {
                from = after;
                continue;
            }
            let Some(rel_end) = html[after..].find('>') else {
                break;
            };
            let end = after + rel_end;
            let tag = &html[start..end];
            let nome = attr_value(tag, "property")
                .or_else(|| attr_value(tag, "name"))
                .or_else(|| attr_value(tag, "itemprop"));
            if nome
                .as_deref()
                .is_some_and(|nome| nome.eq_ignore_ascii_case(key))
            {
                if let Some(value) = attr_value(tag, "content") {
                    let value = unescape(value.trim());
                    if !value.is_empty() && !values.contains(&value) {
                        values.push(value);
                    }
                }
            }
            from = end + 1;
        }
    }
    values
}

fn meta_content(html: &str, keys: &[&str]) -> Option<String> {
    meta_values(html, keys).into_iter().next()
}

fn json_ld_scalar(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        serde_json::Value::Array(items) => items.iter().find_map(json_ld_scalar),
        serde_json::Value::Object(object) => ["url", "contentUrl", "thumbnailUrl"]
            .iter()
            .find_map(|key| object.get(*key).and_then(json_ld_scalar)),
        _ => None,
    }
}

fn json_ld_scalars(value: &serde_json::Value) -> Vec<String> {
    match value {
        serde_json::Value::String(value) if !value.trim().is_empty() => {
            vec![value.trim().to_string()]
        }
        serde_json::Value::Array(items) => items.iter().flat_map(json_ld_scalars).collect(),
        serde_json::Value::Object(object) => ["url", "contentUrl", "thumbnailUrl"]
            .iter()
            .filter_map(|key| object.get(*key))
            .flat_map(json_ld_scalars)
            .collect(),
        _ => Vec::new(),
    }
}

fn json_ld_find(value: &serde_json::Value, keys: &[&str], out: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(object) => {
            for key in keys {
                if let Some(values) = object
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(key))
                    .map(|(_, value)| json_ld_scalars(value))
                {
                    for value in values {
                        if !out.contains(&value) {
                            out.push(value);
                        }
                    }
                }
            }
            for value in object.values() {
                json_ld_find(value, keys, out);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                json_ld_find(item, keys, out);
            }
        }
        _ => {}
    }
}

/// Extrai dados estruturados Schema.org sem executar JavaScript da página.
/// Vários sites publicam `name`, `description` e `image` apenas em JSON-LD.
fn json_ld_values(html: &str, keys: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(i) = find_ci(&html[from..], "<script") {
        let start = from + i;
        let Some(open_end_rel) = html[start..].find('>') else {
            break;
        };
        let open_end = start + open_end_rel;
        let tag = &html[start..=open_end];
        let is_json_ld =
            attr_value(tag, "type").is_some_and(|t| t.eq_ignore_ascii_case("application/ld+json"));
        let Some(close_rel) = find_ci(&html[open_end + 1..], "</script") else {
            break;
        };
        let close = open_end + 1 + close_rel;
        if is_json_ld {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&html[open_end + 1..close])
            {
                json_ld_find(&value, keys, &mut out);
            }
        }
        from = close + 8;
    }
    out
}

/// Microdata Schema.org: aceita `itemprop` em qualquer elemento (não apenas
/// `<meta>`), inclusive imagens/vídeos cujo valor está em `src`, `poster` ou
/// `content`. Não interpreta HTML como código e limita-se ao documento já
/// recebido pelo fetcher.
fn microdata_values(html: &str, keys: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(relative) = find_ci(&html[from..], "<") {
        let start = from + relative;
        let Some(end_relative) = html[start..].find('>') else {
            break;
        };
        let end = start + end_relative;
        let tag = &html[start..=end];
        if tag.starts_with("</") || tag.starts_with("<!") || tag.starts_with("<?") {
            from = end + 1;
            continue;
        }
        let name = attr_value(tag, "itemprop");
        if name.as_deref().is_some_and(|value| {
            value
                .split_ascii_whitespace()
                .any(|token| keys.iter().any(|key| token.eq_ignore_ascii_case(key)))
        }) {
            let value = [
                "content", "href", "src", "data-src", "poster", "datetime", "value",
            ]
            .iter()
            .find_map(|attribute| attr_value(tag, attribute))
            .map(|value| unescape(value.trim()))
            .filter(|value| !value.is_empty());
            if let Some(value) = value {
                if !out.contains(&value) {
                    out.push(value);
                }
            } else if let Some(tag_name) = tag
                .get(1..)
                .and_then(|value| {
                    value
                        .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                        .next()
                })
                .filter(|value| !value.is_empty())
            {
                let close = format!("</{tag_name}");
                if let Some(close_relative) = find_ci(&html[end + 1..], &close) {
                    let raw = &html[end + 1..end + 1 + close_relative];
                    let mut plain = String::with_capacity(raw.len());
                    let mut in_tag = false;
                    for character in raw.chars() {
                        match character {
                            '<' => in_tag = true,
                            '>' => in_tag = false,
                            _ if !in_tag => plain.push(character),
                            _ => {}
                        }
                    }
                    let value = unescape(plain.trim());
                    if !value.is_empty() && !out.contains(&value) {
                        out.push(value);
                    }
                }
            }
        }
        from = end + 1;
    }
    out
}

fn structured_values(html: &str, keys: &[&str]) -> Vec<String> {
    let mut values = json_ld_values(html, keys);
    for value in microdata_values(html, keys) {
        if !values.contains(&value) {
            values.push(value);
        }
    }
    values
}

fn html_title(html: &str) -> Option<String> {
    let i = find_ci(html, "<title")?;
    let open_end = html[i..].find('>').map(|e| i + e + 1)?;
    let close = find_ci(&html[open_end..], "</title")? + open_end;
    let t = unescape(html[open_end..close].trim());
    if t.is_empty() {
        None
    } else {
        Some(t)
    }
}

fn find_icon(html: &str) -> Option<String> {
    let mut from = 0usize;
    let mut best: Option<((u8, u32), String)> = None;
    while let Some(i) = find_ci(&html[from..], "<link") {
        let s = from + i;
        // `<link>` sem '>' fecha o documento: para, nao abandona o que ja achou.
        let e = match html[s..].find('>') {
            Some(v) => s + v,
            None => break,
        };
        let tag = &html[s..e];
        let rel = attr_value(tag, "rel")
            .unwrap_or_default()
            .to_ascii_lowercase();
        // `rel` é uma lista de tokens: substring match aceitava acidentalmente
        // valores como "noticon" e "mask-icon". `shortcut icon` continua válido.
        let tokens: Vec<&str> = rel.split_ascii_whitespace().collect();
        let rank = if tokens.contains(&"apple-touch-icon") {
            3
        } else if tokens.contains(&"icon") {
            2
        } else {
            0
        };
        if rank > 0 {
            if let Some(href) = attr_value(tag, "href") {
                // Dentro da mesma categoria, prefere o maior tamanho declarado.
                // `any` (SVG escalável) recebe prioridade máxima nessa categoria.
                let sizes = attr_value(tag, "sizes").unwrap_or_default();
                let tamanho = sizes
                    .split_ascii_whitespace()
                    .map(|s| {
                        if s.eq_ignore_ascii_case("any") {
                            u32::MAX
                        } else {
                            s.split_once('x')
                                .or_else(|| s.split_once('X'))
                                .and_then(|(w, h)| {
                                    Some(w.parse::<u32>().ok()?.min(h.parse().ok()?))
                                })
                                .unwrap_or(0)
                        }
                    })
                    .max()
                    .unwrap_or(0);
                let score = (rank, tamanho);
                let melhor = best.as_ref().map_or(true, |b| score > b.0);
                if !href.trim().is_empty() && melhor {
                    best = Some((score, href));
                }
            }
        }
        from = e + 1;
    }
    best.map(|(_, href)| href)
}

/// Descobre o endpoint oEmbed declarado pelo próprio site. O protocolo é
/// especialmente útil em plataformas que não publicam `og:image` completo.
fn find_oembed(html: &str) -> Option<String> {
    let mut from = 0usize;
    while let Some(i) = find_ci(&html[from..], "<link") {
        let start = from + i;
        let Some(rel_end) = html[start..].find('>') else {
            break;
        };
        let end = start + rel_end;
        let tag = &html[start..end];
        let rel = attr_value(tag, "rel").unwrap_or_default();
        let tipo = attr_value(tag, "type").unwrap_or_default();
        let alternativo = rel
            .split_ascii_whitespace()
            .any(|token| token.eq_ignore_ascii_case("alternate"));
        let json = tipo.to_ascii_lowercase().contains("json")
            && tipo.to_ascii_lowercase().contains("oembed");
        if alternativo && json {
            if let Some(href) = attr_value(tag, "href") {
                if !href.trim().is_empty() {
                    return Some(href);
                }
            }
        }
        from = end + 1;
    }
    None
}

fn fetch_oembed(page_url: &str, html: &str) -> Option<serde_json::Value> {
    let endpoint = resolve(page_url, &find_oembed(html)?);
    if !url_permitida(&endpoint) {
        return None;
    }
    let (ctype, bytes) = http_get(&endpoint, 256_000)?;
    if !ctype.to_ascii_lowercase().contains("json") {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn oembed_field(value: &serde_json::Value, keys: &[&str]) -> Option<String> {
    let object = value.as_object()?;
    keys.iter().find_map(|key| {
        object
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .and_then(|(_, value)| json_ld_scalar(value))
    })
}

/// A capa é um vídeo (mp4/mov ou webm)?
///
/// Página de GIF hoje quase sempre oferece o loop em mp4/webm no `og:video`.
pub fn capa_e_video(b: &[u8]) -> bool {
    if b.len() > 12 && &b[4..8] == b"ftyp" {
        return true; // mp4/mov/m4v: caixa `ftyp` no começo
    }
    b.starts_with(b"RIFF") && b.len() > 12 && &b[8..12] == b"WEBM"
}

/// `giphy.com/gifs/<qualquer-coisa>-<ID>` -> `https://media.giphy.com/media/<ID>/giphy.gif`.
///
/// Medido: a página do Giphy, para qualquer cliente que não seja um navegador
/// de verdade, entrega `og:image` = **logo da marca** (um gif genérico de
/// 517x517). O Post de verdade só sai pela URL direta, que responde 200
/// `image/gif` sem chave nenhuma — o id está no fim do slug.
fn giphy_direto(url: &str) -> Option<String> {
    let host = host_of(url);
    if host != "giphy.com" && !host.ends_with(".giphy.com") {
        return None;
    }
    if host.starts_with("media.") || host.starts_with("i.") {
        return None;
    }
    let sem_query = url.split(['?', '#']).next().unwrap_or(url);
    let partes: Vec<&str> = sem_query.split('/').collect();
    let pos = partes.iter().position(|p| *p == "gifs" || *p == "embed")?;
    let slug = *partes.get(pos + 1)?;
    let id = slug.rsplit('-').next()?;
    let id_ok = (8..=40).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric());
    if !id_ok {
        return None;
    }
    Some(format!("https://media.giphy.com/media/{id}/giphy.gif"))
}

fn sniff_ext(bytes: &[u8], ctype: &str) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Some("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return Some("jpg");
    }
    if bytes.starts_with(b"GIF8") {
        return Some("gif");
    }
    if bytes.starts_with(b"RIFF") && bytes.len() > 11 && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    if capa_e_video(bytes) {
        return Some("mp4");
    }
    if bytes.starts_with(&[0, 0, 1, 0]) {
        return Some("ico");
    }
    if let Some(t) = ctype.split(';').next() {
        let t = t.trim().to_lowercase();
        if t.contains("svg") {
            return Some("svg");
        }
        for (key, ext) in [
            ("image/png", "png"),
            ("image/jpeg", "jpg"),
            ("image/gif", "gif"),
            ("image/webp", "webp"),
            ("image/x-icon", "ico"),
            ("video/mp4", "mp4"),
            ("video/webm", "webm"),
            ("image/vnd.microsoft.icon", "ico"),
        ] {
            if t == key {
                return Some(ext);
            }
        }
    }
    None
}

fn favicon_cache_valido(bytes: &[u8]) -> bool {
    if bytes.is_empty() || bytes.len() > ICON_MAX {
        return false;
    }
    if matches!(
        sniff_ext(bytes, ""),
        Some("png" | "jpg" | "gif" | "webp" | "ico")
    ) {
        return true;
    }
    // SVG é texto e não tem magic bytes fixos. Aceita raiz SVG direta ou XML
    // com elemento SVG, mas não confia apenas no Content-Type declarado pelo site.
    let prefix = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    let prefix = prefix.trim_start_matches('\u{feff}').trim_start();
    let lower = prefix.to_ascii_lowercase();
    lower.starts_with("<svg") || (lower.starts_with("<?xml") && lower.contains("<svg"))
}

#[allow(dead_code)]
fn mime_of(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => "image/x-icon",
    }
}

fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.trim_start_matches("www.").to_string()
}

/// Extrai o id de um vídeo do YouTube a partir dos formatos de URL comuns.
pub fn youtube_id(url: &str) -> Option<String> {
    let rest = url.split("://").nth(1).unwrap_or(url).to_string();
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_lowercase();
    let valid = |s: &str| {
        !s.is_empty()
            && s.len() <= 24
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    if host.ends_with("youtu.be") {
        let id = rest.split('/').nth(1)?.split(['?', '#']).next()?;
        return valid(id).then(|| id.to_string());
    }
    if !host.contains("youtube.") {
        return None;
    }
    let tail = rest.split_once('/')?.1;
    if let Some(q) = tail.split_once("v=").map(|(_, b)| b) {
        let id = q.split('&').next().unwrap_or(q);
        if valid(id) {
            return Some(id.to_string());
        }
    }
    for prefix in ["shorts/", "embed/", "live/", "v/"] {
        if let Some(rest) = tail.strip_prefix(prefix) {
            let id = rest.split(['?', '&', '/']).next().unwrap_or(rest);
            if valid(id) {
                return Some(id.to_string());
            }
        }
    }
    None
}

/// Hash curto e estável para nome de arquivo da capa.
pub fn short_hash(s: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// Título de vídeo/canal do YouTube via oEmbed: JSON pequeno, estável e sem
/// HTML. Devolve `None` quando não é YouTube ou a API não responde (aí o HTML
/// ainda pode trazer `og:title`).
fn youtube_title(url: &str) -> Option<String> {
    let host = host_of(url);
    if !(host.contains("youtube.") || host == "youtu.be") {
        return None;
    }
    let api = format!(
        "https://www.youtube.com/oembed?url={}&format=json",
        urlencode(url)
    );
    let (ct, bytes) = http_get(&api, 60_000)?;
    if !ct.to_ascii_lowercase().contains("json") {
        return None;
    }
    let json = String::from_utf8_lossy(&bytes).into_owned();
    let raw = json_field(&json, "title")?;
    let v = raw.trim().to_string();
    (!v.is_empty()).then_some(v)
}

/// Valor de um campo string de primeiro nível do JSON (o oEmbed é plano e
/// pequeno, então isto basta). Desfaz os escapes que aparecem em títulos,
/// inclusive pares surrogados de emoji.
fn json_field(json: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":");
    let i = json.find(&pat)? + pat.len();
    let rest = json[i..].trim_start().strip_prefix('"')?;
    let mut out = String::new();
    let mut it = rest.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' => return Some(out),
            '\\' => match it.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'u' => {
                    let hex: String = it.by_ref().take(4).collect();
                    let cp = u32::from_str_radix(&hex, 16).unwrap_or(0xFFFD);
                    if (0xD800..0xDC00).contains(&cp) {
                        let mut vit = it.clone();
                        if vit.next() == Some('\\') && vit.next() == Some('u') {
                            let hex2: String = vit.by_ref().take(4).collect();
                            if let Ok(low) = u32::from_str_radix(&hex2, 16) {
                                if (0xDC00..0xE000).contains(&low) {
                                    let full = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                                    out.push(char::from_u32(full).unwrap_or('\u{fffd}'));
                                    it = vit;
                                    continue;
                                }
                            }
                        }
                    }
                    out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// Codificação mínima para query string (`:` e `/` viram `%3A`/`%2F`).
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// curl.exe do proprio Windows como plano B: o TLS de rustls tem impressao
/// digital propria e alguns sites (Cloudflare — a Pichau, por exemplo) devolvem
/// 403 para ele. O curl.exe existe desde o Windows 10 1803 e passa nessas
/// paginas; o WinINet do sistema, testado aqui, recebia a pagina de manutencao.
fn curl_get(url: &str, max: usize) -> Option<(String, Vec<u8>)> {
    use std::net::ToSocketAddrs;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    // A resposta vai pelo stdout, sem arquivo temporario: a pagina baixada
    // (que pode ser a propria pagina que o usuario copiou) nao fica em claro
    // em `%TEMP%` nem por um instante.
    const MARCA: &str = "
__RAYCLIP_CT__";

    // O curl e um processo separado: nao da para ver os saltos de um `-L`, entao
    // ele **nao segue redirecionamento** (e so fala http/https). Link encurtado
    // que cai aqui fica sem metadados - o ureq, que valida cada salto, cobre o
    // caso comum.
    if !url_permitida(url) {
        return None;
    }
    // O curl usa um resolvedor próprio. Fixamos os IPs já verificados e
    // desativamos proxies de ambiente, para não haver uma segunda resolução
    // fora da política anti-SSRF.
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_string();
    let port = parsed.port_or_known_default()?;
    let addresses: Vec<std::net::SocketAddr> =
        (host.as_str(), port).to_socket_addrs().ok()?.collect();
    if addresses.is_empty() || addresses.iter().any(|a| !ip_publico(a.ip())) {
        return None;
    }
    let mut command = Command::new("curl.exe");
    command.args([
        "-sS",
        "--noproxy",
        "*",
        "--max-redirs",
        "0",
        "--proto",
        "=http,https",
        "--proto-redir",
        "=http,https",
        "--max-time",
        "9",
        "--max-filesize",
        "3000000",
        "--compressed",
        "-A",
        UA,
        "-H",
        "Accept: text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        "-H",
        "Accept-Language: pt-BR,pt;q=0.9,en-US;q=0.8,en;q=0.7",
        "-w",
        &format!("{MARCA}%{{content_type}}"),
    ]);
    for address in addresses {
        let ip = match address.ip() {
            std::net::IpAddr::V4(ip) => ip.to_string(),
            std::net::IpAddr::V6(ip) => format!("[{ip}]"),
        };
        command.arg("--resolve").arg(format!("{host}:{port}:{ip}"));
    }
    let mut child = command
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    // `Command::output()` acumulava a resposta inteira antes de aplicar `max`.
    // Um servidor sem Content-Length podia, portanto, consumir memória sem
    // limite. Captura só o teto + o rodapé Content-Type e continua drenando o
    // pipe até o curl terminar (ou atingir --max-time).
    let captured = read_capped(&mut stdout, max.saturating_add(1024));
    let status = child.wait().ok()?;
    if !status.success() {
        return None;
    }
    // O corpo vem antes da marca; o tipo de conteudo vem depois dela.
    let (corpo, ct) = match rfind(&captured, MARCA.as_bytes()) {
        Some(i) => (
            captured[..i].to_vec(),
            String::from_utf8_lossy(&captured[i + MARCA.len()..])
                .trim()
                .to_string(),
        ),
        None => (captured, String::new()),
    };
    if corpo.is_empty() || corpo.len() >= max {
        return None;
    }
    Some((ct, corpo))
}

/// Captura no máximo `limit` bytes, mas drena o restante do pipe para o
/// subprocesso não bloquear ao escrever. A memória usada é sempre limitada.
fn read_capped<R: std::io::Read>(reader: &mut R, limit: usize) -> Vec<u8> {
    let mut captured = Vec::with_capacity(limit.min(64 * 1024));
    let mut chunk = [0u8; 8192];
    loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let remaining = limit.saturating_sub(captured.len());
        captured.extend_from_slice(&chunk[..n.min(remaining)]);
    }
    captured
}

/// Última ocorrência de `needle` em `hay` (o corpo pode conter a marca).
fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (0..=hay.len() - needle.len())
        .rev()
        .find(|&i| hay[i..i + needle.len()] == *needle)
}

/// Página HTML: ureq primeiro (rápido, sem dependência); se o site recusar o
/// cliente Rust (403), tenta de novo pelo curl do Windows.
fn page_html(url: &str, max: usize) -> Option<(String, String, Vec<u8>)> {
    if let Some((final_url, resp)) = pedir(url, false, true) {
        use std::io::Read;
        let ct = resp.header("content-type").unwrap_or("").to_string();
        let mut body: Vec<u8> = Vec::new();
        if resp
            .into_reader()
            .take(max.saturating_add(1) as u64)
            .read_to_end(&mut body)
            .is_ok()
            && !body.is_empty()
            && body.len() <= max
        {
            return Some((final_url, ct, body));
        }
    }
    // curl não segue redirects: se o cliente Rust não conseguiu, o fallback
    // conserva a URL original e não abre uma segunda política de redirects.
    curl_get(url, max).map(|(ct, body)| (url.to_string(), ct, body))
}

/// Busca (uma vez) os metadados de um link. A capa vem como data URL (nada é
/// gravado em disco: o JSON vai direto para o banco cifrado).
pub fn fetch(url: &str, media: &std::path::Path) -> Option<LinkMeta> {
    let url = norm_url(url.trim());

    // Link direto de arquivo (CDN, PDF, imagem): não é página HTML — nada de
    // baixar centenas de KB nem de procurar <meta>. Só host + favicon do site.
    let ct = head_ct(&url).unwrap_or_default();
    if !ct.is_empty() && !is_html(&ct) {
        let mut meta = LinkMeta {
            url: Some(url.clone()),
            site_name: Some(host_of(&url)),
            icon: resolve_icon(media, &url, None),
            tried: true,
            fetch_v: Some(FETCH_VERSION),
            ..Default::default()
        };
        // Link colado que **é** a mídia (tenor/giphy/IMGUR direto): baixa e
        // guarda como capa. É o "só mandar o link e o GIF aparece" do Discord —
        // e como os bytes vão crus para o disco, o GIF anima na tela.
        let ct_l = ct.to_ascii_lowercase();
        let parece_imagem = ct_l.starts_with("image/") || extensao_de_midia(&url) == Some("imagem");
        let parece_video = ct_l.starts_with("video/") || extensao_de_midia(&url) == Some("video");
        if (parece_imagem || parece_video) && !url_permitida(&url) {
            return Some(meta);
        }
        if parece_imagem || parece_video {
            if let Some((ct2, bytes)) = http_get(&url, MIDIA_MAX) {
                let video = capa_e_video(&bytes);
                let conhecida = video || sniff_ext(&bytes, &ct2).is_some();
                if conhecida && bytes.len() < MIDIA_MAX {
                    meta.image_path = guarda_capa(media, &url, &bytes);
                    meta.cover_video = video;
                    meta.cover_gif = !video && bytes.starts_with(b"GIF8");
                }
            }
        }
        return Some(meta);
    }

    let (base_url, ctype, body) = page_html(&url, 2_500_000)?;
    if !ctype.is_empty() && !is_html(&ctype) {
        // Cabeçalho dizia HTML mas veio um arquivo (CDN): linha com host+ícone.
        return Some(LinkMeta {
            url: Some(url.clone()),
            site_name: Some(host_of(&url)),
            icon: resolve_icon(media, &url, None),
            tried: true,
            fetch_v: Some(FETCH_VERSION),
            ..Default::default()
        });
    }
    if body.is_empty() {
        return None;
    }
    let html = String::from_utf8_lossy(&body).into_owned();
    let tem_titulo = meta_content(&html, &["og:title", "twitter:title", "title"]).is_some()
        || !structured_values(&html, &["headline", "name"]).is_empty();
    let tem_imagem = !meta_values(
        &html,
        &[
            "og:image",
            "og:image:url",
            "twitter:image",
            "twitter:image:src",
            "image",
        ],
    )
    .is_empty()
        || !structured_values(&html, &["thumbnailUrl", "image", "thumbnail", "contentUrl"])
            .is_empty();
    // Só consulta o endpoint adicional quando a página deixou algum dado
    // importante de fora; sites comuns continuam com uma única requisição.
    let oembed = if !tem_titulo || !tem_imagem {
        fetch_oembed(&base_url, &html)
    } else {
        None
    };

    let mut meta = LinkMeta {
        url: Some(url.clone()),
        // YouTube: o oEmbed entrega o título limpo ("ABSURDO! Eu trouxe o GTA 6
        // pro meu PC") em vez de "<title> - YouTube"; a página, sem cookies de
        // consentimento, às vezes vem vazia de metadados.
        title: youtube_title(&url)
            .or_else(|| meta_content(&html, &["og:title", "twitter:title", "title"]))
            .or_else(|| {
                structured_values(&html, &["headline", "name"])
                    .into_iter()
                    .next()
            })
            .or_else(|| oembed.as_ref().and_then(|v| oembed_field(v, &["title"])))
            .or_else(|| html_title(&html)),
        tried: true,
        description: meta_content(
            &html,
            &["og:description", "description", "twitter:description"],
        )
        .or_else(|| {
            structured_values(&html, &["description"])
                .into_iter()
                .next()
        })
        .or_else(|| {
            oembed
                .as_ref()
                .and_then(|v| oembed_field(v, &["description"]))
        }),
        site_name: meta_content(&html, &["og:site_name", "application-name"])
            .or_else(|| {
                oembed
                    .as_ref()
                    .and_then(|v| oembed_field(v, &["provider_name"]))
            })
            .or_else(|| Some(host_of(&base_url))),
        icon: None,
        image_path: None,
        cover_video: false,
        cover_gif: false,
        fetch_v: Some(FETCH_VERSION),
    };
    if let Some(d) = &meta.description {
        let d: String = d.chars().take(300).collect();
        meta.description = Some(d);
    }
    if let Some(t) = &meta.title {
        let t: String = t.chars().take(200).collect();
        meta.title = (!titulo_ruim(&t)).then_some(t);
    }

    // favicon: guardado em disco, servido por `http://rayclip.localhost/fav/<host>`
    // (antes ia como data URL em cada entrada, engordando toda listagem).
    meta.icon = resolve_icon(media, &base_url, find_icon(&html));

    // capa: og:image ou, para vídeos, a miniatura do provedor
    // Capa: og:image da página; para YouTube, também as miniaturas do vídeo
    // (a página sem cookies às vezes vem sem metadados). Lista de candidatas,
    // em ordem de qualidade — a primeira que baixar vira a prévia.
    let mut candidatos: Vec<String> = Vec::new();
    // 1. Regra do provedor: quando a página esconde a mídia de robôs, a URL
    //    direta sai do próprio endereço (Giphy). Sem chave, sem navegador.
    if let Some(direto) = giphy_direto(&url) {
        candidatos.push(direto);
    }
    // 2. Metadados da página.
    let mut imagens = meta_values(
        &html,
        &[
            "og:image:secure_url",
            "og:image:url",
            "og:image",
            "twitter:image",
            "twitter:image:src",
            "image",
        ],
    );
    imagens.extend(structured_values(
        &html,
        &["thumbnailUrl", "image", "thumbnail", "contentUrl"],
    ));
    if let Some(thumbnail) = oembed
        .as_ref()
        .and_then(|v| oembed_field(v, &["thumbnail_url", "thumbnailUrl"]))
    {
        imagens.push(thumbnail);
    }
    imagens.dedup();
    let mut videos = meta_values(
        &html,
        &[
            "og:video:secure_url",
            "og:video:url",
            "og:video",
            "twitter:player:stream",
        ],
    );
    videos.extend(structured_values(&html, &["contentUrl", "embedUrl"]));
    let imagem_animada = imagens.iter().any(|u| {
        let l = u.to_ascii_lowercase();
        l.contains(".gif") || l.contains(".webp")
    });
    // 3. Página de GIF: o `og:video` (mp4/webm do loop) vem **antes** do gif —
    //    baixa rápido e toca sem decodificar 20 MB de GIF.
    if imagem_animada {
        candidatos.append(&mut videos);
    }
    candidatos.append(&mut imagens);
    if !imagem_animada {
        candidatos.append(&mut videos);
    }
    if let Some(id) = youtube_id(&url) {
        candidatos.push(format!("https://i.ytimg.com/vi/{id}/maxresdefault.jpg"));
        candidatos.push(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"));
    }
    if let Some((url_capa, video, gif)) = baixar_capa(media, &base_url, &candidatos) {
        meta.image_path = Some(url_capa);
        meta.cover_video = video;
        meta.cover_gif = gif;
    }

    Some(meta)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn saida_curl_tem_limite_de_memoria() {
        let bytes = vec![b'x'; 2_000_000];
        assert_eq!(
            read_capped(&mut std::io::Cursor::new(bytes), 4096).len(),
            4096
        );
    }

    #[test]
    fn cache_de_favicon_exige_bytes_de_imagem_validos() {
        assert!(favicon_cache_valido(b"\x89PNG\r\n\x1a\nresto"));
        assert!(favicon_cache_valido(b"GIF89a"));
        assert!(favicon_cache_valido(b"<?xml version='1.0'?><svg></svg>"));
        assert!(!favicon_cache_valido(b"<html>Access denied</html>"));
        assert!(!favicon_cache_valido(b""));
        assert!(!favicon_cache_valido(&vec![0u8; ICON_MAX + 1]));
    }

    /// Link que **é** a mídia (GIF do tenor, print no imgur) é reconhecido pela
    /// extensão; página normal não é.
    #[test]
    fn pagina_do_giphy_vira_url_direta() {
        // Medido: a página do Giphy, para quem não é navegador, entrega
        // `og:image` = logo da marca. O Post sai da URL direta montada com o
        // id do fim do slug — sem chave de API e sem abrir navegador.
        let casos = [
            (
                "https://giphy.com/gifs/prison-l0MYt5jPR6QX5pnqM",
                Some("https://media.giphy.com/media/l0MYt5jPR6QX5pnqM/giphy.gif"),
            ),
            (
                "https://giphy.com/gifs/anything-3o7abKhOpu0NwenH3O?ref=share",
                Some("https://media.giphy.com/media/3o7abKhOpu0NwenH3O/giphy.gif"),
            ),
            (
                "https://giphy.com/embed/3o7abKhOpu0NwenH3O",
                Some("https://media.giphy.com/media/3o7abKhOpu0NwenH3O/giphy.gif"),
            ),
            // já é a mídia direta: nada a montar
            (
                "https://media.giphy.com/media/3o7abKhOpu0NwenH3O/giphy.gif",
                None,
            ),
            // slug sem id utilizável
            ("https://giphy.com/gifs/semid", None),
            // outro site
            ("https://exemplo.com/gifs/prison-l0MYt5jPR6QX5pnqM", None),
        ];
        for (entrada, esperado) in casos {
            assert_eq!(giphy_direto(entrada).as_deref(), esperado, "{entrada}");
        }
    }

    #[test]
    fn capa_de_video_e_reconhecida() {
        let mut mp4 = vec![0u8; 24];
        mp4[4..8].copy_from_slice(b"ftyp");
        assert!(capa_e_video(&mp4));

        let mut webm = vec![0u8; 24];
        webm[0..4].copy_from_slice(b"RIFF");
        webm[8..12].copy_from_slice(b"WEBM");
        assert!(capa_e_video(&webm));

        // webp começa igual a webm (RIFF), mas não é vídeo
        let mut webp = vec![0u8; 24];
        webp[0..4].copy_from_slice(b"RIFF");
        webp[8..12].copy_from_slice(b"WEBP");
        assert!(!capa_e_video(&webp));
        assert!(!capa_e_video(b"GIF89a"));
        assert!(!capa_e_video(b""));
    }

    #[test]
    fn extensao_de_midia_reconhece_gif_e_video() {
        assert_eq!(
            extensao_de_midia("https://media.tenor.com/x/gato.gif"),
            Some("imagem")
        );
        assert_eq!(
            extensao_de_midia("https://i.imgur.com/abc.PNG?size=large"),
            Some("imagem")
        );
        assert_eq!(extensao_de_midia("https://cdn.x/v.mp4"), Some("video"));
        assert_eq!(extensao_de_midia("https://exemplo.com/artigo"), None);
        assert_eq!(extensao_de_midia("https://exemplo.com/a.b/c"), None);
    }

    #[test]
    fn attr_aceita_espaco_ao_redor_do_igual() {
        let t = concat!("<meta", " property='og:title' content = 'Oi' >");
        assert_eq!(attr_value(t, "content").as_deref(), Some("Oi"));
    }

    #[test]
    fn attr_nao_confunde_data_content() {
        let t = concat!("<meta data-", "content=\"errado\" content=\"certo\">");
        assert_eq!(attr_value(t, "content").as_deref(), Some("certo"));
    }

    #[test]
    fn attr_sem_aspas_e_case_insensitive() {
        let t = concat!("<META CONTENT=abc", "def>");
        assert_eq!(attr_value(t, "content").as_deref(), Some("abcdef"));
    }

    #[test]
    fn favicon_respeita_tokens_rel_e_tamanho() {
        let html = concat!(
            "<link rel='noticon' href='/falso.png'>",
            "<link rel='icon' sizes='16x16' href='/pequeno.png'>",
            "<link rel='shortcut icon' sizes='48x48' href='/medio.png'>",
            "<link rel='icon' sizes='any' href='/vetorial.svg'>",
            "<link rel='mask-icon' href='/mascara.svg'>",
        );
        assert_eq!(find_icon(html).as_deref(), Some("/vetorial.svg"));

        let apple = concat!(
            "<link rel='icon' sizes='any' href='/vetorial.svg'>",
            "<link rel='apple-touch-icon' sizes='180x180' href='/touch.png'>",
        );
        assert_eq!(find_icon(apple).as_deref(), Some("/touch.png"));
    }

    #[test]
    fn oembed_descobre_endpoint_json_sem_depender_da_ordem_dos_atributos() {
        let html = concat!(
            "<link href='/embed?url=x' type='application/json+oembed' rel='alternate'>",
            "<link rel='icon' href='/favicon.ico'>"
        );
        assert_eq!(find_oembed(html).as_deref(), Some("/embed?url=x"));
        assert_eq!(
            resolve("https://example.com/post/1", "/embed?url=x"),
            "https://example.com/embed?url=x"
        );
    }

    #[test]
    fn oembed_le_campos_padronizados_de_provedor_e_miniatura() {
        let value = serde_json::json!({
            "title": "Post incorporável",
            "provider_name": "Site de teste",
            "thumbnail_url": "https://cdn.example.com/post.jpg"
        });
        assert_eq!(
            oembed_field(&value, &["title"]).as_deref(),
            Some("Post incorporável")
        );
        assert_eq!(
            oembed_field(&value, &["provider_name"]).as_deref(),
            Some("Site de teste")
        );
        assert_eq!(
            oembed_field(&value, &["thumbnail_url"]).as_deref(),
            Some("https://cdn.example.com/post.jpg")
        );
    }

    #[test]
    fn registrable_usa_public_suffix_list_completa() {
        assert_eq!(registrable("cdn.discordapp.com"), "discordapp.com");
        assert_eq!(registrable("www.exemplo.com.br"), "exemplo.com.br");
        assert_eq!(registrable("a.b.example.co.uk"), "example.co.uk");
        // github.io é um sufixo privado: cada projeto tem domínio registrável próprio.
        assert_eq!(
            registrable("assets.meuprojeto.github.io"),
            "meuprojeto.github.io"
        );
    }

    #[test]
    fn meta_content_ignora_trecho_sem_menor_que() {
        let html = concat!(
            "texto solto og:title aqui ",
            "<meta ",
            "property='og:title' ",
            "content='Titulo'>"
        );
        assert_eq!(meta_content(html, &["og:title"]).as_deref(), Some("Titulo"));
    }

    #[test]
    fn metadados_aceitam_atributos_em_ordem_variada_e_chaves_exatas() {
        let html = concat!(
            "<meta content='1200' property='og:image:width'>",
            "<meta content='/capa-1.jpg' PROPERTY='og:image'>",
            "<meta name='twitter:image:src' content='/capa-2.jpg'>",
            "<meta itemprop='image' content='/capa-3.jpg'>",
        );
        assert_eq!(
            meta_values(
                html,
                &[
                    "og:image:secure_url",
                    "og:image:url",
                    "og:image",
                    "twitter:image:src",
                    "image"
                ]
            ),
            vec!["/capa-1.jpg", "/capa-2.jpg", "/capa-3.jpg"]
        );
    }

    #[test]
    fn json_ld_extrai_titulo_descricao_e_miniatura() {
        let html = r#"
            <script type="application/ld+json">
            {
              "@context": "https://schema.org",
              "@type": "VideoObject",
              "name": "Vídeo de teste",
              "description": "Descrição do vídeo",
              "thumbnailUrl": ["https://cdn.example.com/thumb.jpg"],
              "author": {"@type": "Person", "name": "Autor"}
            }
            </script>
        "#;
        assert_eq!(
            json_ld_values(html, &["name"]).first().map(String::as_str),
            Some("Vídeo de teste")
        );
        assert_eq!(
            json_ld_values(html, &["description"])
                .first()
                .map(String::as_str),
            Some("Descrição do vídeo")
        );
        assert_eq!(
            json_ld_values(html, &["thumbnailUrl", "image"])
                .first()
                .map(String::as_str),
            Some("https://cdn.example.com/thumb.jpg")
        );
    }

    #[test]
    fn json_ld_preserva_todas_as_imagens_alternativas() {
        let html = r#"<script type="application/ld+json">{
            "@type":"VideoObject",
            "thumbnailUrl":["/thumb-small.jpg", {"url":"/thumb-large.jpg"}]
        }</script>"#;
        assert_eq!(
            json_ld_values(html, &["thumbnailUrl"]),
            vec!["/thumb-small.jpg", "/thumb-large.jpg"]
        );
    }

    #[test]
    fn json_ld_ignora_json_invalido_e_script_comum() {
        let html = concat!(
            "<script type='application/json'>{\"name\":\"nao\"}</script>",
            "<script type='application/ld+json'>{invalido}</script>"
        );
        assert!(json_ld_values(html, &["name"]).is_empty());
    }

    #[test]
    fn microdata_le_nome_descricao_imagem_e_url_de_video() {
        let html = r#"
            <div itemscope itemtype="https://schema.org/VideoObject">
              <span itemprop="name">Clipe &amp; teste</span>
              <p itemprop="description">Descrição de microdata</p>
              <img itemprop="thumbnailUrl" src="/thumb.webp">
              <video itemprop="contentUrl" poster="/poster.jpg"></video>
            </div>
        "#;
        assert_eq!(
            microdata_values(html, &["name"])
                .first()
                .map(String::as_str),
            Some("Clipe & teste")
        );
        assert_eq!(
            microdata_values(html, &["description"])
                .first()
                .map(String::as_str),
            Some("Descrição de microdata")
        );
        assert_eq!(
            microdata_values(html, &["thumbnailUrl"])
                .first()
                .map(String::as_str),
            Some("/thumb.webp")
        );
        assert_eq!(
            microdata_values(html, &["contentUrl"])
                .first()
                .map(String::as_str),
            Some("/poster.jpg")
        );
    }

    #[test]
    fn resolve_usa_semantica_url_para_query_e_caminho_relativo() {
        assert_eq!(
            resolve("https://site.example/a/b/page?old=1", "../cover.jpg"),
            "https://site.example/a/cover.jpg"
        );
        assert_eq!(
            resolve("https://site.example/a/b/page?old=1", "?new=2"),
            "https://site.example/a/b/page?new=2"
        );
        assert_eq!(
            resolve("https://site.example/a/b/page", "//cdn.example/image.png"),
            "https://cdn.example/image.png"
        );
    }

    #[test]
    fn unescape_cobre_hex_e_nomeados() {
        assert_eq!(unescape("a &amp; b &#x42; &#65;"), "a & b B A");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Enderecos que nunca podem receber requisicao automatica (SSRF).
    #[test]
    fn bloqueia_destinos_internos() {
        let maus = [
            "http://127.0.0.1/",
            "http://127.0.0.1:8080/admin",
            "https://localhost/",
            "http://localhost:1420/",
            "http://LOCALHOST./",
            "http://192.168.0.1/admin",
            "http://192.168.15.1:8000/",
            "http://10.1.2.3/",
            "http://172.20.0.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/",
            "http://0.0.0.0/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[fd00::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[2001:20::1]/",
            "http://[64:ff9b::7f00:1]/",
            "http://[3fff::1]/",
            "http://intranet/",
            "http://servidor.lan/",
            "http://printer.local/",
            "http://api.internal/",
            "http://router.home.arpa/",
            "http://127.1/",
            "ftp://example.com/",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "http://user:senha@127.0.0.1/",
            "http://usuario:senha@example.com/",
            "http:\\127.0.0.1\\admin",
            "http://example.com@127.0.0.1/",
            "http://2130706433/",
        ];
        for u in maus {
            assert!(!url_permitida(u), "deveria bloquear {u}");
        }
    }

    /// Enderecos publicos (literais, sem DNS) passam.
    #[test]
    fn aceita_destinos_publicos() {
        let bons = [
            "http://8.8.8.8/",
            "https://1.1.1.1/icon.png",
            "https://8.8.4.4:8443/x?y=1",
            "http://[2606:4700:4700::1111]/",
        ];
        for u in bons {
            assert!(url_permitida(u), "deveria aceitar {u}");
        }
    }

    #[test]
    fn resolvedor_rejeita_ip_privado_no_instante_da_conexao() {
        assert!(resolve_public("127.0.0.1:80").is_err());
        assert!(resolve_public("192.168.1.1:443").is_err());
        assert_eq!(
            resolve_public("8.8.8.8:443").unwrap()[0].ip(),
            "8.8.8.8".parse::<std::net::IpAddr>().unwrap()
        );
    }

    /// O corpo do `curl_get` e separado da marca de content-type pela **ultima**
    /// ocorrencia (uma pagina HTML pode conter o texto da marca).
    #[test]
    fn separa_corpo_do_content_type() {
        let marca = b"
__RAYCLIP_CT__";
        let mut saida = b"<html>__RAYCLIP_CT__ nao sou eu</html>".to_vec();
        saida.extend_from_slice(marca);
        saida.extend_from_slice(b"text/html; charset=utf-8");
        let i = rfind(&saida, marca).expect("marca presente");
        assert_eq!(&saida[..i], b"<html>__RAYCLIP_CT__ nao sou eu</html>");
        assert_eq!(
            String::from_utf8_lossy(&saida[i + marca.len()..]).trim(),
            "text/html; charset=utf-8"
        );
        assert!(rfind(b"sem marca", marca).is_none());
    }

    /// Classificacao de IP isolada (sem rede).
    #[test]
    fn classifica_ip() {
        use std::net::IpAddr;
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        assert!(ip_publico(ip("8.8.8.8")));
        assert!(ip_publico(ip("2606:4700:4700::1111")));
        assert!(!ip_publico(ip("127.0.0.1")));
        assert!(!ip_publico(ip("192.168.1.1")));
        assert!(!ip_publico(ip("172.31.255.255")));
        assert!(ip_publico(ip("172.32.0.1"))); // fora do /12: publico
        assert!(!ip_publico(ip("169.254.1.1")));
        assert!(!ip_publico(ip("::1")));
        assert!(!ip_publico(ip("fd12:3456::1")));
        assert!(!ip_publico(ip("224.0.0.1")));
        assert!(!ip_publico(ip("255.255.255.255")));
    }

    /// URLs do CDN do Roblox não têm extensão no caminho: o formato real vem
    /// do Content-Type (com capitalização variável) e da assinatura RIFF/WEBP.
    #[test]
    fn imagem_webp_do_roblox_sem_extensao_e_reconhecida() {
        let url = "https://tr.rbxcdn.com/180DAY-exemplo/768/432/Image/Webp/noFilter&quot";
        assert_eq!(extensao_de_midia(url), None);
        let mut bytes = vec![0u8; 24];
        bytes[0..4].copy_from_slice(b"RIFF");
        bytes[8..12].copy_from_slice(b"WEBP");
        assert_eq!(sniff_ext(&bytes, "image/Webp"), Some("webp"));
    }
}
