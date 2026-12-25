# Memória de mídia — 2026-12-24

## Diagnóstico

Na observação anterior, Rayclip 0.1.81 e seus processos WebView2 somavam aproximadamente 7,6 GB de memória privada. A amostra curta não comprovou crescimento exponencial nem identificou uma causa única. O histórico de auditoria registra uma linha de base muito menor para o processo nativo.

## Alterações

- `src-tauri/src/lib.rs`: capas descriptografadas deixam de anunciar cache HTTP imutável de um ano; respostas Range de mídia também usam `no-store`. Evita solicitar retenção prolongada dessas respostas pelo WebView2. Miniaturas continuam com cache.
- `src/components/DetailsPane.tsx`: ao desmontar/trocar capa de vídeo, pausar, remover `src` e chamar `load()` para liberar recursos de mídia. O setup restaura a origem se necessário em ciclos de efeito do React.

## Próxima validação

Comparar memória privada do processo nativo e dos subprocessos WebView2 após inicialização, navegação repetida entre capas/vídeos, retorno à mesma entrada, minimização/suspensão e retomada. Medir por vários minutos; verificar reprodução, seek, GIF, YouTube e suspensão. A alteração reduz retenção potencial, mas não comprova eliminação de vazamento. Investigar separadamente alocações nativas e concorrência de descriptografia se o processo nativo continuar crescendo.

## Preservação

Não alterar o fluxo de salvar/abrir via helper nativo, o modo suspenso ou as alterações locais existentes.
