# Rayclip â€” documentaÃ§Ã£o completa

Rayclip Ã© um **gestor de histÃ³rico de Ã¡rea de transferÃªncia** para Windows, feito do
zero, que recria **apenas** o recurso *Clipboard History* do Raycast para Windows â€”
inclusive a aparÃªncia. O Raycast original foi desmontado (engenharia reversa) para
saber o que copiar: layout, cores, fontes, tempos e comportamento. Nada de cÃ³digo
dele Ã© usado; sÃ³ o resultado visual e funcional foi reproduzido.

- Pasta do projeto: `C:\Users\Lugia\Projects\rayclip`
- Stack: **Tauri v2 (Rust) + React + TypeScript + WebView2**
- VersÃ£o atual: **0.1.66**
- BinÃ¡rio: `src-tauri/target/release/rayclip.exe` (SHA256
  `67f1814074b8661fb67781c327d48b02d50f165307bbc5db922be2df8a2c522b`)
- Instalador: `src-tauri/target/release/bundle/nsis/Rayclip_0.1.74_x64-setup.exe` Â· instala em `C:\Program Files\Rayclip` com UAC

Este documento explica **o que o app faz, como Ã© feito por dentro e como cada
problema difÃ­cil foi resolvido** (com a mediÃ§Ã£o usada para provar).

---

## 1. Escopo

**Dentro:** histÃ³rico do clipboard com busca, prÃ©via, OCR de imagens, prÃ©via de
links, atalhos globais, atalhos internos, aÃ§Ãµes (colar, copiar, colar sem
formataÃ§Ã£o, salvar como, abrir link, fixar, apagar), seleÃ§Ã£o mÃºltipla com colagem
em ordem, bandeja, instÃ¢ncia Ãºnica, inÃ­cio automÃ¡tico elevado, banco cifrado e
importaÃ§Ã£o do histÃ³rico do Raycast.

**Fora (de propÃ³sito):** comandos/extensÃµes do Raycast, launcher de aplicativos,
snippets, cÃ¡lculo, janela de "root search". O app Ã© *sÃ³* o histÃ³rico.

---

## 2. Engenharia reversa do Raycast (2.13.1) â€” o que descobrimos

| Descoberta | Como foi obtida |
|---|---|
| Casca em **C#/.NET WPF** com **WebView2**; backend Node; mÃ³dulo nativo Rust (N-API); SQLite | inspeÃ§Ã£o da pasta de instalaÃ§Ã£o, `.deps.json`, `strings` no binÃ¡rio |
| HistÃ³rico em **SQLite cifrado (SQLCipher)** + chave selada com **DPAPI** (`creds\BackendDBKey.dpapi`) | cabeÃ§alho do `.db` nÃ£o tem `SQLite format 3`; blob DPAPI presente |
| Janela: header 40 px, rodapÃ© 42 px, raio 12, fundo `#000`, texto `#FFF`, acento `#4FA3F8`, vermelho `#FF6363`, verde `#59D499` | leitura dos tokens CSS empacotados (`bundled-raycast-dark`) |
| Fontes **InterVariable** (UI) e **JetBrains Mono** (cÃ³digo) | arquivos de fonte no bundle |
| Captura por **polling** de `GetClipboardSequenceNumber`, nÃ£o por evento | ausÃªncia de `AddClipboardFormatListener` no binÃ¡rio e intervalo constante de consulta |
| Cada cÃ³pia vira arquivos soltos em `%LOCALAPPDATA%\Raycast\clipboard` (`png/jpg/gif/html/rtf/txt`) | conteÃºdo da pasta apÃ³s copiar texto e imagem |
| Fechar ao trocar de app, ficar por cima, atalho global `Alt+Space` | teste de uso |

Detalhe curioso: o `.db` do Raycast nesta mÃ¡quina Ã© **ilegÃ­vel por qualquer
processo** â€” a chave DPAPI estÃ¡ Ã³rfÃ£ (o master key do usuÃ¡rio que a cifrou nÃ£o
existe mais). NÃ£o foi possÃ­vel ler o histÃ³rico por dentro; por isso o Rayclip
importa os **arquivos** de `%LOCALAPPDATA%\Raycast\clipboard`.

---

## 3. Arquitetura

```
 Alt+Space / Win+V â”€â”
 clique na bandeja â”€â”¼â”€â–º show_window() â”€â–º janela sempre-no-topo (Mica/acrÃ­lico)
                    â”‚
 GetClipboardSequenceNumber (polling 320 ms)
        â”‚ mudou
        â–¼
 capture::build_entry()  â”€â”€ texto / link / cor / e-mail / imagem / arquivos
        â”‚                      â””â”€ OCR (Windows.Media.Ocr) â”€â”
        â”‚                      â””â”€ linkmeta (tÃ­tulo, Ã­cone, capa) â”€â”¤
        â–¼                                                       â”‚
 store (SQLCipher) â”€â”€ entries (metadados) + blobs (bytes) â—„â”€â”€â”€â”€â”€â”€â”˜
        â”‚
        â”œâ”€â–º comando list_entries  â”€â–º React (lista virtualizada)
        â””â”€â–º protocolo http://rayclip.localhost/img/<id>  e  /thumb/<id>
                                   (bytes saem do banco, nunca do disco)
```

**Ciclo de vida da janela** (o ponto mais delicado do app):

- aparece com `Alt+Space` / `Win+V` de forma global (`tauri-plugin-global-shortcut`);
- esconde no **clique fora** (hook global `WH_MOUSE_LL`), na **troca de app**
  (`SetWinEventHook` de `EVENT_SYSTEM_FOREGROUND`) e num watchdog de 150 ms como
  rede de seguranÃ§a;
- nunca esconde com diÃ¡logo nativo aberto, com o prÃ³prio menu/popup aberto, nem
  quando um console "pisca" (processo auxiliar) â€” ver Â§7.6.

---

## 4. MÃ³dulos Rust (`src-tauri/src`)

| Arquivo | Responsabilidade |
|---|---|
| `main.rs` | entrada do processo |
| `lib.rs` | estado do app, comandos `#[tauri::command]`, jobs de OCR/thumb/link, protocolo `rayclip://`, bandeja, atalhos, ciclo mostrar/esconder |
| `capture.rs` | monta uma `Entry` a partir do clipboard; normaliza texto; calcula hash de deduplicaÃ§Ã£o |
| `clipimg.rs` | lÃª imagem do clipboard (DIB/DIBV5/Bitmap/PNG) e **publica** de volta (colar imagem) |
| `store.rs` | persistÃªncia: schema, upsert, blobs, retenÃ§Ã£o/limite, migraÃ§Ã£o do `store.json` antigo |
| `sqlite.rs` | wrapper FFI mÃ­nimo do SQLCipher (`open`/`key`/`exec`/`query`/`Val`) |
| `key.rs` | gera/sela a chave de 32 bytes com **DPAPI** (`rayclip.key`) |
| `ocr.rs` | OCR nativo (`Windows.Media.Ocr`), redimensiona para â‰¤2400 px, roda em processo separado sem console |
| `linkmeta.rs` | busca tÃ­tulo/Ã­cone/capa do link (HTTP), guarda a capa como *data URL* |
| `thumbs.rs` | miniaturas de arquivo (PDF, vÃ­deo, documento) e Ã­cone do app de origem |
| `import.rs` | importa `%LOCALAPPDATA%\Raycast\clipboard` agrupando arquivos por cÃ³pia |
| `settings.rs` | `settings.json` (atalhos, limites, preferÃªncias) + migraÃ§Ã£o de valores antigos |
| `sysinteg.rs` | autostart elevado (Tarefa Agendada), `Win+V` (DisabledHotkeys), restart do Explorer |
| `win32.rs` | toda a camada Win32: hooks de foco e de mouse, `ShowWindow`, DPAPI/vizinhanÃ§a de processos, diÃ¡logos nativos, Mica/acrÃ­lico |

### Comandos expostos ao frontend

`list_entries`, `copy_entry`, `paste_entry`, `paste_many`, `save_entry_as`,
`save_image_as`, `save_image_to`, `save_many`, `save_many_to`, `toggle_pin`,
`delete_entry`, `delete_entries`, `clear_entries`, `hide_window`, `reveal_path`, `open_url`,
`ocr_pending`, `ocr_entry`, `copy_ocr_text`, `link_pending`, `link_entry`,
`thumb_entry`, `get_settings`, `save_settings`, `system_status`,
`set_windows_transparency`, `restart_explorer`, `raycast_import_count`,
`import_raycast`.

### Eventos (Rust â†’ React)

`clipboard:focus`, `clipboard:new`, `clipboard:changed`,
`clipboard:multi-pasted`, `rayclip:settings`, `settings:changed`,
`import:progress`.

---

## 5. Frontend

| Arquivo | Papel |
|---|---|
| `App.tsx` | estado (filtro, seleÃ§Ã£o, aÃ§Ãµes), teclado, menus, colagem em lote |
| `components/EntryList.tsx` | lista **virtualizada** + throttle de miniaturas |
| `components/DetailsPane.tsx` | prÃ©via grande, metadados, texto rolÃ¡vel/selecionÃ¡vel |
| `components/ActionPanel.tsx` / `ActionBar.tsx` | painel `Ctrl+K` e barra de aÃ§Ãµes do rodapÃ© |
| `components/SettingsPage.tsx` | configuraÃ§Ãµes em 7 seÃ§Ãµes (atalhos, colar, histÃ³rico, privacidade, dados/seguranÃ§a, sistema, sobre) |
| `components/Dropdown.tsx` | dropdown genÃ©rico (usado em temas, acentos, formatos) |
| `components/SaveManyDialog.tsx` | "Save N Items Asâ€¦" com formato por item |
| `lib/keys.ts` | comparaÃ§Ã£o de aceleradores (`Ctrl+Shift+V`) e keycaps |
| `lib/format.ts` | `mediaUrl(kind,id,v)`, `fileUrl(path)`, datas, tamanhos |
| `lib/theme.ts` | temas e cor de acento via variÃ¡veis CSS |

Regras de interface copiadas do Raycast: fundo preto translÃºcido (Mica), header
40 px com busca, rodapÃ© 42 px com aÃ§Ãµes e keycaps, linha de 44 px, selo `Aa` quando
o resultado veio do OCR da imagem, submenu lateral com hover estÃ¡vel.

**Nada de animaÃ§Ã£o em massa:** sÃ³ o item selecionado (GIF, prÃ©via grande) Ã© lido
do banco e animado; a lista carrega miniaturas apenas das linhas visÃ­veis
(`IntersectionObserver` + fila com concorrÃªncia limitada).

---

## 6. Dados e seguranÃ§a

### 6.1 Por que banco cifrado

O requisito do usuÃ¡rio: *"o conteÃºdo do clipboard nÃ£o pode ser lido por nenhum
outro processo/usuÃ¡rio"*. Um `store.json` + PNGs soltos em `%APPDATA%` nÃ£o
atendem. EntÃ£o o conteÃºdo do clipboard (texto, HTML, RTF, bytes de imagem,
miniaturas e OCR) vive dentro de um **SQLCipher**. Capas/favicons de pÃ¡ginas e
Ã­cones de aplicativos sÃ£o mÃ­dia derivada e ficam em `media/`.

- Chave: 32 bytes aleatÃ³rios (`BCryptGenRandom`) selados com **DPAPI**
  (`CryptProtectData`, escopo do usuÃ¡rio) em `rayclip.key`.
- A chave e os buffers retornados pelo DPAPI usam `zeroize`; a cÃ³pia nativa
  retornada por `CryptUnprotectData` Ã© apagada antes de `LocalFree`.
- `PRAGMA cipher_memory_security = ON` Ã© ativado em cada conexÃ£o, antes da
  primeira leitura, para limpar buffers internos do SQLite/SQLCipher.
- Uma chave legada em claro sÃ³ Ã© re-protegida depois que autentica o banco
  existente; a troca usa arquivo temporÃ¡rio + rename atÃ´mico e preserva a fonte
  se qualquer etapa falhar.
- Se o arquivo de chave existir e **nÃ£o** puder ser aberto (outro usuÃ¡rio,
  backup restaurado), o app **nÃ£o** gera chave nova: o banco simplesmente nÃ£o
  abre â€” evita destruir dados.
- `PRAGMA secure_delete = ON` (conteÃºdo apagado Ã© zerado no arquivo) e
  `journal_mode = DELETE` (WAL deixava um `-wal` de 14 MB com dados).
- **Nenhum** PNG/JPG de conteÃºdo Ã© escrito em disco: a interface recebe as
  imagens pelo protocolo `http://rayclip.localhost/img/<id>` (o sufixo
  `.localhost` Ã© exigÃªncia do Windows para esquemas customizados).
- `media/` guarda mÃ­dia **derivada** (Ã­cone do app de origem, favicon e capa de
  pÃ¡gina); ela nÃ£o Ã© o conteÃºdo original copiado do clipboard.

### 6.2 Como o SQLCipher foi compilado sem OpenSSL e sem Perl

`rusqlite` com `bundled-sqlcipher` panica (`Missing environment variable
OPENSSL_DIR`); com `bundled-sqlcipher-vendored-openssl` falha porque o `perl` do
Git Bash Ã© cygwin e gera caminhos que o `Configure` do OpenSSL nÃ£o entende.

SoluÃ§Ã£o: compilar o SQLCipher **direto da fonte** com o provider **LibTomCrypt**,
que nÃ£o precisa de OpenSSL:

- build-deps: `cc = "1"` e `sqlcipher-src = "=421.0.0"` (SQLCipher 4.21.0;
  requer Rust 1.81 ou superior);
- `build.rs` â†’ `build_sqlcipher()`:
  1. compila `sqlcipher_src::LIBTOMCRYPT_SOURCES` (com `LTC_SOURCE`,
     `LTC_NO_PROTOTYPES`, warnings desligados) em `tomcrypt`;
  2. compila a amalgamaÃ§Ã£o `SOURCE_FILE` com `SQLITE_HAS_CODEC=1`,
     `SQLCIPHER_CRYPTO_LIBTOMCRYPT=1`, `SQLITE_EXTRA_INIT=sqlcipher_extra_init`,
     `SQLITE_EXTRA_INIT_MUTEXED=sqlcipher_extra_init`,
     `SQLITE_EXTRA_SHUTDOWN=sqlcipher_extra_shutdown`, `SQLITE_TEMP_STORE=2`,
     `SQLITE_THREADSAFE=1`, `SQLITE_ENABLE_FTS5/STAT4/RTREE/COLUMN_METADATA`,
     `SQLITE_USE_URI`, `HAVE_USLEEP`.
- `src-tauri/src/sqlite.rs` Ã© um wrapper FFI enxuto (`sqlite3_open_v2`,
  `sqlite3_key`, `prepare/step/column`, `busy_timeout`), com teste que prova que
  a chave errada recebe `error decrypting page 1`.

### 6.3 Modelo de dados

```sql
entries(id TEXT PK, kind, title, text, paths JSON, has_image, image_w, image_h,
        source, source_icon, ocr_text, has_thumb, gif, link JSON, html, rtf,
        size_bytes, created_at, pinned, hash)
blobs(id, kind, bytes BLOB, PRIMARY KEY(id, kind))   -- kind = image | thumb
meta(k TEXT PRIMARY KEY, v TEXT)
```

Ãndices em `created_at` e `hash` (deduplicaÃ§Ã£o). Limite de histÃ³rico
configurÃ¡vel (100â€¦5000, padrÃ£o 500) e retenÃ§Ã£o opcional por dias: ao passar do
limite, o app remove as mais antigas **nÃ£o fixadas** e apaga os blobs junto.

---

## 7. Funcionalidades e como cada uma foi feita

### 7.1 Captura de texto
Polling de `GetClipboardSequenceNumber()` a cada 320 ms (o contador muda mesmo
quando o app dono do clipboard morre; nÃ£o exige abrir o clipboard). Ao detectar
mudanÃ§a, lÃª os formatos disponÃ­veis na ordem: `CF_HTML`, `CF_RTF`,
`CF_UNICODETEXT`. Texto Ã© normalizado (fim de linha, espaÃ§os Ã  direita) e
classificado:

- **e-mail** se for um endereÃ§o vÃ¡lido;
- **cor** se for `#RRGGBB` / `rgb()` / nome CSS conhecido (mostra amostra);
- **link** se comeÃ§ar com `http(s)://` e tiver TLD plausÃ­vel;
- **caminho de arquivo(s)** se todos os caminhos existirem;
- senÃ£o **texto**.

DeduplicaÃ§Ã£o por hash do conteÃºdo: copiar de novo o mesmo item **move** a
entrada existente para o topo em vez de criar duplicata. O hash cobre sÃ³ o
conteÃºdo (texto/bytes), nÃ£o a formataÃ§Ã£o, e o **id Ã© preservado** no bump â€” ver
Â§8.22.

### 7.2 Imagens
Leitura por `CF_DIBV5` â†’ `CF_DIB` â†’ `CF_BITMAP` â†’ PNG registrado. Os bytes
originais (PNG/GIF/WebP) sÃ£o gravados como *blob*; GIFs guardam tambÃ©m um
"pÃ´ster" (primeiro quadro em PNG) para a lista nÃ£o animar 1.400 GIFs de uma vez.

### 7.3 Colar imagem de volta
`copy_entry` publica de uma vez `CF_DIBV5`, `CF_DIB`, `CF_BITMAP` e PNG (alÃ©m de
todos os formatos de texto quando existirem). Publicar os quatro evita o caso
"o app de destino sÃ³ entende um deles".

### 7.4 OCR de imagens
- Motor: `Windows.Media.Ocr` (nativo, sem download de modelo).
- Imagens acima de 2400 px sÃ£o reduzidas antes do reconhecimento; a imagem Ã©
  salva num PNG temporÃ¡rio (nome com PID + timestamp) apenas durante a
  chamada e apagado em seguida.
- Roda **fora** da thread principal e em processo separado, com
  `CREATE_NO_WINDOW` + `Stdio::null()` â€” nenhuma janela de console pisca.
- O texto reconhecido vai para `ocr_text`, entra na busca (com selo `Aa`) e alimenta
  o atalho "Copy text found in image".

### 7.5 PrÃ©via de links
`linkmeta` busca o HTML (ureq + TLS + gzip, limite de tamanho e timeout), extrai
`og:title`/`<title>`, `og:image`/`icon`, e grava a capa como **data URL** dentro
do banco (para nÃ£o virar arquivo em disco). Com **Offline & private** ligado,
nada Ã© buscado e a prÃ©via fica desligada.

### 7.6 Mostrar e esconder (o coraÃ§Ã£o do app)
Ver Â§8.1â€“8.4: Ã© onde estavam os problemas difÃ­ceis.

### 7.7 AÃ§Ãµes
Colar (`Enter`), colar sem formataÃ§Ã£o (`Ctrl+Shift+Enter`), colar mantendo aberto
(`Ctrl+Enter`), copiar texto/OCR (`Ctrl+T`), abrir link (`Ctrl+O`), fixar
(`Ctrl+P`), apagar (`Delete`), limpar histÃ³rico mantendo fixados
(`Ctrl+Shift+Delete`), painel de aÃ§Ãµes (`Ctrl+K`), configuraÃ§Ãµes (`Ctrl+,`).

**Renomear (`Ctrl+E`):** o tÃ­tulo da linha selecionada vira um campo de texto
inline (fundo do accent, texto todo selecionado). `Enter` grava, `Esc` cancela,
clicar fora grava; nome vazio cancela. Vale para **qualquer tipo** de entrada
(inclusive imagens â€” o nome nÃ£o Ã© sobrescrito pelo OCR/miniatura) e o novo nome
entra na busca. TambÃ©m estÃ¡ no painel de aÃ§Ãµes (`Ctrl+K` â†’ "Rename Entry").

**Salvar como:** funciona para **todo** tipo de entrada â€” imagem
(PNG/JPEG/WebP/BMP/GIF), texto (TXT/MD/HTML), arquivos de arquivos â€” com diÃ¡logo
nativo, formato por item e extensÃ£o livre. Selecionando vÃ¡rios itens, "Save N
Items Asâ€¦" salva todos numa pasta escolhida, cada um no seu formato.

### 7.8 SeleÃ§Ã£o mÃºltipla e ordem
`Ctrl`/`Shift` + clique (ou `Shift`+setas) marcam itens; `Enter` cola **na ordem
em que foram marcados** (`paste_many`), com o contador `2/3` na barra.

### 7.9 Origem ("Source")
Detectada por **ancestralidade de processo**: `GetClipboardOwner()` â†’ PID â†’ nome
do processo â†’ cadeia de processos pai. Se quem escreveu foi o prÃ³prio Rayclip (ou
seu processo filho `msedgewebview2`), a origem aparece como **Rayclip** em vez de
`msedgewebview2`. O Ã­cone Ã© extraÃ­do com `SHGetFileInfo` para `media/src-<nome>.png`.

### 7.10 IntegraÃ§Ã£o com o Windows
- **Atalho global** `Alt+Space` (configurÃ¡vel) e **alternativo** `Win+V`.
- **Takeover do Win+V** via `HKCU\...\Explorer\Advanced\DisabledHotkeys` +
  restart do Explorer com confirmaÃ§Ã£o.
- **Iniciar com o Windows**: Tarefa Agendada `\Rayclip` com `/RL HIGHEST`
  (o `HKCU\...\Run` nÃ£o inicia elevado; a tarefa inicia).
- **InstÃ¢ncia Ãºnica**: evento nomeado `Local\RayclipActivateV1`; a segunda
  instÃ¢ncia avisa a primeira e sai sem abrir console.
- **Bandeja**: Ã­cone com "Mostrar", "Limpar histÃ³rico", "ConfiguraÃ§Ãµes", "Sair";
  clique esquerdo mostra a janela.
- **Janela**: sempre no topo, sem borda padrÃ£o, Mica quando os efeitos de
  transparÃªncia estÃ£o ligados (e acrÃ­lico como reforÃ§o), com degradaÃ§Ã£o
  automÃ¡tica para fundo sÃ³lido quando o usuÃ¡rio desliga a transparÃªncia no
  Windows (a opÃ§Ã£o mostra um aviso e um botÃ£o que liga com `reg`).

---

## 8. Como cada problema difÃ­cil foi resolvido

Formato: **sintoma â†’ diagnÃ³stico â†’ soluÃ§Ã£o â†’ verificaÃ§Ã£o**.

### 8.1 A janela demorava a sair da tela (3 rodadas)

**Rodada 1 â€” nÃ£o existia hook, sÃ³ polling.**
Sintoma: ~600 ms para esconder ao clicar em outro app.
DiagnÃ³stico: o watchdog consultava o primeiro plano a cada 150 ms e exigia
duas leituras seguidas.
SoluÃ§Ã£o: `SetWinEventHook(EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT)` numa
thread com *message loop*; a decisÃ£o passa a rodar **no prÃ³prio callback**.
VerificaÃ§Ã£o: 2â€“3 ms atÃ© esconder.

**Rodada 2 â€” proteÃ§Ã£o de cursor e console.**
Sintoma: Alt+Tab deixava a janela na tela atÃ© o mouse sair de cima dela; clicar
num terminal nunca escondia.
DiagnÃ³stico: `cursor_over_window()` bloqueava o hide; `hwnd_is_transient()`
tratava `ConsoleWindowClass` como "flash de processo auxiliar" e o app nunca
escondia naquele terminal; o watchdog tinha carÃªncia de 900 ms.
SoluÃ§Ã£o: o cursor nÃ£o bloqueia mais (se o primeiro plano Ã© outro app, o usuÃ¡rio
saiu); console Ã© **confirmado** 140 ms depois (se continuar na frente, esconde);
carÃªncia do watchdog 900 â†’ 300 ms.
VerificaÃ§Ã£o: clique no Discord ~7 ms; desktop ~54 ms; terminal ~141 ms.

**Rodada 3 â€” a causa real: o caminho do hide.**
Sintoma: mesmo com o hook, "demora um pouco" quando o app Ã© aberto e o usuÃ¡rio
clica em outro app logo em seguida.
DiagnÃ³stico (log com **timestamp em ms**): `desde_show = 758 ms` para um clique
400 ms apÃ³s abrir. `WebviewWindow::hide()` e `is_visible()` **despacham para a
thread principal do Tauri**, que fica ~600 ms ocupada pintando o WebView2 logo
apÃ³s `show()`; todo pedido de esconder entrava na fila.
SoluÃ§Ã£o:
- `win32::hide_now()` â†’ `ShowWindow(SW_HIDE)` no HWND (~40 Âµs); o `hide()` do
  Tauri roda numa thread separada sÃ³ para sincronizar o estado interno;
- visibilidade lida de `IsWindowVisible`, sem round-trip;
- pedidos que chegam nos primeiros 150 ms nÃ£o sÃ£o mais descartados â€” sÃ£o
  **confirmados ao vivo** (`recheck`) em 160 ms;
- novo **hook global de mouse** (`WH_MOUSE_LL`): esconde no instante do botÃ£o
  pressionado em outra janela, sem depender de o outro app processar a ativaÃ§Ã£o
  (o Discord demora). O callback sÃ³ repassa o HWND por canal â€” nenhuma chamada
  ao Tauri dentro do hook, senÃ£o o Windows descarta o hook.
VerificaÃ§Ã£o: abrir e clicar em outro app **32 ms depois** â†’ escondida em **~10 ms**
(antes ~500â€“600 ms).

### 8.2 O hook de clique fechava a janela ao clicar dentro dela

Sintoma (v0.1.6): clicar numa linha nÃ£o selecionava nem colava â€” a janela fechava.
DiagnÃ³stico: o hook comparava o **PID** da janela sob o cursor com o nosso. Dentro
do app o alvo do clique Ã© uma janela filha do **WebView2** (processo
`msedgewebview2`), entÃ£o todo clique interno era lido como "clique fora".
SoluÃ§Ã£o: comparar a **janela raiz** (`GetAncestor(hwnd, GA_ROOT)`) com a nossa;
PID sÃ³ Ã© usado para menus/diÃ¡logos nativos. Barra de tarefas/bandeja atÃ© 450 ms
apÃ³s abrir Ã© ignorada (senÃ£o o duplo-clique no Ã­cone da bandeja fechava o que
acabara de abrir).
VerificaÃ§Ã£o: clique numa linha â†’ janela aberta, linha destacada, painel de
detalhes atualizado; duplo clique â†’ cola e fecha.

### 8.3 Backspace apagava entrada do histÃ³rico

Sintoma: `Ctrl+A` + `Backspace` no campo de busca apagava uma entrada.
DiagnÃ³stico: o atalho de apagar era `Ctrl+Backspace` e o handler global de
teclado nÃ£o verificava o foco.
SoluÃ§Ã£o: apagar virou `Delete` / `Ctrl+Shift+Delete` (valores antigos sÃ£o
migrados no load), e `Backspace`/`Delete` **nunca** disparam aÃ§Ã£o de histÃ³rico
quando o foco estÃ¡ em input/textarea/contenteditable.
VerificaÃ§Ã£o: digitar `abc`, `Ctrl+A`, `Backspace`, `Delete` â†’ **0** chamadas de
`delete_entry`/`clear_entries` no log; trÃªs testes unitÃ¡rios cobrem defaults e
migraÃ§Ã£o.

---

### 8.4 Colar demorava ~400 ms

Sintoma: duplo clique demorava para colar.
DiagnÃ³stico: (a) `copy_entry` chamava `store.save()`, que reescrevia as ~1.450
entradas no banco a cada cÃ³pia; (b) `paste_entry` tinha `sleep` fixo de 220 ms e
`paste_into` outros 80 ms.
SoluÃ§Ã£o: `save()` â†’ `touch()` (uma linha, `INSERT ... ON CONFLICT`); o hide Ã©
imediato e a thread de colagem **espera o alvo voltar ao primeiro plano** (poll
de 5 ms, teto de 250 ms) em vez de dormir.
VerificaÃ§Ã£o: Enter â†’ `Ctrl+V` entregue no app anterior em **29â€“48 ms**, com
cÃ³pia de texto em ~4 ms (antes ~50 ms).

### 8.5 Consoles piscando

Sintoma: processos auxiliares (`reg`, `schtasks`, PowerShell) faziam janelas de
console aparecerem por um instante.
SoluÃ§Ã£o: **todo** processo filho Ã© criado com `CREATE_NO_WINDOW` e
`Stdio::null()`; alÃ©m disso, o hide trata console como caso ambÃ­guo (confirmar
140 ms depois â€” se o terminal continuar na frente, esconde).

### 8.6 SeleÃ§Ã£o de texto sem arrastar a janela

Sintoma: selecionar texto no painel de detalhes arrastava a janela (regiÃ£o de
arraste nativa).
SoluÃ§Ã£o: a regiÃ£o de arraste Ã© apenas a **faixa do cabeÃ§alho** (drag strip) e o
resto Ã© conteÃºdo normal; `user-select: text` no painel de detalhes com
rolagem prÃ³pria.

### 8.7 Miniaturas quebradas ao rolar

Sintoma: ao rolar rÃ¡pido, algumas linhas apareciam sem imagem.
DiagnÃ³stico: todas as imagens eram pedidas de uma vez, e o React reutilizava
nÃ³s `<img>` trocando o `src`.
SoluÃ§Ã£o: lista virtualizada + `IntersectionObserver` + fila com concorrÃªncia
limitada e `key` estÃ¡vel por entrada; `mediaUrl(kind,id,v)` carrega um `v` na
URL para nÃ£o servir cache velho (`Cache-Control: no-store`).
VerificaÃ§Ã£o: 22/22 linhas visÃ­veis com `naturalWidth > 0` e 0 quebradas,
inclusive com `scrollTop = 44922`.

### 8.8 Submenu "Save asâ€¦" fechando ao mover o mouse

Sintoma: ao descer para o submenu, ele voltava para "Paste/Copyâ€¦".
SoluÃ§Ã£o: zona de tolerÃ¢ncia (o submenu sÃ³ fecha quando o ponteiro sai da
interseÃ§Ã£o dos dois painÃ©is por mais de ~120 ms) e foco controlado pelo teclado.

### 8.9 Autostart elevado

Sintoma: `HKCU\...\Run` iniciava sem privilÃ©gios e o `Win+V` nÃ£o era tomado.
SoluÃ§Ã£o: Tarefa Agendada `\Rayclip` com `/RL HIGHEST` e `/SC ONLOGON`;
desligar remove a tarefa e a chave `Run`/`.lnk` para nÃ£o duplicar.

### 8.10 MigraÃ§Ã£o para o banco cifrado

Sintoma: dados antigos em `store.json` + PNGs em `images/`.
SoluÃ§Ã£o: `store.migrate_legacy()` roda na primeira abertura dentro de
`BEGIN IMMEDIATE`: lÃª o JSON, cria as entradas, converte imagens/miniaturas em
blobs, move Ã­cones/favicons para `media/` e **apaga** `store.json` e `images/`.
VerificaÃ§Ã£o: 80 entradas migradas (34 imagens), arquivos antigos removidos,
`rayclip.db` com **zero** ocorrÃªncias de `SQLite format 3`, `\x89PNG`, `IHDR`,
`http` e `pichau`.

### 8.11 ImportaÃ§Ã£o do histÃ³rico do Raycast

Sintoma: precisÃ¡vamos trazer o histÃ³rico real do Raycast, que grava **um arquivo
por formato** de cada cÃ³pia.
SoluÃ§Ã£o: `import.rs` agrupa arquivos pela janela de mtime (`/2000*2000`, imagens
pela prÃ³pria mtime), extrai texto de `CF_HTML` (`<!--StartFragment-->` e offsets
`StartFragment`), usa a mtime original como `created_at`, marca
`source = "Raycast"` e insere em transaÃ§Ãµes de 200, emitindo `import:progress`.
O limite de histÃ³rico Ã© **aumentado automaticamente** (100â†’â€¦â†’5000) para nÃ£o
cortar a importaÃ§Ã£o, e duplicatas sÃ£o ignoradas.
VerificaÃ§Ã£o: **1.381 itens em 10,6 s** (1.272 imagens + 105 textos, 1 duplicata
ignorada), total 1.457 entradas, limite auto-ajustado para 2.000, todas as
miniaturas carregando do banco e "Save asâ€¦" devolvendo os bytes originais.

---

### 8.12 EdiÃ§Ã£o inline no meio de uma lista virtualizada e cheia de atalhos

**Sintoma esperado** (ainda nÃ£o aconteceu, mas o cÃ³digo convidava): apÃ³s
`Ctrl+E`, uma trava global de teclado desativava a janela inteira se o campo
inline sumisse da tela (busca, rolagem, exclusÃ£o).

**DiagnÃ³stico:** a primeira versÃ£o engolia **todas** as teclas sempre que estava
"renomeando". Se a linha em ediÃ§Ã£o saÃ­sse da lista virtualizada, o estado ficava
preso e `Enter`/`Esc`/setas morriam com ela.

**SoluÃ§Ã£o em camadas:**
1. O campo inline chama `stopPropagation()` para **todas** as teclas â€” `Enter`
   grava, `Esc` cancela, nada vaza para o app (setas continuam no campo).
2. A trava global sÃ³ vale quando o **foco** estÃ¡ de fato no campo
   (`document.activeElement` tem a classe `rename-input`).
3. Um `useEffect` limpa o estado de renomear se o campo sumir do DOM (500 ms).

**VerificaÃ§Ã£o:** renomear texto e imagem persiste e entra na busca; `Esc`
cancela sem gravar; `Backspace` dentro do campo **nÃ£o** apaga entrada (0
`delete_entry`/`clear_entries` no log); `Esc` fora do renomear continua a
esconder a janela; painel `Ctrl+K` mostra "Rename Entry â€” Ctrl E".

### 8.13 A lista carregava a imagem inteira (o "travando" da rolagem)

**Sintoma:** rolar o histÃ³rico com muitas capturas de tela "engasgava"; abrir a
janela parecia lento com o banco grande.

**MediÃ§Ãµes (1.573 entradas):** 1.305 imagens, **348 MB** no banco, **nenhuma
miniatura** gerada â€” e a linha pedia a imagem inteira em `/img/<id>`, com
`Cache-Control: no-store`, entÃ£o cada rolagem **decriptografava e transferia**
megabytes por linha. AlÃ©m disso `entries_now` clonava `html`/`rtf` (34 MB)
segurando o mutex, e a capa do link (`og:image`) viajava como data URL de atÃ©
900 KB dentro do JSON da lista.

**SoluÃ§Ã£o:**
- A linha sempre usa `/thumb/<id>`; o backend gera a miniatura de 64 px na
  primeira requisiÃ§Ã£o e grava em `thumb_bytes`. Rolagem de 30 pÃ¡ginas passou a
  fazer **5 requisiÃ§Ãµes** no total e o heap do renderer ficou em 17 MB.
- `/img`, `/thumb`, `/fav` e `/cover` respondem `Cache-Control: immutable`
  (a URL jÃ¡ carrega `?v=`), entÃ£o nada Ã© re-baixado.
- `entries_now` virou projeÃ§Ã£o explÃ­cita (sÃ³ campos da UI; `html`/`rtf` fora).
- **Favicon e capa de link agora sÃ£o arquivos** (`media/fav/<host>`,
  `media/covers/<hash>`) servidos por URL local. Uma migraÃ§Ã£o no start converteu
  **24** entradas antigas: a listagem caiu de **3.014 KB para 1.727 KB** e o
  `list_entries` de **148 ms para 83 ms** (debug).
- Texto da lista: 16 KB â†’ **4 KB** por entrada; o painel de detalhes busca o
  texto completo por `entry_text` (verificado: 4.096 na lista, **40.375** na
  prÃ©via).

**VerificaÃ§Ã£o:** seleÃ§Ã£o e rolagem sobrevivem a `Esc` + reabrir; 0 long tasks ao
rolar; todas as linhas visÃ­veis com favicon carregado.

### 8.14 Ãcone do site nos links (o link do Discord sem logo)

**Sintoma:** `https://cdn.discordapp.com/attachments/...` aparecia com o clipe
genÃ©rico; a captura do usuÃ¡rio mostrava `cdn.discordapp.com` sem Ã­cone.

**DiagnÃ³stico:** a busca de metadados baixava a URL como se fosse HTML (no CDN
era um `.mp4`), nÃ£o achava `<meta>` nem `<link rel=icon>` e caÃ­a em
`cdn.discordapp.com/favicon.ico`, que responde **403**. E o Ã­cone ia como data
URL **em cada entrada**.

**SoluÃ§Ã£o:**
- `HEAD` antes do corpo: se o `Content-Type` nÃ£o Ã© HTML, nada de baixar 700 KB â€”
  a entrada recebe sÃ³ host + favicon.
- Favicon por **host** com cache em disco e cadeia de candidatos:
  `host` â†’ domÃ­nio registrÃ¡vel â†’ `www.registrÃ¡vel`, em `/favicon.ico`,
  `/favicon.png` e `/apple-touch-icon.png` (sondagem por `HEAD`, `GET` sÃ³ do que
  existe); se nada existir, lÃª a **pÃ¡gina inicial** do domÃ­nio e usa o
  `<link rel="icon">` declarado â€” foi o que resolveu o Discord
  (`discord.com/assets/favicon.ico`, 256Ã—256).
- PÃ¡gina inacessÃ­vel (403, timeout) gera metadados **mÃ­nimos** (host + Ã­cone) e
  a entrada deixa de ser re-tentada em toda abertura; `link_pending` tem duas
  filas (Ã­cones primeiro, metadados depois).
- `/fav/<host>` se **auto-conserta**: se o arquivo sumiu, baixa uma vez na hora.
- UI: componente `SiteIcon` com `onError` â†’ tile com a inicial do domÃ­nio, para
  nunca aparecer Ã­cone quebrado nem clipe genÃ©rico.

**VerificaÃ§Ã£o:** log `link: icone de https://cdn.discordapp.com/...`; arquivos
`media/fav/{cdn.discordapp.com,discord.gg,...}` (ICO completo, 285 KB); DOM com
`img.favicon` 256Ã—256 carregado; captura da janela mostra o logo do Discord na
linha **e** no cartÃ£o de detalhes.

### 8.15 Como o Raycast cola "na hora" (e o que mudamos)

InvestigaÃ§Ã£o no binÃ¡rio instalado (2.13.1.0) â€” strings de `Raycast.dll`,
`native.dll` e `Raycast.UIAccess.exe`:

| PeÃ§a do Raycast | O que faz | NÃ³s tÃ­nhamos |
|---|---|---|
| `Raycast.UIAccess.exe` + named pipe `RaycastUIAccessRPC` | **helper elevado com UIAccess** que executa `SendInput` â€” cola atÃ© em janela elevada, sem esbarrar em UIPI | nenhum helper: `keybd_event` do processo normal |
| `rpc_simulate_paste` (`native.dll`, `kb_input_simulation.rs`) | o processo principal **pede a colagem** ao helper e espera a confirmaÃ§Ã£o | `paste_into` local |
| `AllowSetForegroundWindow` + `force_activate_window` + `foreground cloaked retry worker` | garante que o alvo **Ã©** o primeiro plano (com retry para janela "cloaked" do DWM, tÃ­pico de apps da Store) | `SetForegroundWindow` + sondagem de 5 ms atÃ© 280 ms |
| `SendInput` | 4 eventos em **uma chamada atÃ´mica** | 4 Ã— `keybd_event` (outra tecla podia se intrometer) |
| `set_clipboard_to` + `set and verify` + `Held the clipboard open for â€¦` | escreve, **confere** e mantÃ©m o clipboard aberto atÃ© o alvo ler | escreve e segue |
| `ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory` | marca o conteÃºdo para o histÃ³rico do Windows nÃ£o duplicar | nÃ£o marcamos |
| `_textPasteLock`, `_textPasteRunning`, `RunCoalescingPasteLoop` | **serializa** e junta pedidos de colagem; `waitForPaste`, `PasteDelay`, `MaxPasteAttempts` | uma thread por colagem, sem retry |

**O que mudou na v0.1.10:**
1. `win32::paste_into` â†’ um Ãºnico `SendInput` (`send_ctrl_v`).
2. Caminho rÃ¡pido sem espera: se o alvo jÃ¡ estÃ¡ em primeiro plano, **0 ms** de
   sondagem (antes eram 8 ms fixos + atÃ© 280 ms em passos de 5 ms).
3. `AttachThreadInput` imediato quando precisa puxar o foco + sondagem de 1 ms
   (atÃ© 30 ms) + **nova tentativa** se o primeiro `SendInput` nÃ£o sair com o alvo
   na frente.
4. `allow_foreground_any()` (`AllowSetForegroundWindow(ASFW_ANY)`) quando a
   janela aparece â€” devolve o foco ao app anterior sem cair na foreground lock.
5. `PASTE_LOCK`: uma colagem por vez (`paste_many` e `paste_entry` nÃ£o se
   cruzam mais).
6. `paste_many` sem as esperas fixas de 220 ms + 60 ms: esconde na hora
   (`hide_now`) e comeÃ§a a colar; intervalo entre itens 340 â†’ 300 ms.

**Medido (build debug, alvo = Bloco de Notas):** escrita no clipboard **3,9 ms**;
primeiro `SendInput` **+19 ms** depois da chamada; `espera=0ms`; segundo item com
**638 Âµs** de injeÃ§Ã£o; texto chegou no Notepad (conferido por captura). Antes, o
`paste_many` de 2 itens levava ~700 ms sÃ³ de esperas.

**Pendente de propÃ³sito:** helper elevado/UIAccess (colar em janelas elevadas),
marcar o clipboard para o Windows nÃ£o duplicar, e juntar (coalescer) pedidos
repetidos.

### 8.16 O app roda elevado por padrÃ£o (e por que isso resolve a colagem)

Colar em janela elevada (Gerenciador de Tarefas, console de administrador,
editor aberto como admin) Ã© bloqueado pelo **UIPI**: um processo de integridade
mÃ©dia nÃ£o consegue injetar `SendInput` numa janela de integridade alta. O Raycast
contorna isso com um helper `UIAccess` separado. A escolha aqui Ã© mais simples:

**o Rayclip inteiro Ã© elevado.**

1. **Manifesto** â€” `build.rs` gera o manifesto do binÃ¡rio com
   `<requestedExecutionLevel level="requireAdministrator" />` **sÃ³ no profile
   release**; o build de debug continua `asInvoker`, para os testes automatizados
   (um processo nÃ£o elevado nÃ£o consegue mandar teclado para um elevado).
   Conferido no binÃ¡rio: release tem `requireAdministrator`, debug nÃ£o tem.
2. **Nunca rodar rebaixado** â€” `run()` comeÃ§a com uma rede de seguranÃ§a: se o
   processo subiu **sem** elevaÃ§Ã£o e a tarefa existe, ele se reabre por ela e
   sai. Assim, mesmo um build sem manifesto nunca fica sem elevaÃ§Ã£o.
3. **Abrir sem UAC** â€” `sysinteg::ensure_launch_task()` registra a tarefa
   `RayclipElevated` (sem gatilho, `/RL HIGHEST`) apontando para o exe atual.
   `schtasks /Run /TN RayclipElevated` abre o app **jÃ¡ elevado, sem prompt**.
   Se o caminho da tarefa nÃ£o for o do exe em uso (build novo, versÃ£o instalada),
   ela Ã© recriada â€” senÃ£o o atalho abriria a versÃ£o antiga.
4. **Autostart** continua na tarefa `Rayclip` (`ONLOGON` + `/RL HIGHEST`):
   elevado desde o login, sem UAC.

**Medido** (build release elevado, alvo = Bloco de Notas **aberto como
administrador**): `SystemStatus.elevated=true`, colagem com
`espere=0ms total=2,2 ms` e o texto chegou no editor â€” o caso que antes falhava
em silÃªncio.

**Custo aceito:** UAC no inÃ­cio manual (autostart e a tarefa acima nÃ£o pedem),
e arrastar arquivos do Explorer para dentro do app fica bloqueado pelo UIPI
(a direÃ§Ã£o contrÃ¡ria, arrastar para fora, tambÃ©m).

### 8.17 PrÃ©via no diÃ¡logo "Save N items" (coluna fixa + Quick Look)

O diÃ¡logo mostrava sÃ³ um Ã­cone genÃ©rico por linha: com trÃªs imagens selecionadas
nÃ£o dava para saber qual era qual.

**Primeira tentativa (descartada):** um tooltip que seguia o ponteiro. Ficou
errado na prÃ¡tica â€” como o diÃ¡logo ocupa quase toda a janela, o tooltip caÃ­a
sobre o cabeÃ§alho/linhas e mudava de lugar a cada movimento do mouse (flagrado
na `Screenshot_24.png`).

**Como Ã© agora, imitando o Quick Look do macOS** (pesquisado na documentaÃ§Ã£o da
Apple: `EspaÃ§o` abre a prÃ©via grande, `EspaÃ§o`/`Esc` fecha, setas trocam o item
**com a prÃ©via aberta**, e ela fica no mesmo lugar, sem seguir o cursor):

1. **Coluna de prÃ©via fixa** (272 px) Ã  direita da lista, separada por divisÃ³ria:
   tÃ­tulo da entrada, palco preto com a imagem (`object-fit: contain`) ou o texto
   monoespaÃ§ado com fade, e rodapÃ© com tipo/contagem + dica "Space to enlarge".
   Passar o mouse numa linha **atualiza a coluna** â€” nada flutua, nada cobre o
   cabeÃ§alho, e a linha em prÃ©via ganha contorno (`data-previewed`).
2. **AmpliaÃ§Ã£o estilo Quick Look**: `EspaÃ§o`, duplo clique na linha ou clique no
   Ã­cone abrem um card **sempre no centro do diÃ¡logo** (600Ã—420 mÃ¡x) com fundo
   escurecido. `EspaÃ§o`/`Esc` fecham; `â†‘`/`â†“` trocam a entrada com o card aberto;
   clicar fora fecha. `EspaÃ§o` Ã© ignorado enquanto o foco estÃ¡ num campo de
   extensÃ£o (senÃ£o digitava espaÃ§o em vez de abrir).
3. **`Esc` em camadas**: com o card aberto, o primeiro `Esc` fecha o card; o
   segundo fecha o diÃ¡logo.

**Medido (debug, via CDP):** diÃ¡logo com 3 linhas â†’ coluna fixa presente e 2
miniaturas reais nas linhas; `EspaÃ§o` â†’ card **600Ã—373 em x=150, y=58** (mesmo
lugar sempre), imagem de verdade (`naturalWidth` 773Ã—425); na linha de texto o
card mostra `<pre>` com o caminho e o tÃ­tulo; `â†‘` troca de item com o card
aberto; `Esc` fecha o card **e mantÃ©m o diÃ¡logo**.

## 9. Build, release e depuraÃ§Ã£o

### Comandos

```bash
npm install
npx tauri build --debug --no-bundle   # binÃ¡rio debug (~55 s)
npx tauri build                       # release + instalador NSIS (~150â€“240 s)
npx tsc --noEmit                      # checagem de tipos do frontend
cargo test --lib                      # testes do Rust (sqlite, settings, update)
```

Publicar uma versÃ£o (gera release no GitHub, de onde o app se atualiza):

```bat
deploy.bat                 :: 0.1.24 -> 0.1.25, build, hash, push, release
deploy.bat 0.2.0           :: versÃ£o explÃ­cita
deploy.bat --build-only    :: sÃ³ compila e escreve rayclip.exe.sha256
```

O `deploy.bat` usa `_ref/get_version.ps1` e `_ref/bump_version.ps1` (UTF-8 sem
BOM â€” o serde do build recusa BOM no `tauri.conf.json`). Assets publicados:
`rayclip.exe` (Ã© o que o updater baixa), `rayclip.exe.sha256` e
`Rayclip_X.Y.Z_x64-setup.exe`.

**Regra combinada com o dono do projeto:** depois de **todo** update (build,
correÃ§Ã£o, ajuste), **fechar e reabrir o app** â€” nunca deixar o binÃ¡rio antigo
rodando. SequÃªncia padrÃ£o:

```bash
powershell -NoProfile -Command "Stop-Process -Name rayclip -Force -ErrorAction SilentlyContinue"
rm -f "$TEMP/rayclip.log"
powershell -NoProfile -Command "Start-Process 'C:/Users/Lugia/Projects/rayclip/src-tauri/target/debug/rayclip.exe'"
```

Armadilhas conhecidas:

- **Trava do `rayclip.exe` em uso**: `Stop-Process -Name rayclip -Force`
  primeiro (senÃ£o `os error 5` no link).
- `npx tauri dev` serve o frontend de desenvolvimento pelo Vite em
  `127.0.0.1:1420`; esse endereço existe apenas no fluxo de hot reload. O
  executável Release/instalado usa o frontend embutido e não depende do servidor.
  Se `target/debug/rayclip.exe` for aberto diretamente sem Vite, ele encaminha
  para `target/release/rayclip.exe` quando disponível.
- O `build.rs` chama `build_sqlcipher()` **antes** de `tauri_build::try_build`.
- Pode sobrar `src-tauri/.cargo/config.toml` com `PERL5LIB` da tentativa antiga
  de OpenSSL â€” inofensivo, nÃ£o Ã© usado.
- Debug remoto (verificaÃ§Ã£o): colocar `"additionalBrowserArgs":
  "--remote-debugging-port=9222"` na config da janela **apenas** para testar e
  remover antes do release (`grep -c remote-debugging` deve retornar 0).

### Log de depuraÃ§Ã£o

`%TEMP%\rayclip.log` sÃ³ existe em build debug, com **timestamp em ms** (Ã© assim
que se mede latÃªncia). Entradas tÃ­picas:

- `show_window hwnd=â€¦`, `hook: instalado ok=true`, `mouse-hook: instalado ok=â€¦`
- `click-hook: hide (pid=â€¦ desde_show=â€¦)`, `foreground-hook: hide [â€¦]`,
  `recheck: hide [â€¦]`, `hook: console â€¦ confirmando em 140 ms`
- `paste_entry: copiado em â€¦`, `paste_into: alvo=â€¦ fg_ok=â€¦`
- `db: N entradas (cifrado=true) â€¦`, `import: X de Y itens`, `key: â€¦`
- `source: <exe> (self=â€¦)`, `clipimg: 976x721 dib=â€¦ v5 ok bitmap ok`

### Receita de inspeÃ§Ã£o do banco

O conteÃºdo nÃ£o pode aparecer em disco; para conferir:

```python
open(db,'rb').read()  # e contar ocorrÃªncias de
# b"SQLite format 3", b"\x89PNG", b"IHDR", b"IDAT", b"GIF8", b"http" â€” tudo 0
```

### MediÃ§Ãµes automatizadas (scripts em `_ref/` e `/tmp`)

- `measure_hide*.ps1` â€” mostra a janela e mede ms atÃ© `!IsWindowVisible` apÃ³s
  clicar num alvo.
- `measure_fast2.ps1 <x> <y> <delay>` â€” mostra e clica `<delay>` ms depois;
  compara com o `desde_show` do log do app.
- `pastelat.ps1` â€” formulÃ¡rio WinForms alvo: Enter no app â†’ mede o texto chegar.
- `uia_*.ps1` â€” inspeÃ§Ã£o do WebView via UI Automation (houve timeouts: o UIA do
  WebView2 Ã© instÃ¡vel; prefira screenshot + `look_at_image`).

---

## 10. LimitaÃ§Ãµes conhecidas

- Imagens lidas por `CF_DIBV5`, `CF_DIB`, `CF_BITMAP` e PNG registrado; a
  conversÃ£o de DIB valida dimensÃµes, stride e limites antes de decodificar.
- OCR depende dos pacotes de idioma do Windows e reduz imagens acima de 2400 px.
- O banco cifrado (v0.1.4+) nÃ£o Ã© lido por versÃµes antigas; `store.json` antigo
  Ã© migrado automaticamente na primeira abertura.
- Fundo translÃºcido depende dos efeitos de transparÃªncia do Windows; com eles
  desligados o app degrada para sÃ³lido e oferece um clique para ligar.
- 1â€“2 px de franja de cor na borda da janela em screenshots de captura de tela
  (artefato do seletor de janela, nÃ£o um defeito de renderizaÃ§Ã£o).
- UIPI: sintetizar clique/tecla a partir de processo nÃ£o elevado **nÃ£o** alcanÃ§a
  o binÃ¡rio release quando ele roda elevado (autostart) â€” testes de input usam o
  build debug.

---

## 11. HistÃ³rico de versÃµes

| VersÃ£o | O que entrou |
|---|---|
| 0.1.0 | base funcional: captura, lista, busca, aÃ§Ãµes, janela, hooks |
| â€¦ | OCR, prÃ©via de links, miniaturas, virtualizaÃ§Ã£o, bandeja, autostart, temas |
| 0.1.4 | SQLCipher (conteÃºdo cifrado), chave DPAPI, importaÃ§Ã£o do Raycast |
| 0.1.5 | Backspace nunca apaga; hide rÃ¡pido (hook); paste rÃ¡pido (`touch`) |
| 0.1.6 | hide direto no Win32; hook global de clique; recheck em vez de descartar |
| 0.1.7 | fix do clique dentro da janela (comparaÃ§Ã£o pela janela raiz) |
| 0.1.9 | renomear entrada (`Ctrl+E`) com ediÃ§Ã£o inline, atalho configurÃ¡vel e aÃ§Ã£o no painel |
| 0.1.11 | prÃ©via das linhas no "Save N items" (miniatura na linha; primeira versÃ£o com tooltip) |
| 0.1.28 | senhas: simulador de gerenciador de senha (`_ref/fake_pm.rs`), 13 cenÃ¡rios verificados, nomes genÃ©ricos no filtro (`is_ignored_app`) e o limite documentado (cÃ³pia sem janela nÃ£o tem dono identificÃ¡vel) |
| 0.1.27 | auditoria de colar/apagar/exportar: comandos de teste desligados em release, pasta de destino validada, o plano B por `curl` nÃ£o grava mais arquivo temporÃ¡rio e a limpeza cobre os trÃªs restos |
| 0.1.26 | auditoria de seguranÃ§a: chave fail-closed (sem CSPRNG/DPAPI o banco nÃ£o abre), OCR sem arquivo temporÃ¡rio, anti-SSRF na prÃ©via de links, CSP fixa e asset protocol desligado |
| 0.1.24 | atualizaÃ§Ã£o automÃ¡tica pelas releases do GitHub (`Settings â†’ Updates`): confere o SHA-256 publicado, troca o exe por rename (o que roda nunca Ã© sobrescrito), reabre passando o PID antigo, rollback se o novo nÃ£o subir; `deploy.bat` publica a release com `rayclip.exe` + `.sha256` + instalador |
| 0.1.23 | paridade com o Raycast no painel: reordenar fixados, editar conteÃºdo (`Ctrl+Shift+E`), copiar cor em HEX/RGB/HSL/HSV, apagar entradas recentes (5 min â€¦ 24 h) com confirmaÃ§Ã£o e grupos de data "This Year"/"Older" |
| 0.1.22 | idioma da interface trocÃ¡vel (`Settings â†’ Preferences â†’ Language`): inglÃªs (padrÃ£o) e portuguÃªs do Brasil, com ~270 textos traduzidos e fallback para o inglÃªs |
| 0.1.21 | opÃ§Ã£o "Also capture passwords & protected content" (desliga o filtro de conteÃºdo sigiloso) |
| 0.1.20 | captura por listener do Windows (sem perder cÃ³pia em rajada), atalhos registrados um a um, harness de comparaÃ§Ã£o com o Raycast |
| 0.1.19 | prÃ©via do link com capa de verdade (og:image + miniatura do YouTube, bloco de site quando nÃ£o hÃ¡ capa, re-tentativa de capa por execuÃ§Ã£o) |
| 0.1.18 | buscador de metadados confiÃ¡vel: plano B por `curl.exe`, oEmbed do YouTube, `fetch_v`, filtro de pÃ¡gina de bloqueio |
| 0.1.17 | apagar vÃ¡rias seleÃ§Ãµes com confirmaÃ§Ã£o (lote via comando `delete_entries`); aÃ§Ã£o "Delete N Entries" no painel |
| 0.1.16 | dedup mantendo o id e hash sÃ³ do conteÃºdo; busca ordenada por relevÃ¢ncia (texto antes de OCR, fixado, exato/prefixo, recÃªncia); 1Âº resultado sempre selecionado |
| 0.1.15 | prÃ©via e card grande com enquadramento correto (altura 100% resolvida em flex), cursor `grabbing` no arrasto |
| 0.1.14 | zoom sÃ³ depois de **clicar** na imagem, 25%â€“800%, wheel nÃ£o-passivo (nÃ£o rola mais a coluna), card grande no botÃ£o â¤¢ |
| 0.1.13 | zoom na imagem (scroll, arrasto) no painel e visualizador grande redimensionÃ¡vel (`EspaÃ§o`), reaproveitado no "Save N items" |
| 0.1.12 | prÃ©via do "Save N items" em **lugar fixo**: coluna Ã  direita + ampliaÃ§Ã£o estilo Quick Look (`EspaÃ§o`/duplo clique, setas, `Esc`) |
| 0.1.10 | **app elevado por padrÃ£o** (`requireAdministrator` no release + tarefa `RayclipElevated` sem UAC + rede de seguranÃ§a), colagem instantÃ¢nea (`SendInput` atÃ´mico, 0 ms de espera no caso comum, `AllowSetForegroundWindow`, trava de colagem), lista deixa de carregar imagem inteira (miniatura sob demanda + cache imutÃ¡vel), favicon do site por host em arquivo (Discord corrigido), capa de link em arquivo, `system_status` com cache de 30 s (125 ms â†’ 1 ms), seleÃ§Ã£o e rolagem preservadas ao reabrir |
| 0.1.8 | auditoria de riscos + performance do histÃ³rico com 1.457 itens: projeÃ§Ã£o magra (~34 MB â†’ 1,9 MB por listagem), `entry_text` sob demanda, recarga com debounce e sÃ³ com a janela visÃ­vel, crash de stack overflow corrigido, banco Ã  prova de apagÃ£o em leitura (modo degradado), backfill de OCR sequencial/retomÃ¡vel |

---

## 12A. Auditoria de riscos (v0.1.8)

### O que foi encontrado e corrigido

1. **Payload gigante em cada listagem.** `list_entries` mandava `html`/`rtf`
   (usados sÃ³ dentro do Rust) + atÃ© 30 MB de `text` por item: **34 MB / 1,4 s**
   por invocaÃ§Ã£o. Agora a lista manda no mÃ¡ximo **16 KB de texto por item**
   (1,9 MB / 100 ms no total) e o painel busca o texto integral sob demanda
   (`entry_text`), por seleÃ§Ã£o.
2. **Crash (stack overflow, `0xc00000fd`).** Uma substituiÃ§Ã£o automÃ¡tica virou
   `notify_changed` em recursÃ£o infinita quando a janela estava visÃ­vel â‡’ o app
   morria sozinho durante o backfill de OCR. Corrigido e verificado: sobrevive
   a minutos de indexaÃ§Ã£o.
3. **`IsWindowVisible` mentia.** O Tauri mapeia a janela da criaÃ§Ã£o (mesmo com
   `visible: false`), entÃ£o "estÃ¡ visÃ­vel?" respondia `true` sempre. O app agora
   rastreia a prÃ³pria visibilidade (`SHOWN`), o que tambÃ©m destrava o filtro do
   item 4.
4. **NotificaÃ§Ã£o de mudanÃ§a a cada cÃ³pia, mesmo escondido.** Copiar com a janela
   fechada recarregava 1 MB+ de lista Ã  toa (e, no estado anterior, recursava).
   EmissÃµes agora sÃ³ acontecem com a janela na tela; a UI junta os 2â€“3 eventos
   da mesma mudanÃ§a (novo item/OCR/link) numa Ãºnica recarga (debounce 140 ms).
5. **ApagÃ£o total por reaÃ§Ã£o**: se a leitura do banco falhasse (corrupÃ§Ã£o, vÃ­rus,
   disco), `read_all` devolvia lista vazia e o prÃ³ximo `save()` **apagaria todo
   o histÃ³rico**. Agora leitura com erro = modo **degradado**: `save()` sÃ³ grava
   as linhas conhecidas, nunca remove nada.
6. **OCR Ã© desnecessariamente repetido.** 702 imagens importadas sem texto eram
   re-indexadas a cada inicializaÃ§Ã£o: milhares de threads disputando 2 vagas e
   desistindo em 20 s (o Ã­ndice nunca terminava). Agora: tentativa falha Ã©
   marcada com texto vazio (nÃ£o re-tenta), e o backfill Ã© **uma thread
   sequencial** que pausa enquanto a janela estiver aberta â€” termina de vez.
7. **`open_url` executava comandos.** Usava `cmd /C start` com o conteÃºdo do
   clipboard; um texto contendo `&`, `|` ou `%VAR%` virava execuÃ§Ã£o. Agora sÃ³
   `http/https/mailto` via `ShellExecuteW`.
8. **Falhas de mutex envenenado** (panic numa thread segurando o lock) agora
   se recuperam (`into_inner`) em vez de travar o app para sempre.
9. **Temp de OCR (PNGs) limpos no inÃ­cio** â€” nÃ£o acumula lixo apÃ³s morte sÃºbita.

### Verificado e sem risco

- Nomes de arquivo no "Save asâ€¦": caracteres `\ / : * ? " < > |` e de controle
  sÃ£o trocados; nÃ£o hÃ¡ subida de diretÃ³rio (`..`).
- SQL sempre parametrizado (nenhum `format!` com valores em SQL).
- Sem `innerHTML`/`eval`/`dangerouslySetInnerHTML` no frontend; imagens e
  miniaturas sÃ³ pelo `rayclip.localhost` (BLOBs do banco).
- ConteÃºdo continua sÃ³ no banco cifrado; `media/` guarda apenas Ã­cones/capas.

### Performance do histÃ³rico real (1.457 entradas, 391 MB, debug build)

| Medida | antes | depois |
|---|---|---|
| invocaÃ§Ã£o `list_entries` | 1.436 ms | **101 ms** |
| JSON de resposta | 34.114 KB | **1.911 KB** |
| serializaÃ§Ã£o (Rust) | 583 ms | **36 ms** |
| filtro de busca na UI | â€” | **2,1 ms** |
| texto enviado/entrada | atÃ© 13,6 M chars | â‰¤ 16 KB (integral sob demanda) |
| RSS do processo | 95 MB | 91 MB |

A lista continua com os campos que a UI pinta (tÃ­tulo, prÃ©via curta, OCR,
link, origem, tamanho); o que era gigante (`html`, `rtf`, `text` completo)
ficou fora do IPC.

---

## 12. Testes principais (resumo do README)

Captura de 7 tipos de conteÃºdo; OCR com busca por texto dentro da imagem e
persistÃªncia; busca vazia; hover no submenu entrega formato certo no diÃ¡logo;
troca de app â†’ janela escondida em ~7â€“10 ms; bandeja e instÃ¢ncia Ãºnica; tarefa
agendada elevada; importaÃ§Ã£o de 1.381 itens em 10,6 s; banco sem conteÃºdo
legÃ­vel em disco; clique seleciona / duplo clique cola; `Backspace` na busca nÃ£o
apaga nada.

Tabela completa de mais de 30 testes com resultados: ver `README.md`.
### 8.59 A barra de tÃ­tulo "do Windows 7" que aparecia em uns PCs (v0.1.45)

Sintoma: em mÃ¡quinas de amigos e na VM, Ã s vezes aparecia a barra de tÃ­tulo
clÃ¡ssica (aquela dos botÃµes quadradinhos) sobre a interface, e ela **piscava** ao
mover a janela ou clicar em algo. NÃ£o acontecia neste PC.

#### Por que aparecia: o estilo sempre teve `WS_CAPTION`

O `tao` 0.37.3 monta o estilo de **toda** janela com
`WS_CAPTION | WS_CLIPSIBLINGS | WS_SYSMENU` (`window_state.rs`,
`to_window_styles()`) e sÃ³ tira o `WS_CAPTION` na variante usada para **medir**
(`to_adjusted_window_styles()`, que alimenta `AdjustWindowRectEx`). Ou seja: a
janela Ã© criada com o estilo de uma janela **com** barra de tÃ­tulo e sem moldura
apenas no `WM_NCCALCSIZE` (o tao devolve 0, entÃ£o o cliente ocupa tudo).

Medido neste PC, na janela em execuÃ§Ã£o:

```
style=0x14cf0000  caption=True  thickframe=True  sysmenu=True
janela=(900, 660) cliente=(900, 660)
```

Com o cliente ocupando a janela inteira, quem fazia a barra nÃ£o existir era
**sÃ³** o DWM: `DWMWA_NCRENDERING_POLICY = DWMNCRP_DISABLED`.

#### O furo: a polÃ­tica era pedida **uma vez**

O pedido era feito no `setup`, com `let _ = DwmSetWindowAttribute(...)` â€” o
`HRESULT` era descartado. A documentaÃ§Ã£o diz que, quando a composiÃ§Ã£o nÃ£o estÃ¡
ativa, a chamada devolve `DWM_E_COMPOSITIONDISABLED`: o pedido Ã© **ignorado e
ninguÃ©m tenta de novo**. AÃ­ o tema clÃ¡ssico Ã© quem desenha a Ã¡rea nÃ£o-cliente â€”
a barra "do Windows 7" â€” e ela Ã© repintada em toda ativaÃ§Ã£o/movimento: o pisca.

Isso explica "Ã s vezes sim, Ã s vezes nÃ£o": depende de o DWM jÃ¡ estar compondo no
instante em que o app abriu (autostart no logon, mÃ¡quina sem GPU, VM, sessÃ£o
RDP). Neste PC ele estÃ¡ pronto antes do app â€” por isso nunca apareceu aqui.

#### O que **nÃ£o** funcionou: tirar `WS_CAPTION` do estilo

Ã‰ a soluÃ§Ã£o "de manual" (remover o bit e complementar com `WM_NCCALCSIZE`), e foi
o primeiro caminho. Medido: com o bit fora (`0x140f0000`), `WM_NCHITTEST`
continua respondendo `HTBOTTOMRIGHT` (17) no canto... mas **arrastar a borda
deixa de redimensionar**. Com o estilo original, a mesma mediÃ§Ã£o cresce a janela
de `960x720` para `1040x720`; sem o bit, nada acontece. Quem oferece a alÃ§a de
resize neste app Ã© a moldura do sistema â€” tirÃ¡-la quebra o recurso.

#### O que ficou: `WM_NCPAINT -> 0` + reafirmaÃ§Ã£o do DWM

Duas camadas, nenhuma delas mexendo no estilo:

1. **Subclasse da janela** (`SetWindowSubclass`, comctl32) respondendo `0` a
   `WM_NCPAINT`. Ã‰ o que a Microsoft documenta: numa janela **sem** composiÃ§Ã£o,
   Ã© o `DefWindowProc` de `WM_NCPAINT` que pinta a barra; responder 0 remove
   moldura e itens de legenda. Com isso, nem o tema clÃ¡ssico pinta nada.
2. **ReafirmaÃ§Ã£o da polÃ­tica do DWM** em `WM_DWMCOMPOSITIONCHANGED`,
   `WM_THEMECHANGED` e `WM_STYLECHANGED` (por `PostMessage`, para nÃ£o reentrar no
   prÃ³prio callback), mais uma vez a cada `show_window` â€” porque `show()` e
   `set_always_on_top()` fazem o tao reaplicar os estilos da janela.

#### MediÃ§Ãµes (`_ref/teste_moldura.py`, build de depuraÃ§Ã£o)

| # | O que | Resultado |
|---|---|---|
| 1 | `DWMWA_NCRENDERING_ENABLED` ao abrir | `False` (hr `0x00000000`) |
| 2 | depois de esconder/mostrar | `False` (a polÃ­tica sobrevive ao reaplicar estilos) |
| 3 | sabotagem: forÃ§ar `DWMNCRP_ENABLED` e mandar `WM_THEMECHANGED` | forÃ§ado=`True` â†’ depois=`False` (a subclasse estÃ¡ viva e reafirma) |
| 4 | arrastar a borda direita | `960x720` â†’ `1040x720` (resize intacto) |

A sabotagem do item 3 Ã© a prova que importa: ela reproduz o estado de falha (DWM
voltando a desenhar o NC) e mostra que a subclasse o desfaz sozinha.

**LatÃªncia de abrir** (do key DOWN atÃ© `IsWindowVisible`, 6 amostras):
antes `3,8 / 3,9 / 3,9 / 4,4 / 4,5 / 4,9 ms` (mediana 4,4); depois
`3,8 / 4,1 / 4,4 / 4,7 / 4,8 / 5,0 ms` (mediana 4,7). As faixas se sobrepÃµem â€”
o custo do `sem_moldura` no `show_window` (uma chamada ao DWM e um `Atomic`
quando a subclasse jÃ¡ existe) estÃ¡ dentro do ruÃ­do da mediÃ§Ã£o. Fica registrado,
sem afirmar ganho nem perda.

**Print do topo da janela**: cantos arredondados, nenhuma faixa nativa, nenhuma
linha de moldura sobrando.

`cargo test --lib` 61/61 Â· `cargo clippy --all-targets` 0 avisos Â· `npx tsc
--noEmit` 0.

### 8.60 A faixa de tÃ­tulo **presa**: o passo que faltava (v0.1.46)

O usuÃ¡rio relatou o mesmo sintoma da Â§8.59 pela outra ponta: na VM, ao
**maximizar e restaurar** a janela, a barra de tÃ­tulo nativa **desaparecia** â€”
ou seja, ela existia antes e o maximizar/restaurar Ã© que a apagava. Isso inverteu
a leitura do problema: nÃ£o era um tema desenhando sempre, era uma faixa pintada
**uma vez** e ninguÃ©m recalculando depois.

#### A causa, medida numa janela de brinquedo

`_ref/teste_faixa_presa.py` cria uma janela com o **mesmo** estilo que o tao usa
(`WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_VISIBLE`) e mede a diferenÃ§a entre
a janela e a Ã¡rea cliente â€” que Ã© exatamente a altura da faixa do tÃ­tulo:

| Passo | Faixa no topo |
|---|---|
| 1. criada com `WS_CAPTION` | **39 px** |
| 2. trocada para "sem moldura" (`WM_NCCALCSIZE` â†’ 0) **sem** forÃ§ar recÃ¡lculo | **39 px** (presa) |
| 3. depois de `SetWindowPos(..., SWP_FRAMECHANGED)` | **0 px** |

O passo 2 Ã© o bug inteiro: mudar o comportamento do `WM_NCCALCSIZE` **nÃ£o**
recalcula nada. A Ã¡rea nÃ£o-cliente sÃ³ Ã© recalculada quando alguÃ©m pede â€” e no
app quem pedia era o **maximizar/restaurar** do usuÃ¡rio (o `tao` reaplica estilos
com `SWP_FRAMECHANGED`, `window_state.rs`). Por isso a barra sumia justamente ali.

E por que a faixa chegou a ser pintada? Porque o `WM_NCCALCSIZE` que o Windows
manda **durante** o `CreateWindowExW` pode chegar antes de o estado do `tao`
estar pronto para aquela janela; nessa hora o `DefWindowProc` responde com a
geometria clÃ¡ssica (com faixa), e o DWM/tema pinta. Depois disso, silÃªncio.

#### O que mudou

`win32.rs` ganhou `reagir_moldura(hwnd)`: um `SetWindowPos` com
`SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER |
SWP_NOACTIVATE`. Ã‰ o mesmo pedido de recÃ¡lculo que o maximizar/restaurar fazia â€”
sÃ³ que automÃ¡tico, e sem mexer no tamanho nem no foco.

Ele roda em trÃªs momentos:

1. dentro de `sem_moldura`, que Ã© chamado no `setup` **e** a cada `show_window`
   (depois de `show()`/`set_always_on_top()`, que reaplicam estilos);
2. em `WM_NCACTIVATE`, **depois** de deixar o `tao` fazer o trabalho dele (foco,
   `MARKER_ACTIVATE`) â€” ativaÃ§Ã£o Ã© quando o `DefWindowProc` repinta a moldura;
3. na reafirmaÃ§Ã£o pedida por `WM_STYLECHANGED`, `WM_DWMCOMPOSITIONCHANGED` e
   `WM_THEMECHANGED`.

Para nÃ£o virar enxurrada (ativaÃ§Ã£o acontece a cada abrir, colar, clicar), existe
`REAFIRMA_PENDENTE: AtomicBool` + `pede_reafirmar()`: no mÃ¡ximo **uma**
reafirmaÃ§Ã£o enfileirada por vez.

#### Medido na janela real (build de depuraÃ§Ã£o)

| Momento | janela âˆ’ cliente (topo, direita) |
|---|---|
| aberta | `(0, 0)` |
| depois de esconder/mostrar | `(0, 0)` |
| depois de um `WM_NCACTIVATE` | `(0, 0)` |

`DWMWA_NCRENDERING_ENABLED` continua `False`, e arrastar a borda continua
redimensionando (a alÃ§a do sistema nÃ£o foi tocada).

**LatÃªncia de abrir**: nÃ£o remedida nesta rodada â€” o passo novo Ã© um
`SetWindowPos` de tamanho zero, o mesmo tipo de chamada que o `show()` jÃ¡ faz, e
a mediÃ§Ã£o da v0.1.45 (`_ref/latencia_abrir.py`, mediana 4,7 ms) continua valendo
como referÃªncia.

### 8.61 Cor de fundo e transparÃªncia escolhidas pelo usuÃ¡rio (v0.1.46)

PreferÃªncias â†’ AparÃªncia ganhou dois controles:

- **Cor do fundo**: oito chips (mais o chip listrado "PadrÃ£o do tema") e um campo
  `#RRGGBB`. NÃ£o Ã© `<input type="color">` de propÃ³sito: ele abre o seletor
  nativo do Windows, a janela perde o foco e **se esconde** (Ã© o comportamento
  normal do app).
- **TransparÃªncia do fundo**: slider de 0% a 65%, em passos de 5. O piso de 65%
  Ã© o `clamp` do Rust (0.35 de opacidade) â€” abaixo disso o app fica ilegÃ­vel e
  nÃ£o haveria caminho de volta pela interface.

#### Como chega na tela

`applyTheme` â†’ `aplicarFundo` grava `--window-bg` (a janela) e `--page-bg` (a
pÃ¡gina de PreferÃªncias e as listas) **inline** no `<html>`. Inline vence as
regras de tema e de translucidez, e as duas propriedades sÃ£o **removidas antes**
de qualquer leitura e quando o usuÃ¡rio volta ao padrÃ£o â€” senÃ£o a cor ficaria
congelada depois de trocar de tema.

`--page-bg` Ã© token novo (`:root { --page-bg: var(--panel) }`). Os diÃ¡logos
(confirmar, salvar N itens) continuam em `--panel` **opaco** de propÃ³sito:
texto sobre fundo vazado Ã© ilegÃ­vel.

#### MediÃ§Ãµes (`_ref/teste_fundo.py`, build de depuraÃ§Ã£o)

| AÃ§Ã£o | `--window-bg` / `--page-bg` |
|---|---|
| estado inicial | `#0a0a0c` / `#0a0a0c` |
| `bgColor: #1b1016`, `bgOpacity: 0.65` | `rgb(27 16 22 / 0.65)` / `rgb(10 10 12 / 0.73)` |
| cor invÃ¡lida (`red; url(x)`) + `0.1` | `rgb(10 10 12 / 0.35)` / `rgb(10 10 12 / 0.43)` |
| volta ao padrÃ£o | `#0a0a0c` / `#0a0a0c` |

Na interface: `1` chip "PadrÃ£o do tema", `1` slider (`max=65`, rÃ³tulo em pt-BR),
clique no chip `#1b1016` gravou `bgColor` no disco; slider em `35` gravou
`bgOpacity: 0.65` e pintou `rgb(27 16 22 / 0.65)`. Print conferido: os dois
controles ficam alinhados Ã  direita, como as demais linhas.

`cargo test --lib` **62/62** (novo: `fundo_personalizado_e_saneado`) Â·
`cargo clippy --all-targets` 0 Â· `npx tsc --noEmit` 0.

### 8.62 Mexer nas configuraÃ§Ãµes travava o app (v0.1.47)

Sintoma do usuÃ¡rio: "mudar a transparÃªncia ou mexer nas configs faz ele quebrar e
travar".

#### A conta: 1,1 s por gravaÃ§Ã£o

`save_settings` chamava `apply_settings`, que fazia **tudo** a cada gravaÃ§Ã£o:
registrar os atalhos globais de novo, `schtasks` (autostart) e `reg` (ler e
escrever o `DisabledHotkeys` do Win+V). Cada um desses **abre um processo**.

Medido com `_ref/teste_custo_config.py` (ida e volta do IPC, build de depuraÃ§Ã£o):

| MudanÃ§a | Antes | Depois |
|---|---|---|
| opacidade, 20 gravaÃ§Ãµes | 1119â€“1253 ms cada (**23,1 s**) | 3,3â€“11,1 ms (**0,10 s**) |
| cor de fundo, 12 | 1125â€“1233 ms (14,0 s) | 2,6â€“7,1 ms (0,05 s) |
| idioma, 6 | 1148â€“1218 ms (7,0 s) | 2,9â€“58,5 ms (0,14 s) |
| atalho global, 4 | 1116â€“1139 ms (4,5 s) | 4,4â€“5,0 ms (0,02 s) |

Um slider dispara `onChange` a cada passo do mouse: com 1,1 s por chamada, a
fila crescia sem parar e a janela parecia congelada (o Windows atÃ© marca "nÃ£o
estÃ¡ respondendo").

#### O que mudou

1. **Backend aplica sÃ³ o que mudou** (`apply_settings(app, antes, cfg)`): atalhos
   sÃ³ se `show_hotkey`/`paste_hotkey` mudaram; `schtasks` sÃ³ com
   `launch_at_login`; `reg` sÃ³ com `replace_win_v`; limite/retenÃ§Ã£o sÃ³ com
   `max_entries`/`retention_days`; backdrop sÃ³ com `translucent`. `antes` Ã© o
   estado que estava valendo (`None` na abertura, que aplica tudo).
2. **Frontend grava com debounce de 220 ms** (`SettingsPage`): o `setCfg` local
   pinta na hora, mas o `save_settings` sai uma vez sÃ³, 220 ms depois do Ãºltimo
   movimento. `system_status` (mais 3 processos) sÃ³ Ã© relido quando a mudanÃ§a
   mexe em algo do Windows.
3. **Log de tempo**: `settings saved in N ms` â€” acima de ~100 ms Ã© sinal de que
   algum passo caro voltou a rodar sem necessidade.

### 8.63 O translÃºcido "bem fraquinho": dois vÃ©us somados (v0.1.47)

#### O defeito

O app pedia o desfoque **duas vezes para o mesmo efeito**:
`DWMWA_SYSTEMBACKDROP_TYPE = Mica` **e** o `SetWindowCompositionAttribute`
legado com um vÃ©u de 33% de opacidade. Os dois se somam, e o CSS ainda punha
72% por cima:

```
1 - (1 - 0,72) Ã— (1 - 0,33) = 0,81  ->  sobravam ~19% do desfoque
```

AlÃ©m disso o Mica **nÃ£o** desfoca o que estÃ¡ atrÃ¡s: ele amostra o **papel de
parede**. Com o navegador atrÃ¡s da janela o efeito simplesmente nÃ£o aparece.

#### O que ficou

Um mecanismo sÃ³: `DwmExtendFrameIntoClientArea(-1)` + `DWMWA_SYSTEMBACKDROP_TYPE
= 3` (`DWMSBT_TRANSIENTWINDOW`, o **acrÃ­lico**, que desfoca o que estÃ¡ de fato
debocho da janela) e **nenhum** vÃ©u extra â€” a cor e a transparÃªncia vÃªm do CSS,
que Ã© o que o usuÃ¡rio controla. O caminho legado ficou sÃ³ como plano B para
build do Windows 11 que nÃ£o aceite o atributo.

O padrÃ£o da opacidade passou a **0,55** (era 1,0) e o `schema` foi para **2**:
quem jÃ¡ tinha `bgOpacity: 1` salvo ficaria preso no sÃ³lido e nÃ£o veria efeito
nenhum.

#### MediÃ§Ãµes

**TransferÃªncia com um fundo branco atrÃ¡s** (`_ref/teste_translucido.py`,
luminÃ¢ncia mÃ©dia de uma faixa; DWM `DWMWA_SYSTEMBACKDROP_TYPE = 3`):

| OpÃ§Ã£o | LuminÃ¢ncia |
|---|---|
| sÃ³lido (1,00) | **23,6** |
| padrÃ£o (0,55) | **51,4** |
| mÃ¡ximo (0,35) | **63,7** |

O degrau de 0 â†’ 0,55 vale **+27,8** de luminÃ¢ncia: o efeito existe e Ã© grande â€”
antes, o "1,00" do controle ainda caÃ­a no 0,55 do tema e a escala nÃ£o fazia
sentido no fim.

**Desfoca ou sÃ³ fica transparente?** (`_ref/teste_blur_padrao.py`: fundo de
listras pretas/brancas de 10 px atrÃ¡s da janela, interface escondida para a
captura ser sÃ³ o vidro; desvio-padrÃ£o mede se as listras aparecem):

| Mecanismo | MÃ©dia | Desvio | Veredito |
|---|---|---|---|
| acrÃ­lico do DWM (o que ficou) | 63,0 | **3,4** | listras somem: desfoca |
| acrÃ­lico legado (`ACCENT_ENABLE_ACRYLICBLURBEHIND`) | 23,6 | **30,4** | listras aparecem: sÃ³ transparÃªncia |

Esse Ã© o motivo de o caminho legado nÃ£o ser o principal: ele deixa a janela
vazar o que estÃ¡ atrÃ¡s sem desfocar nada (e com vÃ©u escuro de 33% foi o que
originou o "fraquinho").

`cargo test --lib` **62/62** Â· `cargo clippy --all-targets` 0 Â· `npx tsc --noEmit` 0.

### 8.58 Filtro "Somente vÃ­deos" e a prÃ©via duplicada do vÃ­deo (v0.1.44)

Dois ajustes que o usuÃ¡rio pediu depois de abrir um `.mp4` no app.

#### 1. Faltava um tipo "vÃ­deos" no filtro

A lista de tipos tinha texto, imagem, arquivos, links, e-mails e cores. VÃ­deo
caÃ­a dentro de **Arquivos**, junto com pdf, zip e afins â€” quem quer achar um
vÃ­deo tinha de varrer tudo.

Agora existe **Somente vÃ­deos** (`FilterId = "video"`), logo depois de
*Somente imagens*: `matches_filter` passou a ter `"video" => e.kind == "video"`
e o Ã­cone novo `VideoIcon` (moldura com o triÃ¢ngulo de play) aparece tambÃ©m na
lista, no lugar do arquivo genÃ©rico.

**Arquivos continua incluindo vÃ­deo de propÃ³sito**: Ã© o filtro "tudo que Ã©
arquivo", e tirar o vÃ­deo de lÃ¡ quebraria quem usa "Somente arquivos" para ver
o que baixou. O filtro novo Ã© **adicional**.

Medido com o dropdown de verdade (`_ref/teste_filtro_video.py`): o menu lista 8
opÃ§Ãµes (`Todos os tipos â€¦ Somente cores`), e escolher *Somente vÃ­deos* deixa
exatamente os dois `.mp4` da base, com o rÃ³tulo do botÃ£o em pt-BR.

#### 2. O vÃ­deo aparecia duas vezes

O painel desenhava a miniatura solta (bloco `entry.hasThumb`) **e** o
`<video>` cujo `poster` Ã© a mesma miniatura. Resultado: aquele quadro parado em
cima e o player logo abaixo â€” exatamente o que o print do usuÃ¡rio mostrou.

CorreÃ§Ã£o: a miniatura genÃ©rica Ã© pulada quando `temMidia` Ã© verdadeiro (prefixo
`!temMidia` na condiÃ§Ã£o). O `poster` do player jÃ¡ pinta o primeiro quadro, entÃ£o
nada de informaÃ§Ã£o se perde.

Medido: `.details .preview` com mÃ­dia dentro â†’ **1** (`preview preview-media`),
`<img>` solta â†’ **0**, `<video>` â†’ 1, altura 260 px. O cartÃ£o de arquivo que
aparece abaixo do player (Ã­cone, nome, tamanho) Ã© **informaÃ§Ã£o**, nÃ£o prÃ©via.

`cargo test --lib` 61/61 Â· `cargo clippy --all-targets` 0 avisos Â· `npx tsc
--noEmit` 0.

### 8.57 GIF de link que nÃ£o carregava: teto que truncava e site atrÃ¡s do Cloudflare (v0.1.43)

O usuÃ¡rio mandou um print: um link do **klipy.com** abria o cartÃ£o sem prÃ©via.
Investigando, eram **trÃªs** defeitos diferentes no mesmo caminho.

#### 1. A capa era gravada pela metade (o "GIF quebrado")

O download da capa de pÃ¡gina usava `http_get(&img_url, 900_000)` e o `read_to_end`
**truncava em silÃªncio**: um GIF de 2 MB virava 900 KB de arquivo pela metade,
guardado como se estivesse bom. O navegador mostrava um GIF parado, um quadro
solto ou nada â€” dependendo de onde o corte caiu. Como GIF de Klipy/Tenor tem
2â€“20 MB, "alguns" GIFs quebravam e outros nÃ£o: era o tamanho.

CorreÃ§Ã£o: teto prÃ³prio `CAPA_MAX` (12 MB), download inteiro e, se bater no teto,
a capa Ã© **recusada** â€” meia imagem Ã© pior que imagem nenhuma. Medido com um
GIF de 2.792.189 B: arquivo no disco com exatamente 2.792.189 B e 370x208 na
tela (`_ref/teste_gif_grande.py` â†’ `RESULTADO: OK`).

#### 2. PÃ¡gina do Giphy entrega o logo para quem nÃ£o Ã© navegador

`giphy.com/gifs/<slug>-<ID>` foi testado com UA e cabeÃ§alhos de navegaÃ§Ã£o:
`og:image` = `https://giphy.com/static/img/giphy-be-animated-logo.gif`, o logo
de 517x517 da marca â€” nunca o Post. A URL direta, porÃ©m, responde 200
`image/gif` sem chave: `media.giphy.com/media/<ID>/giphy.gif`.

CorreÃ§Ã£o: `giphy_direto()` monta essa URL a partir do id no fim do slug (cobre
`/gifs/`, `/embed/` e id sozinho) e entra como **primeira** candidata. Testes
`pagina_do_giphy_vira_url_direta`.

#### 3. klipy.com responde 403 "Just a momentâ€¦" (Cloudflare)

Medido: `curl` com UA do Chrome 131 + `Accept`/`Accept-Language`/`Sec-Fetch-*`
â†’ **403**, tÃ­tulo `Just a momentâ€¦`, `challenge-platform` no corpo. O HTML nem
tem `og:image`: a pÃ¡gina Ã© montada no cliente. Nenhum cliente Rust passa; sÃ³ um
Chromium de verdade. Foi por isso que quem integra Klipy (Fluxer, Stoat/Revolt)
adotou a API deles por slug â€” que exige chave (`docs.klipy.com`, 100 req/h em
modo de teste).

Escolha do usuÃ¡rio: **navegador escondido, sÃ³ sob demanda**.

- `src-tauri/src/webmeta.rs`: cria uma janela WebView2 **invisÃ­vel**
  (`visible(false)`, sem taskbar, sem moldura), injeta um script que lÃª
  `og:video`/`og:image` (e, em pÃ¡gina montada no cliente, o maior `<img>`
  gif/webp e o primeiro `<video>`) e devolve as URLs navegando para
  `http://rayclip.localhost/webmeta/<base64url>`. A volta Ã© por navegaÃ§Ã£o porque
  a pÃ¡gina Ã© de **outro domÃ­nio**: `fetch` morre no CORS e o IPC do Tauri nÃ£o Ã©
  injetado em origem remota.
- **SÃ³ quando o link estÃ¡ aberto**: `DetailsPane` chama `link_web_meta` com
  espera de 700 ms (passar pelas linhas com as setas nÃ£o dispara nada), uma vez
  por entrada por sessÃ£o, e o Rust recusa se a entrada jÃ¡ tem capa, se uma
  janela estÃ¡ aberta, ou se **Offline & private** estÃ¡ ligado. Nada em segundo
  plano.
- Capa em **vÃ­deo**: pÃ¡gina de GIF entrega o loop em `mp4`/`webm`. `og:video`
  passou a ser candidato (antes do gif quando a pÃ¡gina Ã© animada), o cartÃ£o toca
  `<video autoplay muted loop playsinline>` e a rota `/cover/<hash>` serve
  `video/mp4`/`video/webm` (o sniff agora reconhece `ftyp` e `RIFFâ€¦WEBM`). Ã‰ o
  mesmo que o Discord faz: um mp4 de 1,5 MB no lugar de 20 MB de GIF.

**Duas armadilhas medidas:**

1. Criar um WebView2 **fora da thread principal** devolve
   `HRESULT(0x8007139F)` (`ERROR_INVALID_STATE`) e nenhuma janela nasce. A
   criaÃ§Ã£o foi para `app.run_on_main_thread`, com o resultado devolvido por
   canal; a espera continua na thread de trabalho.
2. `additional_browser_args` **diferente** entre a primeira e a segunda janela
   quebra do mesmo jeito (tauri#11144) â€” e o app tem argumentos extras quando
   `RAYCLIP_CDP` estÃ¡ ligado. `args_webview2()` guarda os argumentos em vigor e a
   janela escondida repete os mesmos. Medido: 4 variantes de janela falhavam
   antes, 2 funcionam depois.

#### MediÃ§Ãµes

| Caso | Resultado |
|---|---|
| GIF de 2,7 MB por pÃ¡gina do Giphy | 2.792.189 B no disco, 370x208 na tela |
| `klipy.com/gifs/prison-29` (debug, sem CDP) | capa de vÃ­deo em ~3,0 s |
| `klipy.com/gifs/lamar-chop` (debug, sem CDP) | 2 candidatas â†’ capa de vÃ­deo em 2,7 s |
| Instalado 0.1.43, **sem CDP**, navegando com as setas | `webmeta: capa de â€¦ (video)` |

`cargo test --lib` â†’ **61/61** (2 novos: `pagina_do_giphy_vira_url_direta`,
`capa_de_video_e_reconhecida`). `cargo clippy --all-targets` â†’ 0 avisos.
`npx tsc --noEmit` â†’ 0.

#### Log no build de release (`RAYCLIP_LOG`)

Diagnosticar isso no build otimizado era impossÃ­vel: `log()` sai do binÃ¡rio em
release (`cfg!(debug_assertions)`), e foi justamente no instalado que o sintoma
apareceu. Agora `RAYCLIP_LOG=1` liga o log **nesta execuÃ§Ã£o** (mesmo padrÃ£o do
`RAYCLIP_CDP`, nada muda por padrÃ£o): sem a variÃ¡vel, o release continua mudo.

### 8.56 EspaÃ§o com a prÃ©via aberta, hover desligado, vÃ­deo e GIF de link (v0.1.41)

Quatro pedidos que vieram do uso.

#### 1. Com a prÃ©via (Quick Look) na tela, a busca nÃ£o digita mais

Era o campo de busca que continuava com o foco por baixo da imagem: as letras
(em especial o **EspaÃ§o**) entravam no filtro, e a lista mudava atrÃ¡s da prÃ©via.
Duas travas juntas:

- `NavBar` recebe `locked` e o `<input>` fica `readOnly` enquanto a prÃ©via estÃ¡
  aberta (corta a digitaÃ§Ã£o, sem perder o texto que jÃ¡ estava lÃ¡);
- ao abrir (`EspaÃ§o`, `â¤¢` ou clique no painel) o app faz `inputRef.blur()`.

O `EspaÃ§o`/`Esc` continuam fechando a prÃ©via: o handler do `ImageViewer` jÃ¡ roda
em fase de captura com `stopImmediatePropagation`, entÃ£o nÃ£o chega ao app.
Medido: com a prÃ©via aberta, `a b c` nÃ£o altera o filtro ('' e `readOnly=true`) e
`EspaÃ§o` fecha.

#### 2. "Preview on hover" passou a nascer desligado

PadrÃ£o trocado para `false` e, para quem jÃ¡ tem `settings.json` gravado, uma
migraÃ§Ã£o de esquema desliga **uma vez** (`schema: 1`); depois disso o valor salvo
manda â€” quem gosta liga nas PreferÃªncias e fica ligado.

Motivo de existir `schema`: com `#[serde(default)]`, mudar o `Default` do struct
nÃ£o muda o arquivo de quem jÃ¡ instalou. Medido: mover o mouse por trÃªs linhas
diferentes nÃ£o muda mais a linha selecionada.

#### 3. VÃ­deo (e Ã¡udio) toca dentro do app

- **Rota `rayclip://video/<id>`** no protocolo prÃ³prio, com **Range**: o
  elemento de mÃ­dia do Chromium pede pedaÃ§os (`bytes=0-`, `bytes=1000-`, sufixo
  `bytes=-N`) para tocar, buscar posiÃ§Ã£o e saber a duraÃ§Ã£o. `resposta_midia()`
  responde `206` + `Content-Range`; sem `Range` devolve o comeÃ§o como parcial
  (arquivo grande nÃ£o vira 300 MB de memÃ³ria). Range impossÃ­vel â†’ `416` com o
  tamanho real; extensÃ£o que nÃ£o Ã© mÃ­dia â†’ `415`.
- **O caminho vem do banco**, nunca da URL: a rota sÃ³ serve o `paths[0]` da
  entrada pedida, entÃ£o a interface nÃ£o ganha acesso a arquivo nenhum do disco.
- **Volume**: `muted` de propÃ³sito â€” abrir uma entrada nÃ£o Ã© pedido para tocar
  som; a barra do player tem o botÃ£o de volume, com a dica "Muted by default".
- `preload="metadata"` + poster da miniatura: mostra o primeiro quadro e a
  duraÃ§Ã£o sem baixar o arquivo todo.
- CSP ganhou `media-src 'self' blob: http://rayclip.localhost` (sem isso o
  `<video>` cai no `default-src` e nÃ£o carrega nada).

Medido com um `.mp4` de 240x480, 6,62 s: player presente, `muted=true`,
`currentTime` avanÃ§ou para 1,15 s tocando de verdade.

#### 4. Link que **Ã©** um GIF aparece animado (tipo Discord)

Antes, link direto de mÃ­dia (`https://media.giphy.com/....gif`) caÃ­a no ramo
"nÃ£o Ã© HTML" do `linkmeta` e saÃ­a sÃ³ com host + favicon. Agora:

- `extensao_de_midia()` reconhece `.gif`/`.webp`/`.png`/`.jpg`/`.avif` (e
  `.mp4`/`.webm`/`.mov`, ainda sem player remoto) na URL;
- o `Content-Type` confirma e os bytes sÃ£o baixados com o mesmo cliente
  anti-SSRF (teto de **8 MB**, `MIDIA_MAX`);
- os bytes vÃ£o **crus** para `media/covers/<hash>` e sÃ£o servidos por
  `rayclip://cover/<hash>` â€” Ã© por nÃ£o reencodar que o GIF continua animado;
- capas de `og:image` passam pelo mesmo `guarda_capa()`, entÃ£o GIF de pÃ¡gina
  tambÃ©m anima.

Medido: link do giphy â†’ capa de 715.492 B, magic `GIF8`, 480x270 na tela.

#### Testes

`cargo test --lib` â†’ **59/59** (6 novos: mime por extensÃ£o, range normal,
sufixo, sem range, 416, 415; mais `extensao_de_midia`). `cargo clippy
--all-targets` â†’ 0 avisos. E2E `_ref/teste_midia.py` no build **instalado**
0.1.41 â†’ `RESULTADO: OK`.

#### De quebra: o app nÃ£o subia

Durante os testes o app passou a "achar" que jÃ¡ havia outra instÃ¢ncia e morria
sem janela. Causa: `CreateMutexW` **sÃ³ seta** o Ãºltimo erro quando o mutex jÃ¡
existe; quando cria um novo, o erro anterior continua lÃ¡ â€” e `create_dir_all`
de uma pasta existente deixa `ERROR_ALREADY_EXISTS` (183). `already_running()`
agora faz `SetLastError(0)` antes. Sem isso, a gravaÃ§Ã£o de configuraÃ§Ã£o (nova,
por causa do `schema`) podia fazer o app nÃ£o abrir.

### 8.54 Colar vÃ¡rios arquivos de uma vez (v0.1.40)

Multi-seleÃ§Ã£o jÃ¡ existia, mas sÃ³ para **texto**: `paste_many` copia um item,
cola, copia o prÃ³ximo, colaâ€¦ Em trÃªs arquivos isso vira trÃªs colagens, e o
clipboard termina com o Ãºltimo. NÃ£o Ã© o que o Explorer entende por "cole estes
trÃªs arquivos aqui".

Agora, quando **todas** as entradas marcadas tÃªm arquivo (`paths` no disco ou
imagem guardada no banco), o comando novo `paste_files` faz o que o Windows
espera: **uma** `CF_HDROP` com todos os caminhos e **uma** colagem.

| SeleÃ§Ã£o | Caminho usado |
| --- | --- |
| tudo arquivo/imagem | `paste_files` â€” uma `CF_HDROP`, uma colagem |
| misto, texto, link, cor | `paste_many` â€” em sequÃªncia, como antes |
| "Paste as plain text" | sempre `paste_many` (arquivo nÃ£o tem versÃ£o texto) |

O `FileList` do `clipboard-win` jÃ¡ era usado para colar **uma** entrada de
arquivo; era sÃ³ agregar. Imagem que sÃ³ existe no banco cifrado Ã© materializada
em `<dados>/drag/<id>.<ext>` pelo mesmo caminho do arrasto â€” daÃ­ a extraÃ§Ã£o do
`arquivos_da_entrada()`, agora usado pelo arrasto **e** pela colagem.

SequÃªncia de eventos: escreve a lista â†’ registra a sequÃªncia para o watcher nÃ£o
re-capturar nossa prÃ³pria escrita â†’ sobe as entradas para o topo (ordem da
seleÃ§Ã£o) â†’ esconde a janela (ou mantÃ©m, com `keep_open`) â†’ **uma** colagem sob
`PASTE_LOCK` â†’ evento `clipboard:multi-pasted`.

#### O defeito que a revisÃ£o pegou junto

`drag_files`/`paste_files` liam `entry.paths.first()`. Um item que representa
**trÃªs** arquivos (copiar trÃªs no Explorer cria um item sÃ³, `kind = "files"`)
arrastava e colava **um** dos trÃªs, em silÃªncio. Agora `arquivos_da_entrada()`
devolve todos os caminhos, e a colagem junta os de todas as entradas marcadas na
ordem da seleÃ§Ã£o.

#### MediÃ§Ã£o

- `_ref/teste_colar_arquivos.py`: trÃªs arquivos copiados separadamente (trÃªs
  itens do histÃ³rico) â†’ Ctrl+clique nos trÃªs â†’ `Enter` com o Explorer na frente
  â†’ **um** `paste_files n=3` no log, uma colagem, os trÃªs arquivos na pasta com
  bytes idÃªnticos. `RESULTADO: OK` no build instalado 0.1.40.
- Armadilha do harness que vale registrar: `Ctrl` apertado **antes** do primeiro
  clique vai para o app que tinha o foco (o Explorer), e o WebView recebe o
  clique com `ctrlKey=false` â€” a seleÃ§Ã£o Ã© substituÃ­da em vez de somada. O Ctrl
  tem que descer depois que o app jÃ¡ estÃ¡ em foco. E `data-selected` marca sÃ³ a
  linha primÃ¡ria: quem conta seleÃ§Ã£o mÃºltipla Ã© `data-multi`.
- `cargo test --lib`: **52/52**; `cargo clippy --all-targets`: **0 avisos**.

### 8.55 RevisÃ£o do cÃ³digo inteiro: quatro defeitos e o que ficou de fora

Passada de revisÃ£o sobre `src-tauri/src` e `src` (17 mil linhas).

1. **Atualizador podia pendurar para sempre.** O teste
   `update::tests::exe_que_nao_sobe_volta_para_o_antigo` ficou mais de 60 s
   "rodando" â€” o `CreateProcess` de um arquivo que nÃ£o Ã© PE Ã s vezes abre caixa
   de erro do Windows em vez de devolver erro, e o app esperava. Agora
   `parece_exe()` confere `MZ` + assinatura `PE\0\0` (2 bytes e 4 no offset
   0x3C) **antes** de lanÃ§ar; arquivo truncado ou em quarentena vira a mensagem
   "the downloaded file is not a valid program" e o rollback do `.old` acontece
   na hora. Era bug de verdade, escondido atrÃ¡s de um teste que travava.
2. **Entrada de vÃ¡rios arquivos entregava um sÃ³** (ver Â§8.54).
3. **CÃ³digo morto perigoso.** `strip_caption()` â€” o caminho `WS_POPUP` que
   **quebra** `WindowFromPoint` (todo clique escondia a janela) â€” continuava no
   arquivo com um comentÃ¡rio "nÃ£o usar". Foi apagado junto das constantes
   `WS_CAPTION`/`WS_THICKFRAME`/`WS_POPUP`/`WS_SYSMENU`; o escolhido,
   `strip_caption_sem_quebrar()` (DWM), ficou. SaÃ­ram tambÃ©m `cursor_point()` e
   `window_rect()` (diagnÃ³stico sem uso).
4. **Mensagens de erro em dois idiomas.** Strings de retorno iam direto ao toast
   (`"arquivo sumiu do disco"`) no meio de uma UI em inglÃªs. Padronizadas em
   inglÃªs, com o teste de caminho de rede acompanhando.

TambÃ©m: `matches_query`/`matched_only_in_ocr` sÃ³ existem para os testes â†’
`#[cfg(test)]`; quatro `return` finais viraram expressÃ£o de cauda; teste do
`Store` usa `..Default::default()`.

**O que ficou de fora, de propÃ³sito:** `lib.rs` tem ~3.800 linhas e mistura
comandos de colagem, de salvamento, de OCR, de link e a montagem da janela. A
divisÃ£o em mÃ³dulos Ã© mecÃ¢nica mas mexe em ~40 comandos; fazer isso junto com
funcionalidade nova aumenta o risco sem ganho visÃ­vel. Fica como tarefa prÃ³pria,
com o harness atual como rede de proteÃ§Ã£o.

### 8.53 Arrasto grande fechado, verificado e publicado (v0.1.39)

Fecho do ciclo do Â§8.50. A soluÃ§Ã£o que ficou **nÃ£o** Ã© OLE Ã  mÃ£o: Ã© o crate
`tauri-plugin-drag` (`@crabnebula/tauri-plugin-drag` no frontend +
`tauri-plugin-drag` no Rust, capability `drag:default`).

#### Como o arrasto escolhe o caminho

| Entrada | Caminho do arrasto |
| --- | --- |
| arquivo no disco (`paths` nÃ£o vazio) | **OLE/`CF_HDROP`** com o caminho original |
| texto que **Ã©** um caminho de arquivo | o arquivo (caminho), nÃ£o o texto |
| imagem/GIF que sÃ³ existe no banco cifrado | materializada uma vez em `<dados>/drag/<id>.<ext>` e arrastada por caminho |
| texto, link, cor | `DownloadURL` do Chromium + `text/plain` (`blob:`, nunca `data:`) |

DecisÃµes que custaram mediÃ§Ã£o e nÃ£o devem ser desfeitas:

- a linha que Ã© **arquivo** nÃ£o recebe o `draggable` do Chromium: dois arrastos
  ao mesmo tempo (o do navegador e o do sistema) travavam a janela;
- o gesto do sistema comeÃ§a no `pointermove` com limiar de **4 px** (clique que
  treme continua clique) e Ã© decidido pelo **tipo da entrada**, de forma
  sÃ­ncrona â€” depender de o caminho jÃ¡ ter vindo no hover fazia o gesto rÃ¡pido
  cair no caminho do Chromium, que Ã© o que falha acima de ~3 MB;
- caminho de rede (`\\servidor\...`) Ã© recusado: Ã© o bug aberto drag-rs #72 e
  derruba o processo;
- `_arrastando`/`ARRASTANDO` impedem a janela de esconder e a lista de
  re-renderizar durante o gesto, com rede de seguranÃ§a de 60 s (`fim()`), senÃ£o a
  janela pararia de esconder para sempre.

#### MediÃ§Ãµes desta mÃ¡quina (24/11, v0.1.39)

- `.exe` de **25.752.442 B** arrastado para uma pasta do Explorer: arquivo criado
  com nome e extensÃ£o certos, **25.752.442 B** (`_ref/teste_arrasto.py` â†’
  `RESULTADO: OK`). Na VM do teste, medido atÃ© **120 MB**.
- `_ref/teste_pos_arrasto.py` (regressÃµes depois do gesto): janela continua
  visÃ­vel, o clique seguinte ainda seleciona (id esperado = id selecionado) e
  `Alt+Space` volta a esconder/mostrar â€” `RESULTADO: OK`.
- `cargo test --lib`: **47/47** (4 testes novos: caminho local, arquivo sumido,
  recusa de rede, e o payload de texto).
- `npx tsc --noEmit`: 0 erros.
- Release instalada em silÃªncio (`/S`): `FileVersion` **0.1.39**, porta **9222
  fechada** com o app aberto.
- Confirmado pelo usuÃ¡rio em uso real: arrasto de arquivo grande, GIF, imagem e
  texto, temas nos 5 esquemas e PreferÃªncias â€” "tudo funciona".

#### DevTools sob demanda (Â§8.51) muda a rotina de teste

`RAYCLIP_CDP=1` (ou o nÃºmero da porta) liga o CDP **sÃ³ naquela execuÃ§Ã£o**, pela
configuraÃ§Ã£o em memÃ³ria, e o `tauri.conf.json` fica sem `additionalBrowserArgs`.
ConsequÃªncia prÃ¡tica: **nÃ£o existe mais** o passo "tirar a flag antes do release";
o build de teste e o de release sÃ£o o mesmo arquivo. `_ref/cdp_env.py` monta esse
ambiente e `_ref/reiniciar.ps1 -Cdp` jÃ¡ sobe o app do jeito certo.

#### Lixo de teste que ficou no disco

- `C:\Users\Lugia\Downloads\AstralRinth App_0.22.0_x64-setup (1).txt` â€” 25 MB,
  Ã© o `.exe` com nome errado, criado pelo bug do v0.1.37 (pode apagar).
- entradas de teste no histÃ³rico (`teste_3mb.zip`, `teste_25mb.zip`,
  `TESTE ARRASTO TEXTO 987654`) e arquivos do `%TEMP%` (`teste_*mb.zip`,
  `alvo_arrasto/`) â€” apagar com `Delete` na lista.

### 8.52 Dois defeitos que o print mostrou: hora do nome e OCR (v0.1.39)

O print da janela tinha duas informaÃ§Ãµes que nÃ£o fechavam: a imagem estava listada
como 21:11 e o arquivo arrastado se chamava `Rayclip image 2026-11-25 00-12-26`
(dia seguinte, trÃªs horas no futuro); e o painel dizia "No text detected" numa
imagem cheia de texto.

#### O nome do arquivo saÃ­a em UTC

`chrono_label()` fazia a conversÃ£o civil a partir do epoch **UTC** â€” o comentÃ¡rio
do cÃ³digo atÃ© admitia. Numa mÃ¡quina em UTC-3, capturar Ã s 21:12 gerava nome de
00:12 do dia seguinte. Agora usa `GetLocalTime` (horÃ¡rio do sistema, jÃ¡ com
horÃ¡rio de verÃ£o resolvido): o mesmo gesto gera `Rayclip image 2026-11-24
21-31-44.png`.

#### O OCR nunca rodava, por dois motivos

1. **Perfil de idiomas vazio.** O cÃ³digo usava sÃ³
   `OcrEngine::TryCreateFromUserProfileLanguages()`. Nesta mÃ¡quina
   `Get-WinUserLanguageList` estÃ¡ vazia, a chamada devolve erro e **toda** imagem
   virava "sem texto" â€” com o pacote `Language.OCR~~~pt-BR` instalado do lado.
   Agora hÃ¡ plano B: se o perfil falhar, usa o primeiro idioma de
   `AvailableRecognizerLanguages()` (preferindo `pt`).
2. **O componente de OCR nÃ£o existe neste Windows.** Mesmo com motor escolhido,
   o WinRT responde `Class not registered` (`0x80040154`):
   `C:\Windows\System32\Windows.Media.Ocr.dll` **nÃ£o existe** (estÃ¡ sÃ³ em
   `WinSxS`, sem link), e a classe `Windows.Media.Ocr.OcrEngine` nÃ£o estÃ¡ em
   `HKLM\SOFTWARE\Microsoft\WindowsRuntime\ActivatableClassId`. Isso Ã© estado
   da mÃ¡quina, nÃ£o do app: sÃ³ conserta com reparo do Windows
   (`DISM /Online /Cleanup-Image /RestoreHealth`, ou `Add-WindowsCapability`).

O que o app faz agora, com razÃ£o: `ocr::disponivel()` testa o motor uma vez e o
comando `ocr_disponivel` deixa a interface dizer **"OCR indisponÃ­vel neste
Windows"** em vez de "Nenhum texto detectado" â€” que era uma mentira confortÃ¡vel.
AlÃ©m disso, imagem nenhuma Ã© marcada como "jÃ¡ tentada" quando o motor nÃ£o existe:
se o componente for instalado depois, o Ã­ndice se completa no prÃ³ximo inÃ­cio, em
vez de ficar vazio para sempre.

Ainda nÃ£o medido: OCR funcionando de verdade (precisa de Windows com o
componente). O teste para isso Ã© arrastar/copiar uma captura com texto e conferir
que a linha aparece na busca pelo texto de dentro da imagem.

### 8.51 DevTools sob demanda, sem flag no build (v0.1.39)

AtÃ© aqui, medir qualquer coisa pela interface exigia colocar
`"additionalBrowserArgs": "--remote-debugging-port=9222"` no `tauri.conf.json`
e **lembrar de tirar** antes do release (era atÃ© uma regra do plano). O build de
teste e o publicado eram arquivos diferentes por causa de uma flag.

Agora a porta existe sÃ³ quando alguÃ©m pede:

```powershell
$env:RAYCLIP_CDP = "1"          # ou o nÃºmero da porta
$env:RAYCLIP_CDP = "1"; src-tauri\target\debug\rayclip.exe --open
```

- `aplicar_cdp()` no `lib.rs` mexe na configuraÃ§Ã£o **em memÃ³ria**, antes de o
  `run` criar as janelas; sem a variÃ¡vel, nada muda e o binÃ¡rio Ã© o de release.
- Sempre em loopback (`--remote-debugging-address=127.0.0.1`): nÃ£o fica um canal
  de controle da interface aberto para a rede.
- Os argumentos passados incluem os padrÃµes do wry
  (`--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection`,
  `--autoplay-policy=no-user-gesture-required`): `additional_browser_args`
  **substitui** o padrÃ£o do wry em vez de acrescentar.

O caminho â€œÃ³bvioâ€ nÃ£o funciona e ficou registrado para nÃ£o ser tentado de novo: a
variÃ¡vel `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` Ã© **ignorada**, porque o wry
sempre define os argumentos por conta prÃ³pria (medido: porta nÃ£o abre, e o
`--remote-debugging-port` nÃ£o aparece na linha de comando do `msedgewebview2.exe`).

Medido: sem a variÃ¡vel, `http://127.0.0.1:9222/json/list` recusa conexÃ£o; com
`RAYCLIP_CDP=1`, responde 200 com 1 alvo, e a linha de comando do WebView2 ganha
`--remote-debugging-address=127.0.0.1 --remote-debugging-port=9222`.

Os testes acompanharam: `_ref/cdp_env.py` (`env_cdp()`) passa a variÃ¡vel para o
app que eles mesmos sobem, e `_ref/reiniciar.ps1 -Cdp` faz o mesmo no teste
manual. Nenhuma ediÃ§Ã£o de configuraÃ§Ã£o durante a mediÃ§Ã£o.

### 8.50 Arrastar arquivo grande para fora: o teto era o Chromium (v0.1.39)

O relato era curto: "pegar um `.zip`/`.exe` de 25 MB e arrastar para uma pasta nÃ£o
faz nada". AtÃ© 3 MB funcionava; acima disso, nada era criado â€” e sem nenhum erro.

#### A causa

O arrasto saÃ­a pelo `DownloadURL` do Chromium, que Ã© a receita que vira
`CF_HDROP` no Explorer â€” mas ele carrega os **bytes** do conteÃºdo. Entre 3 e
25 MB o Chromium simplesmente desiste. O caminho certo para arquivo que jÃ¡ estÃ¡
no disco Ã© OLE (`DoDragDrop` + `CF_HDROP` apontando para o **caminho**): nÃ£o copia
bytes, nÃ£o tem teto e nÃ£o passa pela memÃ³ria do app.

Tentar isso Ã  mÃ£o jÃ¡ tinha travado cinco vezes (Â§2 do `PLANO_VM.md`):
`SHDoDragDrop` nunca voltava e o `QueryContinueDrag` nunca era chamado. A leitura
mais provÃ¡vel, que as tentativas nÃ£o mediram: `SetCapture` feito de uma thread
que **nÃ£o** Ã© a dona da janela sob o cursor (a do WebView2) nÃ£o captura nada, e
sem captura nÃ£o chega mensagem de mouse â€” o laÃ§o espera para sempre.

#### O que resolveu

NÃ£o foi reescrever OLE Ã  mÃ£o: foi o **`tauri-plugin-drag` 2.1.1** (CrabNebula),
que jÃ¡ faz exatamente esse desenho em produÃ§Ã£o (Rust + `@crabnebula/tauri-plugin-drag`
no frontend, permissÃ£o `drag:default`).

- **Entrada que Ã© arquivo** (`paths`, ou tipo `file/files/pdf/video/audio/archive`):
  o comando novo `drag_files` devolve o **caminho** e a linha chama `startDrag`.
  Nenhum byte Ã© lido: o log, que antes mostrava `drag payload: â€¦ 26214400 bytes`,
  agora mostra sÃ³ `drag: comecou`.
- **Imagem/GIF** (que sÃ³ existe no banco cifrado): materializada uma vez em
  `%APPDATA%\com.rayclip.app\clipboard\drag\<nome>.png` e o arrasto leva o
  caminho. Custo aceito: um arquivo a mais no disco do app.
- **Texto/link/cor**: continuam no `DownloadURL` do Chromium (funcionam, e o
  `text/plain` Ã© o que faz o Notepad/Word receberem texto em vez de arquivo).
- **Caminho de rede** (`\\servidor\...`) Ã© recusado: o plugin derruba o app com
  UNC (bug aberto do drag-rs #72). Melhor nÃ£o arrastar do que fechar sozinho.

O caminho do sistema comeÃ§a no **pointermove** (limiar de 4 px, como nos
gerenciadores de arquivo), nÃ£o no `dragstart`: comeÃ§ar de dentro do gesto do
Chromium Ã© justamente a situaÃ§Ã£o que travava. Por isso a linha que Ã© arquivo sai
com `draggable={false}` â€” dois arrastos ao mesmo tempo (o do navegador e o do
sistema) travam a janela.

A escolha Ã© feita pelo **tipo da entrada**, de forma sÃ­ncrona. A primeira versÃ£o
decidia pelo caminho jÃ¡ ter chegado (prefetch do hover); num "pegar e arrastar"
rÃ¡pido o caminho ainda nÃ£o tinha chegado e a linha caÃ­a de novo no Chromium â€” o
bug voltava para quem arrasta rÃ¡pido, que Ã© o caso normal.

#### Medido (build debug, Explorer Ã  direita do app)

| Entrada | Antes | Depois |
| --- | --- | --- |
| `.zip` 3 MB â†’ pasta | OK | OK, 3.145.728 B, `sha256 ff5a7aa5â€¦` |
| `.zip` 25 MB â†’ pasta | nada criado | OK, 26.214.400 B, `sha256 995f4dfeâ€¦` |
| `.exe` 25 MB â†’ pasta | nada criado | OK, 26.214.400 B, nome e extensÃ£o certos |
| imagem do banco â†’ pasta | OK (497 KB) | OK, PNG de 2.399 B (materializado em `drag/`) |
| texto â†’ Notepad | OK | OK (inalterado) |
| arquivos escritos em `%TEMP%` | 0 | 0 (sÃ³ o arquivo de staging das imagens, no disco do app) |
| janela durante o arrasto | visÃ­vel | visÃ­vel (`IsWindowVisible` = true) |
| clique depois do arrasto | seleciona | seleciona |
| `Alt+Space` depois do arrasto | funciona | funciona |

O gesto apressado (`SEM_HOVER=1` no `_ref/teste_arrasto_ole.py`, sem os 250 ms de
hover) foi medido Ã  parte: 3 MB e 25 MB passam igual.

#### Erros do harness (de novo meus, nÃ£o do app)

1. Esperar a janela por 4 s: nesta mÃ¡quina o WebView2 leva ~6 s para abrir â€” o
teste dizia "app nao abriu" sem motivo. Agora sÃ£o 30 s.
2. Medir a lista **antes** do primeiro `search_entries` devolvia "0 linhas" e
   parecia que o filtro nÃ£o funcionava.
3. Com o Explorer em primeiro plano, o app abria e escondia na hora (Ã© o
   comportamento normal: perdeu o foco). O teste tem que trazer a janela para
   frente antes de medir, nÃ£o depois.

#### Limpeza que entrou junto

O log de diagnÃ³stico `hook diag: pt=(â€¦)` do hook de clique saiu. NÃ£o era sÃ³ log:
os argumentos do `format!` chamavam `cursor_point` (2Ã—), `class_of_hwnd`,
`foreground_hwnd` e `window_rect` a **cada clique em qualquer janela**, e em
release tambÃ©m â€” o `log` descarta a mensagem depois, mas os argumentos jÃ¡ foram
calculados.

### 8.49 Arrastar para fora, temas quebrados e moldura nativa (v0.1.37/0.1.38)

TrÃªs pedidos do usuÃ¡rio, cada um com uma causa diferente â€” e, de novo, quase
todo o tempo gasto foi no **harness**, nÃ£o no app.

#### (a) Arrastar uma entrada para fora do app

O Explorer sÃ³ aceita arquivo (`CF_HDROP`). A primeira tentativa foi `DoDragDrop`
por OLE com `SHCreateDataObject`, que **nunca voltava**: o laÃ§o modal precisa da
fila de mensagens da thread que *possui* a janela, e a janela aqui Ã© do WebView2.
Rodar na thread principal tambÃ©m travou, e durante o arrasto a janela aparecia
como invisÃ­vel (`IsWindowVisible` = `false`) sem que nada no cÃ³digo a escondesse.

O caminho que funciona Ã© o **arrasto do prÃ³prio Chromium** (`DownloadURL`):

```ts
e.dataTransfer.setData("DownloadURL", `${mime}:${nome}:${url}`);
```

- `url` Ã© um **`blob:`** criado de base64, nÃ£o um `data:` â€” um `data:` de 500 KB
  fazia o Chromium cancelar o arrasto no mesmo instante (`dragstart` seguido de
  `dragend`, arquivo nenhum criado);
- o payload vem do Rust (`drag_payload`) e Ã© **adiantado no hover** (250 ms
  parado) porque o `dragstart` precisa dele sÃ­ncrono; sem payload pronto o
  `onDragStart` chama `preventDefault()`;
- o cache Ã© um `Map` por id, fora do componente: durante o arrasto o mouse
  atravessa outras linhas e cada `mouseenter` pediria outro payload;
- `text/plain` (e `text/uri-list` para links) vai **junto** do `DownloadURL`,
  entÃ£o soltar no Notepad/Word/Discord cola o texto, e soltar numa pasta cria o
  arquivo;
- `ARRASTANDO` (flag no Rust) e `arrastandoAgora()` (no frontend) impedem que a
  janela esconda e que a lista se re-renderize no meio do gesto â€” re-renderizar
  troca a linha sob o cursor e cancela o arrasto.

Medidos: imagem de 500 KB -> arquivo de **497.252 bytes** idÃªntico na pasta do
Explorer; texto -> Notepad com o texto exato (Ctrl+A, Ctrl+C, `Get-Clipboard`);
`drag payload` de 18 a 40 ms (antes, reencodando PNG, 170 ms).

O travamento relatado ("nÃ£o respondendo" ao clicar num `.zip`) era o payload
sendo lido **sÃ­ncrono no hover**: `fs::read` do zip inteiro + base64 na hora.
Agora `drag_payload` Ã© `async` e roda em `spawn_blocking`, com teto de
**128 MB** (`MAX_ARRASTO`; acima disso o arrasto Ã© recusado e fica sÃ³ uma linha
no log). Medido
com um zip de 120 MB: hover e clique com `SendMessageTimeout` + `IsHungAppWindow`
respondendo sempre.

Uma entrada de texto que **Ã©** um caminho de arquivo (`"C:\...\foto.png"`) agora
arrasta o arquivo de verdade: antes saÃ­a `... .txt` com o caminho dentro. A
extensÃ£o, o nome e o tipo vÃªm do arquivo (`caminho_do_texto`), e o mesmo vale
para entradas com `paths`.

#### (b) Texto ilegÃ­vel nos temas claros

`_ref/audit_temas.py` percorre cada nÃ³ de texto nos 5 temas, descobre a cor de
fundo realmente pintada subindo o DOM e calcula contraste WCAG. Causa: superfÃ­cies
fixas em tema escuro (`.panel` `rgb(24 24 26 / .97)`, `.filter-menu`,
`.dropdown-menu`, `.settings-toast`). Corrigido com os tokens
`--surface-raised`, `--surface-menu`, `--surface-toast`, `--window-bg` e cores
semÃ¢nticas prÃ³prias do tema claro (`--red: #c4281f`, `--yellow: #7a5a00`...).
Resultado: **0 textos abaixo de 3.0** em lista, painel de aÃ§Ãµes (`Ctrl+K`), menu
de tipo e as 3 abas das PreferÃªncias, nos 5 temas.

Armadilha do prÃ³prio auditor: as transiÃ§Ãµes de cor de 130 ms fazem o contraste
ser medido no meio da animaÃ§Ã£o (17 "falhas" falsas); o script injeta
`*{transition:none!important;animation:none!important}` antes de medir.

#### (c) BotÃµes de minimizar/maximizar/fechar no PC do amigo

`decorations: false` nÃ£o basta em todo Windows: a moldura pode voltar. A
tentativa com `SetWindowLong(GWL_STYLE)` (`WS_POPUP | WS_THICKFRAME`) resolveu a
moldura e **quebrou o teste de acerto do mouse** â€” `WindowFromPoint` passou a
devolver a barra de tarefas e o hook de clique passou a esconder a janela a cada
clique. A versÃ£o que ficou nÃ£o mexe no estilo:
`DwmSetWindowAttribute(DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED)`
(`strip_caption_sem_quebrar`, Â§8.49c), que desliga a moldura desenhada pelo DWM
sem alterar o `WS_*` que o Windows usa para decidir onde o clique cai.

#### Os erros do harness (de novo, e todos meus)

1. `GetSystemMetrics(76/77)` Ã© a **origem** da Ã¡rea virtual (0,0), nÃ£o o tamanho
   â€” o cÃ¡lculo virava divisÃ£o por âˆ’1 e **todo** clique sintÃ©tico ia para
   `(0, 1079)`, a barra de tarefas. DaÃ­ a impressÃ£o de "o app esconde quando
   clico" e o clique que caiu no Discord. O certo Ã© 78/79 para tamanho e 76/77
   para origem, com `MOUSEEVENTF_VIRTUALDESK`.
2. `getBoundingClientRect` Ã© da **pÃ¡gina**; faltava somar a origem da janela.
3. `keysafe.focar` sem conferir `GetForegroundWindow` de novo: o console do
   agente roubava o foco entre a mediÃ§Ã£o e o clique.
4. O `Popen` de uma segunda instÃ¢ncia **reinicia** o app (instÃ¢ncia Ãºnica): as
   coordenadas medidas na pÃ¡gina antiga deixavam de valer.

#### (d) Aviso de atalho em conflito

`apply_shortcuts` devolvia o erro cru do plugin
(`HotKey { mods: Modifiers(ALT), key: Space, id: 65598 }`) na UI. Agora devolve
cÃ³digos estÃ¡veis â€” `hotkey-conflict|<campo>|<tentado>|<mantido>` e
`hotkey-failed|<campo>|<tecla>` â€” e o atalho em conflito **volta** para o Ãºltimo
que funcionava (`ATALHOS_ATIVOS`), com traduÃ§Ã£o em EN/pt-BR.

### 8.47 RegressÃ£o: clicar numa linha nÃ£o selecionava (v0.1.35)

Sintoma relatado: "o clique de selecionar nÃ£o funciona mais, ele se recusa".
Real e grave â€” **qualquer** mudanÃ§a de seleÃ§Ã£o (clique, Ctrl+clique, Shift,
setas) era desfeita no mesmo instante, e o app voltava sempre para o primeiro
item. Introduzido no Â§8.44 (v0.1.33, busca no Rust), nÃ£o no v0.1.34.

**Causa, em trÃªs linhas:**

```ts
const refresh = useCallback(..., [selectedId]);   // Â§8.44: passou a depender da seleÃ§Ã£o
useEffect(() => { void refresh(false); ... }, [refresh, t]);   // efeito de montagem
```

`refresh(false)` significa "busca nova, seleÃ§Ã£o cai no primeiro item". Como a
funÃ§Ã£o mudava de identidade a cada troca de seleÃ§Ã£o, o efeito de montagem rodava
de novo a cada clique e chamava `refresh(false)` â€” selecionava e desconceava em
menos de 24 ms.

Efeito colateral medido: **tempestade de buscas**. Cada volta mudava estado e
re-disparava o efeito; o log mostrava pares de `busca: q="" ... -> 200 de 1684
itens, 157 KB` a cada ~24 ms (lista + `ocr_pending`), ou seja, CPU e IPC
constantes enquanto a janela estivesse aberta.

**Conserto:** `refresh` volta a ser estÃ¡vel (`[]`). A seleÃ§Ã£o chega por
`selecionadoRef` (mesmo padrÃ£o jÃ¡ usado para `consulta`), entÃ£o o efeito de
montagem roda uma vez e os cliques nÃ£o o recriam.

**VerificaÃ§Ã£o (build debug, CDP, mouse/teclado de verdade â€” `_ref/probe_select.py`,
`_ref/probe_select_mods.py`):**

| AÃ§Ã£o | Antes | Depois |
|---|---|---|
| clique na 3Âª linha | seleÃ§Ã£o ficava na 1Âª | seleciona a 3Âª |
| clique na 6Âª linha | ficava na 1Âª | seleciona a 6Âª |
| Ctrl+clique em duas linhas | marcava e perdia | `['true:e8ba6e45', 'true:70ae7032']` |
| Shift+clique | intervalo perdido | intervalo de 4 itens |
| seta â†“ / â†‘ | nÃ£o mexia | anda 1 item |
| buscas no log em 8 s | tempestade (~24 ms) | **4** (montagem + pÃ¡ginas) |

**Limite do teste:** a build instalada nÃ£o pÃ´de ser verificada por clique
sintÃ©tico â€” nesta sessÃ£o a janela do app nÃ£o fica na frente (Discord e o console
do agente estÃ£o por cima: `WindowFromPoint` no ponto do clique devolveu
`discord.exe`), e o app se esconde ao perder o foco. A prova vale para o bundle
que foi embarcado: `npx tauri build` compilou o mesmo `dist/` verificado no debug.

**LiÃ§Ã£o:** um `useCallback` que passa a depender da seleÃ§Ã£o nÃ£o pode entrar na
lista de dependÃªncias de um efeito de montagem. Se a funÃ§Ã£o precisa "ver" o
estado atual, leia de um ref e mantenha as dependÃªncias vazias.

### 8.48 O clique sempre funcionou: `SendInput` mudo Ã© que enganava o teste

Depois do Â§8.47 a janela continuava "se escondendo" em todo clique sintÃ©tico, e
o log dizia `click-hook: hide (pid=â€¦ class=Chrome_RenderWidgetHostHWND)` â€” o que
dava a entender que o app se fechava ao clicar dentro dele. A causa nÃ£o estava
no app: **nenhum clique ou tecla era entregue**.

As `structs` de `INPUT`/`MOUSEINPUT`/`KEYBDINPUT` do harness eram escritas Ã  mÃ£o
sem a **uniÃ£o** que existe no C. Resultado: `sizeof(INPUT)` = **32** em vez de
**40** bytes. `SendInput` valida o tamanho, recusa a chamada e devolve **0** â€” e
ninguÃ©m olhava o retorno. O app "se escondia" porque o foco ia para o console do
agente e o clique nunca acontecia.

**Conserto (`_ref/entrada.py`):** uniÃ£o explÃ­cita
(`_UNIAO = MOUSEINPUT | KEYBDINPUT | HARDWAREINPUT`), com
`assert sizeof(INPUT) == 40` e `assert sizeof(MOUSEINPUT) == 32`, e `_enviar()`
que **levanta erro** quando `SendInput != 1`. ExpÃµe `clicar(x, y)` e `tecla(vk)`;
todo teste passa a usar isso em vez de structs inline.

**Prova com entrada de verdade (cliques e teclas do Windows, build debug):**

| AÃ§Ã£o | Resultado |
|---|---|
| seta â†“ / â†“ / â†‘ | seleÃ§Ã£o `e9c16c56` â†’ `78d27958` â†’ `39e66175` â†’ `78d27958` |
| digitar `x` | campo de busca `''` â†’ `'x'` |
| clique nas linhas 2, 4 e 6 | seleciona a linha clicada (CDP, `data-selected`) |

Ou seja: clique, Ctrl+clique, Shift+clique e setas funcionam â€” o defeito real era
sÃ³ o do Â§8.47, e o v0.1.35 publicado jÃ¡ o corrige.

**LiÃ§Ã£o:** struct de `ctypes` para API C com uniÃ£o **tem** que declarar a uniÃ£o, e
toda chamada `SendInput` precisa conferir o retorno. Um teste que nÃ£o falha alto
quando a entrada nÃ£o Ã© entregue produz diagnÃ³sticos falsos â€” e foi o que
aconteceu aqui por horas.

### 8.46 MutaÃ§Ãµes devolvem 26 bytes em vez de 1,8 MB (v0.1.34)

Ãšltima dÃ­vida do Â§8.44. `toggle_pin`, `move_pinned`, `update_entry_content`,
`rename_entry`, `delete_entry`, `delete_entries`, `delete_recent` e
`clear_entries` devolviam **o histÃ³rico inteiro** para a interface se
atualizar. Depois da paginaÃ§Ã£o a interface jÃ¡ pede a pÃ¡gina de novo, entÃ£o esse
payload era sÃ³ custo â€” 1,8 MB por clique em "fixar".

Agora devolvem:

```rust
struct Mudanca { removed: usize, total: usize }   // 26 bytes
```

`removed` alimenta o aviso ("3 recent entries deleted") e `total` a contagem da
lista; `delete_recent` deixou de precisar que a interface comparasse tamanhos.

**Medido (build debug, CDP):**

| Comando | resposta | tempo |
|---|---|---|
| `toggle_pin` (fixar) | `{removed:0,total:1683}` | **1,6 ms** |
| `toggle_pin` (desfixar) | idem | 4,4 ms |
| `delete_recent(0)` | `{removed:0,...}` | 1,8 ms |
| `delete_entry` (id inexistente) | `{removed:0,...}` | 3,2 ms |
| `delete_entries` (ids inexistentes) | `{removed:0,...}` | 2,9 ms |

Antes: 1.846 KB, 33 ms sÃ³ de serializaÃ§Ã£o no log (`list: 1683 entradas...`), e a
partir de ~87 ms de ponta a ponta na mediÃ§Ã£o do Â§8.40. O `list:` sumiu do log
depois de qualquer mutaÃ§Ã£o.

#### O bug que o teste pegou: **deadlock**

A primeira versÃ£o chamava `mudanca(&state, n)` **de dentro** do bloco que
segurava `lock_store(&state.store)` â€” e `mudanca()` chama `lock_store` de novo.
O mutex do store **nÃ£o Ã© reentrante**: o app congelou e o `delete_recent` nunca
respondeu (o CDP deu timeout, o log registrou a entrada e nada depois). Corrigido
com `mudanca_com(removed, total)`, que recebe o total que jÃ¡ estÃ¡ na mÃ£o dentro
do lock. Fixtures que testam mutaÃ§Ã£o precisam ser rodadas **de verdade**: um
teste que sÃ³ compara tipos passaria com esse deadlock no lugar.

**Testes:** 43 (`cargo test --lib`).

**Release 0.1.34:** `Rayclip_0.1.34_x64-setup.exe` (3.57 MiB) instalado; inicia na
bandeja; CDP fora (9222 recusada); publicada no GitHub com `rayclip.exe` +
`rayclip.exe.sha256` + instalador.

### 8.45 Auto-updater verificado ponta a ponta (0.0.9 -> 0.1.33)

A pergunta era "o auto-updater estÃ¡ funcionando?". Estava, mas nunca tinha sido
testado com uma atualizaÃ§Ã£o de verdade â€” sÃ³ com testes de unidade das peÃ§as.

**Como testar sem estragar a instalaÃ§Ã£o:** um build de debug declarando
**0.0.9** (bump temporÃ¡rio em `Cargo.toml`) + CDP ligado, rodando de
`src-tauri/target/debug/`. O swap acontece na pasta do prÃ³prio exe, entÃ£o a
instalaÃ§Ã£o em `AppData\Local\Rayclip` nem foi tocada.

```
invoke('update_check', {force: true})
invoke('update_install')
```

**Resultados:**

| Etapa | O que saiu |
|---|---|
| check | `{current: "0.0.9", version: "0.1.33", tag: "v0.1.33", size: 10871296, hasAsset: true}` |
| install | retornou `"0.1.33"`; log `update: v0.1.33 disponivel` |
| exe antes | 25.950.720 B (debug), sha `cf08df98e6f01bb5â€¦` |
| exe depois | **10.871.296 B**, sha `3a4ad814c5e7550câ€¦` â€” **igual ao asset publicado** |
| backup | `rayclip.exe.old` = o exe de debug, exatamente como o desenho prevÃª |
| processo novo | versÃ£o **0.1.33** rodando do mesmo caminho |
| abertura seguinte | `rayclip.exe.old` **apagado** (a regra "sobrevive Ã  primeira execuÃ§Ã£o") |

O sha256 confere porque o updater Ã© *fail-closed*: sem checksum ou com hash
diferente ele nÃ£o instala (testes `download_sem_checksum_e_recusado`,
`download_de_outro_host_e_recusado`, `versao_maior_e_mais_nova`).

**Depois do teste:** `Cargo.toml` e `tauri.conf.json` restaurados (`git diff`
vazio, `grep -c remote-debugging` = 0) e o build de debug refeito com log.

**ObservaÃ§Ã£o:** o caminho "jÃ¡ estou na Ãºltima versÃ£o" nÃ£o baixa nada â€” Ã© o
estado normal da mÃ¡quina (0.1.33 instalada = 0.1.33 publicada).

### 8.44 Busca e filtro no Rust: 1,8 MB por atualizaÃ§Ã£o -> 158 KB (v0.1.33)

O log sempre soube o tamanho do problema: `list: 1683 entradas, 1846 KB,
serializado em 33 ms`. A cada atualizaÃ§Ã£o (abrir a janela, colar, capturar) a
pÃ¡gina recebia **todo** o histÃ³rico para filtrar em JS â€” e o Â§8.40 jÃ¡ tinha
mostrado que trocar o formato de transporte (`ipc::Response`) nÃ£o muda nada:
quem pesa Ã© o **tamanho**.

**Agora quem filtra Ã© o Rust.** Comando novo:

```rust
search_entries(query, filter, offset, limit) -> { items, total, ms }
```

- `src-tauri/src/search.rs`: `fold` (minÃºsculas e sem acento), `hit_rank`
  (exato > inÃ­cio > comeÃ§o de palavra > meio), `filtrar` (filtro + busca +
  ordenaÃ§Ã£o + pÃ¡gina);
- a projeÃ§Ã£o enxuta Ã© feita **sÃ³ nos casados**;
- a pÃ¡gina carrega **200** itens e a prÃ³xima Ã© pedida quando a rolagem chega a
  trÃªs telas do fim (`EntryList` -> `onNearEnd`);
- digitar/filtrar pede nova consulta com 90 ms de debounce; a seleÃ§Ã£o cai no
  primeiro resultado (regra do Raycast: Enter cola o mais provÃ¡vel).

#### O cache que fez a diferenÃ§a

A primeira versÃ£o dobria (minÃºsculas + sem acento) os campos de 1.683 entradas a
cada consulta: **198 ms por tecla**. Agora o resultado fica num cache em memÃ³ria,
invalidado por `created_at|hash` da entrada (renomear/editar refaz), com corte de
4 KB por campo â€” o mesmo corte da projeÃ§Ã£o antiga, entÃ£o procurar alÃ©m disso
nunca funcionou e continua nÃ£o funcionando. O cache Ã© **aquecido numa thread de
prioridade baixa** ao abrir o histÃ³rico (1.683 entradas em 20 ms).

#### Medido (build debug, 1.683 entradas)

| | antes | agora |
|---|---|---|
| payload por atualizaÃ§Ã£o | 1.846 KB | **158 KB** (200 de 1683) |
| serializaÃ§Ã£o | 33 ms | **4â€“5 ms** |
| primeira busca digitada | â€” | 198 ms -> **8 ms** com o cache |
| aquece o cache | â€” | 1.683 entradas em **20 ms** |
| pÃ¡gina seguinte (rolagem) | â€” | 200 itens, 166 KB, **5 ms** |

#### Conferido na interface

- `"reno"` -> **RENOMEADO-NO-RELEASE** (tÃ­tulo renomeado, prefixo) selecionado e
  acima das imagens que sÃ³ casaram pelo OCR (selo "Aa");
- `"gith"` -> os links do GitHub primeiro, as imagens com OCR de GitHub depois
  (o que casa em `source` conta como campo visÃ­vel);
- rolagem -> `offset=200` no log, mais 200 itens.

#### MudanÃ§a de comportamento (deliberada)

O rÃ³tulo sintÃ©tico de imagem (`Image (23/11/2026, 10:16:14 PM)`) **saiu da
busca**: ele depende do idioma e da formataÃ§Ã£o de data do sistema (a UI em PT
mostrava data em formato americano), entÃ£o casar "image" com toda imagem era
ruÃ­do. `matchesQuery` em `format.ts` foi alinhado Ã  mesma regra e ficou sÃ³ como
referÃªncia das regras + selo de OCR.

#### DÃ­vida assumida

Os comandos de mutaÃ§Ã£o (`toggle_pin`, `delete_*`, `rename_entry`, ...) ainda
**devolvem o histÃ³rico inteiro** (1,8 MB por aÃ§Ã£o). A UI passou a ignorar esse
payload e pedir a pÃ¡gina de novo, mas o certo Ã© cada um devolver sÃ³ a entrada
mexida. Fica anotado como prÃ³ximo passo.

**Testes:** 43 (`cargo test --lib`), 7 novos em `search.rs` (dobra com acento,
filtro por tipo, ordem exato/prefixo/palavra/meio, fixado no mesmo tipo,
paginaÃ§Ã£o com total, selo de OCR).

**Release 0.1.33:** `Rayclip_0.1.33_x64-setup.exe` (3.57 MiB) instalado; inicia na
bandeja; CDP fora (9222 recusada); publicada no GitHub com `rayclip.exe` +
`rayclip.exe.sha256` + instalador.

### 8.43 Renderer do WebView2 morto: recarrega e, no pior caso, reinicia (v0.1.32)

Ãšltima pendÃªncia da lista (item F). Se o processo do renderer do WebView2 morre
(crash, driver de vÃ­deo, memÃ³ria), a janela fica **em branco para sempre** â€” o
Rust continua vivo, o atalho abre, e nÃ£o tem interface. Raycast 2.8 recarrega
nesse caso.

**Como se detecta** (nÃ£o existe evento de morte na API do Tauri 2):

- a pÃ¡gina manda `heartbeat` a cada 3 s (`App.tsx` â†’ `api.heartbeat()`);
- `ULTIMO_BATIMENTO` guarda o instante da Ãºltima batida;
- uma thread no `setup` acorda a cada 5 s e sÃ³ age se a janela estÃ¡ **na tela**
  (`SHOWN`), o app tem mais de **20 s** de vida e a Ãºltima batida tem mais de
  **15 s**.

Usar `SHOWN` de propÃ³sito: com a janela na bandeja o WebView2 estrangula timers
e uma batida atrasada nÃ£o significa renderer morto.

**Escada de recuperaÃ§Ã£o:**

1. `reload()` (atÃ© 2 tentativas, 15 s de folga entre elas);
2. se nem o reload trouxer sinal, o **ambiente inteiro** do WebView2 morreu â€”
   `reload()` nÃ£o recria o processo do navegador. AÃ­ o app sobe uma cÃ³pia de si
   mesmo com `--open` e faz `exit(0)`. Uma vez sÃ³, senÃ£o vira laÃ§o.

**Medido (build debug, com log):**

| CenÃ¡rio | Log | Resultado |
|---|---|---|
| sÃ³ o renderer morto | `renderer morto: sem heartbeat ha 16758 ms -> reload (1)` e **268 ms depois** `renderer voltou a responder heartbeat` | janela igual a antes (media 20.8, desvio 34.1) |
| ambiente WebView2 inteiro morto | `reload (1)` 01:34:03, `reload (2)` 01:34:18, `renderer nao voltou apos 2 reloads (15002 ms) -> reiniciando o app` 01:34:33 | pid novo, janela volta com a interface |

No build de release (sem log) o mesmo teste de matar o renderer deu **mesmo pid**
e a janela de volta ao normal â€” a recuperaÃ§Ã£o nÃ£o depende do log.

#### `_ref/shot_px.py` â€” medir â€œbrancoâ€ por pixel

`PrintWindow` com `PW_RENDERFULLCONTENT` + mÃ©dia/desvio do cinza:

| Estado | media | desvio |
|---|---|---|
| interface de verdade | ~20.8 | ~34 |
| janela morta / em branco | **0.0** | **0.0** |

Isso provou duas coisas que o olho nÃ£o provaria: a janela realmente ficou
uniforme quando matei o renderer, e voltou idÃªntica depois do reload.

#### Duas pegadinhas

- **`cargo build` nÃ£o embute o frontend.** O primeiro teste acusou falso
  positivo (`renderer morto: sem heartbeat ha 20001 ms`) porque o exe de debug
  servia o bundle **antigo**, sem o `heartbeat`. Para build de debug com log e
  frontend novo: `npx tauri build --debug --no-bundle`.
- Logo depois do restart automÃ¡tico a primeira captura deu `media 0.0` â€” era o
  WebView2 ainda subindo, nÃ£o falha. Medindo 5 s depois: 20.8.

**Release 0.1.32:** `Rayclip_0.1.32_x64-setup.exe` (3.56 MiB) instalado; CDP fora
(9222 recusada); inicia na bandeja; `cargo test --lib` 36/36. Publicada no GitHub
com `rayclip.exe` + `rayclip.exe.sha256` + o instalador (Ã© o par que o auto-updater
consome).

**Arquivos:** `src-tauri/src/lib.rs` (`heartbeat`, vigia, `TENTATIVAS_RELOAD`),
`src/api.ts`, `src/App.tsx`, `_ref/shot_px.py`.

### 8.42 Os "14 ms" eram do harness: medindo do key down, 2 ms x 22â€“24 ms

A medida de abertura estava inflada **para os dois apps** pelo prÃ³prio harness:
`send_keys` dorme 12 ms entre apertar e soltar a tecla, e o cronÃ´metro comeÃ§ava
antes desse respiro. O atalho global dispara no **key down**, entÃ£o esses 12 ms
nÃ£o pertencem a ninguÃ©m.

Agora existem `send_down` (devolve o instante do `SendInput`) e `send_up`:

```python
t0 = send_down(*cfg["hotkey"])   # mede daqui
...                              # espera a janela ficar visÃ­vel (poll 0,2 ms)
send_up(*cfg["hotkey"])
```

| App | antes (com o respiro) | agora (do key down) |
|---|---|---|
| Rayclip | 14 ms | **2 ms** (2,2,2,2,2 â€” repetido em duas rodadas) |
| Raycast | 21â€“23 ms | 22â€“24 ms |

A conclusÃ£o anterior ("Rayclip ~10 ms mais rÃ¡pido") estava subestimada: partindo
do repouso na bandeja, a janela aparece em **2 ms**, contra 22â€“24 ms do Raycast â€”
uma ordem de grandeza.

#### A tentativa de otimizar o app: medida e descartada

HipÃ³tese: `win.show()` do Tauri despacha para a thread principal e o
`ShowWindow` direto seria mais rÃ¡pido (Ã© o truque que o `hide_fast` jÃ¡ usa).
Implementei `RAYCLIP_SHOW_LENTO` como chave de comparaÃ§Ã£o e rodei os dois no
mesmo build, 5 rodadas cada:

| Caminho | mediana |
|---|---|
| `win.show()` (original) | **2 ms** (7,2,2,2,2) |
| `ShowWindow` + `force_foreground` direto | **2 ms** (6,2,2,2,2) |

Empate â€” e o mesmo vale para tirar o `set_always_on_top(true)` da abertura. As
duas â€œotimizaÃ§Ãµesâ€ foram **revertidas** (mesma liÃ§Ã£o do Â§8.40): sem ganho medido,
nÃ£o fica. O `show_now` e a flag de A/B saÃ­ram do cÃ³digo.

Os dois picos de 121/127 ms vistos na primeira rodada nÃ£o reapareceram em
nenhuma das quatro rodadas seguintes; parecem ser do aquecimento do WebView2
logo depois de subir, nÃ£o da abertura.

**Sem release:** sÃ³ o harness (`_ref/harness_compare.py`) e documentaÃ§Ã£o
mudaram; a v0.1.31 instalada Ã© a mesma e jÃ¡ mede 2 ms.

### 8.41 Iniciar na bandeja e `--open` para abrir na tela (v0.1.31)

Antes, `setup()` **sempre** fazia `win.show()` + `set_focus()`: quem abre o app no
login via Tarefa Agendada levava a janela na cara, no meio do trabalho.

Agora:

- sem argumento â†’ nasce **na bandeja** (`inicio: janela na bandeja (use --open para
  abrir na tela)` no log);
- com `--open` â†’ mostra a janela jÃ¡ no inÃ­cio, pelo mesmo caminho do atalho
  (`win.show()` + `set_focus()` + `set_shown(true)`, senÃ£o o estado de
  visibilidade ficaria mentindo para o vigia de foco).

A flag Ã© lida em `run()` (para o log) e **de novo dentro da closure do `setup`**:
capturar o `bool` de fora obrigava a closure a ser `move`, e ela sobrevive Ã 
funÃ§Ã£o â€” a primeira tentativa nem compilava (`E0373 closure may outlive`).

**Medido, na instÃ¢ncia instalada (0.1.31):**

| Como inicia | Janela visÃ­vel depois de 6 s |
|---|---|
| sem argumento | **nÃ£o** (`find_window` = None) |
| `--open` | sim (tÃ­tulo "Rayclip") |
| sem argumento + `Alt+Space` | sim |
| sem argumento + abrir o exe de novo | sim (segunda instÃ¢ncia manda a primeira mostrar) |

`_ref/reiniciar.ps1` ganhou `-Hidden`; sem ele passa `--open` (Ã© o que os testes
em `_ref/` precisam para achar a janela). Detalhe que custou uma rodada: com
**duas instÃ¢ncias** vivas o `Alt+Space` nÃ£o abre nada â€” a instÃ¢ncia que ficou
com o registro do atalho nÃ£o era a que respondia. Matando todas e subindo uma, o
atalho volta a funcionar.

**Release 0.1.31:** `Rayclip_0.1.31_x64-setup.exe` (3.56 MiB) instalado; CDP
fora do build (9222 recusada); o app estÃ¡ rodando **na bandeja**, como vocÃª pediu.

**Arquivos:** `src-tauri/src/lib.rs` (`abrir_no_inicio`), `_ref/reiniciar.ps1`
(`-Hidden`).

### 8.40 Colagem 3Ã—5, "Compactar banco" e OCR em prioridade baixa (v0.1.30)

#### Colagem: a diferenÃ§a de 2 ms se mantÃ©m (`_ref/colagem_3x.py`)

TrÃªs rodadas de 5 por app, 15 amostras cada:

| App | mediana | minâ€“max |
|---|---|---|
| Rayclip | 20,1 ms | 18â€“42 |
| Raycast | **17,7 ms** | 17â€“21 |

O Raycast Ã© ~2,4 ms mais rÃ¡pido **de forma consistente** (as trÃªs rodadas deram
22,4/20,0/20,1 contra 17,8/17,7/17,9). NÃ£o dÃ¡ para chamar de empate, mas 2,4 ms
sÃ£o um sÃ©timo de um quadro a 60 Hz â€” invisÃ­vel. O caminho jÃ¡ Ã© o mais curto
possÃ­vel: `copy_entry` â†’ `emit` â†’ `hide_fast` â†’ thread â†’ `SendInput` atÃ´mico com
0 ms de espera e sondagem de foco de 1 ms. O log confirma `espera=0ms` na
maioria das colagens, entÃ£o nÃ£o hÃ¡ sono fixo a remover.

#### `ipc::Response` para a lista: **medido e descartado**

HipÃ³tese: devolver a lista como JSON jÃ¡ serializado (bytes) evitaria uma segunda
serializaÃ§Ã£o no Tauri. Medido no debug, 5 rodadas de cada, mesma janela, 1,8 MB:

| Comando | mediana |
|---|---|
| `list_entries` (Vec<Entry>) | 87,3 ms (84â€“87,4) |
| `list_entries_raw` (`ipc::Response` + `JSON.parse`) | 86,9 ms (85,3â€“87,1) |

**Empate.** O Tauri 2 jÃ¡ manda a string JSON pronta pelo `Channel` (nÃ£o hÃ¡
re-serializaÃ§Ã£o para eliminar), entÃ£o a mudanÃ§a sÃ³ acrescentaria superfÃ­cie.
Revertida â€” o comando e a funÃ§Ã£o voltaram a ser o `Vec<Entry>` de antes. Fica
registrado: **nÃ£o repetir essa â€œotimizaÃ§Ã£oâ€**. Os 87 ms sÃ£o dominados pelo
tamanho do que trafega (1,8 MB) e pelo `JSON.parse` na pÃ¡gina; o ganho real
estaria em mandar menos bytes ou filtrar no Rust, nÃ£o no formato.

#### "Compactar banco" (VACUUM) no Settings

Novo comando `compact_db` e campo em **Data & Security** (EN/pt-BR, com estado
"Compactandoâ€¦" e aviso do resultado). Medido nesta mÃ¡quina, 1680 entradas:

| | bytes |
|---|---|
| antes | 455.913.472 (434,8 MB) |
| depois | 444.649.472 (424,1 MB) |

**âˆ’11,3 MB (âˆ’2,5%)**, e a lista continuou carregando normalmente depois
(1680 entradas). O texto da tela deixa claro que isso devolve **espaÃ§o**, nÃ£o
prova que os bytes antigos saÃ­ram do SSD.

#### OCR em prioridade baixa

O backfill (`run_ocr_for`) chama `win32::thread_below_normal()`
(`SetThreadPriority(THREAD_PRIORITY_BELOW_NORMAL)`) antes de indexar: indexar
imagem Ã© trabalho de fundo e nÃ£o pode competir com a janela que o usuÃ¡rio acabou
de abrir. Em mÃ¡quina com um nÃºcleo livre o efeito Ã© nulo; com a CPU cheia, quem
estÃ¡ na frente ganha a vez.

**Release 0.1.30:** `Rayclip_0.1.30_x64-setup.exe` (3.56 MiB) instalado e
reaberto; CDP fora do build (porta 9222 recusada na instÃ¢ncia instalada);
histÃ³rico **1680** entradas; `cargo test --lib` **36/36**; i18n 329 chaves PT, 0
sem traduÃ§Ã£o.

**Arquivos:** `src-tauri/src/lib.rs` (`compact_db`, prioridade no OCR),
`src-tauri/src/store.rs` (`db_file`), `src-tauri/src/win32.rs`
(`thread_below_normal`), `src/api.ts`, `src/components/SettingsPage.tsx`,
`src/lib/i18n.ts`, `_ref/colagem_3x.py`.

### 8.39 Harness completo numa rodada (e o que impedia o Raycast de ser medido)

O `_ref/harness_compare.py all` agora roda **as trÃªs seÃ§Ãµes numa tacada sÃ³**, sem
abortar o console e sem medir a coisa errada:

| Medida | Rayclip | Raycast |
|---|---|---|
| Atalho â†’ janela visÃ­vel | **14 ms** (14â€“14) | 21 ms (14â€“22) |
| Enter â†’ texto chega no alvo | 21 ms (20â€“25), 5/5 | **19 ms** (17â€“22), 5/5 |
| CÃ³pia â†’ item no histÃ³rico | ok em 30 / 80 / 150 / 300 ms | ok em 30 / 80 / 150 / 300 ms |

Abertura ~7 ms na nossa frente, colagem empatada (a diferenÃ§a de 2 ms anda de
lado entre rodadas: jÃ¡ deu 23 x 23). O que valia mesmo era o harness voltar a
medir os dois de ponta a ponta.

**TrÃªs defeitos do harness, todos do mesmo tipo â€” tecla indo para o lugar errado:**

1. `send_keys` mandava a combinaÃ§Ã£o para **a janela em foco**, qualquer que
   fosse. Sem trava, um `Esc` podia cair no console do agente e cancelar a
   operaÃ§Ã£o. Agora existe `foco_seguro()`: sÃ³ envia se o foco for
   `rayclip.exe`, `raycast.exe`, `pythonw.exe`/`python.exe` (o helper). Se nÃ£o
   for, o foco vai antes para a **janela neutra** do harness (`ALVO_HWND` +
   `keysafe.focar`), e se ainda assim nÃ£o der, a tecla **nÃ£o** sai e fica
   registrada no log.
2. `Alvo.hwnd` procurava a janela do helper sÃ³ como `python.exe`, mas a Tarefa
   Agendada sobe `pythonw.exe` â€” devolvia `None`, e a â€œfocalizaÃ§Ã£oâ€ nÃ£o
   acontecia. Agora tenta as duas formas, primeiro pela classe
   `RayclipHarnessAlvo`.
3. `close_app` mandava `Esc` com o foco na janela neutra, entÃ£o **nÃ£o fechava
   nada**: o Raycast jÃ¡ estava aberto e toda medida dele virava tempo esgotado
   (3.001 ms de abertura, 0/5 colagens). Agora foca **a janela do app** antes do
   `Esc`.

Junto: o harness fecha as duas janelas no fim (nÃ£o deixa app aberto em cima do
trabalho) e as **72 entradas** de marcador (`hxXXXXXX`) que sobraram das rodadas
foram apagadas â€” histÃ³rico de volta a **1680**.

**Sem release:** sÃ³ ferramenta de mediÃ§Ã£o e documentaÃ§Ã£o; a v0.1.29 instalada Ã©
a mesma.

**Arquivos:** `_ref/harness_compare.py` (`foco_seguro`, `pid_em_foco`,
`ALVO_HWND`, `Alvo.hwnd`, `close_app`, limpeza final).

### 8.38 LatÃªncia de imagem, GIF animado e por que o console abortava a operaÃ§Ã£o

TrÃªs resultados e um conserto de app (v0.1.29).

#### LatÃªncia de captura de imagem (`_ref/test_img.py`)

Um PNG novo por rodada (conteÃºdo idÃªntico Ã© deduplicado pelos dois apps),
colado no formato que o navegador usa (**CF_DIB** montado Ã  mÃ£o a partir de
`BITMAPINFOHEADER` + BGR de baixo para cima), 5 rodadas cada:

| App | CÃ³pia â†’ item no histÃ³rico (mediana) |
|---|---|
| **Rayclip** | **57 ms** (56â€“59) |
| Raycast | 223 ms (213â€“228) |

O Raycast sequer vÃª o DIB direto: ele grava `file-*.png` em
`%LOCALAPPDATA%\Raycast\clipboard` (1294 arquivos, 375 MB) e indexa depois. NÃ³s
resolvemos a imagem em memÃ³ria e gravamos uma vez no banco.

#### GIF animado no painel de detalhes

MÃ©todo: dois prints da janela **400 ms** de distÃ¢ncia, contando pixels com
diferenÃ§a forte (>90 somando RGB) e a caixa onde eles estÃ£o â€” se aparecerem
milhares de pixels numa caixa quadrada, Ã© o GIF trocando de quadro; se aparecer
um risco fino no campo de busca, Ã© sÃ³ o cursor piscando.

| Caso | Rayclip | Raycast |
|---|---|---|
| GIF copiado do navegador (formato cru `GIF`) | **anima** (54.061 px, caixa 240Ã—240) | nÃ£o medido com seleÃ§Ã£o confiÃ¡vel |
| GIF copiado do Explorador (arquivo, `CF_HDROP`) | **anima** (55.557 px, caixa 240Ã—240) â€” *depois do conserto* | **anima** (38.518 px, caixa 200Ã—200) |

**O que estava errado:** GIF copiado como **arquivo** entrava pelo caminho de
"lista de arquivos", virava `kind: image` com `gif: false` e a prÃ©via mostrava
um quadro estÃ¡tico (o thumbnail do Windows). O Raycast anima nesse caso.

**Conserto** (`capture.rs`): `gif_de_arquivo()` reconhece `*.gif` de atÃ© 20 MB
que comece com `GIF8` e chama `monta_gif()`, o mesmo construtor do GIF que vem
pelo clipboard â€” bytes crus no BLOB, poster do 1Âº quadro para a lista (GIF fora
da seleÃ§Ã£o **nÃ£o** anima), `hash` do conteÃºdo (o mesmo GIF vindo do navegador e
do Explorador continua sendo **uma** entrada) e `paths` preservado, entÃ£o
"Revelar na pasta" segue funcionando. O antigo braÃ§o `Captured::Gif` passou a
usar o mesmo construtor, sem duplicaÃ§Ã£o.

#### Por que o console abortava a operaÃ§Ã£o (causa, nÃ£o sintoma)

`SendInput` manda a tecla para a **janela em foco**, seja ela qual for. VÃ¡rios
roteiros de teste mandavam `Esc`, `Alt+EspaÃ§o`, setas e texto **sem conferir o
foco**: quando o app de destino nÃ£o abria (ou jÃ¡ estava fechado), as teclas
caÃ­am no console que hospeda o agente â€” e `Esc`/`Alt+EspaÃ§o` ali cancelam a
operaÃ§Ã£o em curso. Era isso o "Command aborted"/"This operation was aborted"
que parecia aleatÃ³rio. Efeito colateral visÃ­vel: o Raycast guardou no histÃ³rico
dele o texto do prÃ³prio console ("Error: This operation was abortedâ€¦"), o que
confirmou o diagnÃ³stico.

**Regra nova, em cÃ³digo (`_ref/keysafe.py`):**

- `focar(hwnd)` usa `AttachThreadInput` + `SetForegroundWindow` + `SetFocus` e
  **confirma** que o foco ficou na janela (o Windows bloqueia troca de foco
  "roubada" quando o processo chamador nÃ£o Ã© o dono do foco).
- `teclas_seguro(pid, â€¦)` e `texto_seguro(pid, â€¦)` sÃ³ enviam se
  `GetForegroundWindow` pertencer ao processo esperado; senÃ£o levantam erro e
  **nada** Ã© enviado.
- Atalho global (o `Alt+EspaÃ§o`/`Ctrl+Shift+V` do Rayclip/Raycast) Ã© enviado com
  o foco numa **janela neutra do harness** (`RayclipHarnessAlvo`): ali um
  `Ctrl+Shift+V` Ã© um colar inofensivo e nunca chega no console.
- Scripts que sÃ³ precisam clicar usam CDP (`Input.dispatchMouseEvent`) â€” zero
  teclado.

Duas armadilhas menores do mesmo dia: `websocket.create_connection` precisa de
`suppress_origin=True` neste WebView2 (senÃ£o o handshake Ã© recusado com "Origin
header is not a valid URL") e `cargo build --release` **nÃ£o** embute o frontend â€”
sobra `chrome-error://chromewebdata/` e todo `invoke` falha; para medir Ã© preciso
`npx tauri build --no-bundle`.

**Release 0.1.29:** instalador `Rayclip_0.1.29_x64-setup.exe` (3.56 MiB),
instalado e reaberto; CDP **fora** do build final (`grep -c remote-debugging` =
0 e a porta 9222 responde "recusado" na instÃ¢ncia instalada). HistÃ³rico de volta
a **1680 entradas**, sem sobras de teste na tela; `cargo test --lib` **36/36**.

**Arquivos:** `src-tauri/src/capture.rs` (`gif_de_arquivo`, `monta_gif`),
`_ref/keysafe.py`, `_ref/test_gif4.py`, `_ref/test_gif5.py`,
`_ref/test_gif_file.py`, `_ref/test_img.py`, `_ref/test_gif2.py` (marca
aleatÃ³ria por rodada, para o dedup nÃ£o mascarar a medida).

### 8.37 Velocidade e ordem da busca: Rayclip x Raycast medidos no mesmo Windows

Duas mediÃ§Ãµes que faltavam, agora com nÃºmero.

#### Velocidade (`_ref/harness_compare.py`, mediana de 5 rodadas)

| Medida | Rayclip | Raycast |
|---|---|---|
| Atalho â†’ janela visÃ­vel | **15 ms** (14â€“17) | 25 ms (22â€“26) |
| Enter â†’ texto chega no alvo | **23 ms** (21â€“29) | **23 ms** (21â€“25) |
| CÃ³pia â†’ item jÃ¡ no histÃ³rico | ok em 30 / 80 / 150 / 300 ms | ok em 30 / 80 / 150 / 300 ms |

Colagem empatada, captura empatada, abertura ~10 ms mais rÃ¡pida (o Raycast Ã©
WPF, nÃ³s somos WebView2 jÃ¡ quente).

**Para o harness voltar a medir colagem foi preciso consertar duas coisas:**

1. `_ref/alvo_helper.py` quebrava sempre que rodava em `pythonw.exe`:
   `sys.stderr` Ã© `None` ali e o `sys.stderr.write(...)` do "alvo pronto"
   derrubava o processo antes de qualquer medida. Por isso as seÃ§Ãµes `[paste]` e
   `[capture]` nunca tinham nÃºmero â€” sÃ³ `[open]` aparecia.
2. `schtasks /RL LIMITED` (o caminho antigo para a janela alvo em integridade
   mÃ©dia) falha nesta mÃ¡quina com "Ãºltimo resultado: 1". Substituto:
   `_ref/alvo_medium.ps1`, que duplica o token do `explorer.exe` e cria o
   processo com `CreateProcessWithTokenW` (integridade mÃ©dia de verdade, sem UAC).
   Dois tropeÃ§os no caminho, ambos do Windows/PowerShell: `CreateProcessWithTokenW`
   mora em **advapi32**, nÃ£o em user32; e `\"` nÃ£o Ã© escape em PowerShell
   (o nome da aplicaÃ§Ã£o chegava com barras invertidas â†’ erro 123).

#### Ordem da busca (`_ref/test_ranking.py`)

Cinco textos com a mesma palavra rara em posiÃ§Ãµes diferentes, copiados do **menos**
relevante para o mais relevante â€” assim relevÃ¢ncia e recÃªncia apontam para lados
opostos e dÃ¡ para ver qual regra cada app usa. Duas rodadas, com a ordem de cÃ³pia
invertida na segunda.

Rodada 1 (copiado: exato â†’ prefixo â†’ comeÃ§o de palavra â†’ dentro de palavra â†’ meio):

| # | Texto | Rayclip | Raycast |
|---|---|---|---|
| 1 | `qk4562` (exato) | **1Âº** | 5Âº |
| 2 | `qk4562 beta` (prefixo) | **2Âº** | 4Âº |
| 3 | `beta qk4562` (comeÃ§o de palavra) | **4Âº** | 3Âº |
| 4 | `beta qk4562bum` (dentro de palavra) | **3Âº** | 2Âº |
| 5 | `xqk4562x` (meio, copiado por Ãºltimo) | 5Âº | **1Âº** |

Rodada 2 (ordem de cÃ³pia invertida: o exato foi o Ãºltimo):

| # | Texto | Rayclip | Raycast |
|---|---|---|---|
| 1 | `qk5780` (exato) | **1Âº** | **1Âº** |
| 2 | `qk5780 beta` | **2Âº** | 2Âº |
| 3 | `beta qk5780` | **3Âº** | 3Âº |
| 4 | `beta qk5780bum` | **4Âº** | 4Âº |
| 5 | `xqk5780x` | 5Âº | 5Âº |

**ConclusÃ£o:** o Raycast para Windows **ordena sÃ³ por recÃªncia** â€” a busca filtra,
nÃ£o classifica (na rodada 1 o "exato" ficou em Ãºltimo; na rodada 2, em primeiro,
sempre acompanhando a data). O Rayclip classifica: exato â†’ prefixo â†’ comeÃ§o de
palavra â†’ meio, com recÃªncia sÃ³ como desempate (na rodada 1, `beta qk4562bum`
veio antes de `beta qk4562` por ser mais novo, ambos no mesmo degrau).

Ã‰ uma divergÃªncia **mantida de propÃ³sito**: quem digita a string inteira espera
ela em primeiro. Fica registrado para nÃ£o ser "corrigido" por engano no futuro.

**Sem release:** nada do app mudou, sÃ³ ferramentas de mediÃ§Ã£o e documentaÃ§Ã£o.
Vale para a v0.1.28 instalada.

**Arquivos:** `_ref/alvo_medium.ps1` e `_ref/alvo_run.py` (novos),
`_ref/alvo_helper.py` (conserto do `stderr`), `_ref/test_ranking.py` (novo),
`_ref/test_pm*.py` (o `sys.stdout` saiu do nÃ­vel do mÃ³dulo, para importar sem
derrubar o stdout de quem importa).

### 8.36 ComparaÃ§Ã£o com o Raycast no mesmo Windows (senhas)

O mesmo simulador (`_ref/fake_pm.rs`) rodou contra o Raycast instalado
(`Raycast.exe`, 2.13.1.0), com o histÃ³rico de clipboard dele aberto por
`Ctrl+Shift+V`. Como o banco do Raycast Ã© SQLCipher sem chave acessÃ­vel, a
leitura foi **pela interface**: cada cÃ³pia recebe um sufixo Ãºnico com prefixo
comum (`rcsenhaXXXX-`), uma Ãºnica busca pelo prefixo mostra exatamente quais
cÃ³pias foram guardadas.

Detalhe do mÃ©todo: o print Ã© tirado **dentro do processo Python**
(`PIL.ImageGrab` sobre o retÃ¢ngulo da maior janela visÃ­vel), porque lanÃ§ar um
`powershell` depois do atalho roubava o foco e o Raycast escondia a janela.

**Conjunto 1 â€” seis cÃ³pias**

| CÃ³pia | Marcador | Raycast guardou? |
|---|---|---|
| `Bitwarden.exe`, texto puro | â€” | **sim** |
| `bloco_de_notas.exe`, texto puro | â€” | sim |
| `bloco_de_notas.exe` | `ExcludeClipboardContentFromMonitorProcessing` | **nÃ£o** |
| `bloco_de_notas.exe` | `CanIncludeInClipboardHistory = 0` | **nÃ£o** |
| `bloco_de_notas.exe` | `CanIncludeInClipboardHistory = 1` | sim |
| `1Password.exe`, texto puro | â€” | **sim** |

**Conjunto 2 â€” o caso do mundo real (gerenciador que publica o marcador)**

| CÃ³pia | Marcador | Raycast guardou? |
|---|---|---|
| `Bitwarden.exe` | `ExcludeClipboardContentFromMonitorProcessing` | **nÃ£o** |
| `Bitwarden.exe` | `CanIncludeInClipboardHistory = 0` | **nÃ£o** |
| `Bitwarden.exe`, sem janela | â€” | sim |
| `1Password.exe` | `ExcludeClipboardContentFromMonitorProcessing` | **nÃ£o** |

**ComparaÃ§Ã£o final**

| CenÃ¡rio | Rayclip | Raycast (Windows) |
|---|---|---|
| Gerenciador de senha, texto puro | **nÃ£o guarda** (nome do processo) | **guarda** |
| Qualquer app + `ExcludeClipboardâ€¦` | nÃ£o guarda | nÃ£o guarda |
| Qualquer app + `CanIncludeInClipboardHistory = 0` | nÃ£o guarda | nÃ£o guarda |
| `CanIncludeInClipboardHistory = 1` | guarda | guarda |
| App comum | guarda | guarda |
| Sem janela (dono desconhecido) + marcador | nÃ£o guarda | nÃ£o guarda |
| Sem janela, sem marcador | guarda | guarda |

**ConclusÃ£o:** nas duas camadas que o Windows oferece por *marcador*, o Rayclip
e o Raycast se comportam igual. Na camada de **nome do processo**, o Rayclip Ã©
mais restritivo: o Raycast para Windows nÃ£o olha quem copiou â€” se o gerenciador
de senha nÃ£o publicar o marcador, o conteÃºdo entra no histÃ³rico dele. Isso nÃ£o Ã©
falha nossa; Ã© uma decisÃ£o de privacidade mantida de propÃ³sito e visÃ­vel em
Settings â†’ Privacy ("Also capture passwords & protected content"), que desliga o
filtro quando o usuÃ¡rio quiser. Na prÃ¡tica os gerenciadores grandes publicam o
marcador, entÃ£o o resultado Ã© o mesmo â€” a diferenÃ§a aparece sÃ³ no caso ruim.

**Sem release:** nÃ£o houve mudanÃ§a de cÃ³digo, sÃ³ mediÃ§Ã£o e documentaÃ§Ã£o. Vale
para a v0.1.28 jÃ¡ instalada.

**Arquivos:** `_ref/test_pm_raycast.py` (novo), `_ref/shot_win.ps1` (novo,
captura a maior janela visÃ­vel de um processo WPF sem `MainWindowHandle`).

### 8.35 v0.1.28 â€” senhas: simulaÃ§Ã£o de gerenciador de senha (o teste que faltava)

O filtro de conteÃºdo sigiloso nunca tinha sido exercitado de verdade: nesta
mÃ¡quina nÃ£o existe gerenciador de senha instalado. Foi criado um **simulador**
(`_ref/fake_pm.rs`, ~180 linhas, sem dependÃªncias, compilado com `rustc`) que
cria uma janela oculta â€” para ser o **dono** do clipboard, como um app real â€”,
escreve um texto e publica os marcadores que os apps usam.

**Como o filtro funciona (para referÃªncia)**

1. **Marcadores nativos** (`capture::is_sensitive`): `ExcludeClipboardContentFromMonitorProcessing`,
   `Clipboard Viewer Ignore` (basta o formato existir) e
   `CanIncludeInClipboardHistory = 0` (DWORD lido do clipboard).
2. **Nome do processo dono** (`win32::clipboard_owner_process` â†’ `GetClipboardOwner`
   â†’ `QueryFullProcessImageNameW`), comparado por substring com `IGNORED_APPS`.
3. `capture_sensitive` (Settings â†’ Privacy, desligado por padrÃ£o) desliga **os dois**.

**Resultado da simulaÃ§Ã£o (build debug, com inspeÃ§Ã£o por CDP)**

| ExecutÃ¡vel | O que fez | Entrou no histÃ³rico? | Esperado |
|---|---|---|---|
| `Bitwarden.exe` | texto puro | **nÃ£o** | nÃ£o |
| `1Password.exe` | texto puro | **nÃ£o** | nÃ£o |
| `KeePassXC.exe` | texto puro | **nÃ£o** | nÃ£o |
| `NordPass.exe` | texto puro | **nÃ£o** | nÃ£o |
| `WindowsPasswordManager.exe` | texto puro | **nÃ£o** | nÃ£o |
| `MeuPasswordVault.exe` | texto puro | **nÃ£o** | nÃ£o |
| `bloco_de_notas.exe` | texto puro | sim | sim |
| `bloco_de_notas.exe` | + `ExcludeClipboardContentFromMonitorProcessing` | **nÃ£o** | nÃ£o |
| `bloco_de_notas.exe` | + `Clipboard Viewer Ignore` | **nÃ£o** | nÃ£o |
| `bloco_de_notas.exe` | + `CanIncludeInClipboardHistory = 0` | **nÃ£o** | nÃ£o |
| `bloco_de_notas.exe` | + `CanIncludeInClipboardHistory = 1` | sim | sim |
| `Bitwarden.exe` | texto, com `capture_sensitive` ligado | sim | sim |

13 de 13 cenÃ¡rios certos. Antes de mexer no cÃ³digo, o teste mostrou dois
"fracassos" que eram **do simulador**: `SetClipboardData(fmt, NULL)` sozinho Ã©
"rendering atrasado" e falha, entÃ£o o formato nunca ficava disponÃ­vel â€” do jeito
que apps reais fazem (um DWORD 1), os dois marcadores passaram a ser respeitados
sem nenhuma mudanÃ§a no Rayclip. Vale registrar: era o harness errado, nÃ£o o app.

**O que a simulaÃ§Ã£o revelou e foi ajustado**

`IGNORED_APPS` ganhou dois nomes genÃ©ricos (`"password"` e `"vaultwarden"`), que
pegam `WindowsPasswordManager.exe`, `MeuPasswordVault.exe` e afins sem pegar app
comum. A comparaÃ§Ã£o saiu para `capture::is_ignored_app(&str)` (testÃ¡vel) com o
teste `reconhece_gerenciador_de_senha`: 10 nomes de gerenciador reconhecidos,
`notepad.exe`, `chrome.exe`, `Code.exe`, `explorer.exe`, `Discord.exe`,
`WindowsTerminal.exe` **nÃ£o**.

**Limite real, medido (nÃ£o teÃ³rico)**

Quando o processo copia **sem janela nenhuma** (`OpenClipboard(NULL)` sem HWND),
o `GetClipboardOwner` devolve `NULL` e o Windows **nÃ£o informa** quem escreveu â€”
logo o nome nÃ£o pode ser checado. Medido com `nowin_text`:

| ExecutÃ¡vel | Modo | Entrou? |
|---|---|---|
| `Bitwarden.exe` | sem janela, texto puro | **sim** (nÃ£o hÃ¡ como saber) |
| `Bitwarden.exe` | sem janela + `ExcludeClipboardâ€¦` | **nÃ£o** |
| `bloco_de_notas.exe` | sem janela, texto puro | sim |

Ou seja: a proteÃ§Ã£o por marcador vale sempre; a proteÃ§Ã£o por nome exige um dono
identificÃ¡vel. Na prÃ¡tica os dois grandes (1Password e Bitwarden) publicam o
marcador **e** tÃªm janela, entÃ£o caem nas duas camadas.

**VerificaÃ§Ã£o**

| VerificaÃ§Ã£o | Resultado |
|---|---|
| `cargo test --lib` | **36 passam** (novo: `reconhece_gerenciador_de_senha`) |
| SimulaÃ§Ã£o com 13 cenÃ¡rios | 13/13 como esperado |
| Entradas de teste | 14 apagadas depois; histÃ³rico de volta a 1.680 |
| Release | `Rayclip_0.1.28_x64-setup.exe` |

**Arquivos tocados:** `src-tauri/src/capture.rs` (`is_ignored_app`, lista,
teste), `_ref/fake_pm.rs` (novo simulador), `_ref/test_pm.py` e
`_ref/test_pm_sem_janela.py` (novos roteiros).

### 8.34 v0.1.27 â€” auditoria dos caminhos de colar, apagar e exportar

Segunda passada da revisÃ£o externa: `capture.rs`, `store.rs` e os comandos IPC de
colagem, exclusÃ£o e exportaÃ§Ã£o. O que estava certo jÃ¡ estava certo; o que faltava
estÃ¡ aqui.

**O que foi verificado e jÃ¡ estava correto**

| Item | SituaÃ§Ã£o |
|---|---|
| SQL em todo o `store`/`sqlite` | **nenhuma** query montada com `format!`: tudo por `?1`, `?2` (`db.run`/`db.query` com `&[Val]`). Sem injeÃ§Ã£o por tÃ­tulo ou texto |
| `open_url` | jÃ¡ aceitava sÃ³ `http`/`https`/`mailto` e usa `shell_open` (sem `cmd /C start`, que interpretava `&`, `\|`, `%VAR%`) |
| `reveal_path` | exige que o caminho **exista** antes de chamar o `explorer` e passa o argumento por `Command::arg` (sem shell) |
| `file_stem` (nome do arquivo salvo) | tira `/\:*?"<>|` e caracteres de controle, corta em 45 bytes **em limite de UTF-8** (nÃ£o entra em panic), remove `.`/`-`/espaÃ§o nas pontas (entÃ£o `..` vira vazio) e escapa nomes reservados do Win32 (`CON`, `NUL`, `COM1`â€¦). Sem traversal |
| `write_entry_as` | sÃ³ grava no caminho que o **diÃ¡logo do Windows** devolveu, ou no `unique_path()` (nunca sobrescreve: `nome 2.ext`) |
| `paste_many` | guarda **8** sequÃªncias em `ignore_sequences`, entÃ£o as cÃ³pias intermediÃ¡rias da colagem mÃºltipla nÃ£o voltam como entradas novas; a colagem Ã© serializada por `lock_paste()` |
| Log (`%TEMP%\rayclip.log`) | nÃ£o registra **conteÃºdo**, sÃ³ ids, contagens, caminhos salvos e URLs |
| Interface | nenhum `dangerouslySetInnerHTML` / `innerHTML`: todo texto do clipboard Ã© renderizado como texto pelo React |

**O que foi corrigido agora**

1. **`save_image_to` e `save_many_to` sÃ£o comandos de teste** â€” escrevem em
   qualquer caminho recebido, sem diÃ¡logo. Em **release** agora recusam
   (`"â€¦ is a development-only command"`); sÃ³ a build de desenvolvimento aceita.
   Ã‰ defesa em profundidade: a interface nunca os chamou.
2. **`write_items` exige que a pasta de destino exista e seja pasta** (antes um
   `dir` invÃ¡lido criava parte do caminho ou falhava item a item).
3. **`curl_get` nÃ£o grava mais arquivo temporÃ¡rio.** O plano B baixava a pÃ¡gina
   em `%TEMP%\rayclip-fetch-<pid>-<n>.out` â€” a pÃ¡gina copiada (com o tÃ­tulo e o
   texto dela) ficava em claro no disco. Agora o corpo vem pelo **stdout** e o
   `Content-Type` por uma marca final (`-w "\n__RAYCLIP_CT__%{content_type}"`),
   separada pela Ãºltima ocorrÃªncia (o HTML pode conter a marca). Teste
   `separa_corpo_do_content_type` cobre exatamente esse caso.
4. **`cleanup_temp()` cobre os trÃªs restos**: `rayclip-ocr-*` (PNG do OCR),
   `rayclip-fetch-*.out` (pÃ¡gina baixada) e `rayclip-thumb-*` (miniatura de
   arquivo). Um crash no meio de qualquer um deles nÃ£o deixa mais lixo para
   sempre no `%TEMP%`.

**VerificaÃ§Ã£o (build 0.1.27)**

| VerificaÃ§Ã£o | Resultado |
|---|---|
| `cargo test --lib` | **35 passam** |
| `save_many_to` em pasta real | 3 arquivos gravados, nomes saneados (`C Users Lugia KitLugia.txt`), sem sobrescrever |
| `save_many_to` em pasta inexistente | `recusado: the destination folder does not exist` |
| `save_image_to` em entrada sem imagem | recusa limpa (e em release recusa por ser comando de desenvolvimento) |
| `%TEMP%` | **0** arquivos `rayclip-ocr-*`, `rayclip-fetch-*`, `rayclip-thumb-*` |
| Release | `Rayclip_0.1.27_x64-setup.exe` |

**O que continua sendo limite conhecido (e aceito):** "Salvar comoâ€¦", "Copiar",
"Salvar N itens" e a colagem existem exatamente para **tirar** o conteÃºdo do
banco cifrado â€” por escolha do usuÃ¡rio, para um caminho escolhido no diÃ¡logo do
Windows. NÃ£o hÃ¡ como isso ser secreto: o dado sai por definiÃ§Ã£o. O que a auditoria
garante Ã© que ele sÃ³ sai por ali, para onde o usuÃ¡rio apontou.

### 8.33 v0.1.26 â€” auditoria de seguranÃ§a: falhar fechado

Uma revisÃ£o externa do cÃ³digo (feita depois que o projeto foi para o GitHub)
listou cinco pontos. Todos os quatro que dependiam de cÃ³digo foram corrigidos
aqui; o quinto (o app inteiro rodar elevado) ficou documentado como decisÃ£o
consciente, com o caminho de saÃ­da anotado.

| Achado | Antes | Depois |
|---|---|---|
| **1. Chave "de reserva"** (`key.rs`) | se `BCryptGenRandom` falhasse, a chave saÃ­a de tempo + endereÃ§o de memÃ³ria (o prÃ³prio comentÃ¡rio admitia: nÃ£o Ã© CSPRNG) | `random_bytes()` devolve `Option`; sem CSPRNG **nÃ£o existe chave** e o banco nÃ£o abre. Uma chave previsÃ­vel Ã© pior que a ausÃªncia de histÃ³rico |
| **2. Chave em claro se o DPAPI falhasse** (`key.rs`) | `protect().unwrap_or_else(...)` gravava os 32 bytes crus em `rayclip.key` | sem `CryptProtectData` nÃ£o se grava nada: `Err(motivo)`, banco fechado. Chave **antiga** crua (de build prÃ©-0.1.26) sÃ³ Ã© aceita depois que autentica o banco existente; a re-proteÃ§Ã£o Ã© atÃ´mica e preserva o arquivo original em caso de falha |
| **3. OCR gravava PNG em `%TEMP%`** (`ocr.rs`) | a imagem do clipboard ia em claro para `rayclip-ocr-<pid>-<ts>.png`, era lida e apagada (e ficava lÃ¡ para sempre se o app morresse no meio) | `InMemoryRandomAccessStream` + `BitmapDecoder`: a imagem reduzida Ã© codificada em PNG **na memÃ³ria** e decodificada de lÃ¡. Nenhum arquivo. `cleanup_temp()` ficou sÃ³ para limpar restos das builds antigas |
| **4. SSRF na prÃ©via de links** (`linkmeta.rs`) | `ureq` seguia redirecionamentos sozinho e nada impedia `http://192.168.0.1/admin`, `http://localhost:8080` ou `http://169.254.169.254/` | `url_permitida()` + `ip_publico()`: sÃ³ http/https, host precisa resolver **sÃ³** para IP pÃºblico (loopback, 10/8, 172.16/12, 192.168/16, 169.254/16, CGNAT 100.64/10, `fc00::/7`, `fe80::/10`, multicast, 0/8, 240/4 fora), nome de mÃ¡quina sem domÃ­nio barrado. `agent().redirects(0)` e `pedir()` seguem atÃ© 5 saltos **revalidando cada `Location`**. O plano B por `curl.exe` nÃ£o segue redirecionamento (`--max-redirs 0 --proto =http,https`) |
| **5. App inteiro elevado** | `requireAdministrator` no manifesto de release | mantido â€” Ã© o que permite colar em janelas elevadas (o Raycast resolve isso com um helper `UIAccess`). O caminho de saÃ­da, se um dia for necessÃ¡rio, Ã© separar um serviÃ§o auxiliar elevado; estÃ¡ anotado no README |
| **6. CSP `null` e asset protocol `**`** (`tauri.conf.json`) | a interface podia carregar qualquer coisa e ler qualquer arquivo do disco | CSP fixa (`script-src 'self'`, `img-src` sÃ³ o prÃ³prio app + `data:`/`blob:`, `object-src 'none'`, `frame-src 'none'`) e **asset protocol desligado**: o Ã­cone do app de origem agora vem de `http://rayclip.localhost/src/<nome>` (nome validado, sÃ³ a pasta `media/`, sem `..`). `connect-src` limitado ao IPC |

**Detalhes que valem registro**

* `Store` ganhou `key_error: Option<String>` e o app **continua abrindo** em modo
  somente-memÃ³ria quando a chave nÃ£o sai; `system_status` publica `keyError` e
  `Settings â†’ Data & Security` mostra o motivo em vermelho. Antes o app abria
  vazio, sem explicar nada.
* O `id` do protocolo chega sem o `.png` (o handler tira o sufixo de todas as
  rotas): a rota `/src/` remonta o nome e sÃ³ aceita `src-*`.
* A CSP foi verificada com o app rodando: **0 violaÃ§Ãµes**, 11 imagens carregadas,
  nenhuma quebrada, e `/src/rayclip.db` â†’ 404 (traversal barrado).
* O `secure_delete` continua ligado, mas a promessa no README foi corrigida:
  em SSD, com *wear leveling*, **nenhum software** garante apagar o setor fÃ­sico.

**VerificaÃ§Ã£o (build 0.1.26)**

| VerificaÃ§Ã£o | Resultado |
|---|---|
| `cargo test --lib` | **34 passam** (inclui 4 de chave, 3 de SSRF, e os de store/settings/update) |
| Chave crua antiga â†’ re-protegida | `chave_antiga_sem_dpapi_e_reprotegida`: arquivo deixa de ter os 32 bytes, DPAPI abre a nova, chave devolvida Ã© a mesma (histÃ³rico preservado) |
| Chave ilegÃ­vel (outro usuÃ¡rio) | `chave_ilegivel_nao_e_sobrescrita`: `Err`, arquivo intacto |
| SSRF | `bloqueia_destinos_internos` (27 URLs: loopback, privados, link-local, metadata da nuvem, IPv6 local, nome sem domÃ­nio, `user@host`, `file:`/`javascript:`) e `aceita_destinos_publicos` |
| Ao vivo: copiar `http://127.0.0.1:9222/json` | log `link: destino nao publico bloqueado (127.0.0.1:9222 salto 0)`; nenhuma requisiÃ§Ã£o saiu |
| Ao vivo: copiar `https://github.com/luigiarrud4/Rayclip` | metadados normais (`site: GitHub` + Ã­cone) â€” a guarda nÃ£o bloqueia o caso comum |
| OCR em memÃ³ria | 3 imagens reindexadas (`ocr: indexed â€¦`), 1.249 entradas com texto preservadas, **0** arquivos `rayclip-ocr-*.png` em `%TEMP%` |
| CSP + `/src/` | 0 violaÃ§Ãµes; `src-opera.png` 32Ã—32 carrega; `rayclip.db` e `../rayclip.db` â†’ falha |
| Release | `Rayclip_0.1.26_x64-setup.exe`, 3.729.413 B, SHA256 `4e4bb5d63f143c234fa91ffa1a857247b3edee1efbf942cc1f8a98505b668f9` |

**Arquivos tocados:** `src-tauri/src/key.rs` (reescrito), `src-tauri/src/ocr.rs`,
`src-tauri/src/linkmeta.rs`, `src-tauri/src/store.rs`, `src-tauri/src/lib.rs`
(`system_status` + rota `/src/`), `src-tauri/tauri.conf.json`, `src/lib/format.ts`,
`src/components/SettingsPage.tsx`, `src/styles.css`, `src/lib/i18n.ts`.

**O que continua valendo como limite conhecido:** enquanto o Rayclip estÃ¡ aberto,
qualquer processo **do mesmo usuÃ¡rio** pode ler o histÃ³rico pela memÃ³ria ou pedir
as imagens ao `rayclip.localhost` â€” DPAPI protege contra *outro usuÃ¡rio* e contra
o arquivo copiado para outra mÃ¡quina, nÃ£o contra o mesmo login. Isso Ã© inerente a
qualquer gerenciador de clipboard (o Raycast tem o mesmo limite) e estÃ¡ escrito no
README.

### 8.32 v0.1.24 â€” atualizaÃ§Ã£o automÃ¡tica (GitHub releases)

Pedido: *"seria bom um sistema de auto updater porque o rayclip vai para o
GitHubâ€¦ use [o updater do robloxmanager] como base para pesquisa"*.

**O que foi olhado antes de decidir.** TrÃªs referÃªncias na mÃ¡quina:

| projeto | como atualiza | o que aproveitamos |
|---|---|---|
| KitLugia (`deploy.bat`, `GitHubUpdater.cs`, `KitLugia.Updater`) | baixa um ZIP da release, confere o `.sha256` publicado, gera um `.cmd` que espera o app fechar e faz `xcopy` de tudo | a ideia do **deploy script** (`gh release create`) e o **fail-closed** do checksum (sem `.sha256`, nÃ£o instala) |
| RobloxManager (`ram_core/src/update.rs`) | baixa o **exe**, confere SHA-256, troca os nomes no lugar, reabre passando o PID antigo | praticamente tudo do mecanismo: swap por rename, rollback, `--after-update <pid>`, `.old` sobrevivendo Ã  primeira execuÃ§Ã£o |
| Tauri (`tauri-plugin-updater`) | baixa e roda o instalador NSIS em silÃªncio | **nÃ£o usado** (ver abaixo) |

**Por que nÃ£o o plugin oficial do Tauri.** Ele exige um par de chaves de
assinatura (minisign) e um `latest.json` publicado, e instala rodando o
instalador NSIS â€” que recria atalhos, mexe no registro e custa ~3,6 MB por
atualizaÃ§Ã£o. O Rayclip Ã© **um Ãºnico exe** e jÃ¡ roda elevado; trocar o arquivo
tem menos partes mÃ³veis, nÃ£o pede UAC (o processo novo herda a elevaÃ§Ã£o) e nÃ£o
toca em nada do sistema. O KitLugia usa ZIP + `.cmd` porque Ã© um app .NET com
dezenas de arquivos; aqui isso seria complexidade sem funÃ§Ã£o.

**Como funciona (`src-tauri/src/update.rs`).**

1. `check(force)` â†’ `GET https://api.github.com/repos/<repo>/releases/latest`
   (o repo vem de `RAYCLIP_UPDATE_REPO` ou da constante `luigiarrud4/Rayclip`).
   Compara a versÃ£o por **nÃºmero** (`0.1.100` > `0.1.99`); tag estranha
   (`tauri-v2.9.3`) nunca vira "atualizaÃ§Ã£o". Cache em memÃ³ria de 6 h para nÃ£o
   gastar o limite de 60 req/h da API anÃ´nima; o botÃ£o "Check now" ignora o
   cache.
2. `instalar()` â€” baixa o asset `rayclip.exe` para `rayclip.exe.update`
   calculando o SHA-256 **enquanto grava**, compara com o checksum da release
   (campo `digest` da API ou o asset `rayclip.exe.sha256`), lÃª o arquivo de
   volta do disco (Ã© aÃ­ que o antivÃ­rus dÃ¡ o veredito) e exige `MZ`. Sem
   checksum, **nÃ£o instala**.
3. Swap: `rayclip.exe` â†’ `rayclip.exe.old`, `rayclip.exe.update` â†’ `rayclip.exe`
   (dois renames no mesmo volume; se o segundo falhar o primeiro Ã© desfeito).
4. `relaunch()` sobe o novo com `--after-update <pid>` e observa 2 s; se ele
   morrer, o `.old` volta a ser `rayclip.exe` e a mensagem aparece na tela.
5. No `run()`, **antes** da checagem de instÃ¢ncia Ãºnica, o processo novo espera
   o PID antigo sair (atÃ© 30 s) â€” senÃ£o os dois abririam o SQLite ao mesmo
   tempo, que Ã© justamente o que estraga o histÃ³rico. Sem o argumento, a
   abertura normal limpa sobras (`.update`, `.old`).

**Interface.** `Settings â†’ Updates`: versÃ£o instalada, "Find updates
automatically" (padrÃ£o ligado; sÃ³ avisa, nunca instala sozinho), "Check now",
cartÃ£o da release com notas e os botÃµes **Install update** / **Release page**,
e uma barra de progresso (`update:progress`). Quando uma versÃ£o nova aparece na
verificaÃ§Ã£o de fundo (15 s apÃ³s abrir e a cada 6 h), o rodapÃ© ganha uma pÃ­lula
discreta `Update 0.1.25` que abre essa seÃ§Ã£o. Em **Offline & private** nada Ã©
consultado (o comando devolve erro e a UI explica).

**Publicar (`deploy.bat`).** Modelado no `deploy.bat` do KitLugia, mas em
versÃ£o Ãºnica:

```bat
deploy.bat                 :: sobe o patch (0.1.24 -> 0.1.25) e publica
deploy.bat 0.2.0           :: publica essa versÃ£o
deploy.bat --build-only    :: compila e calcula o hash, sem publicar
```

Ele grava a versÃ£o nos trÃªs arquivos que precisam concordar (`package.json`,
`tauri.conf.json`, `Cargo.toml` â€” via `_ref/bump_version.ps1`, em UTF-8 **sem
BOM**, senÃ£o o serde do build recusa o `tauri.conf.json`), roda
`npx tauri build`, calcula o SHA-256 com `certutil`, comita, faz push e cria a
release no GitHub com **trÃªs** assets: `rayclip.exe` (o que o updater baixa),
`rayclip.exe.sha256` e `Rayclip_X.Y.Z_x64-setup.exe` (instalaÃ§Ã£o manual).

**VerificaÃ§Ã£o**

| passo | resultado |
|---|---|
| `cargo test --lib update` | **10/10** (versÃ£o numÃ©rica, versÃ£o igual/mais velha, tag invÃ¡lida, checksum ausente, host nÃ£o permitido, swap com o exe aberto, sobras, exe que nÃ£o sobe â†’ rollback, PID inexistente) |
| `update_check` ao vivo (`RAYCLIP_UPDATE_REPO=BurntSushi/ripgrep`) | `{"current":"0.1.24","version":"16.0.0", â€¦}` com as notas da release lidas |
| tag fora do padrÃ£o (`tauri-apps/tauri`, tag `tauri-v2.9.3`) | devolve `null` sem erro (nÃ£o inventa atualizaÃ§Ã£o) |
| release sem o asset | botÃ£o **Install update** desabilitado; o comando responde "release v16.0.0 has no rayclip.exe asset to download" |
| troca de verdade (duas cÃ³pias no `%TEMP%`): `rayclip.exe` â†’ `.old`, novo no lugar, segundo processo com `--after-update <pid>`, antigo morto | o novo **continua vivo** (nÃ£o morre como "instÃ¢ncia duplicada") e o `.old` fica ao lado |
| abertura normal seguinte | `.old` apagado, sÃ³ `rayclip.exe` na pasta |
| `deploy.bat --build-only` | build + `Rayclip_0.1.24_x64-setup.exe` + `rayclip.exe.sha256` com o hash correto |
| **atualizaÃ§Ã£o real, de ponta a ponta**: instalado pelo NSIS em `%LOCALAPPDATA%\Rayclip` (v0.1.24), publicado v0.1.25 com `deploy.bat 0.1.25`, "Check now" â†’ "Install update" na UI | baixou, conferiu o SHA-256, trocou o exe, reabriu: `%LOCALAPPDATA%\Rayclip\rayclip.exe` ficou **v0.1.25** com o **mesmo SHA-256 do asset da release** (`26033c40â€¦`), o antigo virou `rayclip.exe.old` (v0.1.24), sobrou **um** processo sÃ³ |
| abertura normal seguinte (regra de reiniciar) | `.old` apagado; sobrou sÃ³ `rayclip.exe` + `uninstall.exe` |
| UI em inglÃªs e pt-BR | "Installed version / Check for updates / Install update / Release page" e "VersÃ£o instalada / Procurar atualizaÃ§Ãµes / Instalar atualizaÃ§Ã£o / PÃ¡gina da release"; `check_i18n.py` â†’ 321 chaves, 286 usos, 0 sem traduÃ§Ã£o |

**RepositÃ³rio e releases.** O cÃ³digo estÃ¡ em
<https://github.com/luigiarrud4/Rayclip> (pÃºblico â€” o updater lÃª a API do
GitHub sem token) e as releases em
<https://github.com/luigiarrud4/Rayclip/releases>. Para uma versÃ£o nova, basta:

```bat
deploy.bat
```

Se o repositÃ³rio mudar de nome, troque a constante `REPO` no `deploy.bat` e
`REPO_PADRAO` em `src-tauri/src/update.rs` (ou compile com
`RAYCLIP_UPDATE_REPO` no ambiente).

**Pegadinha encontrada no caminho:** o `gh release create` com quebra de linha
por `^` no meio dos argumentos mandava um `tag_name` invÃ¡lido (HTTP 422) â€” a
linha ficou inteira, sem continuaÃ§Ã£o.

### 8.31 v0.1.23 â€” o que ainda faltava em relaÃ§Ã£o ao Raycast (e como foi achado)

Pedido: *"falta mais alguma coisa? olhe novamente o Raycast e o nosso, se quiser
use o IDA Pro com o modo strings"*.

**Como foi investigado.** NÃ£o hÃ¡ IDA Pro nesta mÃ¡quina, entÃ£o o papel do "modo
strings" foi feito por `_ref/strings_dump.py` (extrai ASCII e UTF-16LE de um
binÃ¡rio, igual ao strings do IDA). O que rendeu de verdade, porÃ©m, foram os
arquivos do prÃ³prio Raycast:

| fonte | o que saiu |
|---|---|
| `Raycast.dll` (9,7 MB, extraÃ§Ã£o de strings) | nomes de IPC (`IPCTypesClipboardDecodeQrCodeInput`, `HostClipboardEntry`), funÃ§Ãµes uniffi (`uiaccess_set_clipboard_listener_enabled`), preferÃªncias de organizaÃ§Ã£o (`organization_clipboard_history_retention_days`, `_disabled_applications`) e mensagens de log do backend (`Backend refused the clipboard entry over database contention, retrying inâ€¦`) |
| `frontend/main-window-*.js` (5,8 MB) | a **lista exata** de aÃ§Ãµes do histÃ³rico e o mapa de RPC do backend (`clipboard.deleteAllAfterDate`, `clipboard.movePinnedUp/Down`, `clipboard.updateContent`, `clipboard.getQrCodeFromImage`â€¦) |
| `frontend/clipboard-history-filters-view-*.js` | o que sÃ£o os "Filters": regras por **aplicativo de origem** que aplicam etiquetas automaticamente (`{sourceUrl, tags[], enabled}`) |

Lendo `id:`â€¦`, title:`â€¦`` em volta de `pasteAsPlainText`, apareceu a lista de
aÃ§Ãµes do Raycast. Comparando com o nosso painel, faltavam cinco coisas
(excluindo o que Ã© de outro produto: Snippets, Quicklinks, AI Chat):

| Raycast | nÃ³s |
|---|---|
| `Paste`, `Paste as Plain Text`, `Paste and Keep Window Open` | jÃ¡ tÃ­nhamos |
| `Copy to Clipboard`, `Save as File`, `Reveal` | jÃ¡ tÃ­nhamos |
| `Pin/Unpin Entry`, **`Move Up/Down in Pinned`** | **faltava a reordenaÃ§Ã£o** |
| `Rename Entryâ€¦`, **`Edit`** (`/edit-clipboard-entry-content`, campo "Content") | **faltava editar o conteÃºdo** |
| **`Copy Color asâ€¦`** (`color.getFormatted` â†’ HEX/RGB/HSLâ€¦) | **faltava** |
| `Delete Entry`, **`Delete Recent Entriesâ€¦`** (5/15/30 min, 1 h, 24 h) | **faltava** |
| `Copy Text from Image` (OCR) | jÃ¡ tÃ­nhamos |
| **`Copy Text from QR Code`** (`clipboard.getQrCodeFromImage`) | **nÃ£o entrou** (precisaria de um decodificador de QR novo; ver Â§10) |
| grupos `Pinnedâ€¦This Month`, **`This Year`**, **`Older`** | tÃ­nhamos `Earlier` no lugar dos dois Ãºltimos |
| `Filters` (etiqueta automÃ¡tica por app) | **nÃ£o entrou** (Ã© um recurso Ã  parte, com tela prÃ³pria de configuraÃ§Ã£o) |

**O que foi implementado**

1. **Ordem dos fixados** (`Move Up/Down in Pinned`, `Ctrl+Shift+â†‘/â†“`).
   Coluna nova `pin_order` (com `ALTER TABLE â€¦ DEFAULT 0` para bancos antigos),
   `Store::toggle_pin` coloca o recÃ©m-fixado no topo e `renumber_pins`
   reescreve 0..n-1; `move_pinned(id, up)` troca duas posiÃ§Ãµes e grava sÃ³ as
   linhas que mudaram. `entries_now` passou a ordenar **fixados por
   `pin_order`** e o resto por recÃªncia. Teste de unidade novo:
   `cargo test --lib store` â†’ `fixados_entram_no_topo_e_reordenam` (passa).
2. **Editar conteÃºdo** (`Edit Contentâ€¦`, `Ctrl+Shift+E`) â€” sem mexer no tÃ­tulo,
   que continua sendo o `Ctrl+E`. O texto **inteiro** Ã© carregado por
   `entry_text` antes de abrir (a lista sÃ³ traz os primeiros KB; sem isso salvar
   cortava a entrada â€” o `EditContentDialog` sincroniza o campo **uma vez**,
   quando o texto chega). `update_entry_content` regrava texto, tamanho e o hash
   do conteÃºdo; o tÃ­tulo sÃ³ acompanha quando ainda era derivado do texto.
3. **Copiar cor comoâ€¦** para entradas do tipo `color`, com HEX, HEX + alpha,
   RGB, RGBA, HSL e HSV. O parse e a conversÃ£o ficam em `src/lib/color.ts`
   (aceita `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()/rgba()` e `hsl()/hsla()`), e a
   cÃ³pia usa um comando novo `copy_text` (texto puro, entra na lista de
   sequÃªncias ignoradas para nÃ£o virar item do histÃ³rico).
4. **Apagar entradas recentes** (`Delete Recent Entriesâ€¦`) â€” submenu com
   `Last 5 Minutes`, `15`, `30`, `Last Hour`, `Last 24 Hours`. O comando
   `delete_recent(minutes)` apaga **sÃ³ o que nÃ£o estÃ¡ fixado**, com a mesma
   confirmaÃ§Ã£o do apagar em lote (foco comeÃ§a em **Cancelar** e a lista mostra
   o que vai embora).
5. **Grupos de data iguais aos do Raycast**: `â€¦ This Month`, **`This Year`**,
   **`Older`** (`Earlier` saiu). Conferido com um teste isolado do
   `groupEntries()` (esbuild + node) porque a lista Ã© virtualizada e o rÃ³tulo
   sÃ³ existe na fronteira de cada grupo.

**VerificaÃ§Ã£o (build debug + CDP, depois release)**

| passo | resultado |
|---|---|
| fixar duas entradas | a Ãºltima fixada vira a primeira do grupo (`pin_order` 0 e 1) |
| `Move Up in Pinned` / `Move Down in Pinned` | ordem troca e Ã© persistida; no topo, "subir" nÃ£o faz nada |
| painel de uma entrada fixada | `Unpin Entry` Â· **`Move Up in Pinned`** Â· **`Move Down in Pinned`** |
| `Ctrl+Shift+E` numa entrada de texto | editor abre com **4.055 caracteres** (texto inteiro), dica "Esc to cancel Â· Ctrl+Enter to save", botÃµes Cancel/Save |
| editar e salvar | `entry_text` devolve o texto novo, tÃ­tulo acompanha, e restaurar volta ao original |
| `Copy Color asâ€¦` em `#59D499` | HEX `#59D499` Â· RGB `rgb(89, 212, 153)` Â· HSL `hsl(151, 59%, 59%)` Â· HSV `hsv(151, 58%, 83%)` |
| escolher RGB | clipboard recebe `rgb(89, 212, 153)` **e nenhum item novo entra no histÃ³rico** |
| `Delete Recent Entriesâ€¦` | submenu 5/15/30 min, 1 h, 24 h; confirmaÃ§Ã£o "Delete recent entries? â€¦ Pinned entries are kept." com "Delete 109", foco em **Cancel** |
| grupos de data | `Pinned, Today, Yesterday, This Week, This Month, This Year, Older` |
| pt-BR | "Subir nos fixados" / "Descer nos fixados" / "Editar conteÃºdoâ€¦" / "Copiar cor comoâ€¦" (Voltar) / "Apagar entradas recentesâ€¦" â†’ "Ãšltimos 5 minutos â€¦ Ãšltimas 24 horas" / "Apagar N" |
| `_ref/check_i18n.py` | 298 chaves, 264 usos, **0 sem traduÃ§Ã£o** |

TambÃ©m caiu um detalhe antigo: a linha "Format" do painel de detalhes passava
`"PNG Image"`/`"GIF Image"` **sem `t()`** â€” agora traduz.

**Arquivos tocados:** `src-tauri/src/store.rs` (coluna + ordem + teste),
`src-tauri/src/lib.rs` (4 comandos novos, ordenaÃ§Ã£o da lista),
`src-tauri/src/capture.rs` (`write_plain_text`), `src/components/EditContentDialog.tsx`
(novo), `src/lib/color.ts` (novo), `src/api.ts`, `src/App.tsx`,
`src/lib/format.ts`, `src/lib/icons.tsx`, `src/lib/i18n.ts`, `src/styles.css`,
`src/components/DetailsPane.tsx`.

### 8.30 v0.1.22 â€” idioma da interface (portuguÃªs do Brasil, inglÃªs como padrÃ£o)

Pedido: *"coloque o idioma pt br tambÃ©m nas opÃ§Ãµes para o usuÃ¡rio poder trocar
mas deixe o inglÃªs como padrÃ£o"*.

**Como foi feito.** A decisÃ£o de projeto foi usar **o texto em inglÃªs como
chave**: `t("Paste")`, `t("No results for â€œ{q}â€", { q })`. Vantagens que
pesaram na escolha:

- o cÃ³digo continua legÃ­vel (`t("Save Asâ€¦")` diz o que Ã©);
- texto sem traduÃ§Ã£o **cai no inglÃªs** em vez de mostrar uma chave crua tipo
  `settings.paste.plain`;
- nÃ£o existe lista paralela de identificadores para manter.

Um Ãºnico lugar concentra tudo: `src/lib/i18n.ts` â†’

- `Lang = "en" | "pt-BR"`, `LANGUAGES` (usado no dropdown) e `localeOf()`
  (formataÃ§Ã£o de datas/horas);
- `makeT(lang)` devolve o tradutor; `makeT("en")` **nÃ£o consulta tabela
  nenhuma** (o inglÃªs Ã© o texto original);
- `kindLabel()` traduz o tipo da entrada (Texto, Imagem, Link, E-mailâ€¦);
- a tabela `PT` (~270 chaves) com interpolaÃ§Ã£o `{n}`, `{msg}`, `{q}`â€¦

**Backend.** `Settings.language: String` com `serde(default)` = `"en"` e
sanitizaÃ§Ã£o (`LANGS = ["en", "pt-BR"]`): qualquer outro valor â€” inclusive
string vazia de um `settings.json` antigo â€” volta para `"en"`. Teste de unidade
`cargo test --lib settings` passa (4/4).

**Frontend.** `App` calcula `lang` a partir de `cfg.language` e passa `t` para
cada componente (NavBar, EntryList, DetailsPane, ActionBar, ActionPanel,
ConfirmDialog, SaveManyDialog, ImageViewer/ZoomableImage, SettingsPage).
`groupEntries()` e `displayTitle()` recebem `t` (rÃ³tulos Fixados/Hoje/Ontem e o
"Imagem (data)"). Os rÃ³tulos do painel de aÃ§Ãµes sÃ£o montados jÃ¡ traduzidos em
`App`, com variÃ¡veis (`t("Paste {n} Items in Order", { n })`).

**Onde fica.** `Settings â†’ Preferences â†’ Language` (`English` | `PortuguÃªs
(Brasil)`), primeira linha da pÃ¡gina, com descriÃ§Ã£o "Idioma de toda a
interface". Trocar ali salva na hora (mesmo caminho `saveSettings` do resto) e
a interface inteira muda sem reiniciar.

**VerificaÃ§Ã£o (build debug + CDP):**

| passo | resultado |
|---|---|
| padrÃ£o de fÃ¡brica | `settings.json` sem `language` â†’ abre em **inglÃªs** ("Type to filter entriesâ€¦", "All Types", "Pinned/Today") |
| troca pelo dropdown para PortuguÃªs (Brasil) | grava `"language": "pt-BR"` |
| Settings em pt-BR | nav = PreferÃªncias / Atalhos / Colagem / HistÃ³rico / Privacidade e indexaÃ§Ã£o / Dados e seguranÃ§a / Sistema / Sobre; linhas = Idioma, Offline e privado, Buscar prÃ©vias de link online, PrÃ©via ao passar o mouse |
| janela principal em pt-BR | "Digite para filtrar as entradasâ€¦", "Todos os tipos", "Fixados"/"Hoje", "InformaÃ§Ãµes" com Origem/Tipo/Caracteres/Palavras/Linhas, rodapÃ© "HistÃ³rico do clipboard / Colar / AÃ§Ãµes" |
| painel de aÃ§Ãµes | Colar Â· Colar como texto simples Â· Colar e manter a janela aberta Â· ConfiguraÃ§Ãµesâ€¦ Â· Copiar para o clipboard Â· Salvar comoâ€¦ Â· Renomear entrada Â· Desafixar entrada Â· Apagar entrada Â· Apagar tudo (manter fixados) |
| seleÃ§Ã£o mÃºltipla | "Selecionados Â· 2 itens" + dica "Pressione Enter para colar nessa ordem, ou Esc para limpar a seleÃ§Ã£oâ€¦" |
| confirmaÃ§Ã£o de exclusÃ£o | "Apagar 2 entradas?" / "Elas saem do histÃ³rico para sempre â€” inclusive as fixadas. NÃ£o dÃ¡ para desfazer." / botÃµes **Cancelar** (foco inicial) e **Apagar 2** |
| volta para English pelo dropdown | tudo volta ao inglÃªs; `"language": "en"` |

**Cobertura conferida por script, nÃ£o no olho:** `_ref/check_i18n.py` varre
todo `src/` procurando `t("â€¦")` e compara com as chaves da tabela PT â†’
**236 usos, 0 sem traduÃ§Ã£o, 273 chaves**. Ã‰ o teste que impede um texto novo
entrar em inglÃªs por esquecimento.

Sem mudanÃ§a de comportamento: nenhum atalho, fluxo de colagem, banco ou janela
foi tocado â€” a versÃ£o sÃ³ acrescenta o campo `language` e a camada de textos.

### 8.29 Passo a passo das investigaÃ§Ãµes (como cada coisa foi descoberta)

Registro dos "como descobri", na ordem em que aconteceu â€” para nÃ£o refazer o
caminho na prÃ³xima vez.

**A. Links sem prÃ©via (v0.1.18â€“0.1.19)**

1. Screenshot do usuÃ¡rio â†’ linhas de link apareciam como URL crua. Primeira
   hipÃ³tese (errada): o rÃ³tulo. Mexi em `displayTitle` e o usuÃ¡rio corrigiu:
   *"nÃ£o era sobre o nome, era sÃ³ a visualizaÃ§Ã£o"*.
2. Contei o que existia: `list_entries` no CDP â†’ **25 links, 10 sem
   `link.imagePath`**. Problema no **dado**, nÃ£o no CSS.
3. Teste isolado em Rust (`#[cfg(test)] mod diag4`, `fetch()` direto nos dois
   primeiros casos): tÃ­tulo e `og:image` funcionavam. Logo, o problema
   estava no **caminho do app** (fila/espera), nÃ£o no buscador.
4. Rodei `link_pending` vÃ¡rias vezes e o nÃºmero nÃ£o se mexia â†’ as entradas
   estavam com `tried:true` na versÃ£o atual e ficavam presas para sempre.
5. DaÃ­ a ideia de `fetch_v`: versÃ£o do buscador gravada por entrada. Subir a
   versÃ£o = uma tentativa nova para cada entrada incompleta, sem virar
   trÃ¡fego a cada abertura.
6. Ainda faltava algo: a fila sÃ³ olhava **Ã­cone**. Passei a contar "sem capa"
   como incompleto e acrescentei uma re-tentativa de capa por sessÃ£o
   (`capa_tentadas`, atÃ© 3, sÃ³ quando a fila normal estÃ¡ vazia).
7. Placar final medido no CDP: **16 de 25** com capa; os 9 restantes receberam
   o bloco `.link-ph` (favicon + domÃ­nio). Nunca retÃ¢ngulo vazio.

**B. Fluxo do clipboard (v0.1.20)**

1. Li `capture.rs` inteiro primeiro (formatos, hash, senhas) e sÃ³ depois
   `start_watcher`. O `sleep(320ms)` no laÃ§o chamou atenÃ§Ã£o.
2. **Teste da rajada**: dois textos escritos no clipboard com 100 ms de
   diferenÃ§a â†’ sÃ³ o segundo entrava. Confirmou o diagnÃ³stico sem mexer no
   cÃ³digo (o bug era o `seen = seq` pulando estados intermediÃ¡rios).
3. Troca para `AddClipboardFormatListener` + `WM_CLIPBOARDUPDATE` numa janela
   *message-only*, com worker separado e `LAST_SEQ.swap`.
4. **Re-teste da rajada a 100/50/20/10 ms**: as duas cÃ³pias entram em todos os
   casos (antes: 100 ms jÃ¡ perdia a primeira).
5. Suspeita paralela confirmada no log: `atalhos registrados` sumia quando o
   Raycast estava aberto (`Ctrl+Shift+V` tomado). DaÃ­ o registro um a um.

**C. Harness de comparaÃ§Ã£o (v0.1.20)** â€” quatro becos sem saÃ­da antes de
funcionar:

1. Janela alvo dentro do prÃ³prio harness (elevado) â†’ Raycast colava, mas o
   texto nunca chegava: **UIPI**. Precisa de janela em integridade mÃ©dia.
2. `explorer.exe <bat>` para de-elevar â†’ nÃ£o funciona a partir de shell
   elevado. `runas /trustlevel:0x20000` â†’ falha silenciosa.
3. SoluÃ§Ã£o: **tarefa agendada `/RL LIMITED`** (mÃ©dia, sem UAC) + conversa por
   dois arquivos (`alvo_cmd.txt`/`alvo_state.txt`), com `perf_counter()`
   (QPC global) dos dois lados.
4. Ainda assim o Raycast nÃ£o colava com `Enter`: as teclas "de comando"
   passavam, o `Enter` nÃ£o. Causa: `KEYBDINPUT` com `wScan = 0`. Com
   `MapVirtualKeyW(vk, 0)` o Enter passou a funcionar nos dois apps.
5. ValidaÃ§Ã£o cruzada: clique na linha do Raycast colava, `Enter` nÃ£o â€” foi o
   que apontou para a camada de teclado e nÃ£o para o app.
6. BÃ´nus descoberto no caminho: **`Delete` com o foco na busca nÃ£o apaga no
   Raycast tampouco** â€” nossa regra de nÃ£o apagar enquanto digita estÃ¡
   correta.
7. Efeito colateral tratado: as mediÃ§Ãµes deixam entradas no histÃ³rico. O teste
   apaga os marcadores (`/^(harness-|dbg-|hx[0-9a-f]{6}$)/`) via
   `delete_entries` sempre no final.

### 8.28 v0.1.21 â€” opÃ§Ã£o para guardar senhas e conteÃºdo protegido

Pedido: *"coloque uma opÃ§Ã£o no settings para poder copiar senhas que aÃ­
desativa o filtro de nÃ£o poder copiar certas coisas em guias anÃ´nimas ou
protegidas"*.

- **Settings â†’ Privacy & Indexing â†’ "Also capture passwords & protected
  content"** (desligado por padrÃ£o, como tem de ser).
- Ligado, o app **ignora os trÃªs avisos** que os apps usam para dizer "nÃ£o
  registre isto":
  - `ExcludeClipboardContentFromMonitorProcessing`,
  - `Clipboard Viewer Ignore`,
  - `CanIncludeInClipboardHistory = 0`,

  e tambÃ©m a lista de processos de gerenciadores de senha
  (`ignore_password_managers`). Ã‰ o que cobre gerenciador de senha e cÃ³pia
  vinda de aba anÃ´nima/protegida do navegador â€” os dois caminhos usam esses
  mesmos marcadores.
- Campo novo: `Settings.capture_sensitive` (`serde(default)`, entÃ£o
  `settings.json` antigo continua abrindo â€” coberto por teste).
- `capture::read_current(ignore_password_managers, capture_sensitive)` â€”
  a decisÃ£o fica na funÃ§Ã£o que lÃª o clipboard, nÃ£o espalhada nos chamadores.

**Medido (build debug + CDP, `_ref/test_sigiloso.py`):**

| | resultado |
|---|---|
| texto com `ExcludeClipboardContentFromMonitorProcessing`, opÃ§Ã£o **off** | **nÃ£o** guarda (0 entradas) |
| o mesmo, opÃ§Ã£o **on** | guarda (1 entrada, visÃ­vel na lista) |
| ao voltar para off | volta a nÃ£o guardar |

O toggle aparece alinhado na seÃ§Ã£o, desligado por padrÃ£o (conferido em
screenshot do painel).

### 8.27 v0.1.20 â€” harness de comparaÃ§Ã£o com o Raycast (e o que ele mediu)

Pedido: "crie um harness para o Raycast tambÃ©m para vocÃª fazer uma comparaÃ§Ã£o
direta". EstÃ¡ em **`_ref/harness_compare.py`** (+ `_ref/alvo_helper.py`).

O que ele mede â€” tudo com `SendInput` de verdade, cronometrado, na mesma
mÃ¡quina:

| medida | como |
|---|---|
| **abertura** | atalho global â†’ `IsWindowVisible` da janela do app (ms) |
| **colagem** | `Enter` â†’ o texto aparece na janela alvo (`GetWindowTextW` de um EDIT nosso) |
| **captura** | cÃ³pia â†’ o item jÃ¡ estÃ¡ no histÃ³rico (filtra a busca pelo marcador e cola) |

Cada app abre com o **prÃ³prio atalho**: Rayclip `Alt+Space`, Raycast
`Ctrl+Shift+V`. Nada de API interna â€” Ã© o caminho do usuÃ¡rio.

**Resultado (5 repetiÃ§Ãµes, mediana / mÃ¡x):**

| | Rayclip 0.1.20 | Raycast 2.13.1 |
|---|---|---|
| abrir (atalho â†’ visÃ­vel) | **14 ms** (13â€“14) | **19 ms** (18â€“22) |
| colar (`Enter` â†’ texto no alvo) | **17 ms** (16â€“23) | **14 ms** (13â€“15) |
| capturar a cÃ³pia | â‰¤ 30 ms | â‰¤ 30 ms |

Estamos no mesmo patamar, e a captura deixou de ser o ponto fraco: antes dela
uma cÃ³pia sÃ³ entrava depois de atÃ© **320 ms** (o polling) e, se o usuÃ¡rio
copiasse duas coisas rÃ¡pido, a primeira se perdia para sempre.

**TrÃªs armadilhas que o harness teve de resolver** (e que valem para qualquer
comparaÃ§Ã£o futura):

1. **Janela alvo em integridade mÃ©dia.** O Raycast (integridade mÃ©dia) nÃ£o
   consegue digitar numa janela de processo elevado (UIPI), e o harness precisa
   ser elevado para mexer no Rayclip de release. A janela alvo mora entÃ£o num
   processo separado, criado por **tarefa agendada `/RL LIMITED`** (mÃ©dia sem
   UAC â€” o truque de lanÃ§ar pelo Explorer nÃ£o funciona a partir de shell
   elevado), e a conversa Ã© por dois arquivos (`alvo_cmd.txt`/`alvo_state.txt`).
   Como `time.perf_counter()` Ã© QueryPerformanceCounter no Windows, os dois
   processos medem na mesma linha do tempo.
2. **Scan code obrigatÃ³rio.** Com `wScan = 0`, teclas "de comando" passavam
   (`Ctrl+Shift+V`, letras) mas o **Enter era ignorado** pelo WPF do Raycast.
   Com `MapVirtualKeyW(vk, 0)` no `KEYBDINPUT` o Enter funciona nos dois.
3. **Filtrar pela busca, nÃ£o usar "o primeiro da lista".** Com item fixado
   (pin) no topo, o primeiro da lista nÃ£o Ã© a cÃ³pia mais recente â€” a primeira
   versÃ£o do harness mediu e validou o item errado.

Como rodar:

```
python _ref/harness_compare.py           # tudo
python _ref/harness_compare.py open      # sÃ³ abertura
python _ref/harness_compare.py paste     # sÃ³ colagem
python _ref/harness_compare.py capture   # sÃ³ captura
```

SaÃ­da tambÃ©m em `_ref/compare_resultado.txt`.

### 8.26 v0.1.20 â€” revisÃ£o do fluxo de clipboard (e a mudanÃ§a que faltava)

RevisÃ£o ponta a ponta de `capture.rs` + `start_watcher`: o que estava certo e o
que nÃ£o estava.

**Estava certo** (mantido):

- Formatos "nÃ£o registre isto" respeitados (`ExcludeClipboardContentFromMonitorProcessing`,
  `Clipboard Viewer Ignore`, `CanIncludeInClipboardHistory = 0`) e lista de
  gerenciadores de senha por processo dono do clipboard.
- Ordem de leitura: arquivos â†’ GIF cru â†’ bitmap â†’ texto (com HTML e RTF), com
  `trim` de CR/LF/NUL e descarte de texto sÃ³ de espaÃ§os.
- Hash sÃ³ do **conteÃºdo** (imagem com `hash_bytes`, nÃ£o com `from_utf8_lossy`),
  entÃ£o o mesmo texto vindo do navegador e do editor Ã© uma entrada sÃ³.
- Nossas prÃ³prias escritas no clipboard ficam em `ignore_sequences` (8 posiÃ§Ãµes)
  â€” `paste_many` escreve vÃ¡rias seguidas e o watcher sÃ³ consome uma por vez.
- Ãndice de detecÃ§Ã£o de link/e-mail/cor em `capture.rs` (com os testes de
  `#ggg`, `rgb()/hsl()`).

**O que estava errado â€” e foi corrigido:**

1. **Captura por polling de 320 ms.** Duas cÃ³pias dentro de uma janela de
   320 ms: a primeira **nunca** entrava no histÃ³rico (a sequÃªncia jÃ¡ era a da
   segunda). Agora um **listener do Windows** (`AddClipboardFormatListener` +
   `WM_CLIPBOARDUPDATE`, janela *message-only*) avisa no instante da cÃ³pia; o
   polling de 700 ms fica sÃ³ como rede de seguranÃ§a. Toda a captura roda numa
   thread de trabalho alimentada por canal, entÃ£o o listener nunca segura a
   fila de mensagens. `LAST_SEQ` com `swap` impede que listener e polling
   processem a mesma cÃ³pia duas vezes.
2. **Atalhos registrados em bloco.** `on_shortcuts([show, paste])` falhava
   inteiro se **um** dos dois estivesse tomado (por exemplo `Ctrl+Shift+V` pelo
   Raycast) e o app ficava sem atalho nenhum, sem aviso. Agora cada atalho Ã©
   registrado sozinho e o que falha vira aviso no log/`settings`.

Coberto por: a tabela do Â§8.27 (captura â‰¤ 30 ms e colagem em 21 ms).

### 8.25 v0.1.19 â€” a prÃ©via do link era o problema (nÃ£o o nome)

Depois da 0.1.18 o usuÃ¡rio foi claro: "melhorou mas nÃ£o era sobre o nome era sÃ³ a
visualizaÃ§Ã£o que eu queria mesmo o link pode manter". Olhando a Screenshot_25 de
novo com isso em mente: o cartÃ£o do link no painel de detalhes era uma **tira
estreita com a URL cortada e nenhuma imagem** â€” a prÃ©via, nÃ£o o rÃ³tulo.

CorreÃ§Ãµes:

- **RÃ³tulo da lista de volta para a URL** (`displayTitle` original). O tÃ­tulo da
  pÃ¡gina nÃ£o foi pedido; o que faltava era a imagem.
- **CartÃ£o volta a usar `link.title`** (tÃ­tulo da pÃ¡gina) com `entry.text` de
  reserva â€” o tÃ­tulo ali Ã© parte da prÃ©via, nÃ£o do rÃ³tulo.
- **Capa com candidatas em ordem de qualidade**: `og:image` da pÃ¡gina e, para
  YouTube, `maxresdefault.jpg` (1280Ã—720) e depois `hqdefault.jpg`. A primeira
  que baixa vira a capa; antes era uma tentativa sÃ³ e, se falhasse, ficava vazio.
- **Bloco de reserva `.link-ph`**: sem capa (pÃ¡gina sem `og:image`, arquivo de
  CDN, arquivo apagado) o topo do cartÃ£o mostra o favicon grande + o site sobre
  um gradiente, em vez de um retÃ¢ngulo vazio. `onError` na `<img>` troca para o
  bloco se o arquivo tiver sumido do cache.
- **`FETCH_VERSION = 5` e "sem capa" conta como incompleto** na fila: uma entrada
  com tÃ­tulo mas sem imagem tambÃ©m Ã© re-buscada.
- **Uma re-tentativa de capa por execuÃ§Ã£o** (`capa_tentadas`, atÃ© 3 por abertura,
  sÃ³ quando a fila normal estÃ¡ vazia): download recusado (429, site lento) se
  conserta sozinho na sessÃ£o seguinte, sem virar trÃ¡fego a cada abertura.

**Medido (debug, 25 links no banco real):**

| Entrada | Antes | Depois |
|---|---|---|
| `youtube.com/watch?v=dQw4w9â€¦` | cartÃ£o sem imagem, URL cortada | capa **480Ã—360** (hqdefault), altura 168, tÃ­tulo da pÃ¡gina |
| pichau Abaddon/Hades/mouse | sem prÃ©via | capa OG **300Ã—300** + descriÃ§Ã£o |
| `github.com/â€¦/Leonida` | sem prÃ©via | capa **opengraph 134 KB** (re-tentativa por execuÃ§Ã£o) |
| `discord.gg/PEsaYjhF` | sem prÃ©via | capa **889 KB** |
| klipy / shopee (Cloudflare) | retÃ¢ngulo vazio | bloco com favicon + `klipy.com` / `shopee.co.th` |
| `cdn.discordapp.com/â€¦mp4` | URL crua | bloco com favicon + `cdn.discordapp.com` |

Placar: **16 de 25** links com capa real; os 9 restantes tÃªm o bloco de site â€”
nenhum cartÃ£o fica vazio.

### 8.24 v0.1.18 â€” o buscador de metadados confiÃ¡vel (base da prÃ©via)

O usuÃ¡rio apontou "alguns links que nÃ£o aparecem corretamente" (Screenshot_25).
Investigando, duas falhas de **dados** (nÃ£o de layout) sustentavam qualquer
prÃ©via ruim:

1. **O `ureq` (rustls) leva 403 de vÃ¡rios sites.** ImpressÃ£o digital de TLS
   prÃ³pria: a Pichau responde `403` e o WinINet do sistema, testado como plano
   B, devolvia a pÃ¡gina "Site em ManutenÃ§Ã£o". SÃ³ o **`curl.exe`** do prÃ³prio
   Windows (existe desde o 10 1803) recebeu o HTML do produto.
2. **A fila de re-tentativa sÃ³ olhava Ã­cone.** Quem tinha favicon mas nÃ£o tinha
   tÃ­tulo/capa nunca era buscado de novo â€” ficava incompleto para sempre.

CorreÃ§Ãµes:

- **Plano B por `curl.exe`** (`CREATE_NO_WINDOW`, `Stdio::null()`, `--max-time 9`,
  `--compressed`, `--max-filesize 3 MB`) quando o ureq falha; teto de parse subiu
  para 2,5 MB porque a `<title>` do YouTube fica em ~907 KB de pÃ¡gina.
- **YouTube por oEmbed** (`youtube.com/oembed`, parser JSON prÃ³prio com pares
  surrogados): tÃ­tulo limpo, sem " - YouTube", para vÃ­deo e canal.
- **CabeÃ§alhos de navegador** (`Accept`, `Accept-Language`) nos dois caminhos.
- **`titulo_ruim()`**: "Just a momentâ€¦", "Attention Required", "403 Forbidden",
  "Site em ManutenÃ§Ã£o" nÃ£o viram "nome do link".
- **`LinkMeta.fetch_v` + `FETCH_VERSION`**: cada entrada incompleta ganha **uma**
  nova tentativa quando o buscador melhora, em vez de ficar presa no primeiro
  fracasso (`tried` sozinho nÃ£o permitia isso).

| Link | Antes | Depois |
|---|---|---|
| pichau (3 entradas) | sem metadados (403) | tÃ­tulo do produto + capa OG |
| `youtu.be/NrqjrUPgRsI` | sem tÃ­tulo | `ABSURDO! Eu trouxe o GTA 6 pro meu PC (E TÃ LINDO!!)` |
| `youtube.com/@raycast` | sem tÃ­tulo | `Raycast` |
| klipy (Cloudflare) | tÃ­tulo `Just a moment...` | sem tÃ­tulo (descartado), sem re-tentar |

### 8.23 v0.1.17 â€” apagar vÃ¡rias seleÃ§Ãµes (com confirmaÃ§Ã£o)

AtÃ© a 0.1.16 o `Delete` sÃ³ agia sobre **uma** entrada: com vÃ¡rias marcadas (Ctrl+clique),
o painel de aÃ§Ãµes nÃ£o tinha como apagar o conjunto e a tecla apagava apenas o item
selecionado â€” o usuÃ¡rio via "Paste 3 Items" e "Save 3 Items Asâ€¦" mas nenhum
"Delete 3". Agora existe o caminho completo, com confirmaÃ§Ã£o obrigatÃ³ria.

**Backend â€” um comando para o lote.**

`delete_entries(ids: Vec<String>)` em `lib.rs` pega `lock_store` **uma vez**, remove
todos e devolve `entries_now` (mesmo padrÃ£o de `clear_entries`). Apagar 200 itens
chamando `delete_entry` 200 vezes custaria 200 travadas do store e 200 payloads de
lista (~1,7 MB cada) â€” com o comando de lote Ã© uma travada e um payload.
Exposto no front como `api.deleteEntries(ids)`.

**ConfirmaÃ§Ã£o (`src/components/ConfirmDialog.tsx`).**

Card de 430 px no mesmo `modal-backdrop` do diÃ¡logo "Save N items": Ã­cone de
lixeira em tile vermelho, tÃ­tulo `Delete N entries?`, aviso "They are removed from
the history for good â€” pinned entries included. This can't be undone." e a **lista
real do que vai embora** (atÃ© 5 tÃ­tulos com o tipo em maiÃºsculas, o resto vira
"+N more") â€” o usuÃ¡rio confirma olhando os itens, nÃ£o um nÃºmero abstrato.

Teclado, com a regra de nunca apagar por acidente:

| Tecla | Efeito |
|---|---|
| foco inicial | **Cancel** (nÃ£o o botÃ£o destrutivo) |
| `Enter` com foco em Cancel | **cancela** |
| `Enter` com foco em Delete | apaga |
| `â†` / `â†’` | alterna o foco entre os dois botÃµes |
| `Esc` | cancela |

Os eventos sÃ£o tratados em **capture** com `stopImmediatePropagation`, senÃ£o o `Esc`
vazaria para o handler global e esconderia a janela; o handler principal tambÃ©m tem
`if (confirmIds) return`. O botÃ£o destrutivo Ã© `.btn-danger` (fundo `var(--red)`).

**Onde dÃ¡ para chegar na exclusÃ£o mÃºltipla.**

1. `Delete` com **mais de uma** entrada marcada â†’ abre a confirmaÃ§Ã£o;
2. `Delete` com **nenhuma/uma** marcada â†’ apaga a entrada selecionada na hora, como
   antes (sem diÃ¡logo â€” apagar um item Ã© barato e reversÃ­vel pela memÃ³ria do usuÃ¡rio);
3. painel de aÃ§Ãµes (`Ctrl+K`) com seleÃ§Ã£o mÃºltipla â†’ novo item **"Delete N Entries"**
   (danger, keycap `DELETE`) entre "Save N Items Asâ€¦" e "Clear Selection (N)".

Depois de confirmar: `selection` vai para vazio, o painel fecha e o rodapÃ© mostra
`N entries deleted` (ou `Delete failed - â€¦` em erro, com a lista intacta).

**Medido (debug, mouse/teclado reais via `Input.*` do CDP):**

| O que | Resultado |
|---|---|
| `Ctrl+clique` em 2 linhas + `Delete` | diÃ¡logo `Delete 2 entries?`, os 2 tÃ­tulos listados, foco em **Cancel** |
| `Esc` no diÃ¡logo | fecha o diÃ¡logo, **as 2 continuam marcadas**, janela viva |
| `Enter` com foco em Cancel | **cancela** (nada apagado) |
| `â†’` + `Enter` | apaga as 2: restou 1 de 3 entradas de teste, marcadores limpos, rodapÃ© `2 entries deleted` |
| `Delete` com 1 selecionada | apaga direto, **sem diÃ¡logo** |
| `Ctrl+K` com 2 marcadas | painel mostra `Delete 2 Entries` + keycap `DELETE`, danger |
| item do painel (mousedown real) | fecha o painel, abre a confirmaÃ§Ã£o com os 2 itens |

**Pegadinhas encontradas no caminho** (para nÃ£o repetir): os itens do painel de aÃ§Ãµes
usam `onMouseDown` (nÃ£o `onClick`) â€” `.click()` sintÃ©tico nÃ£o dispara nada; e o token
de cor Ã© **`--red`**, nÃ£o `--color-red`: `var(--color-red)` sem fallback resolve
invÃ¡lido e a declaraÃ§Ã£o Ã© descartada (o botÃ£o destrutivo ficava cinza).

### 8.22 v0.1.16 â€” micro-comportamentos: deduplicaÃ§Ã£o, ordem da busca e digitaÃ§Ã£o

TrÃªs ajustes de "parece natural" (a lista veio de uma anÃ¡lise externa, linha por linha
verificada no cÃ³digo):

**1. Copiar a mesma coisa de lugares diferentes.** A deduplicaÃ§Ã£o por hash jÃ¡ existia
(Â§7.1), mas tinha dois furos:

- o hash incluÃ­a **HTML/RTF**: o mesmo texto copiado do navegador e do editor virava
  **duas** entradas. Agora o hash Ã© sÃ³ do **conteÃºdo** (`hash_of(&["text", texto])`);
  a origem continua guardada como metadado (`source`, `source_icon`) no mesmo registro.
- ao promover o item repetido, o cÃ³digo **criava um id novo**, copiava os blobs de
  imagem para o id novo e apagava a linha antiga. Agora o **id Ã© preservado**: o
  `upsert` sobrescreve a mesma chave primÃ¡ria, os blobs jÃ¡ estÃ£o no lugar e as URLs
  `http://rayclip.localhost/img/<id>` continuam vÃ¡lidas (sÃ³ o `?v=created_at` muda).

O que se mantÃ©m de propÃ³sito: `pinned`, `ocr_text`, `link`, `html`/`rtf` antigos quando
o novo nÃ£o tem, e o `source` passa a ser o da Ãºltima cÃ³pia.

Dados sensÃ­veis: `ExcludeClipboardContentFromMonitorProcessing`, `Clipboard Viewer
Ignore` e `CanIncludeInClipboardHistory = 0` jÃ¡ barravam a gravaÃ§Ã£o (Â§7.1), entÃ£o
gerenciador de senha **nÃ£o** entra nem promove nada.

**2. Ordem da busca.** Antes a lista era sempre re-agrupada por data (Pinned/Today/â€¦),
entÃ£o o ranqueamento era impossÃ­vel: `groupEntries` destruÃ­a qualquer ordem por
relevÃ¢ncia. Agora, **com busca ativa**, os resultados vÃ£o num bloco Ãºnico sem rÃ³tulo
(`buckets = [{ label: "", entries }]`) em ordem de relevÃ¢ncia (`rankEntries` em
`format.ts`):

1. item de texto/vÃ­nculo **antes** de imagem que sÃ³ casou pelo OCR (`tier`);
2. dentro do tipo, **fixados** primeiro;
3. casamento **exato**, depois **inÃ­cio**, depois **comeÃ§o de palavra**, depois **meio**
   (`hitRank`);
4. empate â†’ **recÃªncia** (o `sort` Ã© estÃ¡vel e a lista de entrada jÃ¡ vem da mais recente).

**3. DigitaÃ§Ã£o, seleÃ§Ã£o e prÃ©via.**

- O **primeiro resultado fica sempre selecionado** (`useEffect` sobre `flat`): antes,
  digitar atÃ© o item selecionado sair do filtro deixava a seleÃ§Ã£o nula e o `Enter` nÃ£o
  colava nada.
- Foco na busca com **texto selecionado** (`focusSearch()` â†’ `focus()` + `select()`),
  para digitar substituir; `Ctrl+A` dentro do campo pega sÃ³ o campo.
- `Enter` continua colando e escondendo em ~45 ms (Â§8.15).

**Medido (debug, teclado/mouse reais via `Input.*` do CDP, 1.620 entradas):**

| O que | Resultado |
|---|---|
| copiar "DEDUP-PROVA-2026" 2Ã— (fixado entre as cÃ³pias) | **1** entrada, **mesmo id** `60760bbd`, `pinned=true`, total inalterado, Ã­ndice 0 |
| copiar a mesma imagem 2Ã— | **1** entrada, mesmo id `55cf995d`, `hasImage=true`, `/img/<id>` ainda carrega **3840Ã—2160** |
| copiar mesmo texto com/sem formataÃ§Ã£o | (o `CF_HTML` do teste nÃ£o foi reconhecido pelo Windows â€” verificado sÃ³ no cÃ³digo) |
| busca "processos" (1.620 entradas) | 18 de texto primeiro, **4 de OCR depois** (`primeiroOcr=18 > ultimoTxt=17`) |
| busca "windows" | 22 resultados, fixados no topo, primeiro item **jÃ¡ selecionado** |
| busca exata "DEDUP-PROVA-2026" | 1 resultado, **Ã© o primeiro** e estÃ¡ selecionado |
| latÃªncia digitarâ†’pintar (1 rAF, 1.620 entradas) | **7,9â€“12,4 ms** |
| 8 Ã— `â†“` seguidos | seleÃ§Ã£o passou por 8 entradas diferentes, prÃ©via acompanhou, **~7 ms** por passo |
| `Ctrl+A` + `Backspace` no campo | limpa sÃ³ a busca (nÃ£o a pÃ¡gina) |

### 8.21 v0.1.15 â€” a prÃ©via quebrou na 0.1.14 (duas pegadinhas de CSS)

O usuÃ¡rio reportou a prÃ©via "toda estranha" e a mÃ£ozinha de arrastar errada.
Duas causas independentes, as duas introduzidas no zoom da 0.1.14:

1. **A imagem crescia atÃ© o tamanho natural e era cortada pelo rodapÃ©.** O
   `ZoomableImage` aplicava `style={{ maxHeight: "100%" }}` no `<img>`. Contra um
   pai de altura automÃ¡tica, **porcentagem de `max-height` Ã© ignorada** â€” e isso
   sobrescrevia o `.preview img { max-height: min(340px, 52vh) }`. A imagem ia de
   897Ã—486 para ~897 px de altura dentro de uma coluna de 389 px.
2. **No card grande a imagem continuava estourando.** Mesmo tirando o inline, a
   regra `.viewer-body .zoomwrap img { max-height: 100% }` nÃ£o resolvia porque o
   `.zoomwrap` era `display: grid` com **track automÃ¡tico**: porcentagem contra
   track de tamanho indefinido tambÃ©m Ã© ignorada (o track era dimensionado pelo
   prÃ³prio conteÃºdo â†’ 377 px dentro de um corpo de 282 px).

CorreÃ§Ãµes:

- `max-width`/`max-height` inline removidos do `<img>`; o enquadramento vem do
  CSS de cada contexto (`.preview` mantÃ©m `min(340px, 52vh)` e largura 100%).
- `.zoomwrap` virou **flex** (`align-items/justify-content: center`), em vez de
  grid: em flex a porcentagem de `max-height` resolve contra a altura definida do
  contÃªiner, entÃ£o o card grande encaixa a imagem (696Ã—282 de 282 disponÃ­veis).
- Cursor de arrasto: `.preview-zoomable .zoomwrap.zoomed` (0,3,0) vencia
  `.zoomwrap.grabbing` (0,2,0) â€” a mÃ£ozinha ficava em `grab` durante o arrasto.
  Adicionada `.preview-zoomable .zoomwrap.zoomed.grabbing { cursor: grabbing }`.
  O estado `dragging` agora Ã© **estado React** (antes era `ref`, e a transiÃ§Ã£o
  ficava presa em `none` depois do primeiro arrasto).
- `user-select: none` no `.zoomwrap` (arrastar nÃ£o seleciona a imagem).

**Medido (debug, mouse de verdade via `Input.dispatchMouseEvent`):**

| O que | Antes (0.1.14) | Depois (0.1.15) |
|---|---|---|
| prÃ©via no painel (897Ã—486 natural) | altura estourava a coluna, cortada no rodapÃ© | **469Ã—254** (limite `min(340, 52vh)`), nada cortado |
| imagem no card grande | **696Ã—377** dentro de 282 px disponÃ­veis (`dentro: false`) | **696Ã—282**, `dentro: true` |
| cursor com zoom | `grab` (nunca `grabbing`) | `grab` â†’ **`grabbing`** durante o arrasto â†’ `grab` |
| arrasto no painel | â€” | `translate(-30px, -20px)` aplicado, card **nÃ£o** abriu |
| arrasto no card | â€” | `translate(20px, 12px)` |
| duplo clique | â€” | volta a `scale(1)` |
| arrasto com zoom < 100% | â€” | nÃ£o move (pan sÃ³ com `zoom > 1`) |
| card do "Save N items" | â€” | imagem **400Ã—217** dentro de 400Ã—250 |

### 8.20 CorreÃ§Ãµes do zoom e revisÃ£o de padrÃµes que quebram o app

Dois defeitos encontrados usando a v0.1.13:

1. **O scroll rolava a coluna em vez de tirar o zoom.** Causa: o React registra
   `onWheel` como **passivo**, entÃ£o `preventDefault()` era ignorado e o wheel
   vazava para o `overflow-y: auto` da coluna de detalhes. AlÃ©m disso o zoom
   parava em 100%, entÃ£o girar para baixo nÃ£o fazia nada e o mesmo evento rolava.
2. **NÃ£o dava para reduzir abaixo de 100%.**

O que mudou:

- `wheel` Ã© registrado numa **ref com `{ passive: false }`** (`ImageViewer.tsx`),
  com `preventDefault` + `stopPropagation` de verdade.
- Faixa de zoom **25% a 800%** (era 100%â€“800%).
- No painel de detalhes o zoom sÃ³ Ã© interceptado **depois de clicar na imagem**
  (`armed`). Antes disso o scroll rola a coluna normalmente, como o usuÃ¡rio pediu.
  Um selo "scroll to zoom Â· Esc to exit" e o cursor `zoom-in` avisam do estado.
- O clique na prÃ©via **nÃ£o abre mais** o card grande (era o gesto que o usuÃ¡rio
  queria para armar o zoom): o card grande agora tem um **botÃ£o â¤¢** dedicado, o
  item **Open Preview (Space)** no painel de aÃ§Ãµes e o prÃ³prio `EspaÃ§o`.

**PadrÃµes de quebra revisados** (cada linha virou uma guarda no cÃ³digo):

| Risco | Guarda |
|---|---|
| `Esc` no modo zoom fecharia/esconderia a janela | listener em **capture** com `stopImmediatePropagation`, sÃ³ enquanto `armed` |
| `Esc` enquanto se **renomeia** ou digita na busca | o handler sai fora se `activeElement` Ã© `INPUT`/`TEXTAREA`/`contentEditable` |
| Dois `Esc` concorrentes (zoom da prÃ©via + card grande) fechariam o card no segundo toque | abrir o card **desarma** o zoom (`setZoomArmed(false)` em todos os caminhos: â¤¢, `EspaÃ§o`, painel de aÃ§Ãµes) |
| Scroll preso no zoom sem saÃ­da (nÃ£o conseguiria rolar a coluna) | clique **fora** da imagem desarma (`pointerdown` em capture), `Esc` desarma, trocar de entrada desarma, reabrir a janela desarma |
| Arrastar a imagem abriria o card ao soltar o botÃ£o | `moved` (>3 px) cancela o clique |
| Pan quando a imagem estÃ¡ menor que 100% | pan sÃ³ com `zoom > 1` |
| Zoom de pÃ¡gina do WebView2 com `Ctrl`+scroll | medido: `devicePixelRatio`, largura e altura nÃ£o mudam (nada a fazer) |
| Selo de zoom em cima do selo "GIF" | `%` foi para a **esquerda**, dica para o **topo-esquerdo** |
| Preview do "Save N items" herdando o comportamento antigo | o mesmo componente, jÃ¡ com o wheel nÃ£o-passivo |

**Verificado com entrada real** (`_ref/cdp_wheel.py`, `Input.dispatchMouseEvent`
de wheel e clique de verdade, nÃ£o evento sintÃ©tico; coluna forÃ§ada a rolar com um
espaÃ§ador de 1600 px):

| Passo | Resultado medido |
|---|---|
| wheel **sem** clicar na imagem | `.details.scrollTop` 0 â†’ **360** e zoom **100%** (scroll livre) |
| clique na imagem | `armed=true` |
| wheel **para baixo** armado | zoom **66%**, `scrollTop` continua **0** |
| wheel **para cima** armado | **115%** |
| `Esc` | volta a **100%**, `armed=false`, janela viva |
| â¤¢ â†’ card grande | 720Ã—349 |
| wheel para fora no card | **50%** (antes travava em 100%) |
| `EspaÃ§o` com a prÃ©via armada | card abre e **desarma** a prÃ©via; o 1Âº `Esc` fecha o card |
| clique na tabela de informaÃ§Ãµes | desarma |
| teclado real: `Alt+EspaÃ§o`, `â†“`, `Ctrl+K`, `Esc`, `Esc` | mostra â†’ painel â†’ esconde (nada quebrou) |

### 8.19 Zoom na imagem e visualizador grande (Quick Look do app)

Antes a imagem copiada sÃ³ aparecia enquadrada no painel de detalhes: para ver um
detalhe de um print, nÃ£o havia nada a fazer.

**Componente Ãºnico** (`src/components/ImageViewer.tsx`) com dois usos:

- `ZoomableImage` â€” imagem com **zoom no scroll** (1Ã— a 8Ã—, passo de 15%) e
  **arrasto** para mover quando ampliada, badge com a porcentagem, duplo clique
  volta a 100%. Arrastar **nÃ£o** conta como clique: sÃ³ um clique sem movimento
  dispara `onTap` (senÃ£o mover a imagem abria a prÃ©via).
- `ImageViewer` â€” card grande centrado (padrÃ£o 720Ã—349 numa janela de 900Ã—489),
  **redimensionÃ¡vel** pelo canto (320Ã—240 atÃ© quase a janela inteira), com zoom e
  arrasto dentro, rodapÃ© com `%` e dica, e fechamento por `Esc`, `EspaÃ§o` ou
  clique fora. O `Esc`/`EspaÃ§o` sÃ£o tratados em **capture** com
  `stopImmediatePropagation` para nÃ£o vazarem para os atalhos do app (um `Esc`
  ali esconderia a janela em vez de fechar a prÃ©via).

**Como abrir:** clique na prÃ©via do painel de detalhes, item **Open Preview**
(`EspaÃ§o`) no painel de aÃ§Ãµes, ou `EspaÃ§o` com uma imagem selecionada. O
`EspaÃ§o` sÃ³ abre a prÃ©via quando o campo de filtro estÃ¡ vazio â€” com busca
digitada ele continua sendo espaÃ§o.

O mesmo `ZoomableImage` foi reaproveitado dentro do "Save N items" (Â§8.17), entÃ£o
o card grande de lÃ¡ tambÃ©m ganhou zoom e arrasto.

**Medido (debug, via CDP):** trÃªs eventos de scroll na prÃ©via â†’ `scale(1.52)` e
badge **152%**; clique simples â†’ card **720Ã—349 em x=90, y=70**; scroll dentro do
card â†’ **175%**; arrasto â†’ `translate(60px, 40px)`; canto â†’ card de **720Ã—349
para 600Ã—279**; arrastar na prÃ©via **nÃ£o** abriu o card, clique sem arrasto
abriu; `EspaÃ§o` fechou e reabriu; `Esc` fechou e a janela principal continuou.

### 8.64 A legenda clÃ¡ssica voltava ao abrir pela bandeja (v0.1.48)

Sintoma do usuÃ¡rio: clicar no Ã­cone da bandeja do Rayclip abria a janela **com
a barra de tÃ­tulo do Windows 7** (Ã­cone, "Rayclip", minimizar/maximizar/fechar).

#### Por que todas as medidas anteriores passaram

A correÃ§Ã£o da v0.1.46 mede `janela âˆ’ cliente`: se a faixa dÃ¡ 0, "nÃ£o hÃ¡ barra".
Isso estava â€” e continua â€” correto, mas **incompleto**: com a Ã¡rea nÃ£o-cliente
em zero, o que o Windows faz ao decidir repintar a legenda Ã© desenhÃ¡-la **dentro
da Ã¡rea do cliente**, no alto. A faixa continua 0 e a barra aparece assim mesmo.
Era por isso que o defeito sÃ³ existia no caminho da bandeja: quem dispara esse
repintar Ã© uma mudanÃ§a de composiÃ§Ã£o vinda do shell (a gaveta de Ã­cones), e nÃ£o
o atalho global, que jÃ¡ abre com a composiÃ§Ã£o no estado que o app pediu.

#### ReproduÃ§Ã£o (medida)

`_ref/teste_moldura2.py`, passo 4 â€” deixa a janela no estado que uma mudanÃ§a de
composiÃ§Ã£o deixa: forÃ§a `DWMWA_NCRENDERING_POLICY = DWMNCRP_USEWINDOWSTYLE`
(volta a valer o `WS_CAPTION` do estilo), manda `WM_NCACTIVATE`,
`WM_NCUAHDRAWCAPTION` e `WM_NCUAHDRAWFRAME`.

| Build | Faixa | Pixels claros nas 26 linhas do topo | Veredito |
|---|---|---|---|
| v0.1.47 | (0, 0) | **670** | legenda clÃ¡ssica (confirmado na captura) |
| v0.1.48 | (0, 0) | **0** | sem legenda (confirmado na captura) |

A faixa ser 0 nos dois casos Ã© justamente a liÃ§Ã£o: **este defeito nÃ£o aparece
nessa medida**.

#### O que mudou (`win32.rs`)

1. **`WM_NCACTIVATE` devolve TRUE e descarta o resultado do `DefSubclassProc`.**
   Ã‰ o `DefWindowProc` que repinta a moldura; devolver TRUE diz "eu cuidei, nÃ£o
   repinte". O `DefSubclassProc` **continua sendo chamado antes**, porque o tao
   usa essa mensagem para marcar `set_active` e disparar ganho/perda de foco â€”
   pular a chamada quebraria o estado interno dele.
2. **`WM_NCUAHDRAWCAPTION` / `WM_NCUAHDRAWFRAME` (0x00AE / 0x00AF) -> 0.**
   SÃ£o as mensagens nÃ£o documentadas do caminho clÃ¡ssico de legenda.
3. **`redesenhar_moldura()`** depois de reafirmar a polÃ­tica:
   `RedrawWindow(RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW)`. Reafirmar a
   polÃ­tica **nÃ£o apaga** o que o DWM jÃ¡ compÃ´s â€” Ã© preciso mandar redesenhar a
   moldura na hora.

`WM_NCCALCSIZE` continua **sem** ser interceptado de propÃ³sito: o tao responde 0
para janela sem moldura, mas tambÃ©m encolhe a janela maximizada para nÃ£o cobrir
a barra de tarefas (medido: 1936Ã—1056 numa tela de 1080). Responder 0 aqui
jogaria isso fora.

#### Provas

`_ref/teste_moldura2.py` (build de depuraÃ§Ã£o, janela normalizada em 1120Ã—720):

| Passo | Resultado |
|---|---|
| 1. aberta | faixa **(0, 0)** |
| 2. arrasto na borda direita | 1120 -> **1200** px (resize intacto) |
| 3. maximada | **1936Ã—1056** numa tela de 1080 (deixa a barra) |
| 4. sabotagem | faixa (0, 0), **0** pixels claros no topo (antes: 670) |

E o caminho **real** da bandeja, sem sabotagem: `_ref/teste_tray_clique.py`
pergunta ao prÃ³prio tauri onde estÃ¡ o Ã­cone (`tray_rect`), abre a gaveta de
Ã­cones ocultos e clica nele com entrada sintÃ©tica -> `tray: clicado` no log,
janela aberta, faixa (0, 0) e nenhuma legenda na captura.

Duas portas ficaram no app sÃ³ para esses testes: `tray_rect` (posiÃ§Ã£o do Ã­cone
na tela) e `simular_bandeja` (chama o mesmo `show_window` da bandeja).

`cargo test --lib` **62/62** Â· `cargo clippy --all-targets` 0 Â· `npx tsc --noEmit` 0.

### 8.65 A v0.1.48 trouxe a legenda de volta no atalho â€” e a liÃ§Ã£o do `WM_NCACTIVATE` (v0.1.49)

Na v0.1.48 o `WM_NCACTIVATE` passou a devolver **1**. O valor de retorno dessa
mensagem nÃ£o Ã© decorativo: devolver TRUE **pede** que o sistema repinte a barra
de tÃ­tulo. Numa mÃ¡quina em que a moldura Ã© pintada pelo caminho clÃ¡ssico (sem
composiÃ§Ã£o do DWM â€” VM, RDP, driver antigo), isso desenha a legenda **a cada
ativaÃ§Ã£o**, ou seja, a cada abertura pelo atalho. Foi exatamente o que o usuÃ¡rio
relatou depois da atualizaÃ§Ã£o.

Agora devolve **0** ("nÃ£o repinte a moldura"), e o `DefSubclassProc` continua
rodando antes (o tao precisa da mensagem para marcar `set_active`).

#### O que ficou (medido, um a um)

| PeÃ§a | Por quÃª |
|---|---|
| `WM_NCACTIVATE` -> 0 | nÃ£o pede repintura; era o gatilho do defeito |
| `politica_dwm` na prÃ³pria ativaÃ§Ã£o | a polÃ­tica tem de valer **antes** de o DWM compor a moldura |
| `WM_NCUAHDRAWCAPTION`/`WM_NCUAHDRAWFRAME` -> 0 | caminho clÃ¡ssico de legenda |
| `RedrawWindow(RDW_FRAME ...)` na reafirmaÃ§Ã£o | **Ã© o que apaga** a legenda jÃ¡ composta |
| `WM_NCPAINT` -> 0 | nada de moldura pintada pela janela |

O `RDW_FRAME` foi testado nas duas pontas: **sem** ele (sÃ³ invalidando o
cliente) a legenda composta **nÃ£o** some; **com** ele some. Ele roda sempre na
reafirmaÃ§Ã£o â€” tentar rodÃ¡-lo sÃ³ "quando havia NC composto" falhou, porque o DWM
pode compor a legenda **depois** da polÃ­tica ser desligada.

#### MediÃ§Ãµes

- Atalho `Alt+Space` seis vezes seguidas: `DWMWA_NCRENDERING_ENABLED = False` em
  **6 de 6**, faixa (0, 0) e captura do topo sem legenda.
- Sabotagem (`DWMNCRP_USEWINDOWSTYLE` + `WM_NCACTIVATE` + `WM_NCUAHDRAW*`): a
  captura do topo continua sem legenda.
- Resize pela borda: 1120 -> 1200 px. Maximizar: 1936x1056 numa tela de 1080.

#### Armadilha de mediÃ§Ã£o registrada

Contar "pixels claros nas primeiras 26 linhas" dÃ¡ falso-positivo: em vÃ¡rias
capturas o nÃºmero salta de 0 para ~1230 **sem legenda nenhuma** â€” Ã© a borda de
foco da janela (o realce de 1â€“2 px na moldura) entrando na conta. A conferÃªncia
confiÃ¡vel Ã© a combinaÃ§Ã£o de `DWMWA_NCRENDERING_ENABLED` com a captura olhada de
fato. Foi essa armadilha que fez parecer, por um tempo, que a v0.1.48 tinha
consertado o caminho da bandeja e quebrado o do atalho ao mesmo tempo.

### 8.66 "Isso jÃ¡ era problema antes?" â€” sim, e agora a faixa Ã© forÃ§ada a zero (v0.1.50)

#### A pergunta do usuÃ¡rio

Antes de mexer em cÃ³digo, procurei a assinatura do defeito (o botÃ£o **fechar
vermelho** da legenda nas primeiras 40 linhas) em **todas** as capturas que
existem no projeto e nas enviadas pelo usuÃ¡rio:

| Captura | Quando | Legenda? |
|---|---|---|
| `_ref/capturas/*` (testes das v0.1.3xâ€“0.1.4x) | 2026-11-24 | **nÃ£o** |
| `Screenshot_2..5` | 2026-03-04 | outro app (1162x882) â€” nÃ£o conta |
| **`Screenshot_28`** (bandeja) | 2026-11-25 **21:46** (v0.1.46) | **sim** |
| `Screenshot_29` (configuraÃ§Ãµes) | 2026-11-25 23:41 | faixa **vazia de ~16 px** |
| **`Screenshot_30`** (atalho) | 2026-11-25 **23:44** (v0.1.49) | **sim** |

Duas conclusÃµes:

1. **NÃ£o nasceu na v0.1.48.** A captura de 21:46, feita na v0.1.46, jÃ¡ mostra a
   legenda. A v0.1.48 sÃ³ a tornou mais frequente (ela *pedia* a repintura).
2. **`Screenshot_29` Ã© a peÃ§a que faltava**: uma faixa de ~16 px **vazia** no
   topo. Faixa vazia = a Ã¡rea nÃ£o-cliente existe (o espaÃ§o estÃ¡ reservado) e
   simplesmente nÃ£o foi pintada. Ou seja: o problema de fundo nÃ£o Ã© "alguÃ©m
   pinta a legenda", Ã© **a Ã¡rea nÃ£o-cliente nÃ£o ser zero** â€” quando ela existe,
   em algumas mÃ¡quinas o tema a pinta, em outras ela fica como um talo vazio.

#### O que a v0.1.50 faz

`sem_moldura` passou a **conferir** a faixa depois de pedir a polÃ­tica do DWM e
o recÃ¡lculo. Se nÃ£o for `(0, 0)`, executa `zera_faixa`:

1. tira `WS_CAPTION` do estilo;
2. `SetWindowPos(..., SWP_FRAMECHANGED)` â€” agora o `WM_NCCALCSIZE` devolve a Ã¡rea
   cheia (sem legenda);
3. devolve `WS_CAPTION` **sem** novo `SWP_FRAMECHANGED` â€” a alÃ§a de
   redimensionar volta e o cÃ¡lculo jÃ¡ feito continua nulo.

Medido na janela real (script): faixa `(0, 0)` antes e depois do passe, e o
arrasto na borda direita continua funcionando â€” **1200 -> 1272 px**. Remover o
bit `WS_CAPTION` e deixÃ¡-lo fora quebrava o resize (era a descoberta da v0.1.45);
devolvÃª-lo **sem** recalcular nÃ£o quebra.

O log passou a registrar o nÃºmero em cada abertura:
`moldura: faixa na abertura = (0, 0)`.

#### Se ainda acontecer na mÃ¡quina do usuÃ¡rio

`_ref/diagnostico.ps1` (sÃ³ leitura) imprime, para a janela em uso: retÃ¢ngulos de
janela e cliente, **faixa (NC)**, bits de estilo, `DWMWA_NCRENDERING_ENABLED`,
composiÃ§Ã£o do DWM, build do Windows e tema. Com esses nÃºmeros a diferenÃ§a entre
"Ã¡rea nÃ£o-cliente de verdade" e "pintura por cima do conteÃºdo" deixa de ser
suposiÃ§Ã£o.

### 8.67 A barra sÃ³ aparecia no modo translÃºcido â€” era o vidro estendido (v0.1.51)

Relato do usuÃ¡rio depois de testar a v0.1.50: *"o problema sÃ³ aparece no modo
translÃºcido; testei com o normal, o escuro padrÃ£o, e nÃ£o aparece"*. Isso mudou o
suspeito.

#### Causa

`apply_backdrop` chamava `DwmExtendFrameIntoClientArea(-1, -1, -1, -1)` para o
desfoque cobrir a janela inteira. **Estender o vidro por toda a janela devolve Ã 
janela o direito de pintar a Ã¡rea nÃ£o-cliente** â€” e Ã© isso que faz o Windows
desenhar de novo a legenda. SÃ³ acontece no modo translÃºcido porque Ã© o Ãºnico
caminho que estende o vidro; no sÃ³lido o `apply_backdrop` recebe `kind == 1` e
nunca chama a extensÃ£o. Isso explica exatamente o que o usuÃ¡rio viu, e tambÃ©m a
cor esbranquiÃ§ada da legenda nas capturas dele (`#687A8D`, vidro sobre fundo
claro).

A ordem tambÃ©m estava errada: `sem_moldura` (polÃ­tica do DWM + faixa) rodava
**antes** de `apply_backdrop`, entÃ£o o vidro entrava por cima da polÃ­tica jÃ¡
aplicada.

#### CorreÃ§Ã£o, com mediÃ§Ã£o

O `-1` nÃ£o Ã© necessÃ¡rio no Windows 11 quando se usa
`DWMWA_SYSTEMBACKDROP_TYPE`. Medido com listras preto/branco atrÃ¡s:

| Margens do vidro | Desfoque (mÃ©dia/desvio) | TransparÃªncia por opacidade |
|---|---|---|
| `-1` (vidro inteiro) | 63,4 / **3,4** | 25,1 â†’ 52,8 â†’ 65,0 |
| **`0` (sem vidro)** | 68,0 / **0,0** | 24,3 â†’ 52,2 â†’ 64,5 |

Ou seja: **o desfoque nÃ£o vem do `DwmExtendFrameIntoClientArea`, vem do
`DWMWA_SYSTEMBACKDROP_TYPE`**. As margens passaram a ser sempre `0`, o que remove
o mecanismo que autorizava a legenda. Como reforÃ§o, `apply_backdrop` agora
reafirma a polÃ­tica do DWM **depois** do vidro e forÃ§a a faixa a zero se ela
tiver voltado.

#### Verificado na 0.1.51 instalada

- `Alt+Space` 6Ã— em modo translÃºcido: `faixa=(0,0)`, `nc_render=False`.
- Desfoque: desvio **0,0** com listras atrÃ¡s (listras somem = desfoca de verdade).
- TransparÃªncia: sÃ³lido **24,3** â†’ 0,55 **52,2** â†’ 0,35 **64,5** (`RESULTADO: OK`).
- `faixa (NC) : 0 px` no `_ref/diagnostico.ps1` com a janela aberta.

### 8.68 O piscar que sobrou: o re-apego da moldura era nosso (v0.1.52)

Depois da v0.1.51 a barra ainda aparecia, mas **sumia muito mais rÃ¡pido**. Esse
"aparece e some rÃ¡pido" Ã© a assinatura de duas coisas em sequÃªncia: alguÃ©m pinta
a legenda e, logo depois, alguÃ©m a apaga. O segundo alguÃ©m era o nosso
`redesenhar_moldura`. O primeiro era **nÃ³s mesmos**.

#### Causa

A referÃªncia do `tao` (NucleusFramework #413) tem a mediÃ§Ã£o: *tirar
`WS_CAPTION|WS_THICKFRAME` no meio do caminho desliga a moldura do DWM, e
**todo re-apego pinta de 1 a 3 composiÃ§Ãµes da legenda GDI clÃ¡ssica, em qualquer
ordem de chamada***. E era isso que fazÃ­amos em **toda** abertura:

`WM_NCACTIVATE` -> `pede_reafirmar` -> `REAFIRMA_WM` -> `reagir_moldura`
(`SetWindowPos(SWP_FRAMECHANGED)`) -> o DWM pinta a legenda -> `redesenhar_moldura`
a apaga. DaÃ­ o flash rÃ¡pido.

#### CorreÃ§Ã£o

1. **A moldura nÃ£o Ã© mais re-apegada em abertura normal.** `reagir_moldura` foi
   **removida**; o recÃ¡lculo (`SWP_FRAMECHANGED`) sÃ³ acontece quando a faixa
   estÃ¡ de fato errada (`zera_faixa`).
2. **A legenda nÃ£o tem mais como ser pintada**, mesmo num re-apego:
   `DWMWA_CAPTION_COLOR = DWMWA_COLOR_NONE (0xFFFFFFFE)`,
   `DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE` e
   `DWMWA_TRANSITIONS_FORCEDISABLED = TRUE`, junto da polÃ­tica
   `DWMNCRP_DISABLED`.
3. **`DwmFlush()`** depois da polÃ­tica: sem ele o pedido chega depois de o quadro
   seguinte jÃ¡ ter sido montado â€” Ã© essa diferenÃ§a que aparece como piscar.
4. **A ordem tambÃ©m mudou, como o usuÃ¡rio sugeriu**: a polÃ­tica agora Ã© pedida
   **antes** do `show()`, nÃ£o depois.
5. `REAFIRMA_WM` sÃ³ redesenha a moldura se `DWMWA_NCRENDERING_ENABLED` ainda
   disser que o DWM desenha o NC (`nc_desenhado`).

#### Sobre o Mica (sugestÃ£o do usuÃ¡rio)

O Rayclip **jÃ¡ usa a API moderna** que os mods do Windhawk usam:
`DWMWA_SYSTEMBACKDROP_TYPE`. A diferenÃ§a Ã© o valor:

| Valor | Nome | O que amostra |
|---|---|---|
| `2` | Mica (`DWMSBT_MAINWINDOW`) | o **papel de parede** |
| **`3`** | **AcrÃ­lico (`DWMSBT_TRANSIENTWINDOW`)** | **o que estÃ¡ atrÃ¡s da janela** |

Para um painel flutuante o certo Ã© o `3` (Ã© o que jÃ¡ estÃ¡ lÃ¡ desde a v0.1.47):
Mica num painel flutuante mostraria o papel de parede em vez do conteÃºdo por
baixo. O que faltava nÃ£o era o Mica, era parar de re-apegar a moldura.

#### Medido na 0.1.52 instalada

- `Alt+Space` 6x: `faixa=(0,0)`, `nc_render=False` em **6 de 6**.
- Clique na bandeja: `faixa=(0,0)`, `topo=43,3` contra referÃªncia **43,3** (sem legenda).
- Estado **sabotado** (forÃ§ando `DWMWA_NCRENDERING_POLICY = USEWINDOWSTYLE`):
  `topo_claro = 0` â€” antes da v0.1.52 esse mesmo estado dava 274/279, isto Ã©, a
  legenda era pintada. Agora nÃ£o hÃ¡ mais o que pintar.
- Resize pela borda: 1120 -> **1208 px**; maximizada: **1936x1056** numa tela de 1080.
- **LatÃªncia de abertura: mediana 1,9 ms** (1,7 / 1,8 / 1,8 / 1,9 / 2,3 / 3,6),
  contra 4,4-4,7 ms antes â€” desligar as transiÃ§Ãµes do DWM tambÃ©m acelerou.
- Desfoque: mÃ©dia 63,1 / desvio 3,2 (listras atrÃ¡s somem). TransparÃªncia por
  opacidade: 25,2 -> 40,0 -> 46,7 (`RESULTADO: OK`).

### 8.69 O teste do usuÃ¡rio: sem `WS_CAPTION` e com resize prÃ³prio (v0.1.53)

Ideia do usuÃ¡rio, depois de ver que os primeiros quadros ainda mostravam a barra:
*"mude a borda para algo como se faz no WPF, onde dÃ¡ para arrastar uma janela
numa Ã¡rea especÃ­fica e o mouse fica com formato de cruz"*. Ou seja: em vez de
depender da moldura nativa para redimensionar, tirar a moldura do estilo de vez e
fazer o hit-test por conta prÃ³pria.

#### O que foi feito

1. **`WS_CAPTION` sai do estilo e nÃ£o volta** (`tira_legenda`). Sem o bit, o tema
   clÃ¡ssico **nÃ£o tem onde desenhar legenda** â€” nem no primeiro quadro. O bit Ã©
   re-arrancado na ativaÃ§Ã£o, porque o tao repÃµe os estilos ao mostrar/maximizar/
   fixar no topo.
2. **`WM_NCHITTEST` prÃ³prio**: 8 px de borda e **14 px nos cantos**, escalados
   pelo DPI da janela. Devolve `HTLEFT`/`HTRIGHT`/`HTTOP`/`HTBOTTOM` e os quatro
   cantos, e `DefSubclassProc` no resto â€” quem conduz o arrasto continua sendo o
   Windows, entÃ£o o cursor de redimensionar aparece sozinho.
3. **`WM_GETMINMAXINFO`**: sem `WS_CAPTION` o Windows deixou de descontar a barra
   de tarefas ao maximizar (medido: **1934x1094** numa tela de 1080, cobrindo a
   barra). A Ã¡rea mÃ¡xima passou a ser `rcWork` do monitor da janela: **1920x1040**.

O que **nÃ£o** foi feito: interceptar `WM_NCCALCSIZE` (o tao encolhe ali a janela
maximizada; a regra continua valendo).

#### Medido na 0.1.53 instalada

| Medida | Antes (0.1.52) | Agora (0.1.53) |
|---|---|---|
| `WS_CAPTION` no estilo | presente | **ausente** (`0x140F0000`) |
| 6 aberturas por `Alt+Space` | limpas | limpas (`faixa=(0,0)`, `nc_render=False`) |
| Bandeja | limpa | limpa (`topo=39,6` contra referÃªncia **39,6**) |
| Estado sabotado (DWM forÃ§ado ao estilo) | `topo_claro=0` | `topo_claro=2` = **referÃªncia 2** |
| Resize na lateral | 1120 -> 1208 | 1120 -> **1200** |
| Resize no canto (diagonal) | â€” | **+77 x +55 px**, cursor `65553` = `IDC_SIZENWSE` (a cruz) |
| Maximizada | 1936x1056 | **1920x1040**, faixa `(0,0)`, nÃ£o cobre a barra |
| LatÃªncia de abertura | 1,9 ms | **2,3 ms** (mediana de 6) |
| Desfoque / transparÃªncia | 63,1 / 3,2 Â· 25â†’53â†’65 | **61,5 / 3,4** Â· 24,7 â†’ 52,7 â†’ 65,1 |

#### Conserto no harness

`CreateWindowExW` sem `argtypes` estourava `OverflowError: int too long to
convert` no `hInstance` (o `GetModuleHandleW` era lido como `int`). Passou a ter
`restype = c_void_p` e a lista de `argtypes` em `teste_translucido.py` e
`teste_blur_padrao.py`.

### 8.70 O Ã­cone no canto: arrancÃ¡vamos a legenda **antes** do tao (v0.1.54)

Captura `Screenshot_32.png` (menu Iniciar -> `Win+V` -> clique no app -> print):
em vez da faixa inteira, aparecia uma faixa clara com **o Ã­cone do app no canto
superior esquerdo**. Medido na imagem: linha 0 escura (12), faixa clara de
**~30 px** (luminÃ¢ncia 113-121) e o glifo do Ã­cone entre x=15 e x=65 â€” e **zero**
pixels vermelhos, ou seja, sem botÃµes: era a legenda clÃ¡ssica **sem** a parte
direita.

#### Causa

Duas coisas, ambas no nosso cÃ³digo:

1. **Ordem.** Em `WM_NCACTIVATE` arrancÃ¡vamos `WS_CAPTION` **antes** do
   `DefSubclassProc`, e Ã© o `DefSubclassProc` que roda o tao â€” que **repÃµe os
   estilos**. Ou seja: arrancÃ¡vamos e ele recolocava, tudo antes da composiÃ§Ã£o.
2. **O prÃ³prio arranque re-apegava a moldura.** `tira_legenda` chamava
   `SetWindowPos(SWP_FRAMECHANGED)`, e todo re-apego pinta 1-3 quadros de legenda
   clÃ¡ssica (a mesma mediÃ§Ã£o da Â§8.68).

#### CorreÃ§Ã£o

- `tira_legenda` agora **sÃ³** faz `SetWindowLongPtrW` (`estilo_sem_legenda`),
  **nunca** `SetWindowPos`. A Ã¡rea nÃ£o-cliente jÃ¡ Ã© zero porque o tao responde 0
  no `WM_NCCALCSIZE` â€” isso nÃ£o depende do bit.
- `WM_NCACTIVATE`: o bit Ã© arrancado **depois** do `DefSubclassProc`.
- `WM_NCPAINT`: arranca o bit **antes** de recusar a pintura (`return 0`). Ã‰ o
  momento exato em que a legenda seria desenhada.
- Em `show_window`, `set_always_on_top(true)` (que faz o tao reaplicar os
  estilos) passou a vir **antes** do `show()`, com o arranque no meio: o bit sai
  enquanto a janela ainda estÃ¡ invisÃ­vel.

#### Medido na 0.1.54 instalada

- 5 aberturas por `Alt+Space`, com o estilo lido **com a janela visÃ­vel**:
  `legenda=nao` e `faixa=(0,0)` em **5 de 5**.
- Resize 1120 -> 1208, maximizada 1920x1040 (fora da barra de tarefas), estado
  sabotado `topo_claro = 0` (igual Ã  referÃªncia).
- ReproduÃ§Ã£o do caminho do usuÃ¡rio (`Win+V` sintÃ©tico + clique + 6 capturas do
  topo a cada 120 ms): luminÃ¢ncia **25,4 constante**, sem nenhuma faixa clara. O
  `Win+V` sintÃ©tico nÃ£o abre o app nesta mÃ¡quina (o gancho do shell Ã© quem abre),
  entÃ£o esse caminho continua dependendo do teste do usuÃ¡rio.

### 8.71 "Por que nÃ£o usar no topo o que a barra de baixo faz?" (v0.1.55)

Pergunta do usuÃ¡rio. Resposta medida primeiro: **jÃ¡ era a mesma coisa**. O rodapÃ©
e a faixa de cima usam o mesmo `data-tauri-drag-region`, e o arrasto sintÃ©tico
deu o **mesmo deslocamento** nos dois â€” 48 px pela faixa de cima e 48 px pelo
rodapÃ©. O que diferia era sÃ³ o tamanho: 16 px invisÃ­veis contra os ~34 px do
rodapÃ©, com Ã­cone.

O que mudou:

- A faixa de cima passou a ter **22 px**, com o **Ã­cone de clipboard em laranja**
  Ã  esquerda (mesmo glifo do rodapÃ©, opacidade 0.5 que sobe para 0.9 no hover) e
  `title` traduzido ("Arraste para mover a janela").
- Ela tambÃ©m cobre a Ã¡rea onde o fantasma da legenda ainda conseguia aparecer.

Medido: altura **22 px** no DOM, Ã­cone presente (`32` pixels laranja na captura
da faixa), `title` em portuguÃªs, arrasto pela faixa move **36 px**, e a lista
comeÃ§a em y=63 (antes 57 â€” 6 px a mais de faixa).

Aproveitei para traduzir duas frases soltas do painel de detalhes que o
`check_i18n.py` acusava ("This format cannot be played here", "Muted by
default"): agora **0 sem traduÃ§Ã£o** em 308 usos de `t()`.

### 8.72 Pesquisa: o mesmo defeito tem correÃ§Ã£o mesclada no Electron (v0.1.56)

Pesquisando relatos com o mesmo sintoma (janela sem moldura + translÃºcida que
ganha a barra clÃ¡ssica), apareceram quatro fontes Ãºteis:

| Fonte | O que diz |
|---|---|
| **electron/electron#39959** + **PR #40749** (mesclado) | "phantom titlebar" em janela sem moldura com fundo Mica/acrÃ­lico. CorreÃ§Ã£o: chamar `DefWindowProc(WM_NCACTIVATE)` com **lParam = -1** |
| MSDN `WM_NCACTIVATE` | "If this parameter is set to **-1**, DefWindowProc **does not repaint** the nonclient area to reflect the state change" |
| **tauri#16192** | *"any non-client area at the top makes the system draw a full native titlebar"* â€” por isso a margem de cima do vidro fica em **0** (jÃ¡ Ã© o nosso caso) |
| **microsoft/PowerToys#31838** e **PR #33458** | o PowerToys Run tem exatamente a "imaginary title bar" que some e volta; a correÃ§Ã£o junta acrÃ­lico + `DWMWA_BORDER_COLOR` nenhum |

#### Aplicado

`WM_NCACTIVATE` passou a chamar `DefSubclassProc(hwnd, msg, wp, **-1**)` em vez de
repassar o `lParam` original. Ã‰ a correÃ§Ã£o do Electron, palavra por palavra: com
`-1` o `DefWindowProc` **nÃ£o repinta** a Ã¡rea nÃ£o-cliente ao ativar/desativar â€”
que Ã© o momento em que a barra aparecia.

#### Novo instrumento: `_ref/captura_fantasma.py`

Em vez de supor quem pinta a barra, o script abre o app pelo atalho e, durante
~1,4 s, tira capturas da faixa de topo a cada 30 ms. Quando detecta **uma banda
clara atravessando a largura toda e uniforme** (desvio < 40 â€” pixel vermelho
solto jÃ¡ deu falso positivo), ele:

1. salva o quadro em `C:\Windows\System32\_rayclip_tmpantasma_<volta>_<quadro>.png`;
2. pergunta ao Windows **qual janela estÃ¡ naquele pixel** (`WindowFromPoint`) e
   imprime classe, pid e tÃ­tulo.

Assim o relato do usuÃ¡rio deixa de ser "aparece a barra" e passa a ser "o hwnd
que pinta Ã© X". Uso: `python _ref/captura_fantasma.py 8`.

#### Medido na 0.1.56 instalada

- `captura_fantasma.py 6`: **0 de 6** aberturas com banda clara (antes desse
  ajuste, 6 de 6 davam "vermelho" â€” era falso positivo do detector, corrigido).
- Esconder ao perder o foco continua funcionando (abrir o Bloco de Notas some com
  a janela), e abre de novo pelo atalho.

### 8.73 ENCERRADO: a barra clÃ¡ssica sumiu â€” confirmado pelo usuÃ¡rio (v0.1.57)

Depois da v0.1.56 o usuÃ¡rio confirmou: **"estÃ¡ 100% corrigido"**.

Fica registrado o que de fato resolveu, em ordem, porque o caminho importa para
quem for mexer nisso depois:

1. **v0.1.47** â€” uma Ãºnica mecÃ¢nica de desfoque (DWM acrÃ­lico), sem vÃ©u extra.
2. **v0.1.50** â€” a faixa nÃ£o-cliente passou a ser **medida** e zerada quando
   errada (`zera_faixa`: tira `WS_CAPTION`, forÃ§a o recÃ¡lculo e devolve o bit).
3. **v0.1.51** â€” `DwmExtendFrameIntoClientArea(-1)`, que estendia o vidro pela
   janela toda, era o que autorizava a pintura da Ã¡rea nÃ£o-cliente. Margens `0`
   (o desfoque vem do `DWMWA_SYSTEMBACKDROP_TYPE`, medido).
4. **v0.1.52** â€” o app **re-apegava a moldura** em toda abertura
   (`SWP_FRAMECHANGED`), e todo re-apego pinta 1-3 quadros de legenda. Fora.
   Junto: `DWMWA_CAPTION_COLOR`/`DWMWA_BORDER_COLOR = COLOR_NONE`,
   `DWMWA_TRANSITIONS_FORCEDISABLED` e `DwmFlush`.
5. **v0.1.53** â€” `WS_CAPTION` sai do estilo **de vez**, e o redimensionamento
   passa a ser por `WM_NCHITTEST` prÃ³prio (bordas de 8 px, cantos de 14 px,
   cursor de cruz), com `WM_GETMINMAXINFO` para a maximizada respeitar a barra de
   tarefas.
6. **v0.1.54** â€” a ordem estava errada: arrancÃ¡vamos o bit **antes** do
   `DefSubclassProc` (que roda o tao, e o tao repÃµe os estilos). Agora Ã© depois,
   tambÃ©m dentro do `WM_NCPAINT` e antes do `show()`, **sem** `SWP_FRAMECHANGED`.
7. **v0.1.56 â€” o fecho**: `DefSubclassProc(WM_NCACTIVATE, ..., lp = -1)`, a
   correÃ§Ã£o do Electron (PR #40749). A MSDN: com `-1`, o `DefWindowProc` **nÃ£o
   repinta** a Ã¡rea nÃ£o-cliente ao ativar/desativar. Era esse repintar que ainda
   desenhava a barra no primeiro quadro.

#### Faixa de arrasto do topo

Sem Ã­cone (o puxador visÃ­vel do app Ã© o do rodapÃ©, que jÃ¡ tem o Ã­cone laranja),
mantendo **22 px** de Ã¡rea para pegar com o mouse e o `title`
"Arraste para mover a janela". Medido no DOM: altura `22`, sem `svg` dentro, e o
Ã­cone do rodapÃ© intacto.

#### Instrumento que fica no projeto

`_ref/captura_fantasma.py` â€” captura a faixa de topo a cada 30 ms numa abertura,
salva o quadro quando vÃª banda clara uniforme atravessando a largura e informa
**qual janela estÃ¡ naquele pixel** (`WindowFromPoint`, classe + pid). Se algum dia
voltar, o primeiro passo Ã© rodar isso, nÃ£o supor.

### 8.74 Multi-select de imagens colava a mesma duas vezes (v0.1.58)

Relato do usuÃ¡rio: *"quando tento pegar duas imagens diferentes e colar ele
simplesmente cola a mesma imagem duas vezes"*.

#### Causa, no cÃ³digo

SeleÃ§Ã£o sÃ³ de imagem/arquivo vai por `paste_files`, que monta **um** `CF_HDROP`
com os caminhos de todas as entradas (uma escrita, uma colagem â€” Â§8.30). Cada
entrada de imagem existe sÃ³ dentro do banco cifrado, entÃ£o Ã© **materializada** em
`<dados>/drag/` por `arquivos_da_entrada`, e o nome vinha de `drag_file_stem`:

```rust
// imagem copiada: "Rayclip image <data-hora atÃ© o segundo>"
format!("Rayclip image {}", chrono_label())
```

Duas imagens diferentes copiadas **no mesmo segundo** davam o **mesmo nome**. E
havia um caminho rÃ¡pido que reusava o arquivo existente:

```rust
let pronto = pasta.join(format!("{}.{}", drag_file_stem(entry), ext));
if pronto.is_file() {
    return Ok(vec![pronto]);          // <- devolvia o arquivo da OUTRA imagem
}
```

Resultado: o `CF_HDROP` saÃ­a com **dois caminhos iguais** e o app de destino
colava a mesma imagem duas vezes. O mesmo valia para arrastar duas imagens para
fora.

#### CorreÃ§Ã£o

Novo `nome_materializado(entry, id)`: o nome ganhou os **8 primeiros caracteres
alfanumÃ©ricos do id** (uuid v4), entÃ£o Ã© Ãºnico por entrada e continua legÃ­vel
(`Rayclip image 2026-11-26 16-19-45 e9c16c56.png`). O caminho rÃ¡pido passou a usar
esse nome, e o arquivo escrito depois usa **o mesmo** â€” antes ele usava
`payload.name`, que reintroduzia a colisÃ£o.

#### Provas

- Teste unitÃ¡rio determinÃ­stico `nome_materializado_separa_pelo_id`: dois ids
  diferentes â†’ dois nomes diferentes, com o id dentro.
- Teste de integraÃ§Ã£o `duas_imagens_no_mesmo_segundo_nao_compartilham_arquivo`:
  duas entradas de imagem, dois arquivos, cada um com os seus bytes.
- Ponta a ponta com o app real (`_ref/teste_multisselecao_imagens.py`): chama
  `paste_files` pelo IPC com dois ids de imagem de conteÃºdo diferente e **lÃª o
  `CF_HDROP`** do clipboard. Na 0.1.58 instalada:

```
CF_HDROP (2):
   ...\drag\Rayclip image 2026-11-26 16-19-45 e9c16c56.png
   ...\drag\Rayclip image 2026-11-26 16-19-45 f02522d0.png
RESULTADO: OK - dois arquivos diferentes
bytes: 76118 e 262682 | iguais: False
```

`cargo test --lib` passou a **64** testes.

### 8.75 "O translÃºcido sÃ³ aparece quando o app estÃ¡ em foco?" â€” nÃ£o Ã© proposital (v0.1.58)

Pergunta do usuÃ¡rio. Resposta: **nada no cÃ³digo amarra o vidro ao foco**. O acrÃ­lico
Ã© aplicado em trÃªs lugares e nenhum deles olha foco ou ativaÃ§Ã£o:

- `apply_settings` (troca do ajuste `translucent`),
- `set_windows_transparency` (quando o usuÃ¡rio liga/desliga),
- `setup` (primeira janela).

#### Medido

Com um fundo **branco** atrÃ¡s e a janela aberta pelo atalho, amostrando a
luminÃ¢ncia do painel a cada ~35 ms: **62,5 desde o quadro 0** (vidro presente).
SÃ³lido, na mesma mediÃ§Ã£o da Â§8.63, dÃ¡ ~25. Ou seja: nesta mÃ¡quina o painel **jÃ¡
nasce translÃºcido**, nÃ£o "vira" translÃºcido no foco.

#### Por que nÃ£o reafirmar o vidro em cada abertura

Tentado e **revertido com mediÃ§Ã£o**:

| O que foi tentado | LatÃªncia de abrir (mediana de 6) |
|---|---|
| sem reafirmar (estado da 0.1.58) | **2,0 ms** |
| reafirmar antes do `show()` | **35,1 ms** |
| reafirmar numa thread 40 ms depois | **36,1 ms** |
| reafirmar em thread sÃ³ com a janela visÃ­vel | **36,0 ms** |

Ler/escrever `DWMWA_SYSTEMBACKDROP_TYPE` obriga o DWM a refazer o vidro e a
chamada espera a composiÃ§Ã£o (~2 quadros). Pior: escrever com a janela **escondida**
faz a abertura **seguinte** custar os mesmos ~33 ms. Como o vidro jÃ¡ estÃ¡ correto
no primeiro quadro, o custo nÃ£o compra nada â€” ficou fora, com o motivo no cÃ³digo.

Se em outra mÃ¡quina o painel aparecer sÃ³lido atÃ© a ativaÃ§Ã£o, o caminho Ã© pagar
esses ~33 ms; Ã© uma troca, nÃ£o um bug de ordem.

### 8.76 O tooltip "Arraste para mover a janela" ficava na tela (v0.1.59)

Captura `Screenshot_34.png` (210x62, a caixinha do tooltip): *"o app nÃ£o estÃ¡ aberto
mas o 'Arraste para mover a janela' aparece mesmo assim; acontece tambÃ©m toda vez
que o mouse passa pela borda"*.

#### Causa

O `title` que a v0.1.55 colocou no `drag-strip` (para dizer onde arrastar) Ã©
renderizado pelo **tooltip nativo** do WebView2 â€” e esse tooltip Ã© uma **janela
prÃ³pria** (`tooltips_class32`), filha do processo mas **nÃ£o** filha da nossa
janela. Quando a janela esconde ao perder o foco, o tooltip **nÃ£o** esconde junto.

Pior: com o mouse sobre a faixa de redimensionar (o `WM_NCHITTEST` que devolve
`HTLEFT`/â€¦), o cursor continua "sobre o elemento", entÃ£o o tooltip reaparece e
**fica na tela durante o arrasto**.

#### CorreÃ§Ã£o

`title` removido do `drag-strip` (e a traduÃ§Ã£o que sÃ³ ele usava). O puxador
continua funcionando â€” Ã© o `data-tauri-drag-region`, nÃ£o o tooltip.

#### Medido

- `document.querySelector('.drag-strip').getAttribute('title')` â†’ **`null`**.
- Com o mouse sobre a faixa e depois sobre a borda direita, enumerando as janelas
  **visÃ­veis do processo do app**: nenhuma `tooltips_class32` (sÃ³ o
  `Tao Thread Event Target`, 16x16, que Ã© interno do tao).
- `check_i18n.py`: 306 usos de `t()`, **0 sem traduÃ§Ã£o**.

### 8.77 Instalador: admin, fecha o app em execuÃ§Ã£o, inicia com o Windows (v0.1.61)

Pedido: *"conserte o setup.exe: colocar para iniciar como admin e conseguir fechar o
Rayclip para instalar o novo; e seria legal uma opÃ§Ã£o de iniciar com o Windows, ou
jÃ¡ deixar como padrÃ£o"*.

#### O que mudou no `tauri.conf.json`

```json
"bundle": { "windows": { "nsis": {
  "installMode": "perMachine",
  "installerHooks": "./windows/hooks.nsh"
}}}
```

`perMachine` faz o instalador pedir **UAC** (`RequestExecutionLevel admin` no
`installer.nsi` gerado) e instalar em `$PROGRAMFILES64\Rayclip` em vez de
`%LOCALAPPDATA%`. Era o que faltava: o app roda elevado (`requireAdministrator`),
entÃ£o um instalador sem elevaÃ§Ã£o nÃ£o conseguia nem encerrar o processo em execuÃ§Ã£o.

#### `src-tauri/windows/hooks.nsh`

- **PREINSTALL**: `taskkill /IM rayclip.exe /F` + 900 ms de respiro, **antes** do
  `CheckIfAppIsRunning` do prÃ³prio Tauri (verificado no `installer.nsi`: o gancho
  entra na linha 678 e a checagem na 681). Depois, **migraÃ§Ã£o**: se existe a
  instalaÃ§Ã£o por usuÃ¡rio das versÃµes atÃ© 0.1.59, ela Ã© removida
  (`RMDir /r "$LOCALAPPDATA\Rayclip"` + os atalhos antigos). Os **dados** nÃ£o sÃ£o
  tocados: histÃ³rico e ajustes vivem em `%APPDATA%\com.rayclip.app`.
- **POSTINSTALL**: `ExecWait '"$INSTDIR
ayclip.exe" --iniciar-com-windows'` â€”
  liga o logon usando o **prÃ³prio app**, que cria a tarefa agendada elevada
  (`schtasks /RL HIGHEST`) do jeito que o resto do cÃ³digo espera.
- **PREUNINSTALL**: `--remover-do-inicio` + `schtasks /Delete /TN Rayclip` â€” sem
  isso sobrava uma tarefa apontando para um exe que nÃ£o existe mais.

#### Argumentos novos no app

`--iniciar-com-windows` e `--remover-do-inicio`: gravam `launchAtLogin`, chamam
`sysinteg::set_startup` e **saem sem abrir janela nem bandeja** (rodam antes do
Tauri existir). Para isso, `Settings::load_sem_app`/`save_sem_app`/`path_sem_app`
leem e gravam o `settings.json` sem `AppHandle`.

#### PadrÃ£o

`Settings::default().launch_at_login` passou de `false` para **`true`**: Ã© um painel
de histÃ³rico, tem de estar esperando no logon (Ã© o que o Raycast faz). Teste novo
`inicia_com_o_windows_por_padrao` cobre isso.

#### Verificado

- `RequestExecutionLevel admin` no `installer.nsi`; `$INSTDIR` =
  `$PROGRAMFILES64\Rayclip`; os trÃªs ganchos inseridos (linhas 678, 750, 795).
- `rayclip.exe --iniciar-com-windows` (build de depuraÃ§Ã£o, sem UAC): grava
  `launchAtLogin=true`, cria `\Rayclip` no `schtasks` e **sai com cÃ³digo 0**.
  `--remover-do-inicio` desfaz (tarefa some, `launchAtLogin=false`).
- `cargo test --lib` = **65 testes**, clippy 0.

NÃ£o verificado aqui: o UAC do instalador (este shell nÃ£o Ã© elevado, entÃ£o rodar o
`setup.exe` abriria a janela do UAC sem ninguÃ©m para clicar) â€” fica para o usuÃ¡rio.

### 8.78 Perda de estado com o tempo: vigia do vidro e dos atalhos (v0.1.62)

Relato: *"depois de um tempo com o modo transparente ligado e passando sobre os
links com as setas, uma hora ele perde a transparÃªncia e o atalho de fechar e
abrir o app para de funcionar; e os temas nÃ£o interagem entre si, atÃ© quebram
quando entram em contato"*.

#### O que foi medido antes de mexer

`_ref/teste_navegar_links.py` reproduz o caminho: abre pelo atalho e navega com a
seta para baixo pelas entradas de link, medindo a cada 5 passos quantos
`msedgewebview2.exe` filhos o app tem (cada link visitado cria um Chromium oculto
para o `webmeta`), a memÃ³ria do processo, o backdrop do DWM e se o atalho responde.

20 setas: **webview2 = 7 constante**, memÃ³ria **109 â†’ 116 MB**, backdrop **3 (acrÃ­lico)**
o tempo todo, atalho **funcionando**. Ou seja: nÃ£o hÃ¡ vazamento de Chromium nem
perda de vidro no caminho curto â€” o que o usuÃ¡rio viu precisa de **horas**, e sÃ£o
estados que o **Windows** pode tirar de nÃ³s:

- o DWM larga o `DWMWA_SYSTEMBACKDROP_TYPE` depois de troca de GPU, suspensÃ£o do
  monitor ou reinÃ­cio do compositor â€” e nada no app voltava a pedir;
- o registro do atalho global pode sumir, e ninguÃ©m percebia.

#### CorreÃ§Ã£o: `vigia_estado`

Uma thread a cada **30 s**, com custo desprezÃ­vel, confere e conserta **sÃ³ o que
estÃ¡ errado**:

1. **Atalhos**: `gs.is_registered()` para o mostrar e o colar guardados em
   `ATALHOS_ATIVOS`; se algum nÃ£o estiver registrado, `apply_shortcuts` roda de
   novo (`vigia: atalho(s) perdido(s) [...] -> reaplicando`).
2. **Vidro**: se `translucent` estÃ¡ ligado e o Windows tem efeitos de
   transparÃªncia, mas `backdrop_tipo(hwnd) == 1`, reaplica o acrÃ­lico
   (`vigia: vidro perdido -> reaplicando o acrilico`). A escrita custa os ~33 ms
   medidos na Â§8.75, entÃ£o ela **sÃ³** acontece quando o DWM realmente largou.

#### Verificado

- Sabotando o backdrop por fora (`DWMWA_SYSTEMBACKDROP_TYPE = 1` via
  `DwmSetWindowAttribute`), o vigia devolveu o acrÃ­lico em **25 s** e registrou
  `vigia: vidro perdido -> reaplicando o acrilico`; antes/depois `3`.
- **100 s com tudo saudÃ¡vel: zero linhas `vigia:`** â€” nÃ£o hÃ¡ churn nem
  re-registro de atalho Ã  toa.
- `cargo test --lib` = 65, clippy 0.

Os temas ("nÃ£o interagem, quebram quando entram em contato") nÃ£o foram
reproduzidos aqui; o log agora mostra `renderer morto: sem heartbeatâ€¦` quando o
WebView2 reinicia, que Ã© a causa provÃ¡vel desse sintoma (a pÃ¡gina recarregada
perde estado). Se voltar, o `%TEMP%
ayclip.log` diz qual foi.

### 8.79 Tema claro + Mica: texto preto em fundo escuro (v0.1.63)

Relato: *"o transparente Ã© um e o sÃ³lido Ã© outro, aÃ­ quando mistura o sÃ³lido e o
transparente, por exemplo o Mica padrÃ£o com o tema branco, o texto fica preto e
ilegÃ­vel"*.

#### Duas causas, as duas medidas

**(1) `rgbDe()` nÃ£o entendia hex com alfa.** O `getComputedStyle` devolve as
variÃ¡veis do tema translÃºcido em `#rrggbbaa` (`#f8f9fbb3`), e a funÃ§Ã£o sÃ³ aceitava
`#rrggbb` e `rgb(...)`. Quando nÃ£o entendia, `aplicarFundo` caÃ­a no **fundo escuro
fixo** `{r:10,g:10,b:12}`:

| Tema (Mica ligado) | Painel antes | Painel depois |
|---|---|---|
| dark | 89 | 89 |
| midnight | 93 | 93 |
| nord | 109 | 109 |
| rose | 93 | 93 |
| **light** | **47** | **201** |

O tema claro ficava **mais escuro** que o escuro. Contraste do texto no tema claro:
**2,3:1** antes (ilegÃ­vel) e **9,1:1** depois. Nos temas escuros o fallback
coincidia com a cor do tema, e por isso ninguÃ©m via.

CorreÃ§Ã£o: `rgbDe` passou a aceitar `#rgb`, `#rrggbb` **e `#rrggbbaa`** (o alfa Ã©
ignorado, que Ã© o certo aqui: quem manda no alfa Ã© o controle de transparÃªncia).

**(2) O vidro do DWM era pedido sempre no modo escuro.** `apply_backdrop` fazia
`DWMWA_USE_IMMERSIVE_DARK_MODE = 1` em qualquer tema translÃºcido, entÃ£o o acrÃ­lico
atrÃ¡s da pÃ¡gina clara era escuro. Agora `apply_backdrop(hwnd, kind, escuro)` recebe
`theme != "light"`, e o vigia (Â§8.78) faz o mesmo ao reaplicar.

#### Verificado

Com o app rodando e trocando de tema pelo IPC (Mica ligado, `bgOpacity` 0.55):
painel `dark 89 Â· midnight 93 Â· nord 109 Â· rose 93 Â· light 201`, cada tema com o
**seu** vidro (`rgb(11 18 36 / 0.63)`, `rgb(46 52 64 / 0.63)`â€¦), e o tema claro com
contraste **9,1:1**.

### 8.80 Reforma da Ã¡rea de atualizaÃ§Ãµes (v0.1.64)

Pedido: *"o botÃ£o de atualizar precisa de uma reforma e checks melhores tambÃ©m
para erros"*.

#### Antes

Um `Field` com um botÃ£o "Check for updates", uma linha de status e, quando havia
release, um cartÃ£o com versÃ£o + notas + "Install update". Erros chegavam como um
texto solto e nÃ£o havia nem quando foi a Ãºltima verificaÃ§Ã£o, nem o que estava
sendo baixado, nem como tentar de novo.

#### Depois â€” o que a seÃ§Ã£o mostra

- **BotÃ£o primÃ¡rio** "Procurar atualizaÃ§Ãµes" (grande, alinhado Ã  esquerda) e, ao
  lado, **"Ãšltima verificaÃ§Ã£o: â€¦"** com tempo relativo (`agora`, `3 min`, `2 h`,
  `4 d`). A data vai para o `localStorage` (`rayclip.ultimaChecagem`), entÃ£o
  continua fazendo sentido ao reabrir a pÃ¡gina.
- **CartÃ£o da release** com metadados em linha: instalada â†’ nova, **data de
  publicaÃ§Ã£o**, **tamanho** do download e **"SHA-256 publicado" / "Sem SHA-256
  publicado"** (em vermelho â€” sem checksum a instalaÃ§Ã£o Ã© recusada e o botÃ£o
  explica isso no `title`). As notas ficam num bloco rolÃ¡vel de 132 px.
- **Progresso em duas fases**, vindas do backend pelo evento novo
  `update:phase`: "Baixandoâ€¦ 42%" com **bytes** (`1.2 MB / 3.8 MB`) e, depois,
  "Conferindo o checksum e trocando os arquivosâ€¦".
- **Erro** com ponto vermelho, o motivo e um botÃ£o **"Tentar de novo"** que
  repete a aÃ§Ã£o certa (instalar, se havia release; senÃ£o, verificar).
- **"Offline e privado" ligado** Ã© checado **antes** de sair para a rede, com
  mensagem prÃ³pria em portuguÃªs em vez de um erro do backend.

#### Checks novos no backend

- **Tamanho tem de bater**: se a release anuncia `size` e o que chegou tem outro
  tamanho, o update Ã© recusado **antes** de tocar no exe (proxy/antivÃ­rus/conexÃ£o
  cortada entregando outro conteÃºdo).
- **Um install por vez**: `INSTALANDO` (`AtomicBool`) recusa o segundo pedido com
  `an update is already running` â€” dois cliques nÃ£o baixam nem trocam o exe juntos.
- Continuam valendo os que jÃ¡ existiam: host do download obrigatÃ³rio, checksum
  obrigatÃ³rio (falha fechada), hash conferido durante a gravaÃ§Ã£o, `MZ` conferido
  apÃ³s o swap, `.old` preservado e rollback em qualquer falha.

#### Verificado com o app aberto e o IPC real

| AÃ§Ã£o | Resultado na UI |
|---|---|
| abrir AtualizaÃ§Ãµes | botÃ£o "Procurar atualizaÃ§Ãµes" + "Ãšltima verificaÃ§Ã£o: â€¦" |
| verificar (versÃ£o em dia) | ponto verde, "VocÃª estÃ¡ na versÃ£o mais nova", data gravada |
| verificar com "Offline e privado" ligado | ponto vermelho, "O modo Offline e privado estÃ¡ ligado â€” desligue para procurar atualizaÃ§Ãµes", botÃ£o **Tentar de novo** |

`tsc` 0 Â· `check_i18n` 316 usos, **0 sem traduÃ§Ã£o** Â· `cargo test` 65 Â· clippy 0.

### 8.81 Ctrl+F abria a barra de localizar do WebView2 (v0.1.65)

Relato com captura (`Rayclip image 2026-11-27 01-42-11 1b73d2e4.png`, 478x78):
*"quando aperta Ctrl+F aparece isso e fica flutuando"* â€” uma barra escura com
**^ v â‰¡ X** sobre a interface.

#### O que era

A barra de **localizar do prÃ³prio WebView2** (find in page do Chromium). Reproduz
aqui com `Ctrl+F` sintÃ©tico: a barra aparece no topo-direito da janela (visÃ£o
confirmada em captura) e Ã© **janela do prÃ³prio WebView2**, nÃ£o nossa. O `Ctrl+F`
nÃ£o Ã© atalho do app â€” Ã© o navegador embutido.

#### CorreÃ§Ã£o, nos dois nÃ­veis

1. **Raiz**: `AreBrowserAcceleratorKeysEnabled = FALSE` no WebView2, via
   `WebviewWindow::with_webview` + `ICoreWebView2Settings3` (dependÃªncia nova
   `webview2-com = "0.39"` na mesma versÃ£o do tauri). Isso desliga **todas** as
   teclas do navegador: `Ctrl+F` (localizar), `Ctrl+P` (impressÃ£o â€” que consumia
   o atalho "fixar" antes de a pÃ¡gina vÃª-lo), `Ctrl+U`, `Ctrl+G`, `Ctrl+D`,
   `Ctrl+J`, `Ctrl+H`. Log: `webview2: teclas do navegador desligadas`.
2. **Rede de seguranÃ§a na pÃ¡gina**: `onKey` bloqueia `Ctrl+F/G/J/H/D` **que nÃ£o
   estejam mapeados** em `inAppKeys` â€” se o usuÃ¡rio mapear um deles, o dele vale.

#### Verificado

- `Ctrl+F` com tecla real: **sem barra** (captura conferida por visÃ£o: "No").
- `Ctrl+P` (fixar) com **um** aperto real: `pinned true -> false` â€” antes o
  Chromium consumia a tecla para impressÃ£o e o atalho nunca chegava.
- `Ctrl+K` (aÃ§Ãµes) abre o painel; `Ctrl+T`, `Ctrl+O` seguem configurÃ¡veis.
- `cargo test` 65 Â· clippy 0 Â· tsc 0.

#### Armadilha de teste registrada

`entrada.tecla(vk, cima=True)` manda **keydown + keyup**; chamar
`tecla(vk, cima=False)` e depois `tecla(vk, cima=True)` manda o keydown **duas
vezes** â€” o atalho dispara duas vezes e o "fixar" liga e desliga (parece que nÃ£o
funciona). O jeito certo: `tecla(vk)` (padrÃ£o) para teclas simples e
`tecla(mod, cima=False)` sÃ³ para os modificadores.

### 8.82 "O botÃ£o de atualizar nÃ£o funciona" â€” as releases estavam sem o exe (v0.1.65, backfill)

Captura do usuÃ¡rio (`Screenshot_35.png`): cartÃ£o "v0.1.65" com o botÃ£o
**"Instalar atualizaÃ§Ã£o"** que nÃ£o fazia nada.

#### Causa: erro meu, nÃ£o do app

O `deploy.bat` sempre publicava **trÃªs** assets â€” `rayclip.exe`,
`rayclip.exe.sha256` e o instalador â€” e o comentÃ¡rio no topo dele atÃ© avisa que o
asset do exe Ã© obrigatÃ³rio. Mas da v0.1.61 Ã  v0.1.64 eu publiquei as releases
**na mÃ£o** com `gh release create ... setup.exe`, sem o exe. O updater baixa
exatamente `rayclip.exe` (`ASSET` em `update.rs`), entÃ£o `has_asset` virava
`false` e o botÃ£o ficava desabilitado â€” o clique nÃ£o faz nada, e na 0.1.59 (a que
o usuÃ¡rio rodava) o aviso era sÃ³ o `title` do botÃ£o.

#### CorreÃ§Ã£o

1. **Backfill**: `rayclip.exe` + `rayclip.exe.sha256` publicados na v0.1.65. O
   GitHub calcula o `digest` do asset no upload, e o `update_check` passou a
   devolver `hasAsset: true` com o checksum interno â€” medido:

   ```
   update_check  -> {"v":"0.1.65","asset":true,"size":11188224}
   update_install-> ok:0.1.65   (baixou, conferiu o SHA-256, trocou e reabriu)
   ```

   O teste de ponta a ponta rodou no app real: o processo trocou de arquivo e
   voltou como **0.1.65**, com o exe anterior preservado como `.old`.
2. **Para nÃ£o repetir**: o `deploy.bat` agora **recusa** concluir se a release
   publicada nÃ£o tiver o asset `rayclip.exe` (checagem pÃ³s-publicaÃ§Ã£o com
   `findstr` no JSON; testada contra v0.1.65 = OK e v0.1.61 = FALHOU).
3. A UI da 0.1.64+ jÃ¡ mostra o motivo ("Sem SHA-256 publicado", botÃ£o com o
   `title` explicando) â€” mas a liÃ§Ã£o Ã©: publicar release **sempre** pelo
   `deploy.bat`, nunca na mÃ£o.

#### Nota

As v0.1.61â€“0.1.64 continuam sem o asset do exe (os binÃ¡rios daquelas builds nÃ£o
existem mais); quem estiver nelas atualiza direto para a `latest` (0.1.65), que Ã©
o Ãºnico destino que o updater consulta.

### 8.83 CorreÃ§Ã£o completa do Mica e da transparÃªncia (v0.1.66)

Pedido: *"corrija todos os problemas envolvendo o mica e a transparencia"*. Quatro
defeitos reais, os quatro medidos:

#### 1. Trocar de tema com o translÃºcido ligado nÃ£o mudava o vidro

`apply_settings` sÃ³ reaplicava o backdrop quando **`translucent`** mudava. Trocar
o tema deixava o acrÃ­lico no modo antigo (claro com vidro escuro â€” o mesmo
"texto ilegÃ­vel" da Â§8.79 por outro caminho). Agora a condiÃ§Ã£o Ã©
`translucent mudou || theme mudou`. Medido: `dark â†’ light â†’ dark` alterna
`DWMWA_USE_IMMERSIVE_DARK_MODE` **1 â†’ 0 â†’ 1** com o backdrop sempre 3.

#### 2. O plano B (acrÃ­lico legado) tinha vÃ©u escuro fixo

Em Windows sem `DWMWA_SYSTEMBACKDROP_TYPE`, o fallback `set_acrylic` usava o vÃ©u
`0x55_0C_0A_0A` (escuro) em qualquer tema. Agora o vÃ©u acompanha o tema
(`0x55_FB_F9_F8` no claro, formato ABGR).

#### 3. O vigia sÃ³ consertava o backdrop `1`

Agora **qualquer** valor que nÃ£o seja acrÃ­lico conta como perdido â€” `1` (nenhum)
e `2` (Mica, que amostra o papel de parede em vez do que estÃ¡ atrÃ¡s da janela).
`-1` (consulta sem resposta, Windows sem o atributo) Ã© ignorado: lÃ¡ o plano B
legado Ã© quem cobre. Medido: sabotagem para **2** voltou em **14 s**, para **1**
em **31 s**, com `vigia: vidro perdido -> reaplicando o acrilico` no log.

#### 4. Efeitos de transparÃªncia do Windows ligando/desligando por fora

O `osTransparency` da interface ficava preso ao valor do **arranque**: desligar os
efeitos com o app rodando nÃ£o mudava nada atÃ© reiniciar. O vigia agora compara o
valor do sistema a cada 30 s e, quando muda, emite `system:transparency` +
`settings:changed`; a interface atualiza `data-translucency` na hora. Medido:
desligar por fora â†’ interface em `off` em **23 s** (luminÃ¢ncia 51,8 â†’ 19,6);
ligar de volta â†’ `on` (~30 s). Log: `vigia: efeitos de transparencia do Windows
agora = false -> avisando a interface`.

#### NÃ£o Ã© defeito, registrado para nÃ£o virar um

- **Mica (`DWMSBT_MAINWINDOW`) nÃ£o Ã© usado de propÃ³sito**: amostra o papel de
  parede, nÃ£o o que estÃ¡ atrÃ¡s da janela â€” para um painel flutuante o certo Ã© o
  acrÃ­lico (`DWMSBT_TRANSIENTWINDOW`), que Ã© o que estÃ¡ em uso desde a Â§8.63.
- O vigia **nÃ£o** reaplica o vidro quando a consulta devolve `-1` (sem o
  atributo): nesse caso o caminho Ã© o plano B legado, que jÃ¡ Ã© aplicado no
  `apply_backdrop` quando o `hr` falha.

### 8.84 Links com capa em vÃ­deo viram mÃ­dia tocÃ¡vel (v0.1.68)

**Sintoma.** Link de pÃ¡gina de GIF (Klipy/Tenor/Giphy) cuja capa Ã© o loop
mp4/webm (`LinkMeta.cover_video`, Â§8.43) aparecia como imagem estÃ¡tica
espremida: `.link-cover` corta em `max-height: 168px` com `object-fit: cover`,
e o menu o tratava como link comum (sÃ³ "Abrir link"). O filtro "Somente
vÃ­deos" tambÃ©m nÃ£o o contava.

**Causa.** O `DetailsPane` sÃ³ renderizava player para `entry.kind ===
"video"|"audio"` com arquivo; a capa de link era sempre `<img>` espremida. O
`matches_filter` em `search.rs` sÃ³ olhava `e.kind`.

**CorreÃ§Ã£o (3 frentes).**
1. **Painel de detalhes** (`DetailsPane.tsx`): link com `coverVideo` renderiza
   `<video class="media-player">` de verdade â€” controles, mudo por padrÃ£o,
   `loop`, dica "Muted by default" â€” dentro de `.preview preview-media`, com a
   **altura natural** do vÃ­deo (teto de 420 px; 576Ã—1024 medidos, sem
   espremer). O cartÃ£o ganha fundo preto (`.link-card-midia`) para o primeiro
   quadro nÃ£o piscar branco.
2. **Filtro** (`search.rs`): `"video" => e.kind == "video" || e.link.cover_video`
   â€” Ã© animado, toca como vÃ­deo e o usuÃ¡rio o trata como vÃ­deo. Teste novo no
   `filtro_por_tipo` (link comum continua fora; **65 testes**).
3. **Menu e teclado** (`App.tsx`): a aÃ§Ã£o "Abrir prÃ©via (Space)" aparece para
   link com capa vÃ­deo e abre o `ImageViewer` **com vÃ­deo** â€” o componente
   ganhou a prop `video` (player mudo/loop/controles, `object-fit: contain`,
   fundo preto) no lugar do `ZoomableImage`. O `src` Ã© o `imagePath` **como
   estÃ¡** â€” ele jÃ¡ Ã© URL (`http://rayclip.localhost/cover/<id>`); passar pelo
   `fileUrl` reescrevia para `/src/<basename>` e o vÃ­deo nÃ£o carregava (0Ã—0).
   O Ã­cone da lista (`EntryList`) para esses links passa a ser o de vÃ­deo
   (`KindIcon kind="video"`), nÃ£o o favicon.

**Medido (CDP, build de debug).** Player no painel: 576Ã—1024, altura 420 px,
tocando, controles, mudo, loop. Visualizador grande: 576Ã—1024 tocando, src
`rayclip.localhost/cover/â€¦`. Filtro "Somente vÃ­deos": o link aparece na lista.
`tsc` 0; clippy 0; i18n 0 faltando (318 usos).

### 8.85 Capas de link encaixam como mÃ­dia; YouTube tocÃ¡vel; seek em capas de vÃ­deo (v0.1.69)

**TrÃªs pedidos, uma rodada.**

1. **Capas de link encaixam como os vÃ­deos.** `.link-cover` troca
   `object-fit: cover; max-height: 168px` (recorte que espremia) por
   `object-fit: contain; max-height: 420px` sobre fundo preto â€” a miniatura
   aparece inteira, com a proporÃ§Ã£o natural, igual ao player de mÃ­dia.

2. **YouTube tocÃ¡vel no app, sem conta.** O embed oficial
   `https://www.youtube-nocookie.com/embed/<id>?autoplay=1&mute=1&loop=1&playlist=<id>&rel=0`
   nÃ£o exige conta nem chave de API (Ã© o mesmo iframe do botÃ£o
   Compartilhar â†’ Incorporar; documentaÃ§Ã£o do YouTube, "Embed videos &
   playlists"). `youtubeId()` no frontend reconhece watch?v=, youtu.be,
   shorts, live e embed. O painel de detalhes e a prÃ©via grande
   (`ImageViewer` ganhou a prop `embed`) renderizam o iframe; o CSP saiu de
   `frame-src 'none'` para `frame-src https://www.youtube-nocookie.com` â€” o
   iframe Ã© governado sÃ³ por `frame-src`; o conteÃºdo interno segue a CSP do
   prÃ³prio YouTube. O menu ganha "Abrir prÃ©via (EspaÃ§o)" para esses links.
   Medido: iframe 16:9 no painel; no visualizador o player do YouTube toca e
   `seekTo(10)`/`seekTo(3)` mudam a posiÃ§Ã£o (11.4 s / 4.5 s).

3. **Rebobinar/avanÃ§ar/voltar em mÃ­dia de link.** Causa da mortalidade dos
   controles: a rota `/cover/` servia o arquivo **inteiro sem Range** â€” o
   Chromium exige `Range`/`206` para buscar posiÃ§Ã£o. `resposta_midia` foi
   refatorada em `resposta_midia_com(p, mime, range)` (mime explÃ­cito, porque
   as capas nÃ£o tÃªm extensÃ£o) e a rota `/cover/` agora serve capas
   `capa_e_video` por ela. Teste novo `capa_video_com_mime_explicito_responde_range`
   (**66 testes**). Medido no player de capa Klipy: duraÃ§Ã£o conhecida (7.40 s),
   pausa em 1.0, +5 â†’ 6.00, âˆ’4 â†’ 2.00. GIF de verdade nÃ£o tem seek â€” `LinkMeta`
   ganhou `cover_gif` (serde default, sem migraÃ§Ã£o) e a interface deixa
   **clicar na capa para rebobinar** (remonta o `<img>`, animaÃ§Ã£o volta ao
   quadro 0), com a dica "Click to rewind"/"Clique para rebobinar".

### 8.86 Fallbacks contra o congelamento ao abrir GIF de link (v0.1.70)

**Sintoma.** De vez em quando, ao abrir um GIF do Klipy: o app congela
temporariamente, a transparÃªncia para de funcionar e o atalho de teclado
tambÃ©m. Tudo junto â€” assinatura clÃ¡ssica de **thread da UI preso**: a janela
entra em "nÃ£o respondendo", o DWM derruba o acrÃ­lico da janela e o pump para
de processar `WM_HOTKEY`.

**Causa raiz.** Os handlers de protocolo custom (`register_uri_scheme_protocol`)
rodam **no thread da UI** â€” o evento `WebResourceRequested` do WebView2 chega
lÃ¡ e o closure roda sÃ­ncrono. A rota `/cover/` fazia `std::fs::read` do
arquivo **inteiro** (atÃ© `CAPA_MAX` = 12 MB) **e** um `lock_store` em **cada
request**. Um vÃ­deo de capa em loop dispara requests o tempo todo: leituras
de 12 MB + contenÃ§Ã£o de lock no thread da UI = travadas periÃ³dicas.

**Fallbacks (o app nÃ£o para mais).**
1. **Handler barato por construÃ§Ã£o.** Sniff de mime com **leitura parcial de
   32 bytes** (nunca o arquivo inteiro); `media_dir` cacheado em
   `MEDIA_DIR: OnceLock` (primado no setup) â€” as rotas `/src/`, `/cover/` e
   `/fav/` nÃ£o tocam mais no `lock_store`; capas em vÃ­deo saem por
   `resposta_midia_com` com Range; `PEDACO` de `/video/` baixou de 8 MB para
   2 MB para limitar o custo sÃ­ncrono por request no thread da UI.
2. **Watchdog de autoplay no frontend.** O `<video>` de capa ganha
   `preload="metadata"` e um guarda de 6 s: se nÃ£o chegar `playing`
   (`readyState < 3`), o autoplay desliga e o vÃ­deo fica pausado â€” um decode
   preso nÃ£o pode mais carregar o renderer em loop infinito; o usuÃ¡rio aperta
   play manualmente.
3. **Vigia do pump da UI.** `WM_TIMER` de 1 Hz (id `TIMER_BOMBEIO`,
   instalado junto com a subclassa) alimenta `win32::BOMBEIO_MS`; o vigia
   (30 s) compara com o relÃ³gio: atraso > 15 s â†’ log
   `vigia: pump da UI preso ha X ms` + cutucÃ£o `WM_NULL` no pump. A
   recuperaÃ§Ã£o do vidro e dos atalhos continua pelos itens 1 e 2 do vigia
   assim que o pump voltar â€” e agora temos registro do evento para
   diagnÃ³stico.

**Medido (CDP, build de debug).** VÃ­deo de capa Klipy em loop por 20 s: maior
gap entre timers do JS = **54 ms** (janela viva o tempo todo; antes cada
request lia atÃ© 12 MB no thread da UI). Zero linhas `vigia: pump` no log.
Seek (+5 â†’ 6.00), replay de GIF e embed do YouTube continuam funcionando.
`cargo test --lib` **66**; clippy 0; tsc 0; i18n 0 faltando.

### 8.87 Favicon fora do cache congelava a janela (medal.tv) â€” rede banida do thread da UI (v0.1.71)

**Sintoma.** Ainda travava, desta vez ao **passar o mouse** sobre um link do
medal: congelamento, transparÃªncia morta, atalho morto â€” o mesmo trio da
Â§8.86, resto do mesmo mecanismo.

**Causa.** A rota `/fav/<host>`, no **thread da UI**, baixava o favicon
sincronamente quando o cache nÃ£o tinha o arquivo (`linkmeta::favicon_url`
dentro do handler). Passar o mouse sobre um link cujo favicon nÃ£o estava em
cache (medal.tv, atrÃ¡s de Cloudflare) = HTTP lento sÃ­ncrono no thread da UI â†’
"nÃ£o respondendo" â†’ DWM derruba o acrÃ­lico e o pump para de processar os
atalhos. Segundo buraco: entradas cuja captura nÃ£o gravou `link.icon`
nunca pediam `/fav/` â€” o tile da inicial ficava para sempre mesmo depois do
arquivo chegar ao cache.

**ProteÃ§Ãµes (rede banida do thread da UI em toda a app).**
1. `/fav/` **nunca baixa nada**: cache miss â†’ 404 imediato +
   `agendar_favicon` â€” thread de fundo com guarda `FAV_EM_VOO` (uma busca por
   host por vez) e `FAV_FALHARAM` (host que falhou nÃ£o se repete na sessÃ£o;
   o cache se reconstrÃ³i no prÃ³ximo arranque). Sucesso â†’ evento `fav:ready`.
2. `SiteIcon` pede `/fav/<host>` **mesmo sem `icon` gravado** (host derivado
   do prÃ³prio URL do Ã­cone quando existe, senÃ£o do texto), cai para o tile da
   inicial no erro e **recarrega sozinho** no `fav:ready` (bump de `key`).
3. InstrumentaÃ§Ã£o de lentidÃ£o em todo handler: `resposta_midia_com` (leituras
   de vÃ­deo/Ã¡udio) e o bloco `/img`+`/thumb` (decriptaÃ§Ã£o SQLCipher) logam
   `protocolo: â€¦ ms no thread da UI` acima de 100 ms â€” qualquer futuro ponto
   de congelamento fica registrado.

**Medido (CDP, build de debug).** Hover repetido sobre o link do medal com o
favicon apagado do cache: maior gap de timer do JS = **35 ms** (nada de
congelamento); o Ã­cone volta sozinho apÃ³s o `fav:ready`. Varredura de hover
sobre as linhas da lista: 32 ms. Favicon do medal carrega (natural 16 px).
`cargo test --lib` **66**; clippy 0; tsc 0; i18n 0 faltando.

### 8.88 Site sem capa (justbeamit) travava o app em laÃ§o (v0.1.72)

**Sintoma.** Passar o mouse sobre o link do justbeamit congelava o app de novo
â€” transparÃªncia e atalho junto, o mesmo trio das Â§8.86/Â§8.87.

**Causa.** O justbeamit **nÃ£o tem capa** (`og:image`), entÃ£o
`link.image_path` fica nulo para sempre. E `link_web_meta` â€” chamada a cada
seleÃ§Ã£o, e o hover seleciona â€” testa exatamente `falta_capa`. Logo:

1. cada hover disparava `webmeta::buscar`;
2. `webmeta::buscar` **cria uma janela WebView2 oculta** em
   `run_on_main_thread` e espera o `build()` **no thread da UI** â†’ congelamento;
3. o caminho de falha (`webmeta: nada em â€¦` / `nenhuma capa baixou`) saÃ­a
   **sem marcar `tried`**, entÃ£o o `link_pending` tambÃ©m reenfileirava;
4. resultado: laÃ§o infinito de janelas ocultas no thread da UI.

**CorreÃ§Ã£o (trÃªs travas).**
1. **Nunca com a janela na tela.** `link_web_meta` devolve `false` cedo se
   `visible_now()` â€” criar o WebView2 oculto Ã© trabalho de thread da UI.
2. **Uma tentativa por entrada por execuÃ§Ã£o** (`webmeta_tentadas`): o mesmo
   link nÃ£o pode reiniciar a busca a cada passada de mouse.
3. **A falha marca `tried`** (`marcar_tentada`): some do `link_pending` e nÃ£o
   volta no prÃ³ximo arranque. O trabalho adiado acontece na hora certa: ao
   esconder, `hide_fast` chama `tentar_capas_pendentes`, que busca atÃ© 2 capas
   por vez **em fundo**, aborta se a janela reaparecer, e sÃ³ toca em entradas
   `!tried` (sem repetir fracasso).

**Medido (CDP, build de debug, entrada do justbeamit na tela).** 25 passadas de
mouse em 12 s: maior gap de timer do JS = **27 ms**; **zero** linhas
`webmeta:` novas no log; `tried` da entrada continua `true` (o laÃ§o nÃ£o
recomeÃ§a). 6 ciclos esconder/mostrar: 1301 ms por ciclo, igual ao tempo dos
prÃ³prios sleeps (nenhuma latÃªncia extra); `vigia: pump` = 0. Hover contÃ­nuo:
28 ms. `cargo test --lib` **66**; clippy 0.

