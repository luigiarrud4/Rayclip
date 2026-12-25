# Corte de vídeo

- Downloader: opção de baixar somente um trecho, com início e fim em segundos decimais (até três casas).
- O backend envia `--download-sections` ao yt-dlp e exige FFmpeg para trechos.
- Menu de ações de uma entrada de vídeo: Cortar vídeo, com escolha de destino pelo diálogo nativo. O original não é substituído.
- O corte local recodifica vídeo H.264 e áudio AAC para MP4, em processo separado. Isso pode consumir CPU durante o corte.
- O corte remoto depende do suporte do site e do formato; o servidor pode exigir transferência adicional. Não há garantia de baixar exatamente apenas os bytes do trecho.
- Validação: cargo check, build frontend e deploy.bat --build-only concluídos. Testes manuais de corte local e remoto ainda pendentes.
