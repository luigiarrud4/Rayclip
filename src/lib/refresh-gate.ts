/**
 * Gate de atualizações da lista durante a minimização real da janela.
 * O backend continua trabalhando; somente consultas que terminariam em
 * atualização visual são adiadas até a restauração.
 */
export function createRefreshGate() {
  let minimized = false;
  let dirty = false;

  return {
    /** Retorna true uma única vez quando a restauração precisa atualizar a lista. */
    setMinimized(value: boolean): boolean {
      minimized = value;
      if (minimized || !dirty) return false;
      dirty = false;
      return true;
    },

    /** true: pode atualizar agora; false: registra uma atualização pendente. */
    request(): boolean {
      if (!minimized) return true;
      dirty = true;
      return false;
    },

    isMinimized(): boolean {
      return minimized;
    },

    hasPendingRefresh(): boolean {
      return dirty;
    },
  };
}
