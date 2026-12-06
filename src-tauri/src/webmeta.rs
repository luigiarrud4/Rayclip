//! Metadados que **só um navegador de verdade** consegue ler.
//!
//! Alguns sites ficam atrás do desafio do Cloudflare: `https://klipy.com/gifs/…`
//! responde **403 com a página "Just a moment…"** para qualquer cliente que não
//! seja um Chromium real (medido com `curl` + UA e cabeçalhos de navegação: 403
//! sempre). O HTML desses sites nem tem `og:image` — a página é montada no
//! cliente, então baixar os bytes e procurar `<meta>` não resolve.
//!
//! A saída é usar o WebView2 que o app já tem: uma janela **invisível** carrega
//! a página, um script injetado lê as tags `og:image`/`og:video` (ou o maior
//! `<img>`/`<video>` do DOM) e devolve as URLs por uma rota do protocolo
//! próprio (`rayclip://webmeta/<b64>`), que é o canal de volta sem depender de
//! IPC injetado em página de terceiro.
//!
//! **Só roda sob demanda**: uma por vez, chamada quando o usuário abre uma
//! entrada de link que ficou sem capa. Nada acontece em segundo plano.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use base64::Engine as _;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// Resposta recebida pela rota local, associada ao token da requisição ativa.
static RESPOSTA: Mutex<Option<(String, String)>> = Mutex::new(None);
static PEDIDO_ATIVO: Mutex<Option<String>> = Mutex::new(None);
/// Uma janela escondida por vez: duas ao mesmo tempo brigam por memória e foco.
static OCUPADO: AtomicBool = AtomicBool::new(false);

struct OcupadoGuard(String);
impl Drop for OcupadoGuard {
    fn drop(&mut self) {
        let mut ativo = PEDIDO_ATIVO.lock().unwrap_or_else(|e| e.into_inner());
        if ativo.as_deref() == Some(self.0.as_str()) {
            *ativo = None;
        }
        OCUPADO.store(false, Ordering::SeqCst);
    }
}

const ESPERA_MAX: u32 = 60; // 60 * 150 ms = 9 s
const PASSO_MS: u64 = 150;

/// Já existe uma janela de metadados aberta?
pub fn ocupado() -> bool {
    OCUPADO.load(Ordering::SeqCst)
}

/// Chamada pela rota do protocolo: aceita somente a resposta do pedido ativo.
/// Uma navegação atrasada de um WebView já encerrado não pode contaminar a
/// próxima consulta.
pub fn receber(payload: &str) {
    let Some((token, b64)) = payload.split_once('/') else {
        return;
    };
    if PEDIDO_ATIVO
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_deref()
        != Some(token)
    {
        return;
    }
    let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(b64) else {
        return;
    };
    let Ok(json) = String::from_utf8(bytes) else {
        return;
    };
    let mut resposta = RESPOSTA.lock().unwrap_or_else(|e| e.into_inner());
    if resposta.is_none() {
        *resposta = Some((token.to_string(), json));
    }
}

/// Script injetado a cada passo. Idempotente: marca `__rayclipMeta` antes de
/// navegar, senão cada `eval` repetiria a navegação.
///
/// A volta é por `location.replace` para a rota do protocolo próprio — a página
/// é de outro domínio, então `fetch` para o app seria barrado pelo CORS e o IPC
/// do Tauri não é injetado em origem remota.
const SCRIPT: &str = r#"
(function () {
  try {
    if (window.__rayclipMeta) return;
    function meta(p) {
      var e = document.querySelector('meta[property="' + p + '"]') ||
              document.querySelector('meta[name="' + p + '"]');
      return e && e.content ? e.content : null;
    }
    var out = [];
    function add(raw) {
      if (!raw || typeof raw !== 'string') return;
      try {
        var u = new URL(raw, location.href);
        if ((u.protocol === 'http:' || u.protocol === 'https:') && out.indexOf(u.href) < 0)
          out.push(u.href);
      } catch (e) {}
    }
    // Primeiro os vídeos reais: provedores de GIF costumam publicar um
    // og:image estático (logo/thumbnail) junto do loop em mp4/webm.
    add(meta('og:video:secure_url') || meta('og:video:url') || meta('og:video'));
    var vids = document.querySelectorAll('video');
    for (var j = 0; j < vids.length; j++) {
      var video = vids[j];
      var rawVideo = video.currentSrc || video.src ||
        (video.querySelector('source') && video.querySelector('source').src) || '';
      var lowVideo = rawVideo.toLowerCase();
      if (/\.(mp4|webm|mov)([?#]|$)/.test(lowVideo)) add(rawVideo);
    }
    // Algumas páginas montam a animação no DOM e deixam o og:image apontando
    // para uma imagem genérica. Procura o maior GIF/WebP mesmo quando existe OG.
    var melhor = null, area = 0;
    var imgs = document.querySelectorAll('img');
    for (var k = 0; k < imgs.length; k++) {
      var rawImage = imgs[k].currentSrc || imgs[k].src || '';
      if (!/\.(gif|webp)([?#]|$)/i.test(rawImage)) continue;
      var a = (imgs[k].naturalWidth || 0) * (imgs[k].naturalHeight || 0);
      if (a > area) { area = a; melhor = rawImage; }
    }
    if (melhor) add(melhor);
    // OG continua como fallback para capas estáticas e páginas tradicionais.
    // Aguarda a hidratação do DOM antes de aceitar um OG estático sozinho:
    // Klipy/Tenor podem preencher o player só depois do carregamento inicial.
    if (!out.length && !window.__rayclipWaitStarted) window.__rayclipWaitStarted = Date.now();
    if (!out.length && Date.now() - window.__rayclipWaitStarted < 1200) return;
    add(meta('og:image:secure_url') || meta('og:image') || meta('twitter:image'));
    if (!out.length) return;
    window.__rayclipMeta = 1;
    var b = btoa(unescape(encodeURIComponent(JSON.stringify(out.slice(0, 4)))))
      .replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
    location.replace('http://rayclip.localhost/webmeta/__RAYCLIP_TOKEN__/' + b);
  } catch (e) {}
})()
"#;

/// Abre a janela invisível, espera as URLs e fecha. Bloqueia a thread chamadora
/// (chame de dentro de uma thread, nunca da UI).
pub fn buscar(app: &AppHandle, url: &str) -> Option<Vec<String>> {
    if !crate::linkmeta::url_permitida(url) {
        crate::log("webmeta: URL nao publica recusada");
        return None;
    }
    let alvo: tauri::Url = url.parse().ok()?;
    if OCUPADO.swap(true, Ordering::SeqCst) {
        return None;
    }
    let token = uuid::Uuid::new_v4().simple().to_string();
    *PEDIDO_ATIVO.lock().unwrap_or_else(|e| e.into_inner()) = Some(token.clone());
    let _ocupado = OcupadoGuard(token.clone());
    *RESPOSTA.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let script = SCRIPT.replace("__RAYCLIP_TOKEN__", &token);
    let rotulo = format!(
        "webmeta-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );

    // A janela **tem** de nascer na thread principal: criar WebView2 fora dela
    // devolve `HRESULT(0x8007139F)` (ERROR_INVALID_STATE) e nenhuma janela
    // aparece. O resto (esperar o desafio da Cloudflare) fica na thread de
    // trabalho, senão a interface congelaria por segundos.
    let (envio, recebe) = std::sync::mpsc::channel::<Result<WebviewWindow, String>>();
    // Mutex sincroniza a decisão de cancelar com o envio do handle. Um atomic
    // sozinho deixaria uma janela de corrida entre "não cancelado" e send().
    let cancelada = std::sync::Arc::new(Mutex::new(false));
    let cancelada_ui = cancelada.clone();
    let app_janela = app.clone();
    let rot_janela = rotulo.clone();
    let token_janela = token.clone();
    let pedido = app.run_on_main_thread(move || {
        if *cancelada_ui.lock().unwrap_or_else(|e| e.into_inner()) {
            let _ = envio.send(Err("pedido de webmeta cancelado".into()));
            return;
        }
        // A janela principal pode ter reaparecido entre a checagem do comando
        // e este callback enfileirado. Não crie um segundo WebView2 nesse caso:
        // `build()` é trabalho caro no event loop do Windows.
        if crate::visible_now(&app_janela) {
            let _ = envio.send(Err("janela principal voltou a ficar visivel".into()));
            return;
        }
        let mut construtor =
            WebviewWindowBuilder::new(&app_janela, &rot_janela, WebviewUrl::External(alvo))
                .visible(false)
                .skip_taskbar(true)
                .decorations(false)
                .inner_size(1100.0, 800.0)
                .on_navigation({
                    let token = token_janela;
                    move |url| {
                        let retorno_local = url.host_str() == Some("rayclip.localhost")
                            && url.path().starts_with(&format!("/webmeta/{token}/"));
                        retorno_local || crate::linkmeta::url_permitida(url.as_str())
                    }
                });
        // Mesmos argumentos da janela principal: o ambiente do WebView2 é um só
        // por processo, e argumentos diferentes fazem o `build()` falhar com
        // `HRESULT(0x8007139F)` (tauri#11144).
        if let Some(extra) = crate::args_webview2() {
            construtor = construtor.additional_browser_args(&extra);
        }
        let r = construtor.build().map_err(|e| e.to_string());
        // O worker pode ter desistido enquanto o WebView2 era criado. Nesse
        // caso, nunca deixe uma janela invisível órfã na sessão.
        let cancelada = cancelada_ui.lock().unwrap_or_else(|e| e.into_inner());
        if *cancelada {
            if let Ok(w) = r {
                let _ = w.destroy();
            }
            let _ = envio.send(Err("pedido de webmeta cancelado".into()));
            return;
        }
        let _ = envio.send(r);
    });
    let janela = if pedido.is_err() {
        crate::log("webmeta: thread principal recusou o pedido");
        None
    } else {
        match recebe.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(j)) => Some(j),
            Ok(Err(e)) => {
                crate::log(&format!("webmeta: janela falhou: {e}"));
                None
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                crate::log("webmeta: janela nao respondeu em 10 s");
                let mut cancelada = cancelada.lock().unwrap_or_else(|e| e.into_inner());
                *cancelada = true;
                // Se o callback concluiu exatamente no limite do timeout, o
                // handle já pode estar no canal. O lock garante que ele não
                // será enviado depois desta checagem: nesse caso o callback
                // observa o cancelamento e destrói a janela por conta própria.
                if let Ok(Ok(w)) = recebe.try_recv() {
                    let _ = w.destroy();
                }
                None
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                crate::log("webmeta: callback da janela foi encerrado");
                None
            }
        }
    };

    let mut achado: Option<String> = None;
    let mut n_passos = 0u32;
    if let Some(j) = &janela {
        for _ in 0..ESPERA_MAX {
            std::thread::sleep(Duration::from_millis(PASSO_MS));
            n_passos += 1;
            let _ = j.eval(&script);
            if let Some((resposta_token, json)) =
                RESPOSTA.lock().unwrap_or_else(|e| e.into_inner()).take()
            {
                if resposta_token == token {
                    achado = Some(json);
                    break;
                }
            }
        }
    }
    if janela.is_some() {
        let app_fim = app.clone();
        let rot_fim = rotulo.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(w) = app_fim.get_webview_window(&rot_fim) {
                let _ = w.destroy();
            }
        });
    }
    if achado.is_none() {
        crate::log(&format!(
            "webmeta: sem resposta depois de {n_passos} passos (titulo {:?})",
            janela
                .as_ref()
                .map(|j| j.title().unwrap_or_default())
                .unwrap_or_default()
        ));
    }
    achado.and_then(|j| serde_json::from_str::<Vec<String>>(&j).ok())
}
