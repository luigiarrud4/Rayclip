import { useEffect, useMemo, useRef, useState } from "react";
import type { Entry } from "../lib/types";
import { entryOcrText, entryText, linkWebMeta, ocrDisponivel } from "../api";
import { displayTitle, fileUrl, formatBytes, mediaUrl, shortPath, youtubeEmbed, youtubeId } from "../lib/format";
import { FileIcon, FolderIcon } from "../lib/icons";
import type { T } from "../lib/i18n";
import { kindLabel } from "../lib/i18n";
import { SiteIcon } from "./SiteIcon";
import { ZoomableImage } from "./ImageViewer";

function hexToRgb(hex: string) {
  const h = hex.replace("#", "");
  const full =
    h.length === 3
      ? h
          .split("")
          .map((c) => c + c)
          .join("")
      : h.slice(0, 6);
  const n = parseInt(full, 16);
  if (Number.isNaN(n)) return "";
  return `${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}`;
}

function sourceIconSrc(path?: string | null) {
  return path ? fileUrl(path) : null;
}

function Row({ k, v, wrap }: { k: string; v: string; wrap?: boolean }) {
  return (
    <div className="kv">
      <span className="k">{k}</span>
      <span className="v" data-wrap={wrap} title={v}>
        {v}
      </span>
    </div>
  );
}

function hostOf(url: string) {
  try {
    return new URL(url.startsWith("http") ? url : `https://${url}`).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

export function DetailsPane({
  entry,
  selection = [],
  entries = [],
  onOpenImage,
  zoomArmed = false,
  onZoomArmedChange,
  suspendMedia = false,
  minimized = false,
  t,
}: {
  entry: Entry | null;
  selection?: string[];
  entries?: Entry[];
  /** Abre o visualizador grande (Quick Look) da imagem selecionada. */
  onOpenImage?: (entry: Entry) => void;
  /** Scroll dá zoom na prévia só depois que o usuário clica na imagem. */
  zoomArmed?: boolean;
  onZoomArmedChange?: (armed: boolean) => void;
  /** Suspende players/imagens do painel enquanto o visualizador está aberto. */
  suspendMedia?: boolean;
  /** Evita decodificar GIFs animados enquanto a janela está minimizada. */
  minimized?: boolean;
  t: T;
}) {
  // A lista carrega só os primeiros 16 KB de cada texto (peso do IPC); aqui
  // buscamos o texto integral da entrada selecionada.
  const [fullText, setFullText] = useState<string | null>(null);
  const [fullOcrText, setFullOcrText] = useState<string | null>(null);
  const [textSearchOpen, setTextSearchOpen] = useState(false);
  const [textSearchQuery, setTextSearchQuery] = useState("");
  const [textSearchIndex, setTextSearchIndex] = useState(0);
  const textSearchInputRef = useRef<HTMLInputElement | null>(null);
  const textPreviewRef = useRef<HTMLPreElement | null>(null);
  // Capa do link: se o arquivo sumiu (cache limpo, banco restaurado), a imagem
  // quebra e a prévia fica vazia — aí entra o bloco com o ícone do site.
  const [coverOk, setCoverOk] = useState(true);
  // GIF de verdade não tem seek: clicar na capa remonta o `<img>` e a
  // animação recomeça do quadro 0 — o “rebobinar” que o formato permite.
  const [gifKey, setGifKey] = useState(0);
  const coverVideoRef = useRef<HTMLVideoElement | null>(null);
  const historyMediaRef = useRef<HTMLMediaElement | null>(null);
  useEffect(() => {
    const el = historyMediaRef.current;
    if (!el) return;
    // React pode repetir o efeito em StrictMode; restaura a fonte no setup.
    if (!el.getAttribute("src") && entry) {
      el.src = mediaUrl(entry.kind === "audio" ? "audio" : "video", entry.id, entry.createdAt);
    }
    return () => {
      el.pause();
      el.removeAttribute("src");
      el.load();
    };
  }, [entry?.id, entry?.kind, entry?.createdAt, suspendMedia]);
  // Uma tentativa por entrada e por sessão: o Chromium escondido custa um
  // render, então nada de repetir a cada seleção. Só dispara com a entrada
  // **aberta** aqui no painel e sem capa — nunca em segundo plano.
  const pedidasWeb = useRef<Set<string>>(new Set());
  // "Nenhum texto" só é verdade quando o Windows tem OCR de verdade; numa
  // máquina sem o componente (VM enxuta) tudo cai como "sem texto".
  const [temOcr, setTemOcr] = useState(true);
  useEffect(() => {
    let vivo = true;
    void ocrDisponivel().then((ok) => {
      if (vivo) setTemOcr(ok);
    });
    return () => {
      vivo = false;
    };
  }, []);
  const cover = entry?.link?.imagePath
    ? entry.link.imagePath.startsWith("data:") || entry.link.imagePath.startsWith("http")
      ? entry.link.imagePath
      : fileUrl(entry.link.imagePath)
    : "";
  // YouTube tocável dentro do app: o id sai da URL copiada (watch, youtu.be,
  // shorts, live, embed).
  const ytId = youtubeId(entry?.link?.url ?? entry?.text);
  useEffect(() => setCoverOk(true), [entry?.id, cover]);

  // O fallback de autoplay precisa acompanhar o ciclo de vida do vídeo. Um
  // ref callback inline criava timers/listeners novos a cada render e podia
  // manter elementos já desmontados vivos por até 6 segundos.
  useEffect(() => {
    const el = coverVideoRef.current;
    if (!el || suspendMedia) return;
    // React pode repetir setup/cleanup em desenvolvimento.
    if (!el.getAttribute("src") && cover) el.src = cover;
    const timer = window.setTimeout(() => {
      if (el.readyState < 3) {
        el.autoplay = false;
        el.pause();
        console.warn("rayclip: capa de video nao carregou em 6s — autoplay desligado (fallback)");
      }
    }, 6000);
    const onPlaying = () => window.clearTimeout(timer);
    el.addEventListener("playing", onPlaying, { once: true });
    return () => {
      window.clearTimeout(timer);
      el.removeEventListener("playing", onPlaying);
      // Libera o decoder e o buffer do WebView ao trocar de capa ou suspender.
      el.pause();
      el.removeAttribute("src");
      el.load();
    };
  }, [cover, entry?.id, suspendMedia]);

  useEffect(() => {
    const id = entry?.id;
    if (!id || entry?.kind !== "link" || cover) return;
    if (pedidasWeb.current.has(id)) return;
    // Espera a seleção parar: passar pelas linhas com as setas não deve
    // disparar um render por linha.
    const t = window.setTimeout(() => {
      pedidasWeb.current.add(id);
      linkWebMeta(id).catch(() => undefined);
    }, 700);
    return () => window.clearTimeout(t);
  }, [entry?.id, entry?.kind, cover]);
  // Rede de segurança: clicar fora da imagem sai do modo zoom (senão o scroll
  // das outras partes do painel ficaria preso no zoom).
  const shotRef = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    if (!zoomArmed) return;
    const onDown = (e: PointerEvent) => {
      if (!shotRef.current?.contains(e.target as Node)) onZoomArmedChange?.(false);
    };
    window.addEventListener("pointerdown", onDown, true);
    return () => window.removeEventListener("pointerdown", onDown, true);
  }, [zoomArmed, onZoomArmedChange]);
  const entryId = entry?.id ?? null;
  const entryKind = entry?.kind;
  const isTextEntry = selection.length <= 1 && ["text", "email"].includes(entryKind ?? "");
  const text = fullText ?? entry?.text ?? "";
  useEffect(() => {
    setTextSearchOpen(false);
    setTextSearchQuery("");
    setTextSearchIndex(0);
  }, [entryId]);
  const textMatches = useMemo(() => {
    const needle = textSearchQuery.trim().toLocaleLowerCase();
    if (!needle) return [];
    const haystack = text.toLocaleLowerCase();
    const found: number[] = [];
    let from = 0;
    while (found.length < 2000) {
      const at = haystack.indexOf(needle, from);
      if (at < 0) break;
      found.push(at);
      from = at + Math.max(needle.length, 1);
    }
    return found;
  }, [text, textSearchQuery]);
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "f" && isTextEntry) {
        event.preventDefault();
        event.stopPropagation();
        setTextSearchOpen(true);
        return;
      }
      if (event.key === "Escape" && textSearchOpen) {
        event.preventDefault();
        setTextSearchOpen(false);
        setTextSearchQuery("");
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [isTextEntry, textSearchOpen]);
  useEffect(() => {
    if (textSearchOpen) {
      textSearchInputRef.current?.focus();
      textSearchInputRef.current?.select();
    }
  }, [textSearchOpen]);
  useEffect(() => {
    if (!textSearchOpen || !textMatches.length) return;
    const active = textPreviewRef.current?.querySelector<HTMLElement>(`[data-text-match="${textSearchIndex}"]`);
    active?.scrollIntoView({ block: "center", behavior: "auto" });
  }, [textSearchOpen, textMatches, textSearchIndex]);
  useEffect(() => {
    setFullText(null);
    // Só estes tipos podem ter texto longo que a lista truncou. Pedir o texto
    // integral de imagens/arquivos/cores durante o hover só disputa IPC e lock
    // do store sem produzir qualquer conteúdo útil.
    if (!entryId || !["text", "link", "email"].includes(entryKind ?? "")) return;
    let alive = true;
    // O painel acompanha o hover: aguardar um instante evita uma chamada por
    // cada linha atravessada ao mover o mouse rapidamente pela lista.
    const timer = window.setTimeout(() => {
      entryText(entryId)
        .then((t) => {
          if (alive) setFullText(t);
        })
        .catch(() => {});
    }, 120);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [entryId, entryKind]);

  useEffect(() => {
    setFullOcrText(null);
    if (!entryId || entryKind !== "image") return;
    let alive = true;
    // O resultado da lista é limitado a 4 KB para manter buscas/listagens leves.
    // Ao abrir a imagem, buscamos o OCR completo sem impor um teto visual.
    const timer = window.setTimeout(() => {
      entryOcrText(entryId)
        .then((value) => {
          if (alive) setFullOcrText(value);
        })
        .catch(() => {});
    }, 100);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [entryId, entryKind, entry?.ocrText]);

  if (!entry) {
    return (
      <aside className="details">
        <div className="details-empty">{t("Select an entry to see details")}</div>
      </aside>
    );
  }

  if (selection.length > 1) {
    const chosen = selection
      .map((id) => entries.find((e) => e.id === id))
      .filter((e): e is Entry => Boolean(e));
    return (
      <aside className="details">
        <div className="section-title">{t("Selected · {n} items", { n: selection.length })}</div>
        <div className="multi-list">
          {chosen.map((e, i) => (
            <div className="multi-item" key={e.id}>
              <span className="order-badge">{i + 1}</span>
              <span className="multi-kind">{kindLabel(e.kind, t)}</span>
              <span className="multi-title">{displayTitle(e, t)}</span>
            </div>
          ))}
        </div>
        <div className="settings-hint">
          {t(
            "Press {enter} to paste them in this order, or {esc} to clear the selection. Ctrl+click toggles an item, Shift+click takes a range.",
            { enter: "Enter", esc: "Esc" }
          )}
        </div>
      </aside>
    );
  }

  const isText = ["text", "link", "email"].includes(entry.kind);
  // Vídeo/áudio só toca se a entrada ainda aponta para um arquivo do disco
  // (a URL `rayclip://video/<id>` é resolvida no Rust a partir do banco).
  const MIDIA = /\.(mp4|m4v|mov|webm|mkv|avi|ogv|mp3|wav|flac|m4a|aac|ogg|oga)$/i;
  const temMidia =
    (entry.kind === "video" || entry.kind === "audio") &&
    entry.paths.length > 0 &&
    MIDIA.test(entry.paths[0]);
  const moveTextMatch = (direction: number) => {
    if (!textMatches.length) return;
    setTextSearchIndex((current) => (current + direction + textMatches.length) % textMatches.length);
  };
  const highlightedText = (() => {
    if (!textMatches.length) return text;
    const needleLength = textSearchQuery.trim().length;
    const parts: React.ReactNode[] = [];
    let cursor = 0;
    textMatches.forEach((at, index) => {
      if (at > cursor) parts.push(text.slice(cursor, at));
      parts.push(
        <mark key={at} data-text-match={index} className={index === textSearchIndex ? "text-match-active" : "text-match"}>
          {text.slice(at, at + needleLength)}
        </mark>
      );
      cursor = at + needleLength;
    });
    if (cursor < text.length) parts.push(text.slice(cursor));
    return parts;
  })();
  const color = entry.kind === "color" ? entry.text?.trim() ?? "" : "";

  return (
    <aside className="details">
      {!suspendMedia && !(minimized && entry.gif) && entry.kind === "image" && entry.hasImage && (
        <div
          className="preview preview-zoomable"
          title={t("Click the image to zoom")}
          ref={shotRef}
        >
          {/* Rolagem só dá zoom **depois** de clicar na imagem: antes disso o
              scroll continua rolando esta coluna normalmente. */}
          {/* `key` por entrada: sem elemento novo, o WebView2 podia manter o
              quadro da imagem anterior depois de trocar a seleção. */}
          <ZoomableImage
            key={entry.id}
            src={mediaUrl("img", entry.id, entry.createdAt)}
            armed={zoomArmed}
            onArmedChange={onZoomArmedChange}
            t={t}
          />
          {entry.gif && <span className="preview-badge">GIF</span>}
          <button
            type="button"
            className="preview-open"
            title={t("Open the big preview")}
            onClick={() => {
              onZoomArmedChange?.(false);
              onOpenImage?.(entry);
            }}
          >
            ⤢
          </button>
        </div>
      )}

      {/* Vídeo/áudio não mostram a miniatura solta: o `<video>` logo abaixo já
          pinta o mesmo quadro como `poster`. Sem esta condição o painel exibia
          duas prévias iguais, uma imagem e um player. */}
      {!suspendMedia && !temMidia && (entry.kind !== "image" || !entry.hasImage) && !color && !isText && entry.hasThumb && (
        <div className="preview">
          <img
            key={entry.id}
            src={mediaUrl("thumb", entry.id, entry.createdAt)}
            alt=""
            draggable={false}
          />
        </div>
      )}

      {!suspendMedia && temMidia && (
        <div className="preview preview-media">
          {entry.kind === "video" ? (
            <video
              key={entry.id}
              ref={(el) => { historyMediaRef.current = el; }}
              className="media-player"
              // `preload="metadata"`: mostra a primeira imagem e a duração sem
              // baixar o arquivo inteiro. `muted` porque abrir uma entrada não
              // é pedido para tocar som no meio do trabalho.
              preload="metadata"
              controls
              muted
              playsInline
              controlsList="nodownload"
              poster={entry.hasThumb ? mediaUrl("thumb", entry.id, entry.createdAt) : undefined}
              src={mediaUrl("video", entry.id, entry.createdAt)}
            >
              <span className="media-falhou">{t("This format cannot be played here")}</span>
            </video>
          ) : (
            <audio
              key={entry.id}
              ref={(el) => { historyMediaRef.current = el; }}
              className="media-player audio"
              preload="metadata"
              controls
              muted
              src={mediaUrl("audio", entry.id, entry.createdAt)}
            />
          )}
          <span className="media-hint">{t("Muted by default")}</span>
        </div>
      )}

      {color && (
        <div className="preview">
          <div className="preview-swatch" style={{ background: color }} />
        </div>
      )}

      {entry.kind === "link" && (
        <div className={`link-card${entry.link?.coverVideo || ytId ? " link-card-midia" : ""}`}>
          {ytId && !suspendMedia ? (
            // YouTube: player embutido oficial (youtube-nocookie, sem conta e
            // sem chave de API) — os controles de seek/pular são os do
            // próprio YouTube, e `mute=1` é o que autoriza o autoplay.
            <div className="preview preview-media yt-wrap">
              <iframe
                className="yt-embed"
                key={ytId}
                src={youtubeEmbed(ytId)}
                title="YouTube video player"
                allow="accelerometer; autoplay; encrypted-media; picture-in-picture"
                allowFullScreen
                referrerPolicy="strict-origin-when-cross-origin"
              />
              <span className="media-hint">{t("Muted by default")}</span>
            </div>
          ) : cover && coverOk && !suspendMedia && !(minimized && entry.link?.coverGif) ? (
            entry.link?.coverVideo ? (
              // Página de GIF que entrega o loop em mp4/webm: **player de
              // verdade**, igual aos vídeos copiados — com controles, mudo por
              // padrão, em repetição e com a altura natural do vídeo (a classe
              // `.link-cover` com `max-height: 168px` espremia a animação).
              // É o que o Discord faz, e um mp4 de 2 MB toca sem o custo de
              // decodificar 20 MB de GIF.
              <div className="preview preview-media">
                <video
                  className="media-player"
                  key={cover}
                  src={cover}
                  autoPlay
                  muted
                  loop
                  controls
                  playsInline
                  controlsList="nodownload"
                  preload="metadata"
                  ref={coverVideoRef}
                  onError={() => setCoverOk(false)}
                />
                <span className="media-hint">{t("Muted by default")}</span>
              </div>
            ) : (
              <>
                <img
                  className={`link-cover${entry.link?.coverGif ? " link-cover-gif" : ""}`}
                  key={gifKey}
                  src={cover}
                  alt=""
                  draggable={false}
                  onClick={
                    entry.link?.coverGif
                      ? () => {
                          // Remonta o elemento: a animação volta ao quadro 0.
                          setGifKey((k) => k + 1);
                        }
                      : undefined
                  }
                  onError={() => setCoverOk(false)}
                />
                {entry.link?.coverGif && (
                  <span className="media-hint">{t("Click to rewind")}</span>
                )}
              </>
            )
          ) : (
            // Sem capa (página sem og:image, arquivo de CDN, arquivo apagado):
            // a prévia não pode virar um retângulo vazio — mostra o site.
            <div className="link-ph">
              <SiteIcon entry={entry} />
              <span>{entry.link?.siteName ?? hostOf(entry.text ?? "")}</span>
            </div>
          )}
          <div className="link-card-body">
            <div className="link-site">
              <SiteIcon entry={entry} />
              <span>{entry.link?.siteName ?? hostOf(entry.text ?? "")}</span>
            </div>
            <div className="link-title">{entry.link?.title ?? entry.text ?? ""}</div>
            {entry.link?.description && (
              <div className="link-desc">{entry.link.description}</div>
            )}
          </div>
        </div>
      )}

      {isText && entry.kind !== "link" && text && (
        <div className="preview">
          {textSearchOpen && (
            <div className="text-search-bar">
              <input
                ref={textSearchInputRef}
                value={textSearchQuery}
                onChange={(event) => { setTextSearchQuery(event.target.value); setTextSearchIndex(0); }}
                onKeyDown={(event) => {
                  if (event.key === "Enter") { event.preventDefault(); moveTextMatch(event.shiftKey ? -1 : 1); }
                  if (event.key === "Escape") { event.preventDefault(); setTextSearchOpen(false); setTextSearchQuery(""); }
                }}
                placeholder={t("Find in text…")}
                aria-label={t("Find in text…")}
              />
              <span className="text-search-count">{!textSearchQuery.trim() ? "" : textMatches.length ? `${textSearchIndex + 1} / ${textMatches.length}${textMatches.length === 2000 ? "+" : ""}` : t("No matches")}</span>
              <button type="button" title={t("Previous match")} onClick={() => moveTextMatch(-1)} disabled={!textMatches.length}>↑</button>
              <button type="button" title={t("Next match")} onClick={() => moveTextMatch(1)} disabled={!textMatches.length}>↓</button>
              <button type="button" title={t("Close")} onClick={() => { setTextSearchOpen(false); setTextSearchQuery(""); }}>×</button>
            </div>
          )}
          <pre className="preview-text" ref={textPreviewRef}>{highlightedText}</pre>
        </div>
      )}

      {entry.paths.length > 0 && (
        <div className="preview">
          <div className="preview-files">
            {entry.paths.slice(0, 5).map((p) => {
              const name = p.split(/[\\/]/).pop() ?? p;
              const isDir = !name.includes(".");
              return (
                <div className="preview-file" key={p} title={p}>
                  {isDir ? <FolderIcon size={14} /> : <FileIcon size={14} />}
                  <span>{name}</span>
                </div>
              );
            })}
            {entry.paths.length > 5 && (
              <div className="preview-file">
                <span style={{ opacity: 0.6 }}>+{entry.paths.length - 5} more</span>
              </div>
            )}
          </div>
        </div>
      )}

      <div className="section-title">
        {entry.kind === "image" ? t("Metadata") : t("Information")}
      </div>

      <div className="kv">
        <span className="k">{t("Source")}</span>
        <span className="v" title={entry.source ?? t("Unknown")}>
          <span className="source-app">
            {entry.sourceIcon && (
              <img src={sourceIconSrc(entry.sourceIcon)!} alt="" draggable={false} />
            )}
            <span>{entry.source ?? t("Unknown")}</span>
          </span>
        </span>
      </div>

      {entry.kind === "image" && (
        <>
          <Row
            k={t("Dimensions")}
            v={
              entry.imageWidth && entry.imageHeight
                ? `${entry.imageWidth} × ${entry.imageHeight}`
                : "—"
            }
          />
          <Row
            k={t("Type")}
            v={t(entry.gif ? "GIF Image" : "PNG Image")}
          />
          <Row k={t("Size")} v={formatBytes(entry.sizeBytes)} />
        </>
      )}

      {entry.kind === "link" && entry.text && (
        <>
          <Row k={t("Type")} v={t("Link")} />
          <Row k={t("URL")} v={entry.text} wrap />
          <Row k={t("Domain")} v={hostOf(entry.text)} />
        </>
      )}

      {entry.kind === "email" && (
        <>
          <Row k={t("Type")} v={t("Email")} />
          <Row k={t("Address")} v={entry.text ?? ""} wrap />
        </>
      )}

      {entry.kind === "color" && (
        <>
          <Row k={t("Type")} v={t("Color")} />
          <Row k="Hex" v={(entry.text ?? "").trim().toUpperCase()} />
          <Row k="RGB" v={hexToRgb(color)} />
        </>
      )}

      {entry.kind === "text" && (
        <>
          <Row k={t("Type")} v={t("Text")} />
          {/* length conta unidades UTF-16: um emoji vira 2. */}
          <Row k={t("Characters")} v={String([...(entry.text ?? "")].length)} />
          <Row
            k={t("Words")}
            v={String(
              (entry.text ?? "")
                .trim()
                .split(/\s+/)
                .filter(Boolean).length,
            )}
          />
          <Row
            k={t("Lines")}
            v={String(entry.text ? entry.text.split("\n").length : 0)}
          />
        </>
      )}

      {entry.paths.length > 0 && (
        <>
          <Row
            k={t("Type")}
            v={entry.paths.length > 1 ? `${entry.paths.length} ${t("Files")}` : t("File")}
          />
          {entry.paths.length === 1 && (
            <Row k={t("Name")} v={displayTitle(entry, t)} wrap />
          )}
          <Row k={t("Where")} v={shortPath(entry.paths[0])} wrap />
          <Row k={t("Size")} v={formatBytes(entry.sizeBytes)} />
        </>
      )}

      {entry.kind === "image" && (
        <section className="ocr-section">
          <div className="section-title">{t("Text in Image")}</div>
          {(fullOcrText ?? entry.ocrText) ? (
            <pre className="ocr-text">{fullOcrText ?? entry.ocrText}</pre>
          ) : (
            <div className="ocr-empty">
              {temOcr ? t("No text detected") : t("OCR unavailable on this Windows")}
            </div>
          )}
        </section>
      )}
    </aside>
  );
}
