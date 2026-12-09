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
