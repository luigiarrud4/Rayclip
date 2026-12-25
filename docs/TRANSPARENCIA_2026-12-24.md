# Transparência intermitente — 2026-12-24

- Relato: fundo ficou sólido por cerca de um segundo; captura Rayclip image 2026-12-24 20-48-54 f6a5cede.png.
- Hipótese: evento `system:backdrop` indisponível durante ativação/restauração fazia o frontend trocar imediatamente para fundo opaco. Não há log dessa execução que confirme a causa: release só registra com `RAYCLIP_LOG=1`.
- `src/App.tsx`: confirmar indisponibilidade após 700 ms, consultar estado nativo atual e descartar respostas antigas quando chega novo evento; disponibilidade confirmada continua imediata. Preferência do Windows continua respeitada.
- `src-tauri/src/win32.rs`: recuperação DWM e tentativas limitadas já existentes; restauração da janela força reconstrução do efeito.
- `npm run build` e `git diff --check` aprovados. Validar visualmente alternando foco, Win+V e minimizar/restaurar; se persistir, capturar log com RAYCLIP_LOG=1. Não apagar perfil nem histórico.
