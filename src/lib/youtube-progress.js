/**
 * Combina progresso do yt-dlp (rede) e do watcher de arquivos temporários
 * (disco). As fontes podem alternar e informar totais diferentes; o estado
 * visual nunca deve voltar. A conclusão terminal é tratada pelo evento final.
 */
export function mergeYoutubeProgress(previous, next) {
  if (!previous || ["finished", "error", "cancelled"].includes(next.state)) return next;

  const downloaded = Math.max(previous.downloaded, next.downloaded);
  const total = next.total > 0 ? next.total : previous.total;
  const previousPercent = previous.percent ?? (previous.total > 0
    ? (previous.downloaded / previous.total) * 100
    : null);
  const nextPercent = next.percent ?? (total > 0 ? (downloaded / total) * 100 : null);
  const knownPercentages = [previousPercent, nextPercent]
    .filter((value) => value != null && Number.isFinite(value));
  const percent = knownPercentages.length > 0 ? Math.max(...knownPercentages) : null;

  return {
    ...previous,
    ...next,
    downloaded,
    total,
    percent: percent == null ? null : Math.min(99.5, percent),
    speed: next.speed || previous.speed,
    eta: next.eta || previous.eta,
  };
}
