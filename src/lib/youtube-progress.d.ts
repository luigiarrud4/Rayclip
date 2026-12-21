import type { YoutubeProgress } from "../api";

export function mergeYoutubeProgress(
  previous: YoutubeProgress | null,
  next: YoutubeProgress
): YoutubeProgress;
