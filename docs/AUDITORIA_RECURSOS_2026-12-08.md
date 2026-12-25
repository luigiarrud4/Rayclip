# Auditoria de memória, GPU e ciclo de vida — 08/12/2026

## Escopo

Revisão incremental após a implementação do modo suspenso da interface. O foco
foi identificar crescimento de memória, uso de GPU, handles GDI/USER, threads,
timers, listeners e workers que pudessem permanecer ativos sem necessidade.

## Estado do processo e atribuição do WebView2

- A instância Release de auditoria foi identificada pelo caminho completo
  `src-tauri/target/audit-release/release/rayclip.exe`, PID **33328**.
- Antes de encerrar, estava respondendo e apresentava aproximadamente **71,5 MB
  de working set**, **45,4 MB de memória privada** e **399 handles**.
- O processo foi encerrado com autorização do usuário. Não restou processo
  `rayclip.exe` correspondente à instância auditada.
- Os processos `msedgewebview2.exe` remanescentes foram atribuídos a
  `SearchHost.exe`, `Raycast.exe`, `WhatsApp.Root.exe`, `WeMod.Overlay.exe` e
  `weblauncher (2).exe`. Não foram encerrados nem contabilizados como consumo do
  Rayclip.

## Evidências anteriores de GPU

Na amostra curta registrada na auditoria anterior, a GPU dedicada atribuída ao
Rayclip/WebView2 ficou em aproximadamente **23,93 MB**, com **1,21 MB
compartilhados**, **27,03 MB totais** e **0,04–0,05% de engine 3D**, sem tendência
de crescimento durante cerca de **25 segundos**.

Essa amostra é um baseline curto, não um teste de estresse nem uma prova de
ausência de vazamento após uso prolongado. O teste de 30–60 minutos com ciclos de
abrir/fechar mídia, GIFs, vídeos, imagens, transparência e janela oculta continua
pendente.

## Revisão estática do ciclo de vida

### Frontend

- Listeners React examinados removem os handlers no cleanup dos efeitos.
- O listener de scroll da lista cancela o `requestAnimationFrame` pendente e
  desconecta o `ResizeObserver` no cleanup.
- Timers de hover, texto integral, OCR, vídeo e polling de progresso são
  cancelados no cleanup dos componentes/efeitos correspondentes.
- URLs `blob:` do cache de arrasto são revogadas na expulsão do cache. O cache é
  pequeno e limitado (a condição atual permite no máximo sete entradas).
- O arrasto de arquivo tinha um `setTimeout(fim, 60_000)` agendado **depois** de
  `fim()` já ter sido chamado no `finally`. Como `fim()` retorna imediatamente
  quando `_arrastando` já é falso, esse timer não oferecia proteção: apenas
  mantinha um callback inútil por até um minuto após cada arrasto. Foi removido;
  o encerramento continua garantido pelo callback do plugin e pelo `finally`.
- O heartbeat React continua a cada 3 segundos de propósito. Não deve ser
  suspenso ao minimizar, pois o watchdog nativo depende dele para distinguir
  suspensão visual de travamento real.

### Backend Rust e filas

- Favicons: um consumidor, fila limitada a **128** hosts e deduplicação de
  solicitações/em voo/falhas.
- OCR: um consumidor, fila limitada a **512** IDs e deduplicação; evita criar
  threads bloqueadas por captura.
- Miniaturas: um consumidor, fila limitada a **32** IDs.
- Metadados de links: um consumidor, fila limitada a **64** IDs.
- OCR, links e miniaturas compartilham limite de **dois trabalhos pesados** em
  paralelo (`JobGuard` libera a vaga via `Drop`).
- O padrão de worker usa flag atômica, drena a fila e revalida a fila após baixar
  a flag; não foi identificado um caminho óbvio que deixe solicitações novas
  permanentemente presas na transição entre worker ativo/inativo.

### Recursos nativos

- `thumbs.rs`: os caminhos examinados liberam o DC com `DeleteDC`, o bitmap com
  `DeleteObject` e chamam `CoUninitialize` quando `CoInitializeEx` teve sucesso.
- `win32.rs`: hooks de mouse/foreground e listener do clipboard rodam em threads
  com message loop. São recursos persistentes intencionais enquanto o processo
  está vivo; o encerramento do processo encerra essas threads e seus handles.
- O flusher de geometria acorda a cada 600 ms, mas só grava o JSON quando há
  bounds pendentes. O polling de clipboard de 700 ms é fallback para o listener
  nativo, e o vigia de foco de 150 ms é parte do auto-hide. Não foram alterados
  sem evidência de custo relevante.

## Correção aplicada

Foi removido somente o timer redundante de 60 segundos no `finally` do arrasto de
arquivo em `src/components/EntryList.tsx`. Nenhum worker, hook global, timer de
watchdog, limite de fila ou mecanismo de captura foi reescrito.

## Validação

- `npm test`: **10/10 aprovados**.
- `npm run build`: TypeScript e Vite aprovados (46 módulos transformados).
- `cargo fmt --manifest-path src-tauri/Cargo.toml --check`: aprovado.
- `cargo check --manifest-path src-tauri/Cargo.toml`: aprovado.
- `cargo test --manifest-path src-tauri/Cargo.toml`: **120/120 aprovados**.
- Os testes SQLCipher emitem mensagens esperadas de HMAC/decriptação ao testar
  chaves incorretas; os testes correspondentes passaram.

## Baseline de execução — Release 0.1.77

Após o build Tauri completo, o executável foi iniciado em
`src-tauri/target/audit-release/release/rayclip.exe` (PID **38448**). O caminho
foi construído com frontend incluído; o processo respondeu normalmente e abriu
seu próprio perfil WebView2 em `AppData/Local/com.rayclip.app/EBWebView`.

O baseline inicial do processo principal, após 8 segundos de inicialização, foi:

| Métrica | Processo principal |
|---|---:|
| Working set | 71,32 MB |
| Memória privada | 45,73 MB |
| Handles | 467 |
| Threads | 67 |
| GDI | 21 |
| USER | 98 |

O grupo do Rayclip (processo principal + seis processos WebView2 descendentes)
foi acompanhado por 30 segundos em repouso. A primeira amostra, ainda durante
acomodação da inicialização, marcou 221,67 MB privados, 441,51 MB de working set,
3.566 handles, 219 threads, 21 GDI, 81 USER, 23,24 MB de GPU dedicada e 1,55 MB
compartilhados. A última amostra marcou 216,52 MB privados, 434,35 MB de working
set, 3.549 handles, 215 threads, 21 GDI, 81 USER e os mesmos valores de GPU.

Não houve crescimento contínuo no repouso; memória, handles e threads caíram
ligeiramente enquanto processos auxiliares terminavam a inicialização. Os
valores do grupo incluem WebView2 e não devem ser comparados diretamente com a
memória privada isolada do executável Rayclip. Esta é uma amostra curta de idle,
não substitui o teste de estresse manual.

### Smoke test de inicialização e GPU

- Processo principal PID **38448**, `Responding=True`, CPU acumulada de 2,23 s
  após a inicialização e seis processos WebView2 descendentes.
- Nenhum listener local do Rayclip nas portas **1420** ou **9222**; portanto,
  esta Release não depende de servidor Vite nem de porta CDP para abrir.
- A GPU 3D do processo WebView2 GPU (PID 18388) foi amostrada cinco vezes:
  **0,041–0,057%** de utilização. Memória GPU do grupo ficou estável em
  **23,24 MB dedicada** e **1,55 MB compartilhada** durante o repouso medido.

## Teste manual de estresse — concluído

O usuário confirmou a execução completa do roteiro: 2 minutos em repouso; cerca
de 20 cópias variadas; 10 ciclos de abrir/fechar imagem grande com rolagem; 3–5
GIFs/vídeos reproduzidos por alguns segundos; 2 minutos minimizado com 5–10 novas
cópias; restauração e conferência de lista/seleção/posição; e mais 2 minutos em
repouso. Não foi relatada falha funcional no retorno do usuário.

### Amostras após o estresse

Imediatamente após a confirmação, o processo principal PID **38448** continuava
respondendo (`Responding=True`) e o grupo permanecia com seis processos WebView2
descendentes. A amostra inicial pós-uso registrou:

| Métrica | Grupo Rayclip + WebView2 |
|---|---:|
| Memória privada | 479,80 MB |
| Working set | 688,62 MB |
| Handles | 4.193 |
| Threads | 220 |
| GPU dedicada (PID GPU 18388) | 78,15 MB |
| GPU compartilhada (PID GPU 18388) | 4,77 MB |

Após mais **120 segundos sem interação**, nova amostra praticamente idêntica:
479,98 MB privados, 688,83 MB de working set, 4.193 handles e 219 threads.
O processo principal isolado estava em 51,70 MB privados, 91,07 MB de working
set, 554 handles e 39 threads. A engine 3D do processo GPU do Rayclip marcou
**0%** na amostra final de repouso.

Comparado ao último baseline idle anterior ao estresse (216,52 MB privados,
434,35 MB de working set, 3.549 handles, 215 threads, 23,24 MB GPU dedicada e
1,55 MB compartilhada), houve retenção/crescimento expressivo de recursos após o
uso de imagens e mídia. Porém, as duas amostras separadas por 2 minutos ficaram
estáveis: isso **não demonstra vazamento contínuo**, mas também não permite
concluir que a memória retida seja apenas cache normal do WebView2. O consumo
dedicado de GPU subiu cerca de 54,9 MB e permaneceu retido no intervalo medido.

GDI/USER não foram coletados nesta rodada porque os objetos `System.Diagnostics.Process`
expostos pelo ambiente não forneceram essas propriedades; não inferir valores a
partir da amostra anterior. A medição de GPU 3D final foi zero; não foi possível
obter amostra confiável de engine 3D durante reprodução a partir do teste já
encerrado.

## Conclusão e próximos critérios

Não há vazamento contínuo confirmado: após o estresse, os recursos ficaram
estáveis por 2 minutos e a engine 3D voltou a 0%. Ainda assim, o patamar retido
de memória privada e GPU ficou substancialmente acima do baseline anterior. É
necessário um teste adicional com várias rodadas equivalentes, incluindo coleta
durante reprodução e após fechamento/espera mais longa, antes de classificar
esse aumento como cache esperado ou leak. A revisão estática encontrou apenas o
timer redundante removido acima.

Antes de alterar workers persistentes ou suspender timers de infraestrutura,
coletar amostras seriadas do Rayclip aberto (working set, private bytes, handles,
threads, GDI/USER objects e GPU dedicated/shared) em repouso e após operações
repetidas. Comparar início/fim após estabilização e investigar somente tendências
reprodutíveis. O teste manual do modo suspenso foi concluído pelo usuário; a
classificação do aumento de memória/GPU pós-estresse permanece em aberto. O
Rayclip permanece aberto para eventual rodada adicional.

## Compatibilidade de transparência e responsividade — 21/12/2026

### Transparência entre versões do Windows

- O caminho moderno usa `DWMWA_SYSTEMBACKDROP_TYPE` (atributo 38), cujo suporte
  começa no Windows 11 build 22621. Windows 10 e Windows 11 21H2 não possuem esse
  atributo; `DwmGetWindowAttribute` retorna falha e `backdrop_tipo()` devolve `-1`.
- O fallback anterior chamava `SetWindowCompositionAttribute` com
  `ACCENT_ENABLE_ACRYLICBLURBEHIND`, mas descartava o BOOL de retorno e não
  tentava outro efeito se o estado Acrylic fosse recusado.
- `set_accent()` agora verifica o retorno da API. O fallback tenta Acrylic e,
  se não for aceito, tenta `ACCENT_ENABLE_BLURBEHIND`. O tint do Acrylic continua
  acompanhando o tema claro/escuro.
- Quando o DWM aceita o backdrop moderno, o accent policy legado é desligado para
  impedir que dois efeitos se acumulem. O mesmo tratamento foi aplicado ao
  caminho de recuperação depois de suspensão/troca de GPU.
- O watchdog agora também chama a recuperação quando a consulta retorna `-1`;
  isso cobre sistemas sem o atributo 38. A leitura do registro de transparência
  passou a ser reutilizada no mesmo ciclo do watchdog, evitando um segundo
  processo `reg.exe` desnecessário a cada 30 segundos.
- O teste de execução mostrou que `show()`/reaplicação de estilos pode devolver o
  atributo ao estado `AUTO` (0). `show_window()` agora consulta o backdrop depois
  de exibir a janela e só reaplica se o tipo não for 3. O estado de transparência
  do Windows é mantido em `AtomicBool`, atualizado pelo setup e pelo watchdog;
  assim a thread da janela não precisa consultar o registro.
- O caminho inicial `--open` também faz a conferência após `show()`.
- O mecanismo legado é uma API de compatibilidade exportada por `user32.dll` e
  marcada pela Microsoft como não recomendada para novas implementações. Ela é
  mantida apenas como fallback porque o backdrop DWM moderno não existe em
  versões anteriores do Windows 11.

### Responsividade e mídia

- Vídeos e áudios já eram pausados ao minimizar. GIFs renderizados em `<img>` não
  respondem a `HTMLMediaElement.pause()` nem ao `animation-play-state` do CSS e
  continuavam decodificando quadros em segundo plano.
- O App agora propaga o estado real de minimização ao `DetailsPane`; as prévias
  GIF (tanto de entradas de imagem quanto capas de links) são desmontadas enquanto
  a janela está minimizada e montadas novamente ao restaurar. O restante do DOM,
  seleção e rolagem permanece montado; o ciclo de vida de vídeo/áudio continua
  usando o mecanismo existente de pausa/retomada.
- A inspeção confirmou que captura, OCR, miniaturas e metadados usam workers e
  filas dedicados. A criação de WebView2 auxiliar ainda ocorre na thread principal
  por exigência do framework, mas só é solicitada com a janela principal oculta,
  com espera limitada a 10 segundos e cancelamento do pedido em timeout.
- O arrasto OLE executa `DoDragDrop` no thread principal, conforme exigido pelo
  Windows; esse loop modal permanece ativo enquanto o usuário arrasta. Não foi
  alterado porque é parte do protocolo de arrasto e não representa trabalho de
  fundo em repouso.

### Validação desta rodada

- Windows do host: Windows 11 Pro, versão 10.0.28000 (o teste local exercita o
  caminho moderno do DWM; não comprova por si só o fallback em Windows 10).
- `cargo check --manifest-path src-tauri/Cargo.toml`: aprovado.
- `cargo test --manifest-path src-tauri/Cargo.toml --lib`: **135/135** aprovados.
- `rustfmt --edition 2021 --check src-tauri/src/lib.rs src-tauri/src/win32.rs`:
  aprovado para os dois arquivos alterados; a verificação global ainda aponta
  diferenças preexistentes em `build.rs` e `youtube.rs`.
- `npm test`: **10/10** aprovados.
- `npm run build`: TypeScript/Vite aprovados (46 módulos).
- `git diff --check`: aprovado. O `cargo fmt --all -- --check` global ainda aponta
  diferenças de formatação preexistentes em `build.rs` e `youtube.rs`; somente
  `win32.rs` foi formatado nesta rodada para não reformatar trabalho alheio.
- Build Release Tauri isolada, sem bundle, concluída em
  `src-tauri/target/transparency-compat-20261221/release/rayclip.exe`.
- Smoke test da Release isolada: PID **24744**, `Responding=True`; consulta real
  ao HWND retornou `DWMWA_SYSTEMBACKDROP_TYPE=3` depois da abertura, com a
  preferência de transparência do Rayclip e os efeitos do Windows ativados. A
  instância foi deixada aberta.
- As VMs disponíveis neste host são Windows 11; não há VM Windows 10 ou Windows
  11 21H2 para comprovar visualmente o fallback legado. O caminho legado compila,
  mas ainda precisa de validação funcional nessas versões antes de afirmar
  compatibilidade empírica em todos os builds.

## Compatibilidade ampliada de cartões de links — 21/12/2026

- **Objetivo:** fazer mais sites entregarem título, descrição, favicon e capa no
  Rayclip sem manter uma lista frágil de domínios específicos.
- **Metadados HTML:** a leitura agora compara o nome completo da propriedade e
  aceita `property`, `name` e `itemprop`, independentemente da ordem dos atributos.
  Isso evita confundir `og:image:width` com `og:image` e reconhece variantes de
  Twitter Cards (`twitter:image:src`) e Microdata em elementos comuns, não apenas
  em `<meta>` (`src`, `href`, `content`, `poster`, `datetime` e texto).
- **Várias capas:** são consideradas as múltiplas declarações `og:image`,
  `og:image:url`, `og:image:secure_url`, Twitter Cards e imagens declaradas por
  Schema.org. URLs de vídeo incluem `og:video` e `twitter:player:stream`; o fluxo
  mantém a prioridade do vídeo quando a imagem declarada é animada.
- **Schema.org / JSON-LD:** páginas com `application/ld+json` podem fornecer
  `headline`/`name`, `description`, `image` e `thumbnailUrl`, inclusive arrays
  com várias capas e objetos com `url`/`contentUrl`, mesmo quando não publicam os
  campos equivalentes do Open Graph. JSON inválido e scripts JSON comuns são ignorados.
- **oEmbed:** quando falta título ou miniatura, o Rayclip procura um endpoint
  `rel=alternate` + `type=*json*oembed` declarado pelo site. Se responder JSON,
  aproveita `title`, `provider_name`, `description` e `thumbnail_url`. Sites que
  já entregam título e imagem não recebem essa requisição extra.
- **Segurança e recursos:** o endpoint oEmbed e as capas passam pela mesma
  validação de URL pública, resolução DNS e validação de cada redirecionamento já
  usada no restante do buscador. A resposta oEmbed tem limite de 256 KB. Não há
  execução de scripts de terceiros nem injeção do HTML de embed na interface.
- **Cache:** `FETCH_VERSION` foi elevado de 7 para 8 para permitir uma nova
  tentativa em entradas antigas que já tinham sido marcadas como processadas.
- **Testes adicionados:** metadados em ordem variável e com nomes exatos,
  múltiplas imagens, JSON-LD válido/inválido e descoberta/leitura dos campos
  padronizados do oEmbed.
- **Redirects e URLs relativas:** o HTML é associado à URL final retornada pelo
  cliente HTTP, e `Url::join` resolve caminhos relativos, `//host`, `../` e
  parâmetros sem reconstruir a origem manualmente. Leituras de resposta agora
  detectam também quando o corpo ultrapassa o limite, em vez de aceitar um
  documento truncado como se estivesse completo.
- **Validação:** suíte Rust **147/147** na validação integrada; `cargo check`, `npm test`
  (**14/14**), `npm run build` e `git diff --check` aprovados. A validação final
  integrada está registrada abaixo.
- **Limites:** isso amplia a compatibilidade genérica, mas não contorna login,
  conteúdo privado, bloqueios anti-bot ou páginas cujo conteúdo só existe após
  interação. A extração via WebView2 já existente continua como fallback sob
  demanda. Não foram fornecidas URLs de sites específicos para um teste E2E real
  nesta rodada.

## Barra de progresso do downloader — 21/12/2026

- **Causa:** a interface recebia eventos alternados de duas fontes: o hook do
  yt-dlp (bytes recebidos pela rede) e o watcher de arquivos `.part` (bytes já
  gravados). Cada evento também podia trazer totais diferentes; a interface
  trocava a fórmula do percentual conforme o estado `downloading`/
  `writing_file`, causando saltos e sensação de reinício da barra.
- **Correção:** o diálogo agora combina as duas fontes numa única porcentagem
  monotônica: considera o maior percentual conhecido, conserva o maior número
  de bytes e o último total válido. Uma atualização de disco não apaga o
  percentual fornecido pelo yt-dlp. O indicador só fica indeterminado enquanto
  ainda não há percentual nem total utilizável.
- **Estabilidade visual:** a largura usa transição curta e suave; removido o
  brilho animado que se deslocava continuamente dentro da parte preenchida.
  A barra não chega a 100% antes do evento de conclusão, evitando declarar
  finalização prematura durante a mesclagem/conversão.
- **Validação:** `npm test`, `npm run build` e `git diff --check` aprovados.

## Transparência, ciclo de vida e pilha de renderização — 21/12/2026

- **Comparação dos builds:** a máquina de teste reporta `DisplayVersion=26H1`,
  build `28000.3784`. A documentação da Microsoft identifica 26H1 como uma
  versão de plataforma para silício específico, não como uma atualização de
  recursos linear posterior à 25H2; 26H2 usa a linha `26300`. O número maior de
  build de 26H1 não significa que tenha mais recursos que 26H2. Fontes:
  [Windows 11 release information](https://learn.microsoft.com/windows/release-health/windows11-release-information)
  e [Windows Insider Flight Hub](https://learn.microsoft.com/windows-insider/flight-hub/).
- **DWM:** `DWMWA_SYSTEMBACKDROP_TYPE` (atributo 38) é suportado desde Windows 11
  build 22621. Portanto, 26H1/28000 e 26H2/26300 atendem ao requisito documentado;
  a diferença de transparência entre as máquinas não deve ser atribuída apenas
  ao rótulo 26H1/26H2. Devem ser comparados HRESULT, valor efetivo consultado,
  compositor, runtime WebView2, driver, configuração de transparência e ciclo de
  vida da janela. Fonte: [DWMWINDOWATTRIBUTE / DWM_SYSTEMBACKDROP_TYPE](https://learn.microsoft.com/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute).
- **Diagnóstico interno:** cada aplicação/recovery registra versão/build via
  `RtlGetVersion`, estado de composição DWM, backdrop solicitado, HRESULT de
  `DwmSetWindowAttribute`, HRESULT/valor de `DwmGetWindowAttribute`, modo escuro,
  aceitação do fallback legado e resultado efetivo. O watchdog também registra
  consultas não confirmadas e falhas de recuperação. Uma coleta única de GPU,
  versão do driver e runtime WebView2 é feita em worker PowerShell com timeout de
  4 s; ela não participa da abertura da janela.
- **Confirmação local:** no teste desta máquina, o DWM respondeu `S_OK`, consulta
  retornou tipo `3` (`DWMSBT_TRANSIENTWINDOW`), composição estava habilitada e o
  fallback legado não foi necessário. O registro `EnableTransparency=1`; GPU
  principal `NVIDIA GeForce RTX 5070 Ti`, driver `32.0.16.2147` (também detectado
  `Virtual Display Driver 11.30.4.434`); WebView2 Runtime `159.0.4402.72`. O
  smoke test do executável release ficou `Responding=True`, com ~52,8 MiB de
  working set, 26,3 MiB privados, 43 threads e 414 handles. O Registro também devolveu um `ProductName` contraditório
  (`Windows 10 Pro`), por isso o build/release foram usados como referência.
- **Ciclo de vida/fallback:** backdrop é reaplicado quando DWM ou tema do Windows
  notificam alteração e após a reafirmação de estilos. O resultado efetivo é
  comunicado à interface; se DWM e fallback legado não confirmarem o efeito, o
  CSS usa fundo sólido e a página de configurações explica o fallback. O caminho
  `SetWindowCompositionAttribute` Acrylic/blur para Windows 10 foi preservado;
  não houve VM Windows 10 disponível para novo teste visual nesta rodada.
- **Miniaturas:** a rota de protocolo já usa `register_asynchronous_uri_scheme_protocol`
  e `spawn_blocking`; a decodificação não ocorre na thread de UI. A geração de
  miniaturas de imagens ausentes agora passa pela fila limitada de thumbnails,
  em vez de ser repetida no pedido HTTP. Ao persistir a miniatura, `hasThumb`
  altera o parâmetro `ready` da URL, forçando novo pedido sem alterar `created_at`
  nem a ordenação do histórico.
- **Filas e cancelamento:** o semáforo global de dois trabalhos pesados usa
  `Condvar` em vez de polling de 150 ms e não descarta OCR, links ou miniaturas
  apenas porque uma vaga demorou mais que 20/30 s. O worker revalida OCR ligado e
  prévias de links/offline antes de executar trabalho pendente. A fila de captura
  do clipboard agora é limitada a 6 snapshots e 96 MiB; em pressão extrema remove
  os snapshots mais antigos, preserva os mais recentes e registra a perda, em
  vez de reter memória sem limite. A fila de miniaturas é limitada a 256 IDs.
- **Observação de dados do teste:** um primeiro arranque de debug, antes de aplicar
  o identificador de teste isolado, abriu o perfil normal e executou a migração
  idempotente já existente de 254 links com imagens para arquivos cifrados. A
  migração confirma a gravação antes da limpeza da fonte; nenhuma entrada foi
  removida. Esse arranque também atualizou temporariamente as tarefas de
  inicialização para `target/debug`; as duas tarefas e o valor `Run` foram
  restaurados para `target/release`. Os testes seguintes usaram
  `com.rayclip.app.test`.

## Downloader — validação funcional completa — 21/12/2026

- **Causa adicional encontrada pela UI:** `yt-dlp --windows-filenames` pode
  substituir caracteres inválidos do nome (por exemplo, `|` por `｜`) no arquivo
  gravado, enquanto `after_move:filepath` ainda informa o caminho pré-sanitização.
  A primeira execução pela interface concluiu a transferência, mas a validação
  procurou o nome antigo e declarou erro.
- **Correção consolidada:** o caminho informado continua sendo a primeira opção.
  Se não existir, o Rayclip compara o nome reportado com a chave normalizada do
  nome Windows (caracteres reservados ASCII e equivalentes fullwidth), em vez de
  aceitar qualquer arquivo novo na pasta. Só considera arquivos de mídia novos,
  regulares, não vazios e com tamanho estável em duas leituras separadas por
  120 ms. Arquivos antigos, diretórios, temporários e candidatos com nome
  divergente são recusados; se houver mais de uma correspondência, falha sem
  adivinhar. O evento `finished`/100% só é emitido depois dessa validação.
- **Teste real pela interface:** download público de *Big Buck Bunny* via
  Dailymotion, seleção aproximada de 360p. A barra foi observada durante as fases
  `downloading` e `writing_file`: percentual monotônico, sem retorno ao início;
  permaneceu em 99,5% durante a finalização e só passou a 100% depois de o arquivo
  existir e ser validado. Arquivo final: `36.297.634` bytes, duração FFprobe
  `634,747330 s`, nenhum `.part` restante. O caminho foi recuperado após a
  sanitização de nome do Windows.
- **Testes de regressão:** testes JavaScript cobrem alternância rede/disco, totais
  diferentes, estado indeterminado, teto de 99,5% e liberação terminal de 100%.
  Testes Rust cobrem caminho inexistente/vazio, recuperação do nome sanitizado,
  rejeição de um arquivo novo não relacionado e estabilidade do arquivo final.

### Revalidação real complementar — 21/12/2026

- Foi executado um download real com o `yt-dlp` instalado na máquina, usando o
  mesmo template, `--windows-filenames`, `--progress-template`, Deno, FFmpeg e
  seleção até 360p usados pelo Rayclip. O vídeo público de teste foi *Big Buck
  Bunny* (`aqz-KE-bpKQ`).
- A transferência produziu dois fluxos (vídeo e áudio), com eventos de progresso
  separados; o log observou os dois ciclos de rede e a etapa de merge. O
  `after_move:filepath` apontou para o arquivo final, sem `.part` remanescente.
- `ffprobe` confirmou vídeo AV1 640×360, áudio AAC, duração **634,624 s** e tamanho
  **46.364.938 bytes**. Duas leituras de tamanho separadas por 250 ms coincidiram;
  o SHA-256 foi coletado para a amostra. Este teste valida o comportamento real
  do yt-dlp/FFmpeg e a saída final; não foi confundido com uma nova medição visual
  da barra dentro da janela.
- A inspeção visual anterior pela interface WebView2 permanece registrada acima
  (99,5% durante a finalização e 100% somente após validação). Nesta
  revalidação complementar, a barra foi coberta novamente pelos testes
  automatizados de monotonicidade, enquanto a transferência real foi observada
  pelo log de progresso do yt-dlp.

## Fechamento da rodada — 21/12/2026

- **Builds e integridade:** `cargo test --lib` **147/147**, `cargo check`,
  `npm test` **14/14**, `npm run build`, `npm run tauri -- build --no-bundle`
  e `git diff --check` concluídos sem falha. `rustfmt` foi aplicado somente aos
  arquivos Rust alterados; não houve formatação global.
- **Limites de validação:** a transparência foi executada e consultada na máquina
  26H1/build 28000, e o downloader foi testado pela interface WebView2. Não houve
  acesso a uma máquina externa 26H2/build 26300 nem a uma VM Windows 10; portanto,
  esses dois ambientes continuam pendentes de confirmação visual real.
- **Publicação:** versão permaneceu `0.1.80`. Não houve `deploy.bat`, bundle de
  instalador, commit, push, release ou reinício/substituição da instância de
  produção. A compilação final isolada, após a correção adicional do nome, ficou
  em `src-tauri/target/final-validation/release/rayclip.exe`; não foi iniciada
  nem copiada sobre a instância aberta.

## Busca do histórico — termos independentes — 21/12/2026

- **Problema observado nos prints:** a busca exigia que o texto inteiro fosse
  encontrado como uma única substring contínua. Assim, `github kitlugia` não
  encontrava uma URL/título que contivesse os dois termos em ordem diferente ou
  em campos distintos.
- **Comportamento novo:** a consulta é dividida em termos por espaço; todos os
  termos precisam existir, mas cada um pode aparecer em qualquer posição e em
  qualquer campo pesquisável (título, texto, caminho, origem ou OCR). A busca
  continua parcial por termo, sem diferenciar maiúsculas/minúsculas ou acentos.
  Ex.: `kitlu github` encontra `https://github.com/.../KitLugia`.
- **Relevância:** correspondência da frase completa na ordem digitada vem antes
  de termos soltos; dentro disso, começo de campo/palavra tem prioridade sobre
  ocorrência no meio. Correspondências que dependem de OCR continuam atrás das
  correspondências visíveis. Fixados, filtros, paginação e recência em empates
  permanecem preservados.
- **Escopo:** a alteração está no filtro/ordenação Rust (`search.rs`); não faz
  busca textual dentro do conteúdo binário de arquivos nem introduz fuzzy-match
  por erros de digitação. O modelo é o AND de termos parciais e sem ordem do
  Everything, aplicado aos campos do histórico do clipboard.
- **Regressões adicionadas:** ordem invertida, prefixo parcial, termos em campos
  diferentes, exigência de todos os termos, preferência da frase exata e
  prioridade de resultados visíveis sobre resultados que dependem de OCR.
- **Validação:** `cargo test --lib` **151/151**, `cargo check`, `npm test`
  **14/14**, `npm run build`, `rustfmt --check src/search.rs`,
  `npm run tauri -- build --no-bundle` e `git diff --check` concluídos. O build
  Tauri foi isolado em diretório de validação e não foi iniciado nem copiado para
  a instalação em uso; não houve reinício, `deploy.bat`, commit ou publicação.

## Watchdog do WebView2 e confirmação do backdrop — 22/12/2026

- **Relato externo:** Rayclip fechando ao abrir e transparência que altera a cor
  sem blur em Windows 11 Pro 26H2, build informado `26300.10075`. O build é
  recente; a versão do Windows, isoladamente, não prova suporte/funcionamento do
  efeito na GPU/driver do colega.
- **Causa identificada no código:** o watchdog iniciava um segundo executável e
  chamava `process::exit(0)` imediatamente. A nova instância verificava o mutex
  `Local\\RayclipSingletonV1` antes de o processo anterior liberar o handle;
  podia concluir que já havia instância ativa e encerrar também. O handle criado
  pelo processo proprietário agora fica retido explicitamente durante sua vida;
  tentativas que encontram mutex existente fecham seus handles não proprietários.
- **Recuperação coordenada:** o substituto recebe `--recover-after-renderer`,
  aguarda a aquisição real do mutex em tentativas de 100 ms (limite 45 s), e só
  então continua a inicialização. O processo anterior inicia a substituição uma
  única vez e sai pelo ciclo de encerramento do Tauri, não por `process::exit`.
  Se o spawn falhar, permanece ativo, registra o erro e reinicia a janela de
  observação sem criar um loop de processos.
- **Falsos positivos reduzidos:** o watchdog só considera renderer travado após
  20 s de carência e 15 s sem heartbeat enquanto a janela está visível e não
  minimizada. Ocultar por toggle, perder foco ou minimizar não é tratado como
  crash. `CloseRequested` é interceptado e logado como ocultação para a bandeja,
  não encerramento do processo.
- **Diagnóstico:** Release só grava log quando `RAYCLIP_LOG=1` exatamente. O
  startup registra o modo de recuperação e o estado da variável. Os logs do DWM
  incluem build, estado da composição, HRESULT de `DwmSetWindowAttribute`,
  HRESULT/valor de `DwmGetWindowAttribute`, tipo efetivo e se o fallback legado
  teve Acrylic ou blur aceito por `SetWindowCompositionAttribute`. GPU/driver e
  versão WebView2 continuam sendo coletados em worker com timeout.
- **Backdrop:** DWM moderno (`DWMWA_SYSTEMBACKDROP_TYPE`, valor 3) e fallback
  legado foram preservados. O fallback agora registra separadamente a aceitação
  de Acrylic e de blur básico. Aceitação da chamada legada não é apresentada
  como confirmação visual do blur; só o atributo DWM permite consultar o tipo
  efetivo. A transparência CSS continua sendo independente e não comprova blur.
- **Testes:** três regressões verificam carência inicial, exclusão de janela
  oculta/minimizada e disparo nos limites corretos do watchdog.
- **Validação:** `cargo test --lib` **154/154**, `cargo check`, `npm test`
  **14/14**, `npm run build`, rustfmt nos dois arquivos Rust alterados e
  `git diff --check` passaram. `npm run tauri -- build --no-bundle` também
  concluiu em Release otimizado, com o executável isolado em
  `src-tauri/target/diagnostic-validation/release/rayclip.exe`. Não foi iniciado
  nem copiado para a instalação em uso. Permaneceu apenas o aviso conhecido do
  linker sobre geração dos arquivos `.lib/.exp` e o aviso existente do bundle
  identifier `com.rayclip.app`.
- **Pendente de comprovação externa:** sem `%TEMP%\\rayclip.log` da máquina do
  colega, ainda não é possível afirmar se o DWM realmente rejeita o Acrylic, se
  o driver/WebView2 falha, ou se o relato de fechamento corresponde a crash
  nativo. O código agora distingue melhor esses caminhos e registra os dados
  necessários para fechar o diagnóstico.
## Reaplicação do backdrop após troca de foco — 22/12/2026

- Relato confirmado pelo usuário: o blur/acrílico funciona quando reaplicado manualmente, mas pode desaparecer após abrir/fechar o histórico do clipboard com `Win+V` algumas vezes ou não ser restaurado automaticamente ao abrir a janela.
- Causa provável no fluxo: a subclasse já recuperava o backdrop em `WM_DWMCOMPOSITIONCHANGED` e `WM_THEMECHANGED`, mas não tratava a perda que ocorre em caminhos de ativação/visibilidade/reposicionamento sem essas mensagens.
- Adicionado `REAPLICA_VIDRO_WM` (mensagem `WM_APP + 82`) e agendamento coalescido por `VIDRO_REAPLICACAO_PENDENTE`. `WM_NCACTIVATE`, `WM_ACTIVATE`, `WM_SHOWWINDOW` e `WM_WINDOWPOSCHANGED` agora pedem uma verificação fora do callback original.
- A mensagem adiada consulta o estado efetivo e só chama `reaplica_vidro` quando `backdrop_translucido_aplicado` informa que o efeito foi perdido. Isso também respeita o fallback legado no Windows que não implementa `DWMWA_SYSTEMBACKDROP_TYPE`; não reescreve o efeito em cada troca de foco quando ele continua aplicado.
- Ainda é necessária validação visual real com várias sequências de `Win+V`, pois a ferramenta de build não reproduz o compositor DWM nem a interface do clipboard do Windows.
## Ciclo de vida do backdrop e sincronização com o frontend — 22/12/2026

### Achados da auditoria

- A aplicação nativa era feita no `setup`, logo após obter o HWND, antes de o WebView2 terminar necessariamente a inicialização e antes de o DWM estabilizar a composição. Um `DwmSetWindowAttribute` recusado nessa janela temporal não tinha uma segunda tentativa imediata garantida.
- O frontend consultava `system_status` pelo cache normal de 30 segundos. Se a primeira consulta ocorresse antes da confirmação do backdrop, o CSS podia permanecer no estado opaco mesmo depois de uma recuperação nativa.
- Os eventos Win32 de ativação/visibilidade já tinham uma mensagem coalescida de recuperação, mas a mudança de composição ainda fazia chamada direta dentro do callback e o caminho de confirmação não notificava consistentemente o frontend.
- O `REAFIRMA_WM` podia chamar a recuperação mesmo quando o backdrop já estava confirmado, gerando escrita redundante no DWM.

### Correções integradas

- Acrescentado retry nativo limitado e progressivo (150 ms a 5 s, sete tentativas), usando timer da própria janela e coalescimento atômico. Falhas transitórias no primeiro `CreateWindow`/startup não dependem de polling de 30 segundos nem de clique manual.
- Retry é cancelado e zerado quando o efeito é confirmado ou quando a configuração desativa a transparência. Esgotadas as tentativas, eventos futuros de ativação, visibilidade ou composição ainda podem iniciar uma nova recuperação.
- `WM_DWMCOMPOSITIONCHANGED` e `WM_THEMECHANGED` agora usam a mesma mensagem adiada e idempotente dos eventos de ativação. O caminho `REAFIRMA_WM` consulta o estado antes de reescrever o backdrop.
- Ao recuperar foco, o backend espera 220 ms, verifica/reaplica o estado nativo e emite `system:backdrop`; assim o CSS recebe o resultado real após a composição, não uma suposição baseada apenas na configuração.
- A consulta inicial do frontend usa `systemStatus(true)`, ignorando o cache de 30 segundos para não herdar um estado anterior à criação/estabilização do HWND.
- Mantidos `DWMWA_SYSTEMBACKDROP_TYPE` (Acrylic moderno) e `SetWindowCompositionAttribute` (Acrylic/blur legado). A confirmação distingue o valor efetivo do DWM do fallback aceito pelo user32.

### Testes e limites

- Adicionado teste unitário para os sete atrasos progressivos e o limite de retries.
- Os testes automatizados validam política/limites, compilação e integração; não simulam o compositor DWM, o popup real do Win+V, drivers de GPU nem o timing de inicialização do WebView2.
- A validação visual final deve cobrir iniciar o app já visível, iniciar na bandeja e abrir pelo atalho, alternar Win+V repetidamente e alternar a preferência de transparência durante a execução.

### Resultado da rodada — 22/12/2026

- `cargo test --lib`: **155/155** aprovados; inclui o novo teste dos retries do backdrop.
- `cargo check`, `rustfmt --edition 2021 --check src\win32.rs src\lib.rs` e `git diff --check`: aprovados.
- `npm test`: **14/14** aprovados; `npm run build`: aprovado.
- `npm run tauri -- build --no-bundle`: Release otimizado gerado em `src-tauri/target/release/rayclip.exe` (13.337.088 bytes na verificação do artefato). A compilação adicional redundante foi interrompida para não consumir recursos; o executável Release já havia sido atualizado pela compilação anterior.
- Não foi feita inspeção visual do Win+V nesta rodada. A instância já aberta usa `target/diagnostic-validation` e foi preservada; não foi fechada, substituída nem publicada. O Release novo não foi iniciado porque a instância atual ainda detém o mutex global.

### Revisão integrada final — 22/12/2026

#### Evidências de código

- Revisitado o caminho completo: `setup` obtém o HWND, instala a subclasse e solicita o backdrop antes de mostrar a janela; `WM_ACTIVATE`, `WM_NCACTIVATE`, `WM_SHOWWINDOW`, `WM_WINDOWPOSCHANGED`, `WM_DWMCOMPOSITIONCHANGED` e `WM_THEMECHANGED` encaminham a confirmação/recovery pelo pump da janela; `Focused(true)` do Tauri faz confirmação tardia adicional; o frontend consulta `system_status(force=true)` e só liga a aparência translúcida quando a configuração, os efeitos do Windows e a confirmação nativa permitem.
- `backdrop_translucido_aplicado` considera o valor efetivo `DWMWA_SYSTEMBACKDROP_TYPE == 3` no caminho moderno. Quando o atributo não é suportado, usa o aceite do `SetWindowCompositionAttribute` associado ao HWND como evidência disponível para Acrylic legado/blur; Windows 10 não fornece a mesma consulta DWM do atributo 38, portanto esse caminho não pode oferecer confirmação visual equivalente.
- O retry é limitado e progressivo. Ao desativar a preferência, `BACKDROP_REQUESTED` é desligado e o timer é cancelado; mensagens/timers já enfileirados verificam novamente essa flag antes de reaplicar. A verificação de foco não chama `reaplica_vidro` se o estado nativo já está confirmado.
- O vigia existente de 30 s permanece como última rede de segurança para perda do compositor/driver sem mensagem de janela observável; não é o único mecanismo: inicialização, mensagens Win32 e foco do Tauri acionam recuperação por evento, além do retry curto no pump.
- As correções de mutex, encerramento coordenado do watchdog e logging em Release foram preservadas no diff; nenhuma alteração foi feita para contornar o mutex durante o teste.

#### Validação automatizada

- `cargo test --lib`: **155/155 aprovados**, incluindo os três testes de limiar/visibilidade do watchdog e o teste dos sete atrasos do retry.
- `cargo check`: aprovado.
- `rustfmt --edition 2021 --check src\win32.rs src\lib.rs`: aprovado.
- `git diff --check`: aprovado.
- `npm run tauri -- build --no-bundle`: aprovado; executou `tsc --noEmit`, `vite build` e compilação otimizada Tauri. Artefato atualizado: `src-tauri/target/release/rayclip.exe`, 13.337.088 bytes, timestamp 22/12/2026 15:59:28.
- `npm test` não foi repetido nesta rodada: o frontend não recebeu novas alterações desde a execução anterior documentada (14/14 aprovados). O build atual voltou a executar o TypeScript (`tsc --noEmit`) e o Vite.

#### Inspeção visual e bloqueio do ambiente

- Não foi possível executar o novo Release em paralelo com segurança. A instância em uso continua ativa a partir de `src-tauri/target/diagnostic-validation/release/rayclip.exe` (PID observado 30604) e mantém o mutex global `Local\\RayclipSingletonV1`. O Release não possui perfil isolado habilitado; iniciar outra cópia tentaria usar o mesmo banco/estado e poderia interferir nos atalhos globais. Não encerramos a instância, não mudamos o mutex e não tocamos na instalação.
- O repositório não contém um `UiShotHarness`/`PagesBench` executável nesta árvore; há imagens históricas e `harness_compare.py`, mas não um harness capaz de exercitar o DWM e o popup real do Win+V. Uma captura estática da janela existente não validaria o Release recém-compilado nem a perda do backdrop pelo Shell.
- Portanto, compilação e consultas ao DWM no código não são apresentadas como prova de blur visual. A validação externa ainda necessária está descrita abaixo.

#### Procedimento mínimo para a validação visual pendente

1. Com a instância atual encerrada normalmente pelo usuário, iniciar `src-tauri/target/release/rayclip.exe` com `$env:RAYCLIP_LOG = '1'` (não substituir a instalação; executar diretamente o artefato de teste).
2. Confirmar que o blur aparece sem tocar nas configurações; abrir/fechar `Win+V` pelo menos 10 vezes, incluindo alternância rápida de foco; observar se o fundo continua desfocado.
3. Nas configurações do Rayclip, desligar e ligar a transparência; confirmar que desligado fica sólido e que ligado recupera o blur sem reiniciar.
4. Se falhar, preservar `%TEMP%\\rayclip.log` e uma captura de tela do estado opaco. As linhas `vidro: apply`, `vidro: retry`, `vidro: recovery` e `system:backdrop`/consultas permitem distinguir rejeição do DWM, fallback legado e perda posterior.

**Status:** implementação, integração e Release compilados; testes automatizados aprovados. A transparência ainda não é declarada definitivamente corrigida porque o ciclo visual real com Win+V não pôde ser executado sem interferir na instância atualmente em uso.
