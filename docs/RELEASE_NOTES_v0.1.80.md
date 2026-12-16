# Rayclip v0.1.80 — notas de lançamento

## Melhorias

- A busca localiza conteúdo em textos e resultados de OCR além dos primeiros 4 KiB, mantendo a resposta da lista compacta para o frontend.
- O cache de busca respeita um orçamento global de memória e evita aquecer documentos grandes durante a inicialização.
- A captura de rich text preserva os bytes originais de RTF e volta a publicar HTML/RTF ao colar, mantendo o texto Unicode como fallback.
- Adicionada uma lista configurável de aplicativos que nunca devem ser capturados. As exclusões são normalizadas, limitadas a 128 entradas e continuam valendo mesmo quando a captura de conteúdo protegido está ativada.
- Adicionada a ação **Copiar como caminho** para imagens: exporta uma cópia persistente em `exports` e copia o caminho entre aspas.
- A exportação de RTF recupera os bytes armazenados sem perda.

## Compilação e desempenho de desenvolvimento

- Adicionado o perfil `fast-release` para iterações locais, sem alterar as opções do perfil oficial `release`.
- Adicionado `scripts/build-fast.ps1` com sccache e cache incremental para acelerar recompilações de desenvolvimento.
- O build nativo do SQLCipher/libtomcrypt reutiliza artefatos quando o fingerprint de fontes, headers, compilador e flags permanece igual.
- Removida a observação redundante da árvore `src` pelo build script, evitando reexecutá-lo em cada alteração de código Rust.
- O instalador oficial continua sendo produzido pelo perfil `release` e pelo bundle NSIS do Tauri.

## Compatibilidade

- Migração automática das configurações para o schema 3; instalações anteriores recebem uma lista de exclusões vazia.
- O perfil `fast-release` é destinado a testes locais. A distribuição desta versão usa exclusivamente `release`.

## Validação

- Testes Rust no perfil de desenvolvimento rápido: 131/131 aprovados.
- Testes frontend: 10/10 aprovados.
- Build frontend: aprovado.
- Build `fast-release`: aprovado.
- Build oficial `release`: concluído com sucesso (4 min 06 s de compilação Rust).
- Smoke test: o executável oficial iniciou e permaneceu ativo na bandeja; a janela principal permaneceu oculta conforme a configuração padrão.

## Artefatos oficiais

- Executável: `rayclip.exe` — 12,63 MiB (13.243.392 bytes).
- Instalador NSIS x64: `Rayclip_0.1.80_x64-setup.exe` — 5,79 MiB (6.072.387 bytes).
- SHA-256 do executável: `4f2eb21dd65eceab5eb1d5c09a277eaa7360b25e9114c9f3f059b0b45f4ec7dd`.
- Arquivo `rayclip.exe.sha256` incluído para o atualizador interno.
- O binário não possui assinatura Authenticode; não há certificado de assinatura configurado neste ambiente.
