# Conflitos de nome no downloader

- Antes de iniciar a transferência, o Rayclip consulta o nome e a altura do formato selecionado pelo yt-dlp, junto com a estimativa de tamanho.
- Se o arquivo já existe, a interface oferece Cancelar, Manter os dois ou Substituir.
- Manter os dois acrescenta a altura informada pelo extrator (por exemplo, ` - 480p`) antes da extensão. Se esse nome também existir, usa ` (2)`, ` (3)` etc. Para áudio, usa ` - audio`.
- Substituir autoriza o yt-dlp a sobrescrever o destino; sem autorização, usa `--no-overwrites`.
- Testes automatizados: frontend 14/14, Rust 155/155 e build frontend concluídos. O teste manual de conflito com mídia real ainda é necessário antes da release.
- Não foi publicada uma versão com esta alteração.
