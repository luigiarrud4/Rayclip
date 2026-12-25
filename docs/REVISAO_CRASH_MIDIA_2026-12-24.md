# Revisão de mídia e crash — 2026-12-24

## Mídia

- Imagens integrais do histórico são obtidas dos blobs do banco (`Store::image_bytes`); não são arquivos soltos necessariamente. A rota `/img/` agora responde `no-store`, evitando a cópia no cache HTTP do WebView2. Miniaturas e ícones continuam com cache HTTP.
- Vídeo e áudio do histórico são servidos do caminho registrado no banco por intervalos, sem criar uma cópia adicional. As respostas de mídia e capas usam `no-store`.
- Corrigido o Content-Range quando o arquivo é truncado durante a leitura; leitura vazia retorna 404.
- Players de detalhes e visualizador liberam a fonte ao desmontar. O conteúdo original e a criptografia não foram alterados.
- Capas de links podem estar cifradas no diretório de mídia; a leitura/descriptografia ainda usa memória temporária. `no-store` não impede buffers de decodificação nem garante ausência de vazamento.

## Crash

- Evento Windows 1000, 17:49:15: `0xc000001d`, Rayclip 0.1.81, offset `0xf7c45`. Dump `%LOCALAPPDATA%\CrashDumps\rayclip.exe.40748.dmp` examinado com CDB/WinDbg. Pilha passa por emissão de evento de janela e clonagem de webview no Tauri; instrução `ud2`. Causa raiz não confirmada; validar correspondência de símbolos e investigar ciclo de vida de janelas/eventos.
- Dump anterior `rayclip.exe.14360.dmp`: `0xc0000005` em alocação de heap do Windows, pilha incompleta. Não prova que a causa seja a mesma.
- Não atribuir os crashes exclusivamente ao cache. Investigar com símbolos correspondentes e reprodução se voltarem.

## Validação

- `npm run build`: passou após ajuste de tipagem de ref.
- `cargo test --manifest-path src-tauri/Cargo.toml --lib`: 155 passaram.
- `git diff --check`: sem erros de whitespace (avisos de CRLF).
- Não apagar histórico, banco, chave, perfil WebView ou arquivos de clipboard. Medição prolongada e reprodução manual ainda necessárias.
