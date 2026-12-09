# Suspensão da interface ao minimizar — padrão do Rayclip

**Implementado em 07/12/2026.** A minimização reduz atividade visual sem encerrar
o renderer, desmontar componentes ou interromper tarefas do backend.

## Comportamento

1. A janela principal recebe `Resized` ao minimizar/restaurar no Windows. O
   backend confirma o estado com `is_minimized()` e emite `app:minimized` apenas
   quando o estado realmente muda. `Focused(true)` é uma segunda oportunidade
   de detectar a restauração.
2. O frontend aplica/remove `html.app-minimized`. A classe pausa a linha do tempo
   das animações CSS e desativa transições enquanto a janela está minimizada.
3. Elementos HTML `video`/`audio` que estavam tocando são pausados e guardados.
   Ao restaurar, somente esses elementos são retomados, preservando `currentTime`
   e respeitando mídias que já estavam pausadas pelo usuário.
4. Um listener de `play` também pausa mídias que tentem iniciar durante a
   minimização, para que não comecem a tocar em segundo plano.
5. O auto-hide por perda de foco ignora a janela enquanto ela está minimizada;
   `show_window` chama `unminimize()` antes de exibi-la, permitindo restaurar
   pelo atalho global ou pelo ícone da bandeja.
6. Eventos de alteração do clipboard continuam sendo recebidos e processados no
   backend, mas consultas que atualizariam a lista React são consolidadas enquanto
   a janela está minimizada. Consultas que já estavam em andamento também são
   impedidas de publicar resultados no DOM nesse período. Na restauração, uma
   única atualização debounced sincroniza a lista, preservando seleção e rolagem.

## O que continua ativo

- React e DOM permanecem montados: seleção, rolagem, painéis, diálogos e estado
  local não são perdidos nem reconstruídos.
- Backend Rust, captura do clipboard, downloads e operações em andamento seguem
  normalmente.
- O heartbeat do renderer continua ativo. Ele é usado pelo watchdog nativo para
  detectar travamentos reais; suspendê-lo faria o watchdog confundir a
  minimização com uma falha e poderia provocar reload/reinício indevido.
- Esconder a janela na bandeja ou pelo auto-hide não ativa este modo. O gatilho é
  a minimização real do Windows, não `SHOWN == false`.

## Invariantes para futuras alterações

- Não desmontar a árvore React nem recarregar o WebView2 para economizar GPU.
- Não suspender o processo/backend nem desativar o heartbeat do renderer.
- Não pausar mídias que já estavam pausadas antes da minimização.
- Não deixar o auto-hide converter minimização em ocultação; a janela precisa
  continuar restaurável pelo Windows, pelo atalho e pela bandeja.
- Não interromper captura, OCR, metadados de links ou downloads no backend; a
  suspensão adia apenas a atualização visual da lista.
- Ao restaurar, retomar apenas mídias que o próprio Rayclip pausou e que ainda
  estejam conectadas ao DOM.
- Manter o evento nativo `app:minimized` como fonte única do estado; não inferir
  minimização a partir de perda de foco ou janela escondida.

## Validação automatizada inicial

- `cargo fmt --manifest-path src-tauri/Cargo.toml --check`: aprovado.
- `cargo check --manifest-path src-tauri/Cargo.toml`: aprovado.
- `cargo test --manifest-path src-tauri/Cargo.toml`: 120 testes aprovados.
- `npm run build`: TypeScript e Vite aprovados.
- `git diff --check`: aprovado.

## Otimização incremental (07/12/2026)

- Criado `createRefreshGate` para consolidar atualizações visuais enquanto a
  janela está minimizada. A restauração consome o sinal pendente uma única vez.
- O gate também protege consultas de busca/paginação que já estavam em voo no
  instante da minimização, evitando que publiquem novo estado React em segundo
  plano.
- Adicionados testes unitários para estado visível, múltiplos eventos, restauração
  sem alterações e consulta iniciada antes da minimização.
- `npm test` executa os testes Node. O import de `i18n.ts` em `format.ts` explicita
  a extensão para que o Node 26 consiga executar o teste existente diretamente;
  Vite/TypeScript continuam resolvendo o módulo normalmente.
- Validação após a otimização: `npm test` **10/10**; `npm run build` aprovado;
  `cargo fmt --check` e `cargo check` aprovados; `cargo test` **120/120**;
  `git diff --check` aprovado.
- Release local completo gerado com `npx tauri build --no-bundle` em um diretório
  de target isolado, sem sobrescrever o executável que estava aberto. A nova
  instância foi iniciada a partir desse executável; Vite (1420) e CDP (9222)
  permaneceram desligados.
- A validação automatizada cobre o gate de refresh; a confirmação visual final
  de minimizar/restaurar nesta build continua sendo um teste manual do usuário.

A validação interativa de minimizar/restaurar ainda deve ser feita com esta
versão em execução; os testes automatizados não simulam o ciclo de vida nativo
da janela do Windows.
