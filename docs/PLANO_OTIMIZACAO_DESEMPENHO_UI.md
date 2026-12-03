# Plano de otimização de desempenho da interface do Rayclip

**Base segura:** Rayclip `v0.1.73`  
**Checkpoint Git:** `checkpoint/v0.1.73-before-performance-20261201`  
**Branch de recuperação:** `backup/pre-performance-optimizations-v0.1.73`  
**Referência externa:** [Glisse](https://github.com/0kzh/glisse) (`0kzh/glisse`, MIT, versão 1.0.2 analisada em 2026-12-01)

## Objetivo

Melhorar a fluidez da lista, a resposta ao hover e o uso de recursos sem mudar a identidade visual, os atalhos, a seleção, o preview ou o comportamento de arrastar e soltar. O Rayclip continuará com sua arquitetura Tauri + Rust + React; Glisse é referência de técnicas, não uma dependência a adicionar.

## O que o Rayclip já faz bem

- Histórico paginado pelo backend (200 entradas por página).
- Lista virtualizada: só monta as linhas visíveis e o overscan.
- Busca binária para localizar o início da janela visível, em vez de filtrar todo o histórico a cada scroll.
- Miniaturas com `loading="lazy"` e `decoding="async"`.
- Busca com debounce e execução no Rust.
- Preparação antecipada e cache limitado de payloads/caminhos de arrasto.
- Debounce de operações caras no painel de detalhes.

Essas otimizações devem ser preservadas; não substituir a virtualização nem aumentar o volume de dados carregado.

## Referências úteis observadas no Glisse

- `src/internal/spring.ts`: loop compartilhado de `requestAnimationFrame` que para quando não há springs em movimento; animação salta diretamente ao destino quando a página está oculta ou `prefers-reduced-motion` está ativo.
- `src/internal/refraction.ts`: observers compartilhados e atualizações agrupadas por frame; observers são desligados quando não há consumidores.
- `src/internal/lens.ts`: cache de mapas de refração por dimensões/opções e limite de densidade por `devicePixelRatio`.
- `src/internal/press.ts`: animações curtas controladas por RAF e canceladas quando deixam de ser necessárias.

Não importar o motor de refração do Glisse para a lista: Canvas/ImageData, filtros SVG e mapas de deslocamento são custos visuais sem benefício funcional claro para um gerenciador de clipboard.

## Melhorias priorizadas

### P0 — Agrupar atualizações de scroll por frame

- Em `src/components/EntryList.tsx`, consolidar vários eventos `scroll` em no máximo uma atualização de `scrollTop` por frame.
- Manter o listener `passive`, o carregamento antecipado da próxima página e a medição do viewport.
- Cancelar o RAF pendente no cleanup do efeito.
- Critério: rolagem rápida continua sem lacunas, sem atraso perceptível e sem perder o gatilho de paginação.

### P0 — Evitar renderizações de linhas sem mudanças

- Usar `React.memo` em `EntryRow`.
- Passar callbacks estáveis que recebem o ID da entrada, em vez de criar closures por linha a cada renderização da lista.
- Evitar arrays `[id]` transitórios nas linhas não selecionadas; montar o array apenas no momento do arrasto.
- Pré-calcular a posição de cada ID na seleção múltipla em um `Map`, reduzindo `includes`/`indexOf` repetidos por linha.
- Critério: hover/scroll não deve renderizar novamente linhas cujo conteúdo e estado visual não mudaram; seleção, renomeação, menu de contexto e drag-and-drop devem permanecer idênticos.

### P1 — Isolar atualizações do preview

- Medir a cascata de renderização iniciada por `selectedId`/hover em `App.tsx`.
- Se ainda houver custo relevante depois de P0, separar o estado do preview da árvore da lista ou mover o preview para uma fronteira memoizada.
- Preservar a preferência `hoverPreview`, o atraso para carregar texto integral e a suspensão de mídia.
- Não duplicar estado sem uma medição que justifique a complexidade.

### P1 — Suspender mídia fora de uso

- Avaliar pausar vídeo/áudio e evitar animação de GIF quando a janela do app fica oculta ou o preview deixa de estar ativo.
- Retomar somente quando apropriado; não alterar autoplay esperado, controles, estado de mute ou a experiência do Quick Look.
- Testar links com vídeo, GIF, YouTube e imagens animadas.

### P2 — Manter efeitos visuais baratos

- Manter `backdrop-filter` limitado a menus/overlays; evitar filtros por linha.
- Respeitar `prefers-reduced-motion` nas animações novas.
- Não adicionar refração Canvas/SVG, WebGL ou dependência Glisse sem caso de uso e benchmark.

## Alterações aplicadas nesta primeira etapa

- P0: scroll agrupado com `requestAnimationFrame` e cancelamento no cleanup.
- P0: `EntryRow` memoizada; callbacks por ID estabilizados; mapa de ordem da seleção; arrays de IDs de arrasto criados sob demanda.
- P1/P2 permanecem como próximos itens de investigação, sem alteração especulativa.

## Validação e critérios de aceite

**Executado em 2026-12-01:** `npm run build` passou (TypeScript + Vite; 45 módulos transformados), `cargo fmt --check` passou, `cargo test --lib` passou (101/101) e `git diff --check` passou. O Rayclip Release que estava aberto foi encerrado com autorização do usuário e substituído por uma execução de desenvolvimento da árvore modificada (`src-tauri/target/debug/rayclip.exe`, PID 21116), respondendo normalmente; o servidor Vite em `http://127.0.0.1:1420/` respondeu HTTP 200. Nenhum executável Release ou instalador foi publicado.

1. `npm run build` (TypeScript + Vite) sem erros.
2. `git diff --check` sem erros.
3. Testes manuais com histórico grande: scroll rápido, hover preview ligado/desligado, setas, clique, Ctrl/Shift seleção, renomear, menu de contexto, duplo clique/colar, arrastar arquivo/imagem/texto e paginação.
4. Comparar Profiler do React e Performance do WebView2 antes/depois com o mesmo conjunto de dados; observar renders de `EntryRow`, tempo de frame, CPU e memória.
5. Só avançar para P1 se a medição mostrar gargalo residual.

**Atualização em 02/12/2026:** o usuário confirmou que arrastar uma imagem e fazer colagem múltipla no Paint funcionam. Isso fecha a validação manual desse caminho específico. Permanecem pendentes a interação geral da lista com histórico grande, comparação de perfis React/WebView2 e testes de arrasto para Explorer e Discord. Os testes Rust não exercitam os eventos visuais do WebView2.

## Recuperação

O estado anterior às otimizações está preservado no commit `919b28396e58e38c68205a3ef3501a76f9cc2c20`, no tag `checkpoint/v0.1.73-before-performance-20261201` e na branch remota `backup/pre-performance-optimizations-v0.1.73`. Para comparar/recuperar, consultar o checkpoint antes de qualquer reset. Não usar `git reset --hard` nem `git clean` sobre alterações locais.
