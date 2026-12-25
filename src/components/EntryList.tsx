import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as api from "../api";
import type { Entry } from "../lib/types";
import { displayTitle, mediaUrl } from "../lib/format";
import type { T } from "../lib/i18n";
import { KindIcon, PinIcon, SearchIcon } from "../lib/icons";
import { SiteIcon } from "./SiteIcon";

export interface Bucket {
  label: string;
  entries: Entry[];
}

const ROW_H = 31;
const LABEL_H = 26;
const OVERSCAN = 0.75;

/**
 * Payloads de arrasto já prontos, por id.
 *
 * Vive fora do componente porque o `dragstart` precisa do dado **no mesmo tick**
 * e porque o mouse passa por outras linhas durante o arrasto (o hover de cada uma
 * pediria um payload diferente). A URL é `blob:`, não `data:` — um `data:` de
 * centenas de KB faz o Chromium cancelar o arrasto na hora.
 */
type Arrasto = {
  name: string;
  mime: string;
  url: string;
  text: string | null;
  link: boolean;
};

// Hover, mousedown e início do gesto podem coincidir; compartilhe a mesma
// requisição para não decodificar o payload duas vezes.
const payloadRequests = new Map<string, Promise<Arrasto | null>>();

/**
 * `true` enquanto um arrasto está em curso. A lista não pode ser re-renderizada
 * nesse momento: a linha sob o cursor pode mudar de identidade e o Chromium
 * cancela o arrasto no meio.
 */
let _arrastando = false;
export const arrastandoAgora = () => _arrastando;
let _payloads: Map<string, Arrasto> | null = null;
function payloadCache() {
  if (!_payloads) _payloads = new Map();
  return _payloads;
}

/**
 * Caminhos no disco por id, quando a entrada **tem** arquivo.
 *
 * O arrasto do sistema (`CF_HDROP` via OLE) leva o caminho e não tem teto de
 * tamanho; o `DownloadURL` do Chromium leva os bytes e para de funcionar entre 3
 * e 25 MB. A busca acontece no hover porque, no instante do gesto, é preciso
 * saber **de forma síncrona** qual dos dois caminhos usar (o `draggable` da linha
 * tem que ser desligado antes de o Chromium resolver iniciar o arrasto dele).
 */
let _caminhos: Map<string, string[]> | null = null;
const caminhosPendentes = new Map<string, Promise<string[]>>();
const CAMINHOS_CACHE_MAX = 256;
function caminhosCache() {
  if (!_caminhos) _caminhos = new Map();
  return _caminhos;
}

function obterCaminhos(id: string): string[] | undefined {
  const cache = caminhosCache();
  const paths = cache.get(id);
  if (paths) {
    // Map preserva ordem de inserção: mover a leitura para o fim transforma
    // a remoção do primeiro elemento em LRU real, não apenas FIFO.
    cache.delete(id);
    cache.set(id, paths);
  }
  return paths;
}

function guardarCaminhos(id: string, paths: string[]) {
  const cache = caminhosCache();
  cache.delete(id);
  cache.set(id, paths);
  while (cache.size > CAMINHOS_CACHE_MAX) {
    const oldest = cache.keys().next().value;
    if (oldest === undefined) break;
    cache.delete(oldest);
  }
}

function carregarCaminhos(id: string): Promise<string[]> {
  const cached = obterCaminhos(id);
  if (cached) return Promise.resolve(cached);
  const pending = caminhosPendentes.get(id);
  if (pending) return pending;
  const request = api.dragFiles(id)
    .then((paths) => {
      if (paths.length) guardarCaminhos(id, paths);
      return paths;
    })
    .finally(() => caminhosPendentes.delete(id));
  caminhosPendentes.set(id, request);
  return request;
}

/**
 * Adianta o arrasto da linha: caminho primeiro, bytes **só** se não houver
 * caminho.
 *
 * A ordem importa: pedir os dois ao mesmo tempo fazia o `drag_payload` ler o
 * arquivo inteiro (25 MB → base64) mesmo quando o arrasto ia pelo OLE só com o
 * caminho — o log mostrava `drag payload: … 26214400 bytes` em cada arrasto de
 * zip grande.
 */
function prefetchArrasto(id: string, semArquivo: () => void) {
  if (obterCaminhos(id)) return;
  void carregarCaminhos(id)
    .then((c) => {
      if (!c.length) semArquivo();
    })
    .catch(semArquivo);
}

/**
 * A entrada é arquivo (ou imagem no banco) e portanto sai pelo arrasto do
 * sistema.
 *
 * Decidido pelo **tipo da entrada**, de forma síncrona: depender do caminho já
 * ter chegado (prefetch do hover) fazia o gesto rápido — pegar e arrastar na
 * hora — cair no caminho do Chromium, que é justamente o que falha acima de
 * ~3 MB. O backend ainda confirma no `drag_files` (se o arquivo sumiu, o arrasto
 * não começa).
 */
function arquivoProvavel(entry: Entry): boolean {
  if (entry.hasImage) return true;
  if (entry.paths.length > 0) return true;
  return (
    entry.kind === "file" ||
    entry.kind === "files" ||
    entry.kind === "pdf" ||
    entry.kind === "video" ||
    entry.kind === "audio" ||
    entry.kind === "archive"
  );
}

/**
 * Arrasto do sistema: o Explorer (ou qualquer alvo OLE) recebe `CF_HDROP` com o
 * caminho. Nada é copiado para a memória do app, então um `.exe` de 25 MB (ou
 * 120 MB) chega inteiro.
 */
async function arrastarArquivo(id: string, ids: string[] = [id], isImage = false) {
  if (_arrastando) return;
  // Uma seleção só de imagens usa um único OLE com CF_HDROP multipath. Se a
  // seleção for mista, o backend devolve false e seguimos pelo arrasto normal.
  if (isImage && ids.length > 1) {
    _arrastando = true;
    try {
      if (!pointerDown.current) return;
      if (await api.dragImages(ids)) return;
    } catch (e) {
      console.warn("arrasto de múltiplas imagens falhou:", e);
      return;
    } finally {
      _arrastando = false;
      void api.dragEnd();
    }
  }
  // Editores como Paint recebem pixels por CF_DIB/PNG; CF_HDROP só informa
  // que existe um arquivo e não representa uma imagem para o canvas.
  if (isImage && ids.length === 1) {
    _arrastando = true;
    try {
      if (!pointerDown.current) return;
      await api.dragImage(id);
    } catch (e) {
      console.warn("arrasto de imagem OLE falhou:", e);
    } finally {
      _arrastando = false;
      void api.dragEnd();
    }
    return;
  }
  // OLE próprio (CF_HDROP + CF_UNICODETEXT): além do arquivo, publica os
  // caminhos como texto, que é o formato aceito por terminais/consoles e
  // campos de texto — o plugin antigo só oferecia CF_HDROP e esses destinos
  // mostravam o cursor de bloqueado.
  if (_arrastando) return;
  if (!pointerDown.current) return;
  _arrastando = true;
  const fim = () => {
    if (!_arrastando) return;
    _arrastando = false;
    void api.dragEnd();
  };
  try {
    await api.dragPathsOle(ids);
  } catch (e) {
    console.warn("arrasto do sistema falhou:", e);
  } finally {
    fim();
  }
}

/**
 * Texto sai por OLE/CF_UNICODETEXT, não pelo DataTransfer do WebView2.
 * Isso preserva literalmente aspas iniciais/finais e caminhos citados.
 */
async function arrastarTexto(carregar: () => Promise<Arrasto | null>) {
  if (_arrastando) return;
  _arrastando = true;
  let iniciou = false;
  const fim = () => {
    if (!_arrastando) return;
    _arrastando = false;
    if (iniciou) void api.dragEnd();
  };
  try {
    const p = await carregar();
    // O payload pode terminar de carregar depois de o usuário soltar o mouse.
    // Nesse caso não iniciar um OLE tardio que pareceria um arrasto fantasma.
    if (!p || p.text === null || !pointerDown.current) return;
    iniciou = true;
    await api.dragText(p.text);
  } catch (e) {
    console.warn("arrasto textual OLE falhou:", e);
  } finally {
    fim();
  }
}

// Compartilhado com arrastarTexto para cancelar a preparação assíncrona se o
// usuário soltar o botão antes de o payload estar pronto.
const pointerDown = { current: false };

/** base64 → `blob:` sem decodificar byte a byte no thread do renderer. */
async function blobUrl(base64: string, mime: string): Promise<string> {
  // `atob` + loop de cópia é síncrono e bloqueia o JS por dezenas/centenas de
  // ms em payloads grandes. Deixa o Chromium decodificar a data URL no pipeline
  // de recursos e só cria a URL local depois que o Blob estiver pronto.
  const response = await fetch(`data:${mime};base64,${base64}`);
  if (!response.ok) throw new Error("could not decode drag payload");
  return URL.createObjectURL(await response.blob());
}

/** Miniatura da linha: poster estático para GIF (não anima na lista). */
function thumbSrc(entry: Entry): string | null {
  // Sempre a miniatura: o backend gera (e guarda) uma quando a entrada não tem.
  // Antes a lista pedia a imagem inteira — 348 MB em 1.305 linhas.
  if (entry.kind === "image" && entry.hasImage) {
    // `ready` muda quando a miniatura é persistida em background. Isso força
    // uma nova URL sem alterar `createdAt` (e sem mover o item no histórico).
    return `${mediaUrl("thumb", entry.id, entry.createdAt)}&ready=${entry.hasThumb ? 1 : 0}`;
  }
  if (entry.hasThumb) return mediaUrl("thumb", entry.id, entry.createdAt);
  return null;
}

function EntryRow({
  entry,
  dragIds,
  selected,
  order,
  ocrHit,
  renaming,
  onRename,
  onHover,
  onClick,
  onPaste,
  onContextMenu,
  t,
}: {
  entry: Entry;
  /** IDs a arrastar: seleção atual se esta linha fizer parte dela. */
  dragIds?: string[];
  selected: boolean;
  /** 1-based quando faz parte de uma seleção múltipla. */
  order?: number;
  ocrHit?: boolean;
  /** `true` enquanto o título desta linha está sendo editado. */
  renaming?: boolean;
  onRename: (id: string, title: string, cancel?: boolean) => void;
  onHover: (id: string) => void;
  onClick: (id: string, mods: { ctrl: boolean; shift: boolean }) => void;
  onPaste: (id: string) => void;
  onContextMenu: (id: string) => void;
  t: T;
}) {
  const color = entry.kind === "color" ? entry.text?.trim() ?? "" : "";
  const isColor = entry.kind === "color" && /^#|^rgb/.test(color);
  const src = thumbSrc(entry);
  const renameDone = useRef(false);
  // Arrasto para fora: o payload (nome + tipo + URL de dados) é buscado já no
  // `mousedown`/hover, porque o `dragstart` precisa dele **síncrono**. Sem
  // payload pronto, o arrasto é cancelado em vez de abrir um fantasma vazio.
  const arrastou = useRef(false);
  // Ponto onde o botão desceu; o arrasto começa no primeiro movimento >4 px.
  const press = useRef<{ x: number; y: number } | null>(null);
  const porArquivo = arquivoProvavel(entry);
  // Hover parado por 250 ms adianta o payload (inclusive de arquivos do disco)
  // sem ler 30 MB cada vez que o mouse atravessa a lista.
  const espera = useRef<number | null>(null);
  useEffect(
    () => () => {
      if (espera.current !== null) window.clearTimeout(espera.current);
    },
    []
  );
  const aoEntrar = () => {
    onHover(entry.id);
    if (espera.current !== null) window.clearTimeout(espera.current);
    // Imagens usam OLE com pixels (CF_DIB/PNG) e não precisam gerar um arquivo
    // temporário para CF_HDROP. Para os outros tipos, adianta o caminho/payload.
    if (entry.hasImage) return;
    espera.current = window.setTimeout(() => {
      espera.current = null;
      // Caminho primeiro: se existir, o arrasto nem precisa dos bytes.
      prefetchArrasto(entry.id, buscarPayload);
    }, 250);
  };
  const aoSair = () => {
    if (espera.current !== null) {
      window.clearTimeout(espera.current);
      espera.current = null;
    }
  };

  const buscarPayload = (): Promise<Arrasto | null> => {
    const cache = payloadCache();
    const pronto = cache.get(entry.id);
    if (pronto) return Promise.resolve(pronto);
    const pendente = payloadRequests.get(entry.id);
    if (pendente) return pendente;
    const request = api
      .dragPayload(entry.id)
    .then(async (p) => {
        const c = payloadCache();
        // Alguns poucos por vez: cada payload de imagem são centenas de KB.
        if (c.size > 6) {
          const velho = c.keys().next().value as string;
          URL.revokeObjectURL(c.get(velho)?.url ?? "");
          c.delete(velho);
        }
      const url = await blobUrl(p.data, p.mime);
      const pronto: Arrasto = {
          name: p.name,
          mime: p.mime,
        url,
          text: p.text,
          link: p.link,
        };
      c.set(entry.id, pronto);
      return pronto;
      })
      .catch(() => null)
      .finally(() => payloadRequests.delete(entry.id));
    payloadRequests.set(entry.id, request);
    return request;
  };

  return (
    <div
      className="row"
      data-selected={selected}
      data-multi={order ? "true" : undefined}
      data-id={entry.id}
      onMouseEnter={aoEntrar}
      onMouseLeave={aoSair}
      onMouseDown={() => {
        arrastou.current = false;
        if (!entry.hasImage) prefetchArrasto(entry.id, buscarPayload);
      }}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        pointerDown.current = true;
        press.current = { x: e.clientX, y: e.clientY };
        // Captura o ponteiro: num gesto rápido o cursor pode sair da linha
        // (31 px de altura) antes do primeiro pointermove, e sem a captura o
        // evento ia para outra linha — o arrasto simplesmente não começava.
        try {
          e.currentTarget.setPointerCapture(e.pointerId);
        } catch {
          // pointerId já liberado pelo navegador; o gesto segue normalmente.
        }
      }}
      onPointerMove={(e) => {
        const p = press.current;
        if (!p || _arrastando) return;
        if ((e.buttons & 1) === 0) {
          press.current = null;
          return;
        }
        // Mesmo limiar de 4 px dos gerenciadores de arquivo: clique que treme
        // continua sendo clique.
        if (Math.hypot(e.clientX - p.x, e.clientY - p.y) < 4) return;
        press.current = null;
        // OLE/plugin assumem o mouse; solta a captura para não disputar com ele.
        try {
          e.currentTarget.releasePointerCapture(e.pointerId);
        } catch {
          // sem captura ativa
        }
        if (!porArquivo) {
          // Texto/link/cor: arrasto nativo OLE com CF_UNICODETEXT. O Chromium
          // não decide formato nem interpreta aspas/caminhos.
          arrastou.current = true;
          void arrastarTexto(buscarPayload);
          return;
        }
        arrastou.current = true;
        void arrastarArquivo(entry.id, dragIds ?? [entry.id], entry.hasImage);
      }}
      onPointerUp={(e) => {
        pointerDown.current = false;
        press.current = null;
        try {
          e.currentTarget.releasePointerCapture(e.pointerId);
        } catch {
          // sem captura ativa
        }
      }}
      onPointerCancel={(e) => {
        pointerDown.current = false;
        press.current = null;
        try {
          e.currentTarget.releasePointerCapture(e.pointerId);
        } catch {
          // sem captura ativa
        }
      }}
      // Linha que é arquivo **não** ganha o `draggable` do Chromium: dois
      // arrastos ao mesmo tempo (o do navegador e o do sistema) travam a janela.
      draggable={false}
      onDragStart={(e) => {
        if (porArquivo) {
          e.preventDefault();
          return;
        }
        const p = payloadCache().get(entry.id);
        if (!p) {
          e.preventDefault();
          buscarPayload();
          return;
        }
        arrastou.current = true;
        _arrastando = true;
        e.dataTransfer.effectAllowed = "copy";
        e.preventDefault(); // todos os arrastos são iniciados pelo Pointer Events
      }}
      onDragEnd={() => {
        _arrastando = false;
        window.setTimeout(() => {
          arrastou.current = false;
        }, 60);
        void api.dragEnd();
      }}
      onClick={(e) => {
        // Um arrasto não deve também selecionar/colar.
        if (arrastou.current) {
          arrastou.current = false;
          return;
        }
        onClick(entry.id, { ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey });
      }}
      onDoubleClick={() => onPaste(entry.id)}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onContextMenu(entry.id);
      }}
    >
      <div className="glyph" data-tile={!src && !isColor}>
        {src ? (
          <img src={src} alt="" draggable={false} loading="lazy" decoding="async" />
        ) : isColor ? (
          <span className="swatch" style={{ background: color }} />
        ) : entry.kind === "link" && !entry.link?.coverVideo ? (
          // Favicon do site; sem ele (offline, cache apagado), a inicial do
          // domínio — nunca o clipe genérico.
          <SiteIcon entry={entry} />
        ) : entry.kind === "link" && entry.link?.coverVideo ? (
          // Preserva a identidade do site; o pequeno play indica que a capa
          // desse link é uma animação/vídeo, sem trocar o favicon pelo player.
          <span className="site-video-glyph">
            <SiteIcon entry={entry} />
            <span className="site-video-play" aria-hidden="true" />
          </span>
        ) : (
          <KindIcon kind={entry.kind} />
        )}
      </div>
      {renaming ? (
        <input
          className="rename-input"
          defaultValue={entry.title || displayTitle(entry, t)}
          autoFocus
          spellCheck={false}
          draggable={false}
          onFocus={(e) => {
            renameDone.current = false;
            e.currentTarget.select();
          }}
          onClick={(e) => e.stopPropagation()}
          onDoubleClick={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Enter") {
              e.preventDefault();
              renameDone.current = true;
              onRename(entry.id, e.currentTarget.value);
            } else if (e.key === "Escape") {
              e.preventDefault();
              renameDone.current = true;
              onRename(entry.id, e.currentTarget.value, true);
            }
          }}
          onBlur={(e) => {
            if (renameDone.current) return;
            renameDone.current = true;
            onRename(entry.id, e.currentTarget.value);
          }}
        />
      ) : (
        <span className="title">{displayTitle(entry, t)}</span>
      )}
      {ocrHit && (
        <span className="ocr-badge" title="Matched text inside the image">
          Aa
        </span>
      )}
      {order !== undefined && (
        <span className="order-badge" title={`Paste order #${order}`}>
          {order}
        </span>
      )}
      {entry.pinned && (
        <span className="pin-dot">
          <PinIcon size={12} />
        </span>
      )}
    </div>
  );
}

const MemoEntryRow = memo(EntryRow);

export function EntryList({
  buckets,
  selectedId,
  selection,
  onSelect,
  onHover,
  onActivate,
  onPaste,
  hasEntries,
  totalEntries,
  query,
  isOcrHit,
  onContextMenu,
  renamingId,
  onRename,
  onNearEnd,
  t,
}: {
  buckets: Bucket[];
  selectedId: string | null;
  /** Entradas marcadas com Ctrl/Shift, na ordem em que serão coladas. */
  selection: string[];
  onSelect: (id: string, mods: { ctrl: boolean; shift: boolean }) => void;
  onHover: (id: string) => void;
  onActivate: (id: string) => void;
  onPaste: (id: string) => void;
  hasEntries: boolean;
  totalEntries: number;
  query: string;
  isOcrHit?: (e: Entry) => boolean;
  onContextMenu: (id: string) => void;
  /** Chamado quando a rolagem chega perto do fim (pede a próxima página). */
  onNearEnd?: () => void;
  /** Id da entrada com o título em edição (ou `null`). */
  renamingId?: string | null;
  onRename: (id: string, title: string, cancel?: boolean) => void;
  t: T;
}) {
  // Pointer-up may happen outside the list. Clear the shared guard globally
  // so an async payload cannot start an OLE drag after the button was released.
  useEffect(() => {
    const release = () => {
      pointerDown.current = false;
    };
    window.addEventListener("pointerup", release, true);
    window.addEventListener("pointercancel", release, true);
    window.addEventListener("blur", release);
    return () => {
      window.removeEventListener("pointerup", release, true);
      window.removeEventListener("pointercancel", release, true);
      window.removeEventListener("blur", release);
    };
  }, []);
  const scrollRef = useRef<HTMLDivElement>(null);
  const onNearEndRef = useRef(onNearEnd);
  onNearEndRef.current = onNearEnd;
  const [scrollTop, setScrollTop] = useState(0);
  const [viewH, setViewH] = useState(480);
  const handleRename = useCallback(
    (id: string, title: string, cancel?: boolean) => onRename(id, title, cancel),
    [onRename]
  );
  const handleHover = useCallback((id: string) => onHover(id), [onHover]);
  const handleSelect = useCallback(
    (id: string, mods: { ctrl: boolean; shift: boolean }) => onSelect(id, mods),
    [onSelect]
  );
  const handlePaste = useCallback((id: string) => onPaste(id), [onPaste]);
  const handleContextMenu = useCallback((id: string) => onContextMenu(id), [onContextMenu]);
  const selectionOrder = useMemo(
    () => new Map(selection.map((id, index) => [id, index + 1])),
    [selection]
  );

  // Lista "achatada" com alturas fixas: permite renderizar só o que aparece.
  const items = useMemo(() => {
    const out: { label?: string; entry?: Entry; top: number; h: number }[] = [];
    const byId = new Map<string, { label?: string; entry?: Entry; top: number; h: number }>();
    let y = 0;
    for (const bucket of buckets) {
      // Bloco sem rótulo = resultado de busca, que vem em ordem de relevância.
      if (bucket.label) {
        out.push({ label: bucket.label, top: y, h: LABEL_H });
        y += LABEL_H;
      }
      for (const entry of bucket.entries) {
        const row = { entry, top: y, h: ROW_H };
        out.push(row);
        byId.set(entry.id, row);
        y += ROW_H;
      }
    }
    return { rows: out, byId, height: y };
  }, [buckets]);

  // O container `.vlist` só existe quando há entradas, então religamos o
  // listener quando a lista deixa de estar vazia (senão o scroll não atualiza).
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    let scrollFrame = 0;
    const onScroll = () => {
      if (!scrollFrame) {
        scrollFrame = requestAnimationFrame(() => {
          scrollFrame = 0;
          setScrollTop(el.scrollTop);
        });
      }
      // Faltando 3 telas de rolagem para o fim: pede mais. O `loadMore` do App
      // ignora o pedido se não houver mais nada ou se já estiver carregando.
      if (
        onNearEndRef.current &&
        el.scrollTop + el.clientHeight >= el.scrollHeight - el.clientHeight * 3
      ) {
        onNearEndRef.current();
      }
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    setScrollTop(el.scrollTop);
    setViewH(el.clientHeight || 480);
    const ro = new ResizeObserver(() => setViewH(el.clientHeight || 480));
    ro.observe(el);
    return () => {
      el.removeEventListener("scroll", onScroll);
      if (scrollFrame) cancelAnimationFrame(scrollFrame);
      ro.disconnect();
    };
  }, [hasEntries]);

  // Mantém o item selecionado visível sem renderizar o histórico inteiro.
  useEffect(() => {
    const el = scrollRef.current;
    if (!el || !selectedId) return;
    const row = items.byId.get(selectedId);
    if (!row) return;
    const top = el.scrollTop;
    const bottom = top + el.clientHeight;
    if (row.top < top) el.scrollTop = Math.max(0, row.top - 6);
    else if (row.top + row.h > bottom) el.scrollTop = row.top + row.h - el.clientHeight + 6;
  }, [selectedId, items]);

  if (!hasEntries) {
    if (totalEntries > 0) {
      return (
        <div className="empty">
          <span className="glyph">
            <SearchIcon size={17} />
          </span>
          <div>{t("No results for “{q}”", { q: query.trim() })}</div>
          <div style={{ opacity: 0.7 }}>{t("Try a different search term.")}</div>
        </div>
      );
    }
    return (
      <div className="empty">
        <span className="glyph">
          <KindIcon kind="text" />
        </span>
        <div>{t("No clipboard entries yet")}</div>
        <div style={{ opacity: 0.7 }}>{t("Copy something and it will show up here.")}</div>
      </div>
    );
  }

  const start = Math.max(0, scrollTop - viewH * OVERSCAN);
  const end = scrollTop + viewH * (1 + OVERSCAN);
  // `rows` já está ordenado por `top`. Filtrar com Array.filter percorria
  // milhares de entradas em TODO evento de scroll, anulando parte do ganho da
  // virtualização. Busca binária encontra a primeira linha visível; daqui em
  // diante só percorremos as poucas linhas dentro da janela + overscan.
  let lo = 0;
  let hi = items.rows.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (items.rows[mid].top + items.rows[mid].h < start) lo = mid + 1;
    else hi = mid;
  }
  const visible = [];
  for (let i = lo; i < items.rows.length && items.rows[i].top <= end; i += 1) {
    visible.push(items.rows[i]);
  }

  return (
    <div className="vlist" ref={scrollRef}>
      <div className="vlist-inner" style={{ height: items.height }}>
        {visible.map((r) =>
          r.entry ? (
            <div className="vslot" style={{ top: r.top, height: r.h }} key={r.entry.id}>
              <MemoEntryRow
                entry={r.entry}
                dragIds={selectionOrder.has(r.entry.id) ? selection : undefined}
                selected={r.entry.id === selectedId}
                order={selectionOrder.get(r.entry.id)}
                ocrHit={isOcrHit?.(r.entry)}
                renaming={r.entry.id === renamingId}
                onRename={handleRename}
                onHover={handleHover}
                onClick={handleSelect}
                onPaste={handlePaste}
                onContextMenu={handleContextMenu}
                t={t}
              />
            </div>
          ) : (
            <div className="vslot" style={{ top: r.top, height: r.h }} key={`l-${r.label}-${r.top}`}>
              <div className="section-label">{r.label}</div>
            </div>
          )
        )}
      </div>
    </div>
  );
}
