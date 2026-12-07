# Diálogos nativos do Windows — padrão do Rayclip

**Adotado e validado em 06/12/2026.** O usuário confirmou que o seletor voltou a
receber os cliques normalmente após esta alteração. Este documento registra a
solução para que futuras mudanças não reintroduzam a disputa de foco.

## Regra padrão

Todo seletor nativo de arquivo ou pasta iniciado pelo Rayclip deve seguir este
fluxo:

1. Criar `DialogGuard` na janela principal. Ele marca `AppState.dialog_open`,
   atualiza `SHOWN` e esconde imediatamente a janela via `win32::hide_now`.
2. Iniciar o próprio executável Rayclip em um processo auxiliar, passando um
   argumento privado `--rayclip-dialog-*`.
3. O processo auxiliar identifica o argumento em `run_dialog_helper()` **antes
   de inicializar Tauri/WebView2**, banco, tray ou single-instance.
4. O auxiliar chama o seletor COM nativo (`IFileSaveDialog` ou
   `IFileOpenDialog`/seletor de pasta) com `HWND` owner nulo (`0`).
5. Se o usuário escolher um caminho, o auxiliar escreve o caminho em `stdout`.
   Cancelamento retorna saída vazia; erros são propagados pelo status do processo.
6. O processo principal lê a saída e, ao sair do escopo do `DialogGuard`, o
   `Drop` limpa `dialog_open` e restaura a janela, TOPMOST e foco pelo caminho
   normal de `show_window`.

## Implementação de referência

- `src-tauri/src/lib.rs`: `DialogGuard`, `dialog_in_helper()` e
  `run_dialog_helper()`.
- `src-tauri/src/main.rs`: chama `run_dialog_helper()` no início de `main()` e
  encerra imediatamente se o processo for um auxiliar de diálogo.
- `src-tauri/src/win32.rs`: implementação dos diálogos COM nativos. Manter o
  seletor nativo preserva nomes sugeridos, filtros e comportamento padrão do
  Windows.

Os fluxos existentes que usam este padrão incluem salvar uma entrada, salvar
uma imagem, salvar várias entradas e escolher a pasta de downloads do YouTube.
Novos seletores devem reutilizar a mesma arquitetura e o mesmo guard.

## Por que este desenho

O Rayclip mantém sua janela principal em modo TOPMOST. A implementação anterior
executava o diálogo COM no thread principal do Tauri e passava o HWND da janela
principal como proprietário. Na prática, a janela do Rayclip e o seletor do
Windows podiam permanecer visualmente realçados ao mesmo tempo, disputando
ativação e impedindo que os cliques fossem entregues corretamente.

Executar o seletor em outro processo, sem Tauri/WebView2 e sem janela
proprietária, isola o ciclo de vida e o foco do diálogo. Esconder a janela
principal durante esse período elimina a concorrência visual e de ativação.

**Nota sobre Explorer:** não há um comando genérico do `explorer.exe` que
substitua `IFileSaveDialog` preservando nome sugerido e filtros personalizados.
Portanto, não trocar esta solução por uma invocação improvisada do Explorer.
O requisito importante é o isolamento em processo auxiliar, não usar
literalmente `explorer.exe`.

## Invariantes para futuras alterações

- Não executar diálogos COM no thread principal do Tauri.
- Não passar o HWND da janela principal como owner; usar `0` no auxiliar.
- Não manter a janela principal visível/TOPMOST enquanto o diálogo está aberto.
- Não inicializar Tauri/WebView2 no processo auxiliar.
- Sempre manter `DialogGuard` vivo durante toda a espera pelo processo auxiliar,
  inclusive cancelamento e erro, para que a janela seja restaurada.
- Ao adicionar um novo seletor, reutilizar os argumentos/helper existentes ou
  estender `run_dialog_helper()`; não criar um segundo mecanismo concorrente.

## Verificação registrada

Na validação de 06/12/2026, após a refatoração:

- `cargo fmt --manifest-path src-tauri/Cargo.toml --check`: aprovado.
- `cargo test --manifest-path src-tauri/Cargo.toml`: 114 testes aprovados.
- `npm run app:build`: build de frontend e Rust Release concluída.
- `git diff --check`: aprovado.
- O usuário testou o seletor e confirmou: **“agora foi”**.

Essa confirmação valida o comportamento interativo que os testes automatizados
não conseguem reproduzir. Se o código de diálogo for alterado, repetir o teste
manual de abrir, interagir, confirmar e cancelar o seletor.
