# Seletor visual de corte

- No diálogo de corte de vídeo existente, a prévia usa o protocolo de mídia do Rayclip e carrega metadados para obter a duração.
- Dois puxadores definem início e fim; a faixa selecionada e os campos de segundos são sincronizados com precisão de milissegundos. Ao arrastar, o vídeo busca a posição correspondente.
- A prévia reproduz a seleção e pausa no fim. Se o navegador não conseguir decodificar o vídeo, os campos manuais continuam disponíveis.
- Controles adicionais: play/pause, barra de posição arrastável dentro do trecho, tempo atual, mudo e volume de 0 a 100%. Ao pausar, o play continua da posição atual; ao atingir o fim, reinicia a seleção no próximo play.
- O salvamento continua criando uma cópia via FFmpeg, sem modificar o original.
- A seleção de downloads remotos continua por campos de tempo; não há prévia remota implementada nesta alteração.
- Build frontend validado. Testar interação e codecs manualmente no aplicativo.
