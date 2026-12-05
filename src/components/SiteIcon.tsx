import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type { Entry } from "../lib/types";

/** Primeira letra do domínio do link (tile sem favicon). */
export function siteLetter(entry: Entry): string {
  const raw = entry.link?.siteName || entry.text || "";
  const host = raw.replace(/^https?:\/\//, "").split(/[/?#]/)[0];
  const clean = host.replace(/^www\./, "");
  return (clean[0] || "?").toUpperCase();
}

/**
 * Favicon do site do link. Se o arquivo não existir (cache apagado) ou o
 * download falhar, cai para o tile com a inicial do domínio — nunca deixa o
 * ícone quebrado do navegador na lista.
 */
export function SiteIcon({ entry }: { entry: Entry }) {
  // Sem `icon` gravado (busca de favicon falhou na captura, entrada
  // importada) a interface **ainda assim** pede `/fav/<host>`: a rota
  // responde 404 na hora (nunca rede no thread da UI), agenda o download em
  // fundo e avisa `fav:ready` — o ícone se conserta sozinho (§8.87).
  const bruto = entry.link?.icon || entry.text || "";
  const mHost = bruto.match(/\/fav\/([^/?#]+)/);
  const host = mHost
    ? (() => {
        // Imported/corrupt metadata may contain malformed percent escapes.
        // Never let decodeURIComponent throw during React rendering.
        try {
          return decodeURIComponent(mHost[1]).replace(/[^a-zA-Z0-9.-]/g, "");
        } catch {
          return mHost[1].replace(/[^a-zA-Z0-9.-]/g, "");
        }
      })()
    : bruto.replace(/^https?:\/\//, "").split(/[/?#]/)[0].replace(/^www\./, "");
  const url = entry.link?.icon ?? (host ? `http://rayclip.localhost/fav/${host}` : null);
  const [bad, setBad] = useState(false);
  // Recarga quando o favicon baixa em fundo (§8.87): a rota `/fav/` responde
  // 404 na hora (nunca rede no thread da UI) e o backend avisa `fav:ready`
  // quando o arquivo chega ao cache.
  const [tento, setTento] = useState(0);
  useEffect(() => {
    if (!host) return;
    const p = listen<{ host: string }>("fav:ready", (e) => {
      if (e.payload.host === host) {
        setBad(false);
        setTento((t) => t + 1);
      }
    });
    return () => {
      void p.then((un) => un());
    };
  }, [entry.id, entry.link?.icon, entry.text]);
  // Entrada reciclada (mesmo componente, outro link): volta a tentar.
  useEffect(() => setBad(false), [url]);

  if (url && !bad) {
    return (
      <img
        key={tento}
        className="favicon"
        src={url}
        alt=""
        draggable={false}
        onError={() => setBad(true)}
      />
    );
  }
  return <span className="site-tile">{siteLetter(entry)}</span>;
}
