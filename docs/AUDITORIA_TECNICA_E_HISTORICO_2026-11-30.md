# Rayclip — auditoria técnica, correções e histórico de validação

**Data de fechamento desta rodada:** 30/11/2026 (horário local do ambiente)  
**Versão do projeto:** `0.1.72` (`package.json` e `src-tauri/Cargo.toml`)  
**Workspace:** `/rayclip`  
**Plataforma-alvo:** Windows 10/11, Tauri 2, Rust, React, TypeScript e WebView2.

Este documento é o registro durável da auditoria. Ele complementa `DOCUMENTACAO.md`, que descreve a arquitetura histórica e as decisões de produto. **Não repetir as verificações já registradas aqui sem motivo concreto**: ao retomar o trabalho, ler este arquivo, conferir o estado Git e executar primeiro apenas os testes relacionados às alterações novas.

## 1. Objetivo e método

Objetivo solicitado: inventariar o que o Rayclip faz, seguir as ações da interface até os comandos Tauri e módulos nativos, procurar caminhos de falha e corrigir as causas sem regressões.

Método usado:

1. Conferir o estado do repositório e preservar todas as alterações existentes; não usar `git reset`, `git clean` ou descarte de arquivos.
2. Cruzar `src/api.ts`, chamadas em `src/App.tsx` e `src/components`, handlers de interface e comandos `#[tauri::command]` em `src-tauri/src/lib.rs`.
3. Ler os módulos nativos por responsabilidade e rastrear caminhos de sucesso, erro, concorrência, persistência e recursos do Windows.
4. Adicionar testes de regressão junto às correções.
5. Executar formatação, testes Rust, verificação Rust, build frontend e build Release Windows.
6. Distinguir testes automatizados de interações que exigem aplicativos externos; não declarar Paint/Discord testados sem execução real.

## 2. Inventário funcional coberto

| Domínio | Implementação principal | Aspectos examinados |
|---|---|---|
| Captura do clipboard | `capture.rs`, `lib.rs`, `win32.rs` | sequência, concorrência, retry, texto rico, imagens, GIF, arquivos, formatos sensíveis, limites e deduplicação |
| Publicação/colagem | `capture.rs`, `clipimg.rs`, `lib.rs`, `win32.rs` | Unicode, HTML/RTF, imagem em formatos Windows, Ctrl+V, retorno de `SendInput`, sequência de cópias próprias |
| Arrastar e soltar | `EntryList.tsx`, `lib.rs`, plugin drag Tauri | payload Chromium/DownloadURL, seleção múltipla, tamanho máximo, temporários, caminhos e ciclo de vida |
| Histórico e banco | `store.rs`, `sqlite.rs`, `key.rs` | SQLite/SQLCipher, blobs, migração, recuperação, exclusão, limpeza, consistência memória/disco, limites de parâmetros |
| Pesquisa e seleção | `search.rs`, `App.tsx`, `EntryList.tsx` | filtros, ordenação, seleção múltipla, estado e atualização da lista |
| Importação | `import.rs`, `lib.rs`, `SettingsPage.tsx` | JSON/arquivos legados, limites por arquivo, dimensões de imagem, falha parcial e modo de recuperação |
| Exportação e salvar | `lib.rs`, diálogos e componentes de salvar | arquivos, imagens, texto, múltiplos itens, leitura limitada e caminhos |
| Links e metadados | `linkmeta.rs`, `webmeta.rs` | SSRF, DNS, IPs especiais, redirecionamento, timeout, tamanho de resposta, concorrência e respostas fora de ordem |
| Configurações | `settings.rs`, `lib.rs`, `SettingsPage.tsx` | defaults, migração, gravações concorrentes, validação e atalhos |
| Atualizador | `update.rs`, `lib.rs` | URL de download, checksum, arquivo parcial, staging, swap, backup, rollback e recuperação após crash |
| Windows/UI | `win32.rs`, `lib.rs`, `main.rs` | hooks, janela, tray, instância única, atalhos, foco, WebView2, inicialização e encerramento |
| OCR e miniaturas | `ocr.rs`, `thumbs.rs`, `lib.rs` | processamento fora da thread principal, temporários, limites e retorno assíncrono |

O inventário não significa que cada combinação de software externo foi exercitada manualmente. A cobertura automática e os limites de validação externa estão na seção 7.

## 3. Achados e correções registrados

### 3.1 Clipboard, captura e colagem

- **Capturas próprias podiam voltar ao histórico.** A cópia de múltiplos itens altera a sequência do clipboard várias vezes, enquanto o watcher consome em polling. A lista de sequências ignoradas foi ampliada para cobrir as últimas cópias e evitar que cópias internas do Rayclip reentrem como itens novos (`lib.rs`).
- **Falha temporária ao abrir o clipboard podia ser confundida com ausência de conteúdo.** A leitura agora distingue erro/retry de conteúdo vazio/ignorado, permitindo nova tentativa (`capture.rs`).
- **Formatos que pedem para não monitorar conteúdo precisavam ser respeitados.** A captura consulta marcadores Windows de exclusão do monitoramento e o marcador `CanIncludeInClipboardHistory`; a preferência explícita do usuário é tratada separadamente (`capture.rs`). Há também lista de processos de gerenciadores de senha ignorados quando a proteção correspondente está ativa.
- **Listas de arquivos e texto podiam ser grandes demais.** Foram adicionados limites antes de alocar/ler: lista CF_HDROP, texto Unicode, HTML/RTF e formatos de imagem (`capture.rs`).
- **CF_BITMAP não cobre todos os produtores de imagens.** Alguns aplicativos publicam somente CF_DIB ou CF_DIBV5. Foi implementada a leitura DIB e conversão para PNG (`capture.rs`, `dib_to_png`), validando cabeçalho, dimensões, stride, tamanho e overflow antes de decodificar. O teste `converte_dib_sem_bitmapfileheader_e_rejeita_dimensoes_invalidas` valida um bitmap conhecido e dimensões maliciosas.
- **Hash binário via UTF-8 lossily podia colidir para imagens diferentes.** Hash de bytes foi separado do hash textual (`capture.rs`).
- **Colar imagem exige compatibilidade de vários consumidores.** A publicação oferece CF_DIB, CF_DIBV5, CF_BITMAP e formato PNG; limites de bytes/pixels e liberação de HBITMAP em falha foram reforçados (`clipimg.rs`).
- **SendInput não podia ser presumido bem-sucedido.** O retorno agora é conferido e, em envio parcial, há tentativa de liberar Ctrl/V para não deixar modificadores presos (`win32.rs`).
- **Editar o texto podia deixar HTML/RTF antigo.** A edição textual invalida os formatos ricos associados, evitando colar conteúdo anterior (`lib.rs`).

### 3.2 Arrastar e soltar

- O caminho de arrasto usa payload de arquivo do Chromium/DownloadURL para conteúdo gerado e texto/URI para destinos compatíveis; arquivos do sistema são tratados por seus caminhos reais. A auditoria verificou o limite de 128 MiB para conteúdo binário e 200 mil caracteres para texto (`lib.rs`, `EntryList.tsx`).
- A leitura de arquivo aplica limite **antes** da alocação integral, evitando que um arquivo de vários GB cause pressão de memória antes de ser recusado (`read_drag_file`).
- A deduplicação e a seleção múltipla foram revisadas para evitar caminhos repetidos e preservar a ordem escolhida.
- Imagens cifradas que precisam ser entregues como CF_HDROP são materializadas temporariamente na pasta `drag/`. Uma queda abrupta podia deixar esses arquivos em claro. `cleanup_drag_files_older_than` remove arquivos temporários com mais de 24 horas na inicialização, preservando os recentes para não interromper outro processo/instância que ainda possa estar concluindo um drop. O teste `limpeza_de_arrasto_remove_arquivos_temporarios_antigos` cobre a limpeza.
- **Limitação conhecida:** o plugin upstream `@crabnebula/tauri-plugin-drag` (linha 2.1.x) continua sendo usado no caminho de arrasto de arquivos e contém caminhos nativos/COM que não controlamos neste repositório. O arrasto textual foi separado desse plugin e usa OLE próprio. Não foi feita alteração em `node_modules`; Paint, Explorer e Discord continuam sendo destinos obrigatórios para teste manual de regressão dos caminhos de arquivo/imagem, múltiplos arquivos, texto e links.

### 3.3 Banco, migração e consistência

- **Migração do histórico legado:** a fonte antiga não deve ser removida antes de confirmar que o banco migrado pode ser lido integralmente. A leitura pós-migração agora é verificada; falhas deixam o store em estado degradado e preservam a fonte para recuperação (`store.rs`).
- **Blob de imagem:** falha ao gravar o blob não pode deixar metadados dizendo que a imagem foi persistida. O teste `blob_falho_nao_marca_imagem_como_persistida` simula rejeição por trigger SQLite e verifica o estado resultante.
- **Exclusão em lote:** falha SQL não pode remover itens apenas da memória. `delecao_em_lote_nao_remove_da_memoria_se_o_banco_recusar` simula falha de deleção e compara memória/banco.
- **Limpeza durante recuperação:** `clear_keep_pinned` recusa operação destrutiva quando o banco está em modo degradado. A importação também é bloqueada nesse estado; `system_status` expõe `degraded` para a interface e Configurações apresenta aviso e desabilita a importação (`store.rs`, `lib.rs`, `api.ts`, `SettingsPage.tsx`, `i18n.ts`).
- **SQL:** tamanhos de strings/blobs usam conversão verificada para `c_int`; quantidade de parâmetros também é validada, em vez de casts que poderiam truncar (`sqlite.rs`).
- **Compactação:** VACUUM e consultas relacionadas foram revisados quanto ao lock e ao retorno de erro (`lib.rs`).

### 3.4 Importação e exportação

- A importação usa leitura limitada (`read_limited`) e limites explícitos: imagens até 64 MiB, texto até 16 MiB e imagens até 9 milhões de pixels (`import.rs`).
- Dimensões são validadas com multiplicação verificada antes de decodificar/alocar.
- Foram adicionados testes de leitura acima do limite e de remoção/normalização de marcação HTML.
- O caminho de importação não deve tentar alterar um banco em recuperação; retorna erro explícito para preservar os dados originais.
- Exportação/arrasto aplica limites próprios para evitar carregar arquivos enormes na memória; falhas são propagadas ao chamador.

### 3.5 Segurança de links e metadados

- A política de IP público foi endurecida para IPv4/IPv6 e intervalos especiais, incluindo loopback, unspecified, multicast, link-local, unique-local, documentação, IETF special-purpose, 6to4, Teredo e NAT64 well-known (`linkmeta.rs`).
- A normalização de host lida com colchetes de IPv6 e ponto final.
- Resolução DNS é validada antes de conectar e o destino resolvido é usado para reduzir DNS rebinding; redirecionamentos e destinos não públicos são reavaliados.
- Requisições têm timeout e limite de bytes; URLs inválidas e respostas grandes são recusadas.
- Resultados concorrentes de metadados não devem sobrescrever um estado mais novo: respostas assíncronas são correlacionadas com o item/estado esperado (`webmeta.rs`, `lib.rs`).
- Testes adicionados incluem endereços IPv6 especiais (`2001:20::1`, `64:ff9b::7f00:1`, `3fff::1`).

### 3.6 Configurações e atalhos

- **Gravações concorrentes:** `save_settings` usa revisão monotônica e mutex para serializar snapshots e impedir que uma gravação antiga concluída depois sobrescreva a mais nova (`lib.rs`).
- A validação/migração de configurações e o tratamento de atalhos foram revisados em `settings.rs` e no registro dos atalhos globais. Falhas de registro devem aparecer como avisos em vez de serem tratadas como sucesso silencioso.
- Alterações que afetam limite/retenção do histórico e integração Windows aplicam seus efeitos no backend e retornam avisos quando o Windows recusa a operação.

### 3.7 Atualizador

- O download é restrito ao host GitHub esperado, tem timeout, staging, SHA-256 obrigatório, validação do tamanho anunciado e assinatura PE mínima `MZ` antes de mexer no executável (`update.rs`).
- A substituição usa `ReplaceFileW`/`MoveFileExW` com write-through e backup, em vez de depender apenas de dois renames suscetíveis a falha com o executável em uso.
- O executável instalado é lido de volta e comparado com o hash; em falha tenta restaurar o `.old`.
- `recuperar_backup` trata inicialização com executável ausente/inválido e limpeza de backup após confirmação do atual. Teste `recupera_backup_quando_o_executavel_sumiu_ou_esta_invalido`; testes de troca e limpeza também foram atualizados.
- O backup deve ser mantido quando a restauração falhar; nunca apagar a única cópia válida.

### 3.8 Inicialização, janela e WebView

- O erro histórico `ERR_CONNECTION_REFUSED` foi tratado no executável de desenvolvimento: `main.rs` espera até 30 segundos pelo Vite em `127.0.0.1:1420` e valida HTTP 200 mais marcadores esperados do HTML antes de abrir o WebView. Se o servidor não estiver pronto, mostra instrução e não abre a página recusada.
- Isso é proteção específica do modo debug/dev. A build Release usa assets empacotados; não depende do Vite local.
- Ciclo de vida da janela, tray, hooks de foco, watchdog/heartbeat do WebView e instância única foram revisados. Fechar a janela principal é intencionalmente convertido em hide; para encerrar o processo deve-se usar **Quit Rayclip** no menu do tray.

## 4. Arquivos que receberam alterações nesta rodada de trabalho

O estado Git observado incluiu alterações em:

- Frontend: `src/App.tsx`, `src/api.ts`, `src/components/EntryList.tsx`, `src/components/NavBar.tsx`, `src/components/SettingsPage.tsx`, `src/lib/i18n.ts`.
- Backend Rust: `src-tauri/src/capture.rs`, `clipimg.rs`, `import.rs`, `lib.rs`, `linkmeta.rs`, `main.rs`, `search.rs`, `settings.rs`, `sqlite.rs`, `store.rs`, `update.rs`, `webmeta.rs`, `win32.rs`.
- Configuração/build: `package.json`, `src-tauri/tauri.conf.json`, `vite.config.ts`.
- Ferramentas: `scripts/rayclip.mjs`.
- Documentação existente também tinha mudanças em `README.md`; ela foi preservada.

O diff observado antes da documentação: 23 arquivos rastreados, aproximadamente 2.382 inserções e 628 remoções, além do novo script `scripts/rayclip.mjs`. Esse número é uma fotografia daquele momento, não um contrato para futuros diffs.

## 5. Testes e comandos executados

Comandos de validação:

```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo check --manifest-path src-tauri/Cargo.toml
npm run build
```

Resultado registrado nesta rodada:

| Verificação | Resultado |
|---|---|
| `cargo fmt` | concluído; formatação aplicada |
| `cargo test --lib` | **99 testes aprovados, 0 falhas** |
| `cargo check` | aprovado |
| `npm run build` | aprovado (TypeScript + Vite) |
| `git diff --check` | sem erro de whitespace no momento da checagem |
| Build Release Windows | concluído com `tauri build --no-bundle` |

O build Release foi direcionado a um target separado para não tentar sobrescrever um executável que estava em execução:

```powershell
$env:CARGO_TARGET_DIR = Join-Path $env:TEMP 'rayclip-audit-target'
npm run tauri -- build --no-bundle
```

Artefato produzido:

```text
%TEMP%\rayclip-audit-target\release\rayclip.exe
Tamanho: 12.234.240 bytes
SHA-256: 01D9745B8531BF309E3C627E4FD0861929926C752D46C9B04998250574557448
```

Esse hash identifica **aquela build auditada**. Se o código for alterado depois, o hash deixa de identificar o novo executável.

### Instalação local após autorização do usuário

O usuário autorizou encerrar a instância anterior para instalar a build. A instância antiga (PID `47228`) foi encerrada; o executável anterior foi preservado em:

```text
src-tauri/target/release/rayclip.exe.pre-audit-20261130.bak
Tamanho: 12.285.952 bytes
```

A build auditada foi copiada para `src-tauri/target/release/rayclip.exe`. O SHA-256 do arquivo instalado foi recalculado e correspondeu exatamente ao SHA-256 da build temporária acima. Em seguida, a nova instância (PID `47764`) foi iniciada; após 8 segundos continuava em execução, respondendo ao Windows, com caminho do processo apontando para o executável atualizado e HWND não nulo. Isso comprova o smoke test básico de processo/janela, **não** a validação visual/interativa de todas as funcionalidades.

## 6. Como retomar sem repetir a auditoria inteira

Na próxima sessão:

1. Ler este documento e `DOCUMENTACAO.md`.
2. Executar `git status --short` e `git diff --stat`; não descartar mudanças sem identificar seu autor/objetivo.
3. Se não houve alteração em Rust, não repetir a suíte Rust completa apenas por rotina. Para mudanças locais, executar o teste específico; antes de release, executar novamente a suíte completa.
4. Para mudança frontend, executar `npm run build`.
5. Para mudança em Rust, executar `cargo fmt --check`, o teste de módulo relevante e `cargo check`; para release, `cargo test --lib` e build Release.
6. Para qualquer mudança em captura/drag/clipboard, repetir teste manual com Paint, Explorer e Discord, além de imagem, texto e múltiplos arquivos.
7. Para mudanças em `store.rs`/`sqlite.rs`, usar banco temporário e verificar tanto estado em memória quanto estado persistido após reabrir.
8. Para mudanças em `linkmeta.rs`, cobrir IP privado/reservado, IPv4-mapped IPv6, redirecionamento, DNS e timeout.
9. Para mudanças em `update.rs`, testar download interrompido, checksum inválido, executável inválido, swap, rollback e recuperação de backup em Windows.
10. Registrar novos achados, patch, testes e hashes nesta documentação ou em uma seção datada posterior. Não sobrescrever o histórico anterior.

Comandos úteis para mapear a superfície funcional:

```powershell
rg -n 'export (async )?function|export const|invoke\(' src/api.ts
rg -n 'api\.[A-Za-z0-9_]+\(' src/App.tsx src/components
rg -n 'on[A-Z][A-Za-z]+=|on[A-Z][A-Za-z]+\s*\{' src/App.tsx src/components
rg -n '#\[tauri::command\]' src-tauri/src/lib.rs
```

## 7. Limitações e validações ainda não realizadas

> **Atualização em 02/12/2026:** os itens históricos abaixo devem ser lidos junto da seção 13. O usuário confirmou que arrastar uma imagem para o Paint e a colagem sequencial de múltiplas imagens funcionam. Portanto, essa validação não está mais pendente.

- Foi comprovado manualmente que arrastar o texto citado para o Bloco de Notas entrega o texto literal, incluindo aspas, pela nova rota OLE (detalhes na seção 11). Ainda não foi comprovado que arrastar imagem para Paint, vários arquivos para Explorer e texto/link para Discord funcionam em todas as versões/destinos. Os testes automatizados e a leitura do caminho de código não substituem esses testes.
- Não foi exercitada manualmente uma captura DIB originada de cada aplicativo gráfico/Office/browser. A conversão possui teste unitário sintético.
- A build Release foi compilada e passou no smoke test básico de processo/janela descrito acima, mas isso não prova que tray, hotkeys, OCR, clipboard e atualização funcionam em uma sessão real.
- O teste de instalação/atualização de ponta a ponta com download real, antivírus e rollback não foi executado.
- O plugin de drag upstream possui código COM fora deste repositório; se uma falha for reproduzida, registrar versão, destino, sequência e logs antes de considerar fork/patch/upgrade.
- A contagem 99/99 corresponde à execução reportada nesta rodada; qualquer alteração posterior exige nova validação apropriada.

### Estado atualizado em 02/12/2026

- **Paint — aprovado manualmente:** imagem individual arrastada para o Paint e seleção múltipla com colagens sequenciais foram confirmadas pelo usuário após a build Release. Ver seção 13 para o mecanismo e os cuidados de regressão.
- **Automação atual — aprovada:** `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check`; `cargo test --manifest-path src-tauri/Cargo.toml --release --lib` (**103/103**); `cargo test --manifest-path src-tauri/Cargo.toml --release -p rayclip-drag-text-ole` (**3/3**); `cargo check --manifest-path src-tauri/Cargo.toml --release`; `npm run build` (TypeScript + Vite); `git diff --check`.
- **Ainda depende de teste manual externo:** arrasto de arquivos comuns e múltiplos arquivos para o Explorer; texto/link para Discord; captura de imagens originadas em diferentes aplicativos gráficos/Office/browser; comportamento real de tray, atalhos globais, OCR e atualizador em sessão Windows; instalação/atualização real com download, antivírus e rollback.
- **Desempenho da UI:** a memoização/estabilização de callbacks e o scroll via `requestAnimationFrame` estão implementados. Falta comparar React Profiler/WebView2 com um histórico grande e exercitar manualmente teclado, seleção, renomeação, menus e paginação. Não há evidência atual de que P1/P2 sejam bugs; só avançar com base em medição.
- **Contagem histórica:** 99/99 e 101/101 são resultados de rodadas anteriores; a rodada de 02/12 atingiu 103/103 no crate principal e 3/3 no crate OLE.

## 8. Correção adicional — colagem de texto com caracteres especiais (01/12/2026)

- **Sintoma relatado:** texto copiado para o histórico que contém aspas (`"`), barras, acentos ou outros caracteres especiais não colava corretamente em aplicativos de destino.
- **Causa identificada no caminho de publicação:** ao restaurar uma entrada de texto, o Rayclip publicava `CF_UNICODETEXT` e também republicava HTML/RTF capturados. O RTF era armazenado como `String::from_utf8_lossy` apesar de o formato original do Windows ser ANSI/bytes; reemitir esses bytes como RTF podia produzir um formato rico inválido. Aplicativos que priorizam HTML/RTF podiam rejeitar a colagem mesmo com o texto Unicode correto.
- **Correção:** `capture::write_entry` agora publica apenas `CF_UNICODETEXT` para entradas textuais. O texto é transmitido literalmente em Unicode; HTML/RTF permanecem no histórico, mas não são anunciados ao destino até existir uma serialização/validação fiel desses formatos. O tratamento de imagens e listas de arquivos permanece separado e inalterado.
- **Arquivo alterado:** `src-tauri/src/capture.rs`, função `write_entry`.
- **Validação automatizada:** `cargo fmt --check` aprovado; `cargo test --lib` aprovado (**99/99**); `cargo check` aprovado; `npm run build` aprovado; build Release Windows `tauri build --no-bundle` aprovada em target temporário (`%TEMP%\\rayclip-textpaste-target`) para não sobrescrever o executável em uso.
- **Instalação local:** a instância anterior foi encerrada após preservar `src-tauri/target/release/rayclip.exe.pre-textpaste-20261201.bak`; a build nova foi copiada para `src-tauri/target/release/rayclip.exe`. SHA-256 do executável instalado: `0EA4438CE357CA8FF25BE82070065D038FBC9A824110F3AB6605B9119BDC88C6`. O novo processo (PID `35756`) foi iniciado e, após 5 segundos, continuava respondendo ao Windows.
- **Validação manual ainda pendente:** confirmar colagem de texto com aspas, acentos, símbolos, barras e quebras de linha em pelo menos Bloco de Notas e outro aplicativo. O smoke test confirma o processo responsivo, não substitui esse teste de clipboard real.

## 9. Correção de arrasto de texto para o Bloco de Notas (01/12/2026)

- **Esclarecimento do sintoma:** o problema relatado não era copiar/colar pelo clipboard; era arrastar uma entrada de texto do Rayclip para o Bloco de Notas, com falha quando o texto começava por aspas.
- **Hipótese inicial rejeitada pelo teste manual:** entradas com `text !== null` passaram a anunciar exclusivamente `text/plain` (e `text/uri-list` para links), reservando `DownloadURL` a imagens/arquivos. O usuário testou e confirmou que isso não resolveu o caso; portanto, não é causa comprovada.
- **Arquivo alterado:** `src/components/EntryList.tsx`, handler `onDragStart` de `EntryRow`.
- **Validação automatizada:** `npm run tauri -- build --no-bundle` aprovado; TypeScript e Vite passaram e a build Release Windows foi gerada em `%TEMP%\\rayclip-textpaste-target`.
- **Instalação local:** a instância anterior foi encerrada com backup `src-tauri/target/release/rayclip.exe.pre-dragtext-20261201.bak`; a nova Release foi instalada e iniciada. SHA-256: `55D828471975834F2D2C6AE139C05BD97F55BAACA609969D5B9C8E624DBAF751`. Processo PID `41592`, respondendo após 5 segundos.
- **Resultado manual informado:** a alteração acima **não resolveu** o caso no Bloco de Notas; não considerar a hipótese `DownloadURL` + `text/plain` como causa comprovada.
- **Instrumentação instalada:** backend registra comprimento, codepoint inicial e MIME types anunciados no `DataTransfer`, sem registrar o texto. A revisão também remove o título derivado do conteúdo do log textual (usa apenas o rótulo `texto`).
- **Regressão adicionada:** `payload_de_arrasto_preserva_aspas_no_inicio_sem_converter_em_arquivo` confirma que uma string iniciada por `""` sai do backend intacta como `text/plain`; teste direcionado aprovado. `cargo check` e `npm run build` também aprovados nesta rodada.
- **Próxima validação manual necessária:** com logging `RAYCLIP_LOG=1`, arrastar uma frase iniciada por `""` ao Bloco de Notas e então conferir `drag payload` e `drag: texto iniciou` em `%TEMP%\\rayclip.log`. Esses metadados não registram o conteúdo copiado.

- **Build instrumentada e instalação:** build Release limpa com `CARGO_TARGET_DIR` em `%TEMP%\\rayclip-textdrag-20261201-fresh-target` concluída; TypeScript/Vite, `cargo fmt --check` e teste direcionado `payload_de_arrasto_preserva_aspas_no_inicio_sem_converter_em_arquivo` aprovados. SHA-256 instalado: `16D4E72E8B04A49609F9A48967DE046F1AF77ADAE8A3558B50BCB1EC7A3108ED`. Processo PID `33020`, respondendo; `RAYCLIP_LOG=1` habilitado.
- **Privacidade do diagnóstico:** o log antigo foi preservado como `%TEMP%\\rayclip.log.pre-textdrag-privacy-20261201.bak`; a nova execução começou com log limpo. O payload textual agora usa o rótulo genérico `texto` no log, sem expor título/frase copiada.

## 10. Regra de manutenção deste registro

Ao corrigir um novo problema, acrescentar uma entrada com **data, sintoma, causa, arquivos/funções, correção, teste de regressão, comandos e resultado**. Atualizar a seção de limitações quando um teste manual for finalmente executado. Não apagar achados antigos que expliquem decisões arquiteturais.

## 11. Arrasto textual nativo OLE para caminhos citados (01/12/2026)

- **Sintoma confirmado pelo usuário:** arrastar uma entrada textual contendo um caminho Windows entre aspas para o Bloco de Notas falhava; sem as aspas, o gesto funcionava. O caminho é conteúdo de texto de teste, não uma solicitação para abrir a imagem.
- **Causa identificada no código:** `caminho_do_texto` removia aspas externas antes de verificar `is_file()`. Um texto como `"C:\Users\...\arquivo.png"` podia, portanto, ser reinterpretado como um arquivo real e sair como payload de imagem/arquivo (`image/png`/`CF_HDROP`), em vez do texto literal. Agora strings entre aspas externas permanecem texto; o payload original continua preservando os bytes UTF-8 e as aspas.
- **Estratégia anterior rejeitada:** anunciar somente `text/plain` e retirar `DownloadURL` não resolveu no teste manual do usuário. Essa hipótese não foi reutilizada como solução.
- **Implementação nativa:** o texto agora é publicado pelo OLE como `CF_UNICODETEXT` em `HGLOBAL`, com `IDataObject`, `IDropSource` e `DoDragDrop`. O OLE é executado na thread principal via `run_on_main_thread`; `OleInitialize`/`OleUninitialize` são pareados por RAII. `IDataObject::SetData(..., true)` recebe a propriedade do `HGLOBAL` em caso de sucesso.
- **Isolamento de bindings COM:** o plugin `tauri-plugin-drag 2.1.1` usa `windows 0.52`, enquanto o app usa `windows 0.62`. Para não misturar traits/macros incompatíveis, a implementação OLE foi isolada em `src-tauri/drag-text-ole`, crate local que usa somente `windows 0.52`. O app principal chama uma API simples `Result<bool, String>` e não compartilha tipos COM entre crates.
- **Interação e janela:** `EntryList.tsx` mantém o threshold de movimento de 4 px, aguarda o payload pré-carregado e cancela a operação se o botão for solto antes de o payload ficar pronto. `dragEnd` só é chamado se `dragStart` ocorreu. Durante o gesto, `drag_start` remove o estado topmost para não cobrir o destino; `drag_end` restaura o comportamento normal.
- **Privacidade dos logs:** são registrados apenas quantidade de caracteres, codepoint inicial, formatos e estado final do OLE (`dropped`, `cancelled` ou erro). O texto arrastado e o título derivado dele nunca são registrados.
- **Testes automatizados após a implementação final:** `cargo fmt --check`, `cargo check`, `cargo test --lib` (**101/101**), `npm run build` e `git diff --check` aprovados. Os testes `payload_de_arrasto_preserva_aspas_no_inicio_sem_converter_em_arquivo` e `caminho_existente_entre_aspas_permanece_texto_literal_no_arrasto` passaram.
- **Build Release limpa:** `npm run tauri -- build --no-bundle`, com `CARGO_TARGET_DIR=%TEMP%\\rayclip-ole-textdrag-final-20261201-target`, concluída. Executável: `%TEMP%\\rayclip-ole-textdrag-final-20261201-target\\release\\rayclip.exe`; tamanho 12.252.160 bytes; SHA-256 `EBDEEBBCEF93443EDE262E438BA19418BDF1695B1DFF159B7908DC39249DDB67`; cabeçalho PE `MZ` confirmado.
- **Instalação:** SHA-256 do executável instalado em `src-tauri/target/release/rayclip.exe` confere com a Release. O executável substituído foi preservado em `rayclip.exe.pre-ole-textdrag-final-20261201.bak`; a troca atômica também preservou a versão substituída em `rayclip.exe.swap-final-20261201.bak`. Logs anteriores foram preservados em `%TEMP%\\rayclip.log.pre-ole-textdrag-20261201.bak` e `%TEMP%\\rayclip.log.pre-ole-textdrag-final-20261201.bak`. Nova instância PID `30136`, `Responding=True`, HWND `1377770`; inicialização, banco cifrado, tray, listener do clipboard e hooks registrados sem erro no `%TEMP%\\rayclip.log`.
- **Validação manual no Bloco de Notas — APROVADA (01/12/2026):** o usuário confirmou explicitamente: “realmente agora deu certo”. O gesto de arrastar do Rayclip para o Bloco de Notas foi aceito e o conteúdo foi recebido corretamente, preservando as aspas. Não foi necessário abrir nem acessar a imagem referenciada pelo caminho.
- **Evidência de diagnóstico correlata:** `%TEMP%\\rayclip.log` registrou `drag: texto iniciou chars=73 first_codepoint=Some(34) formats=["CF_UNICODETEXT"]`, seguido de `drag OLE text: solicitado chars=73 first_codepoint=Some(34)` e `drag OLE text: dropped CF_UNICODETEXT`. Isso confirma que o arrasto usou o formato Unicode nativo e que o OLE concluiu o drop; o log não contém o texto arrastado.
- **Status:** correção do arrasto de texto com aspas **confirmada no Bloco de Notas** por teste manual do usuário e log compatível. A validação universal ainda não está concluída: regressões de imagem para Paint, múltiplos arquivos para Explorer e texto/link para Discord permanecem pendentes. Não generalizar o resultado do Bloco de Notas para todos os destinos sem esses testes.

## 12. Arrasto de imagem para editores gráficos (01/12/2026)

- **Sintoma relatado:** imagens do Rayclip eram aceitas ao colar por duplo clique/Ctrl+V, mas arrastar diretamente para o Paint não inseria a imagem.
- **Causa técnica:** o caminho de imagens usava `tauri-plugin-drag`, que entrega arquivos por `CF_HDROP`. O Paint espera receber os pixels por formatos de imagem no `IDataObject` OLE; um caminho de arquivo não é um bitmap arrastado para o canvas.
- **Correção implementada:** imagens individuais agora usam o OLE nativo isolado em `src-tauri/drag-text-ole`, publicando `CF_DIB`, `CF_DIBV5` e o formato registrado `PNG`. Arquivos comuns e seleções múltiplas continuam no fluxo de `CF_HDROP`; o arrasto textual `CF_UNICODETEXT` permanece separado.
- **Arquivos alterados:** `src-tauri/drag-text-ole/Cargo.toml`, `src-tauri/drag-text-ole/src/lib.rs`, `src-tauri/src/win32.rs`, `src-tauri/src/lib.rs`, `src/api.ts` e `src/components/EntryList.tsx`.
- **Validação automatizada:** `npm run build`, `cargo fmt --check`, `cargo check`, `cargo test --lib` (**101/101**) e `git diff --check` aprovados. A build Release Windows foi gerada isoladamente em `%TEMP%\\rayclip-paint-drag-20261201-target`.
- **Instalação local:** Release final instalada em `src-tauri/target/release/rayclip.exe`, com backup da versão anterior `rayclip.exe.pre-paint-drag-no-temp-20261201.bak`. SHA-256: `499F26A2FC3051051719E7A7B6ACA5EB22D1544CAFB1D25048765FD8A60F4CB3`. Rayclip reiniciado e responsivo (PID `5244`). A primeira build intermediária foi substituída após retirar a materialização de imagens no hover.
- **Próximo teste manual:** arrastar uma imagem do Rayclip diretamente para a área de desenho do Paint; repetir com PNG/JPEG e GIF (primeiro quadro). Confirmar também que arquivo comum continua indo ao Explorer, múltiplos arquivos continuam juntos e texto com aspas continua chegando ao Bloco de Notas.


## 13. Recuperação do arrasto de imagens no Paint e colagem múltipla (02/12/2026)

- **Resultado manual confirmado pelo usuário:** após a última compilação Release e reinicialização do Rayclip, arrastar uma imagem para o Paint voltou a funcionar; o usuário também confirmou que as múltiplas colagens funcionaram. Esta é a validação prática do fluxo, não apenas uma inferência a partir do build.
- **Comportamento OLE observado:** o Paint encerra o `DoDragDrop` com `DRAGDROP_S_DROP` (`hr=0x00040100`), porém `effect=0`. Isso significa que o gesto terminou, mas o destino não confirmou um efeito OLE. Não tratar esse caso como cancelamento: ele deve acionar o fallback. `DRAGDROP_S_CANCEL` continua sem fallback.
- **Fallback de imagem única que funcionou:** ao receber `DroppedWithoutEffect`, obter a janela externa sob o cursor com `win32::drop_target_at_cursor()`; publicar os bytes originais usando `clipimg::write_image_bytes` (CF_DIB, CF_DIBV5 e PNG); em seguida chamar diretamente `win32::paste_into(target)`. Esse helper ativa/confirma a janela alvo e envia Ctrl+V. O caminho validado não usa `paste_with_retry` nem `lock_paste`.
- **Evidência do teste:** `%TEMP%\\rayclip-drag.log` registrou `DoDragDrop ... effect=0`, acionamento do fallback, coordenadas e HWND encontrados, PID externo `7160`, janela em primeiro plano após a ativação igual ao HWND alvo e `sent=true`. O diagnóstico grava apenas metadados do arrasto/janela; não grava bytes da imagem. O logger geral `%TEMP%\\rayclip.log` pode estar desativado no Release quando `RAYCLIP_LOG` não está definido, portanto não usá-lo como única fonte de diagnóstico.
- **Múltiplas imagens:** a seleção múltipla de imagens segue pelo comando `drag_images`, com um único OLE que oferece os caminhos `CF_HDROP` e os formatos de pixels para cada item. Se o destino terminar sem efeito, o backend publica cada imagem no clipboard e executa a colagem sequencial no mesmo HWND, aguardando 350 ms entre itens. O usuário confirmou que esse fluxo também funcionou. Não substituir esse comportamento por uma única publicação de clipboard para todo o lote: cada imagem precisa ser consumida antes da próxima substituir o clipboard.
- **Separação dos caminhos no frontend:** `EntryList.tsx` encaminha uma imagem individual para `dragImage`, uma seleção de várias imagens para `dragImages`, e os demais itens para o arrasto de arquivos (`CF_HDROP`). Preservar essa separação; o caminho de arquivos não substitui o caminho de pixels exigido pelo canvas do Paint.
- **Diagnóstico permanente:** `rayclip_drag_text_ole::drag_diagnostic` grava em `%TEMP%\\rayclip-drag.log` mesmo no Release. Os eventos adicionados registram dispatch do fallback, HWND sob o cursor, janela raiz, PID, foreground e resultado do envio de Ctrl+V. Manter o log sem conteúdo/bytes das imagens.
- **Regra de manutenção para evitar regressão:** não adicionar lock/retry ao fallback de imagem única sem reproduzir e validar no Paint. Não alterar duplo clique, Enter ou os comandos de colagem existentes ao corrigir drag-and-drop. Não considerar `effect=0` equivalente a cancelamento. Após mudanças, validar no mínimo uma imagem e seleção múltipla no Paint; build/testes automatizados não substituem o teste manual.
- **Validação automatizada desta recuperação:** `cargo fmt --all`, `cargo check --release -p rayclip`, `cargo test --release -p rayclip-drag-text-ole` (3/3), `git diff --check` e `npm run app:build` aprovados. A primeira tentativa de build completo encontrou o executável em uso (acesso negado); após encerrar o processo antigo, a compilação Release e o instalador NSIS foram gerados com sucesso. O Rayclip foi reiniciado pela tarefa `RayclipElevated`.

## 14. Auditoria e empacotamento final (02/12/2026)

- **Árvore preservada:** a auditoria começou com alterações locais em 15 arquivos e o plano de desempenho novo. Nenhuma alteração foi descartada, nenhum reset/clean foi executado e a instância que já estava em execução (PID `19952`) não foi encerrada nem substituída.
- **Formatação e integridade do diff:** `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check` e `git diff --check` aprovados após as atualizações documentais.
- **Rust Release:** `cargo test --manifest-path src-tauri/Cargo.toml --release --lib` — **103/103**; `cargo test --manifest-path src-tauri/Cargo.toml --release -p rayclip-drag-text-ole` — **3/3**; `cargo check --manifest-path src-tauri/Cargo.toml --release` — aprovado.
- **Frontend:** `npm run build` — TypeScript e Vite aprovados (45 módulos transformados).
- **Executável Release isolado:** build Tauri `--no-bundle` e build Tauri com bundle concluídas em `%TEMP%\rayclip-final-audit-20261202`, sem sobrescrever o executável em uso. `rayclip.exe`: 12.347.904 bytes, PE x64 (`MZ`, máquina `0x8664`), SHA-256 `08535D9DF00AECAC20889D6FFA24979BBD5F362AC6DA0D4DEDBDD582C72CAF2C`. Sidecar `rayclip.exe.sha256` criado.
- **Instalador NSIS:** `%TEMP%\rayclip-final-audit-20261202\release\bundle\nsis\Rayclip_0.1.73_x64-setup.exe`, 4.069.461 bytes, SHA-256 `C479BA067595D1DC54A1E9DB5FC4A5C61068BBED702766076F3F5E7E093F6259`.
- **Avisos de build:** Tauri emitiu o aviso conhecido de que o identificador `com.rayclip.app` termina em `.app` (observação voltada ao empacotamento macOS; o alvo gerado é Windows x64). O linker também emitiu mensagem informativa ao criar a import library da DLL; a compilação terminou com sucesso.
- **Teste Node legado:** a execução direta `node --test tests/format.test.mjs` falhou antes de executar os casos porque Node 26 não resolve o import TypeScript sem extensão `./i18n` vindo de `format.ts`. O projeto não define script/loader para essa suíte; não foi alterada a configuração de testes como parte desta auditoria. O build oficial TypeScript/Vite passou.
- **Fora do alcance automatizado nesta sessão:** não foi instalado o NSIS nem substituído/reiniciado o processo atual; isso evita alterar a instalação ativa e tarefas/registro do usuário. O teste manual de Paint já foi confirmado; Explorer, Discord, perfis de desempenho WebView2 e o ciclo E2E de atualização continuam como validações externas.

## 15. Downloader para plataformas compatíveis com yt-dlp (08/12/2026)

- **Solicitação:** ampliar o downloader já testado com YouTube para links de outras plataformas, incluindo Instagram e Twitter/X, desde que a integração não prejudique o Rayclip.
- **Implementação:** o downloader existente continua usando o `yt-dlp` já instalado. A validação de URL agora aceita uma lista explícita de domínios oficiais e seus subdomínios: YouTube, Instagram, Twitter/X, TikTok, Facebook/fb.watch, Reddit/redd.it, Twitch, Vimeo, Dailymotion, SoundCloud, Streamable e Pinterest/pin.it. Hosts fora da lista são recusados antes de iniciar processos externos.
- **Validação de segurança:** continuam aceitos somente HTTP/HTTPS; URLs com credenciais embutidas ou porta explícita são recusadas. A comparação de domínio exige correspondência exata ou limite de subdomínio, evitando aceitar domínios como `instagram.com.example.org`.
- **Interface:** o comando e a janela agora usam rótulos genéricos de sites compatíveis. Formato de vídeo/MP3, resolução, pasta Downloads ou pasta escolhida, barra de progresso, cancelamento e instalação de dependências reaproveitam o fluxo anterior.
- **Dependências:** não foi adicionada biblioteca Rust ou JavaScript. O fluxo atual continua exigindo yt-dlp e Deno 2.3+; FFmpeg continua necessário para MP3 e para mesclar faixas quando aplicável.
- **Limite de compatibilidade:** a lista de domínios indica que o Rayclip permite encaminhar o link ao yt-dlp; não garante que toda página de cada plataforma seja extraível. Login, conteúdo privado, DRM, mudanças de API, desafios anti-bot e restrições regionais podem impedir downloads. Não há tentativa de contornar essas barreiras.
- **Arquivos alterados:** `src-tauri/src/youtube.rs`, `src/components/YoutubeDownloadDialog.tsx`, `src/App.tsx`, `src/lib/i18n.ts`.
- **Validação automatizada:** `cargo test --manifest-path src-tauri/Cargo.toml --lib` — **120/120**; `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check` — aprovado; `npm run build` — TypeScript/Vite aprovados; `git diff --check` — aprovado. O `npm test` geral teve **9/10** testes aprovados e falhou no caso preexistente `grupos usam os ultimos 7 dias para This Week`: com o relógio atual, `now - 26h` cai em anteontem (23h do dia anterior ao de ontem), mas o teste espera o bucket `Yesterday`. O teste e `format.ts` não foram alterados nesta tarefa.
- **Ferramenta local conferida:** o `yt-dlp` disponível é a versão **2026.11.23**. `--list-extractors` confirma extratores para Instagram, Twitter, TikTok, Facebook, Reddit, Twitch, Vimeo e SoundCloud. A listagem também marca alguns extratores secundários como atualmente quebrados (por exemplo `instagram:user` e algumas rotas do TikTok); isso reforça que o suporte depende da URL concreta e do estado de cada site.
- **Teste manual externo pendente:** YouTube permanece previamente testado pelo usuário. Instagram, X/Twitter e demais provedores ainda precisam de um link público de teste por plataforma; não declarar esses downloads confirmados apenas pela validação do domínio ou pelo build.

## 16. Recuperação de cópias perdidas no watcher do clipboard (09/12/2026)

- **Sintoma relatado:** em algumas ocasiões, Ctrl+C conclui no aplicativo de origem, mas o item não aparece no histórico do Rayclip.
- **Causa identificada:** `start_watcher` encaminhava `WM_CLIPBOARDUPDATE` como um sinal sem payload por `sync_channel(1)`. Enquanto o worker fazia leitura, decodificação de imagem e persistência, novas notificações eram coalescidas no único slot. Ao acordar, o worker consultava apenas a sequência atual do Windows; conteúdos substituídos nesse intervalo já tinham sido perdidos.
- **Correção:** o callback agora lê imediatamente o payload dentro da thread dedicada da janela *message-only* e envia o snapshot completo por um canal FIFO ao worker. Decodificação de imagem, miniaturas e persistência continuam fora da thread de mensagens. O polling de 700 ms fica ativo apenas se o listener não registrar; `LAST_SEQ` e `lock_paste` preservam a deduplicação e a serialização com cópias feitas pelo próprio Rayclip. A thread principal Tauri/WebView2 permanece livre.
- **Limite:** o canal FIFO preserva os snapshots recebidos, mas uma rajada maior que a capacidade prática de processamento pode acumular memória, pois imagens são enfileiradas em bytes. Os limites individuais de tamanho já existentes continuam valendo; validar rajadas com imagens e formatos reais em uso.
- **Validação automatizada:** `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check`, `cargo test --manifest-path src-tauri/Cargo.toml --lib` (**120/120**), `cargo check --manifest-path src-tauri/Cargo.toml`, `npm run build` e `git diff --check` aprovados. Os avisos SQLCipher de HMAC incorreto aparecem nos testes que verificam deliberadamente chave errada; esses testes passaram.
- **Teste manual pendente:** confirmar com o usuário texto, imagem e várias cópias consecutivas em aplicativos reais. O build e os testes unitários não simulam o escalonamento real de `WM_CLIPBOARDUPDATE` no Windows.

## 17. Preservação da transparência dos ícones de origem (09/12/2026)

- **Sintoma:** alguns ícones de aplicativo, como o Lightshot, apareciam com áreas pretas em vez de transparência no histórico.
- **Causa técnica:** `file_icon()` convertia o `HBITMAP` de `IShellItemImageFactory` com `GetDIBits`. Para bitmaps `BI_RGB` de 32 bits, o byte reservado não garante alpha válido; além disso, o fallback anterior considerava inválido qualquer bitmap com pelo menos 99% de pixels alpha-zero, podendo tornar opacos pixels transparentes legítimos. O cache `src-{stem}.png` também impedia regenerar ícones já defeituosos.
- **Correção:** `file_icon()` agora obtém um `HICON` via `SHGetFileInfoW`, separa bitmap colorido e máscara AND com `GetIconInfo`, preserva alpha parcial/real e reconstrói alpha pela máscara somente quando o canal colorido está inteiramente zerado. Bitmaps temporários e o HICON são liberados. O PNG é gravado em temporário e substitui o cache antigo após a geração; assim os caminhos já gravados no banco continuam válidos e são atualizados na próxima captura daquele aplicativo.
- **Miniaturas:** `file_thumb()` continua usando `IShellItemImageFactory` para miniaturas verdadeiras. Quando não há miniatura e o Shell falha com `THUMBNAILONLY`, o fallback passa por `file_icon()` para não reintroduzir o defeito de transparência.
- **Fallback genérico:** o conserto de alpha de `hbitmap_to_rgba()` agora só força opacidade quando todos os bytes alpha estão zerados, não quando 99% dos pixels estão transparentes.
- **Limitação:** a máscara AND fornece transparência binária para ícones antigos sem alpha; ícones modernos com alpha parcial mantêm esse canal original. O teste visual com ícones reais do Windows ainda é necessário.
- **Arquivos alterados:** `src-tauri/src/thumbs.rs`, `src-tauri/Cargo.toml`.
- **Validação automatizada:** `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check`, `cargo test --manifest-path src-tauri/Cargo.toml --lib` (**122/122**, incluindo reconstrução da máscara e preservação de alpha parcial), `cargo check --manifest-path src-tauri/Cargo.toml`, `npm run build` e `git diff --check` aprovados.
- **Release:** `npm run tauri -- build --no-bundle` concluída em `src-tauri/target/icon-alpha-20261209/release/rayclip.exe`. A primeira tentativa no target `audit-release` foi bloqueada porque o executável estava em uso; a build isolada evitou encerrar/substituir a instância ativa.
- **Validação manual pendente:** conferir o ícone Lightshot e outros ícones com transparência no Rayclip em execução. A Release foi gerada, mas não instalada nem aberta nesta tarefa.
- **Reversão após teste visual (09/12/2026):** o usuário observou que o ícone Lightshot deixou de aparecer. A extração via `SHGetFileInfoW`/`GetIconInfo`, a reconstrução por máscara AND e os helpers/testes associados foram removidos; `src-tauri/src/thumbs.rs` voltou exatamente à implementação anterior. Também foram removidas do `Cargo.toml` as duas features Win32 usadas exclusivamente pela tentativa. Mantida somente a feature `custom-protocol`, independente dessa alteração. Preferência confirmada: manter o comportamento antigo dos ícones, sem a nova lógica.
## 18. Release carregando localhost e identificação de build (09/12/2026)

- **Sintoma:** ao abrir o executável de Release, o WebView podia mostrar `127.0.0.1:1420` / `ERR_CONNECTION_REFUSED`, embora o Release devesse funcionar sem Vite.
- **Causa raiz:** `src-tauri/Cargo.toml` não declarava a feature padrão `custom-protocol` do Tauri. Sem `tauri/custom-protocol`, o binário otimizado não incorporava o protocolo de produção e podia continuar usando o `devUrl` (`http://127.0.0.1:1420`) configurado para desenvolvimento.
- **Correção:** declarar `default = ["custom-protocol"]` e `custom-protocol = ["tauri/custom-protocol"]`. O fluxo `tauri dev` continua sendo o caminho de desenvolvimento com Vite; os builds independentes passam a usar os assets embutidos.
- **Identificação visual:** a barra superior mostra `DEBUG` (âmbar) somente quando `import.meta.env.DEV` está ativo. Em builds de produção não há rótulo de canal: Release é o modo normal do usuário e não precisa ser anunciado na interface.
- **Validação:** `npm run build` e `cargo metadata` confirmaram a feature padrão; `cargo tree -e features -i tauri` mostrou `tauri feature "custom-protocol"`. Build Release compilada com sucesso em `src-tauri/target/protocol-release-20261209/release/rayclip.exe` (13.182.976 bytes; SHA-256 `329635BD0287E04F1E71FCC73160B50D6A6236E2B9211346079E9D32A46102C7`).
- **Smoke test real anterior:** a Release foi aberta sem Vite. O WebView2 reportou `http://tauri.localhost/` (não `127.0.0.1:1420`), título `Rayclip`, processo responsivo e a porta 1420 permaneceu fechada. A porta CDP `9339` foi usada somente para inspeção local e desligada antes da abertura final.
- **Build isolada atualizada para teste:** `src-tauri/target/rayclip-user-test-20261209/release/rayclip.exe`, 13.182.976 bytes; SHA-256 `C3B1DCD66BE3663F407F8983C21204AB7C060447D7410E8B0BD9DB59F8D5AE2A`. Compilada depois do `npm run build` com a feature `custom-protocol` ativa, sem sobrescrever outros executáveis/targets.
- **Execução atual:** a instância anterior PID `7324` (target `protocol-release-20261209`) foi encerrada conforme a solicitação de reinício. A nova instância abriu de `rayclip-user-test-20261209`, PID `35740`, `Responding=True`, HWND não nulo. A porta `127.0.0.1:1420` não possui listener, confirmando que esta execução não depende do Vite. O teste manual de navegação/uso continua recomendado.
- **Separação de execução:** `npm run app:agent`/`npm run app:dev` é Debug com Vite e hot reload; `npm start` abre a Release independente. A etiqueta `DEBUG` identifica somente a instância de desenvolvimento; o modo normal permanece sem rótulo.

## 19. Teste real do downloader fora do YouTube e ajuste Vimeo (09/12/2026)

- **Motivação:** após publicar a v0.1.78, foi observado que a ampliação do downloader para outras plataformas ainda não tinha sido confirmada com uma transferência real.
- **Ambiente testado:** yt-dlp `2026.11.23`, Deno `2.9.8` e FFmpeg `9.0.1` encontrados pelos aliases WinGet já instalados no Windows.
- **Falha encontrada no link comum:** `https://vimeo.com/22439234` falhou no extrator Vimeo do yt-dlp com a mensagem de que o cliente web exige login, mesmo sendo um vídeo público. Portanto, apenas permitir o domínio na validação não bastava para esse formato de URL.
- **Correção local:** `validate_youtube_url()` converte páginas Vimeo comuns com ID numérico para `https://player.vimeo.com/video/<id>`, preserva URLs do player e transfere o hash de privacidade de caminhos `/id/hash` para o parâmetro `h`. A normalização só ocorre para `vimeo.com` e `www.vimeo.com`; os demais provedores não são alterados.
- **Teste de transferência real:** usando o mesmo fluxo de argumentos do Rayclip e o player público `https://player.vimeo.com/video/22439234`, yt-dlp baixou e FFmpeg finalizou `The Mountain [22439234].mp4` com sucesso. O arquivo resultante tem 126.450.588 bytes, duração 185,877 s, vídeo H.264 1920×1080 e áudio AAC. `ffprobe` reconheceu o contêiner MP4 e as duas faixas.
- **Progresso:** Vimeo não informou `filesize` nem `filesize_approx` (`SIZE|NA|NA`); a consulta de tamanho retornou zero sem interromper o download. O arquivo final foi concluído normalmente, mas a atualização visual do progresso em um download HLS ainda não foi confirmada na janela do Rayclip.
- **Testes automatizados após a correção:** teste específico de normalização Vimeo aprovado; suíte Rust **121/121**; `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check` e `git diff --check` aprovados. `npm run build` também passou (nenhum código frontend foi alterado).
- **Escopo ainda não confirmado:** esta transferência valida o motor yt-dlp/FFmpeg com Vimeo por URL de player, não cada uma das plataformas listadas nem o clique completo na janela do Rayclip. Instagram, X/Twitter, TikTok, Facebook, Reddit, Twitch, Dailymotion, SoundCloud, Streamable e Pinterest ainda precisam de URLs públicas reais de teste. O comportamento também depende das restrições e mudanças de cada serviço.
- **Publicação:** correção ainda local, não incluída na release v0.1.78 e não publicada no GitHub. A instância instalada continua na v0.1.78 até uma próxima build/release.

## 20. Testes reais multissite e correção da emissão de progresso (09/12/2026)

- **Ambiente:** yt-dlp `2026.11.23`, Deno `2.9.8` e FFmpeg `9.0.1`. Os downloads foram executados em `%TEMP%\\rayclip-nonyoutube-e2e`, fora do repositório, com os mesmos argumentos centrais usados pelo Rayclip (nomes Windows, runtime Deno, seleção de formatos e mesclagem/conversão FFmpeg).
- **TikTok — download real aprovado:** `https://www.tiktok.com/@scout2015/video/6718335390845095173`. Arquivo MP4 de 1.542.130 bytes, duração 10,495 s, HEVC 720×1280 + AAC.
- **Instagram — download real aprovado sem cookies:** `https://www.instagram.com/reel/Dd40mIugnWt/`. Arquivo MP4 de 50.935.207 bytes, duração 87,863 s, VP9 1080×1920 + AAC. O teste comprova este Reel público específico; não implica que Reels privados, com restrição etária ou que exijam sessão funcionem sem autenticação.
- **X/Twitter — download real aprovado:** `https://x.com/Remotion/status/2013626968386765291`. Arquivo MP4 de 401.790 bytes, duração 8,085 s, H.264 1080×700 + AAC. O ID de mídia retornado pelo extrator (`2013626156570877952`) difere do ID do post, comportamento normal do extrator.
- **Dailymotion — download real aprovado:** `https://www.dailymotion.com/video/x7tgad0`. Arquivo MP4 de 22.163.425 bytes, duração 86,967 s, H.264 1280×720 + AAC.
- **SoundCloud — conversão real aprovada:** `https://soundcloud.com/monstercat/pegboard-nerds-self-destruct`. Arquivo MP3 de 6.612.983 bytes, duração 212,618 s; FFprobe reconheceu a faixa MP3.
- **Vimeo:** mantém-se aprovado pelo teste da seção 19 (MP4 de 126.450.588 bytes, H.264 1080p + AAC).
- **Correção de progresso identificada durante os testes:** com a saída do yt-dlp redirecionada para pipes (como no Rayclip), `--progress-template` sozinho não emitiu nenhuma linha `PROGRESS|`. A reprodução em TikTok retornou **0 eventos** sem `--progress` e **2 eventos** com `--progress`. O comando de download em `youtube.rs` agora força `.arg("--progress")` antes do template, permitindo que o leitor de stdout/stderr receba as atualizações mesmo sem terminal interativo.
- **Estimativa de tamanho:** os metadados retornaram `SIZE|NA|NA` para Vimeo, Dailymotion, Instagram e X; TikTok informou tamanho exato de 1.542.130 bytes e SoundCloud informou estimativa de 4.252.340 bytes. O parser já infere o total a partir do percentual e dos bytes recebidos quando o servidor fornece percentual, mas não total. A barra dentro da janela Rayclip ainda precisa de validação manual após abrir uma build com esta correção.
- **Falhas de teste não conclusivas:** um post X antigo de teste não tinha vídeo; outro clipe Twitch escolhido já não estava disponível; o post Reddit escolhido exigiu autenticação. Isso não permite concluir falha geral desses extratores. Facebook, Twitch, Reddit, Streamable e Pinterest continuam sem download público confirmado nesta rodada.
- **Validação automatizada após adicionar `--progress`:** Rust **121/121**; `npm test` **10/10**; `npm run build` aprovado (46 módulos); `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check` e `git diff --check` aprovados.
- **Build Release isolada:** `npm run tauri -- build --no-bundle` concluída em `src-tauri/target/rayclip-downloader-test-20261209/release/rayclip.exe` (13.194.752 bytes; SHA-256 `CEBEBC19558E5F5476825BEAF08DCAC3A330921169FCE878966CD3888FE3EFF9`). O target separado evitou sobrescrever a instalação/instância atual. O linker emitiu somente a mensagem informativa de criação da import library da DLL; a build terminou com sucesso.
- **Limite do teste:** as seis transferências foram executadas diretamente pelo yt-dlp/FFmpeg com argumentos equivalentes ao backend, não pelo clique na janela do Rayclip. A build isolada está pronta, mas ainda não foi aberta porque a instância atual (PID `40356`) foi preservada; falta validar a barra pela interface. Nenhuma publicação foi feita; a release permanece v0.1.78.

## 21. Busca integral em textos e OCR longos (12/12/2026)

- **Base:** versão `v0.1.79`, publicada no GitHub. A árvore rastreada estava limpa antes desta implementação; os artefatos locais `.work/` e `home=C#/` foram preservados e permanecem excluídos apenas por `.git/info/exclude`.
- **Problema confirmado:** `search_entries` criava a projeção leve (`projeta_entry`) antes de chamar `search::filtrar`, e `search.rs` ainda aplicava `BUSCA_MAX = 4 KiB`. Uma palavra no final de texto/OCR longo não era localizada.
- **Correção no backend:** `search_entries` agora cria referências às entradas completas do `Store`, aplica filtro/ranking/paginação sobre o conteúdo integral e só depois projeta os itens da página com `projeta_entry`. `search::filtrar` recebe e devolve referências; não clona o histórico completo nem os campos HTML/RTF.
- **Limite de IPC preservado:** `LIST_TEXT_MAX` continua em 4 KiB. `entries_now` e `projeta_entry` continuam enviando texto/OCR curtos à interface; o conteúdo integral segue sendo carregado sob demanda pelo painel de detalhes.
- **Cache de normalização:** orçamento máximo de 32 MiB e 6.000 entradas. Campos acima do orçamento continuam pesquisáveis na consulta atual, mas não são mantidos no cache. O aquecimento em segundo plano ignora documentos cuja soma dos campos pesquisáveis ultrapassa 64 KiB, evitando dobrar textos grandes durante a inicialização.
- **Concorrência:** a busca roda em `spawn_blocking`, mas mantém o mutex do `Store` durante a varredura para usar referências sem duplicar textos/OCR grandes. Isso evita cópias adicionais do histórico, porém deve ser medido com conteúdos excepcionalmente grandes para confirmar que captura/persistência não ficam esperando tempo excessivo pelo lock.
- **Testes adicionados:** termo em texto após 4 KiB; termo em OCR após 4 KiB com Unicode multibyte; filtragem devolve a entrada completa; projeção da lista continua cortando texto/OCR em 4 KiB.
- **Validação automatizada:** `cargo test --manifest-path src-tauri/Cargo.toml --lib` — **125/125**; `cargo check --manifest-path src-tauri/Cargo.toml` — aprovado; `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check` — aprovado; `npm test` — **10/10**; `npm run build` — TypeScript/Vite aprovados (46 módulos); `git diff --check` — aprovado.
- **Avisos dos testes:** mensagens SQLCipher `hmac check failed` aparecem nos casos que testam deliberadamente uma chave incorreta; os testes correspondentes passaram. Não são falhas da suíte.
- **Limitações ainda abertas:** a função `fold` continua com a tabela manual de Latin-1/Latin Extended-A; normalização Unicode completa deve ser avaliada separadamente. Ainda não foi feito teste manual no Rayclip com texto copiado de aplicativos reais nem benchmark de latência/lock com o maior histórico configurado.
- **Publicação:** implementação local após `v0.1.79`; nenhum commit, push ou nova release nesta rodada.

## 22. Publicação de formatos ricos HTML/RTF no clipboard (12/12/2026)

- **Problema confirmado:** `capture::write_entry` publicava somente `CF_UNICODETEXT`, embora HTML/RTF já fossem capturados e persistidos. O HTML exige CF_HTML com cabeçalho/offsets; RTF é um fluxo de bytes e não deve passar por `String::from_utf8_lossy`.
- **HTML:** a escrita usa `clipboard_win::formats::Html`, que serializa o fragmento no formato registrado `HTML Format` e gera o cabeçalho CF_HTML com offsets calculados em bytes UTF-8. O formato é acrescentado sem limpar `CF_UNICODETEXT`.
- **RTF sem perda:** novas capturas codificam os bytes originais em Base64 com prefixo `rayclip:rtf-base64:` na coluna `rtf` (TEXT) já existente. Isso preserva bytes não UTF-8 sem migração do schema SQLCipher. Entradas legadas/importadas sem o prefixo continuam sendo interpretadas literalmente como bytes UTF-8 armazenados.
- **Colagem:** `write_entry` publica Unicode primeiro e acrescenta HTML e RTF com setters que não limpam o clipboard. Se HTML/RTF falhar, o texto Unicode continua disponível. `plain_text=true` ignora ambos e mantém o comportamento de texto puro. Arquivos e imagens seguem seus fluxos próprios.
- **Exportação:** salvar como `.rtf` decodifica o prefixo Base64 para gravar os bytes originais; entradas antigas continuam compatíveis.
- **Testes adicionados:** round-trip de bytes RTF contendo `0x80` e `0xFF`, leitura de string RTF legada e rejeição de Base64 malformado.
- **Validação:** suíte Rust **126/126**; `cargo check` aprovado; `cargo fmt --check` aprovado após formatação localizada; `npm test` **10/10**; `npm run build` aprovado (46 módulos); `git diff --check` aprovado. O build/test Rust compila o caminho Win32, mas não substitui teste real do clipboard.
- **Build Release isolada (primeira compilação P0):** `npm run tauri -- build --no-bundle` concluiu no caminho `src-tauri/target/rich-clipboard-check/release/rayclip.exe` (13.216.768 bytes; SHA-256 `F9C4C85FD4F4F79F08BD459FE3C1957047E93690D7EEE875AE54D505082F944D`). Esse executável foi posteriormente substituído pelo build mais recente da seção 23; o hash acima é apenas o registro histórico do primeiro build P0.
- **Teste manual pendente:** colar conteúdos com formatação, links, listas, tabelas, acentos e emoji em Word/Outlook, WordPad ou alternativa, Chrome/Edge, Firefox, Discord e Notepad. Confirmar prioridade de CF_HTML/RTF, fallback Unicode, opção plain text e ausência de recaptura das próprias cópias.
- **Limitações:** RTF antigo já armazenado após `String::from_utf8_lossy` não pode recuperar os bytes que foram substituídos; a nova captura preserva os bytes a partir desta versão. O seletor explícito `Paste as…` fica para decisão após os testes manuais; a opção plain text atual continua disponível.
- **Publicação:** implementação local depois de `v0.1.79`; sem commit, push ou release nesta rodada.

## 23. Exclusões configuráveis por aplicativo (12/12/2026)

- **Objetivo:** permitir que o usuário exclua processos próprios (além da lista fixa de gerenciadores de senha) sem alterar os marcadores de privacidade do Windows.
- **Configuração:** `Settings.excluded_apps` foi adicionado ao `settings.json`; schema atualizado de 2 para 3. Arquivos antigos recebem lista vazia. O padrão continua sem exclusões personalizadas.
- **Normalização:** até 128 nomes; aceita `app`, `app.exe` e caminho completo; extrai apenas o basename, converte para minúsculas, acrescenta `.exe` quando ausente, remove duplicatas e rejeita curingas/caracteres inválidos/nomes acima de 128 caracteres.
- **Aplicação:** `capture::read_current` recebe snapshot da lista e compara exatamente com o nome do processo dono do clipboard, sem substring. Uma regra personalizada sempre prevalece, mesmo se `capture_sensitive=true`. A lista interna de password managers e os marcadores do clipboard permanecem separados; o toggle `capture_sensitive` continua afetando somente esses mecanismos existentes.
- **Interface:** Configurações → Privacidade tem caixa multilinha, uma aplicação por linha; aceita nome, `.exe` ou caminho completo e salva ao perder o foco. A mudança entra em vigor no próximo evento de clipboard, sem reiniciar.
- **Testes adicionados:** canonicalização de nome/caminho, rejeição de wildcard, deduplicação, limite de 128, comparação exata/case-insensitive sem falso positivo por substring e confirmação de que regra customizada não é bypassada pelo toggle de captura sensível.
- **Validação automatizada:** Rust **131/131**; `cargo check` aprovado; `cargo fmt --check` aprovado após formatação localizada; Node **10/10**; `npm run build` aprovado (46 módulos); `git diff --check` aprovado.
- **Limitação:** a comparação usa o processo que é dono do clipboard, não toda a árvore de processos. Se o Windows não permitir identificar o owner, a regra por app não pode ser aplicada naquele evento; os marcadores de privacidade continuam ativos.
- **Teste manual pendente:** configurar `notepad.exe`, copiar texto no Notepad e confirmar ausência no histórico; remover a regra e confirmar captura normal; testar uma exclusão personalizada com `captureSensitive` ligado.
- **Build Release isolada:** `npm run tauri -- build --no-bundle` concluída em `src-tauri/target/rich-clipboard-check/release/rayclip.exe` (13.222.912 bytes; SHA-256 `DCF139668E2C26BCD955C96FEBFD7A719231D52CF54F618E9923D8C9A16D9825`). O target isolado preservou o executável publicado e a instalação existente; o build terminou com sucesso.
- **Instância preservada:** já havia um Rayclip `v0.1.79` ativo em `src-tauri/target/release/rayclip.exe` (PID 38756). Não foi fechado nem substituído. O executável isolado não foi aberto para evitar conflito com o mutex de instância única e interrupção da sessão em uso.
- **Publicação:** código e documentação locais após `v0.1.79`; nenhum commit, push ou release nesta rodada.

## 24. Copiar imagem como caminho (15/12/2026)

- **Objetivo:** pelo menu de botão direito de uma imagem, copiar um caminho de arquivo que outros aplicativos possam abrir e enviar.
- **Interface:** adicionada a ação `Copiar como caminho` ao menu de contexto das entradas do tipo imagem. Ao acioná-la, a interface pede a exportação ao backend e copia o caminho entre aspas duplas (`"C:\\...\\imagem.png"`) para o clipboard, pronto para uso em comandos e campos que interpretam caminhos com espaços.
- **Exportação:** `export_image_path` lê os bytes já descriptografados do BLOB SQLCipher e grava uma cópia normal em `<dados do Rayclip>/exports/`, preservando os bytes PNG/GIF originais, transparência e animação. O nome inclui parte do ID da entrada para evitar colisões.
- **Persistência e segurança:** o histórico original permanece criptografado. A cópia em `exports/` fica sem criptografia e persiste entre reinicializações; não é removida pela limpeza de temporários de arrasto. O usuário pode apagar os arquivos exportados quando não precisar mais deles.
- **Validação automatizada:** `cargo check --manifest-path src-tauri/Cargo.toml` aprovado; Rust **131/131**; `npm test` **10/10**; `npm run build` aprovado (TypeScript/Vite, 46 módulos); `git diff --check` sem erros de whitespace.
- **Teste manual pendente:** abrir o menu com botão direito em uma imagem PNG e em um GIF, acionar `Copiar como caminho`, colar o texto no Explorer e anexar/abrir o arquivo em outro aplicativo. Confirmar que a cópia continua disponível após reiniciar o Rayclip.
- **Publicação:** implementação local após `v0.1.79`; nenhum commit, push ou release nesta rodada.

---
