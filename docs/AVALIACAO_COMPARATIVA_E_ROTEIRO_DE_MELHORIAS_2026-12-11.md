# Rayclip — avaliação comparativa, auditoria do código e roteiro de melhorias

**Data:** 11/12/2026  
**Versão-base publicada:** `0.1.79` (`package.json` e `src-tauri/Cargo.toml`)
**Workspace:** `C:\Users\Lugia\Projects\rayclip` (`/rayclip`)  
**Escopo:** registrar a avaliação comparativa, verificar as oportunidades no código e acompanhar sua implementação incremental. A primeira correção P0 (busca integral) foi implementada após a publicação da v0.1.79.

> Este documento é uma auditoria de estado do código, não uma declaração de que os recursos propostos já foram implementados. As referências a arquivos e linhas são pontos de partida; as linhas podem mudar em futuras alterações.

## 1. Resumo executivo

O Rayclip é um gerenciador de histórico de clipboard para Windows construído com Tauri 2, React/TypeScript e Rust. A arquitetura atual já contém decisões técnicas maduras: persistência com SQLCipher, chave protegida por DPAPI, captura nativa, OCR WinRT em memória, filas limitadas, busca/paginação no backend, lista virtualizada e integração profunda com Win32.

**Conclusão:** a base não precisa ser reescrita. A evolução deve priorizar a fidelidade dos formatos de clipboard, a cobertura da busca em conteúdos longos, a organização dos itens e recursos complementares como QR Code e snippets. Sincronização deve permanecer opcional e condicionada a um desenho de segurança próprio.

### Prioridades propostas

| Prioridade | Área | Situação confirmada | Direção |
|---|---|---|---|
| P0 | Formatos ricos | **Backend implementado nesta rodada:** publica CF_HTML/RTF com fallback Unicode; validação manual em apps Windows pendente | Testar Word/Outlook/navegadores e decidir se ainda é necessário um seletor explícito de formato |
| P0 | Busca longa | **Corrigido nesta rodada:** pesquisa usa texto/OCR integrais; resposta da lista continua limitada a 4 KiB | Medir latência/lock em históricos grandes e preservar testes de regressão |
| P1 | Coleções e tags | Não há entidades/relacionamentos correspondentes no modelo e schema atuais | Criar organização persistente sem mudar o histórico padrão |
| P1 | QR Code | Não foi encontrada implementação de decodificação QR | Adicionar ação explícita para extrair texto/URL de imagem |
| P1 | Snippets | Não há entidade/fluxo de snippets no modelo atual | Permitir salvar entradas como snippets reutilizáveis |
| P1 | Privacidade por aplicativo | **Implementado nesta rodada:** lista configurável de até 128 executáveis, aplicada antes da captura | Testar com processos reais e confirmar o fluxo de edição/remoção |
| P2 | Busca e indexação | Busca em memória com cache, sem índice textual persistente identificado | Avaliar FTS/indexação incremental somente após benchmark |
| P2 | Sincronização | Não encontrada | Considerar apenas como recurso opcional, E2E e sem enfraquecer o modo local |

## 2. Estado do workspace e limites desta auditoria

Na auditoria que originou este documento, `git status --short` apresentou alterações preexistentes que foram preservadas e posteriormente incluídas na publicação `v0.1.79`:

```text
 M docs/AUDITORIA_TECNICA_E_HISTORICO_2026-11-30.md
 M src-tauri/src/lib.rs
 M src-tauri/src/sysinteg.rs
 M src-tauri/src/youtube.rs
?? .work/
?? home=C#/
```

Após a publicação `v0.1.79`, a árvore rastreada ficou limpa. `.work/` e `home=C#/` são artefatos locais excluídos apenas no `.git/info/exclude`; permanecem fora do repositório e não devem ser removidos nem enviados.

O código foi inspecionado principalmente em `capture.rs`, `search.rs`, `store.rs`, `ocr.rs`, `key.rs`, `settings.rs`, `lib.rs`, `App.tsx`, `DetailsPane.tsx`, `NavBar.tsx` e `types.ts`. Não foi feita nesta rodada uma bateria manual com Word, Outlook, navegadores, Discord, Paint ou outros consumidores de clipboard.

## 3. Comparação com projetos semelhantes

Esta comparação considera recursos documentados pelos próprios projetos e o código atual do Rayclip. Não é um benchmark independente de latência, memória, GPU ou confiabilidade.

### 3.1 Raycast Clipboard History

O Raycast é a referência funcional mais próxima do objetivo do Rayclip. A documentação oficial descreve captura de texto, imagens, arquivos, links, e-mails e cores; preservação de representações originais; ações de colagem como texto puro/RTF/HTML; OCR; leitura de QR Code; snippets; exclusões por aplicativo; e colagem sequencial.

Referências:
- https://manual.raycast.com/clipboard-history
- https://www.raycast.com/changelog/windows
- https://www.raycast.com/changelog/windows/0-63

**Diferenças relevantes identificadas no Rayclip:**
- Já captura HTML e RTF, mas não os republica na colagem textual.
- Já possui OCR de imagens, mas não foi encontrada ação de QR Code.
- Já possui colagem múltipla em ordem de seleção; isso não é exatamente o mesmo fluxo de `Paste Sequentially` do Raycast, que avança por uma sequência de itens.
- Já possui proteção para conteúdo sensível, mas a exclusão por processo ainda não aparece como uma lista arbitrária configurável pelo usuário.
- Já possui renomear e fixar; não foi encontrada entidade de snippet.

### 3.2 Ditto

O Ditto é uma extensão do clipboard do Windows, com histórico de tipos variados, incluindo texto, imagens, HTML e formatos customizados. O site oficial destaca operação local, sem login, sem nuvem e sem telemetria. Portanto, **não usar o Ditto como exemplo de sincronização em nuvem**.

Referência: https://ditto-cp.sourceforge.io/

O Ditto é uma referência de maturidade e integração Windows. A documentação pública consultada não sustenta afirmar que ele oferece sincronização em nuvem por padrão.

### 3.3 CopyQ

O CopyQ é uma referência especialmente forte para organização e extensibilidade: abas, tags, edição, comandos customizados, scripts, automações e atalhos globais. A documentação explica que itens podem ser movidos entre abas e que comandos podem organizar automaticamente conteúdo. Os dados locais são descritos como não criptografados por padrão, salvo quando a criptografia é habilitada.

Referências:
- https://copyq.readthedocs.io/en/latest/
- https://copyq.readthedocs.io/en/latest/tabs-and-items.html
- https://copyq.readthedocs.io/en/latest/writing-commands-and-adding-functionality.html
- https://copyq.readthedocs.io/en/latest/security.html

### 3.4 ClipboardFusion

O ClipboardFusion se diferencia por macros em C#, triggers baseados em eventos e sincronização de clipboard entre dispositivos/contas. É uma referência para automação e sincronização, não necessariamente para a experiência visual minimalista do Rayclip.

Referências:
- https://www.clipboardfusion.com/features
- https://www.clipboardfusion.com/Features/Triggers/
- https://www.clipboardfusion.com/Help/

### 3.5 ClipClip

O ClipClip apresenta organização de clips, itens fixados, ações de transformação, editores/conversores e histórico local criptografado segundo sua página oficial de recursos. É uma referência para coleções e ações integradas.

Referência: https://www.clipclip.com/features

### 3.6 Matriz de posicionamento

| Dimensão | Rayclip (código atual) | Concorrente de referência |
|---|---|---|
| Integração nativa com Windows | Forte: Win32, WinRT, Win+V, tray, clipboard e diálogos COM isolados | Ditto / Raycast Windows |
| Armazenamento local protegido | SQLCipher + chave DPAPI | CopyQ tem criptografia opcional; ClipClip declara armazenamento local criptografado |
| Formatos originais ao colar | Parcial: HTML/RTF armazenados, não publicados no `write_entry` | Raycast / Ditto / CopyQ |
| Organização em abas/tags | Fixados e renomeação; sem coleções/tags gerais encontradas | CopyQ / ClipClip |
| Automação | Ações nativas específicas; sem sistema geral de macros identificado | ClipboardFusion / CopyQ |
| OCR | Implementado com Windows.Media.Ocr | Raycast |
| QR Code | Não encontrado | Raycast |
| Sincronização | Não encontrada; foco local | ClipboardFusion; CopyQ pode ser estendido |
| Interface compacta | Forte, orientada a histórico e preview | Raycast |

Não atribuir superioridade global ao Rayclip: os concorrentes têm ecossistemas, integrações e anos de maturidade que não são comparáveis apenas pela lista de recursos.

## 4. Auditoria das melhorias citadas

### 4.1 P0 — republicação segura de HTML e RTF

**Achado confirmado; publicação de formatos ricos implementada no backend em 12/12/2026.**

Arquivos e pontos relevantes:
- `src-tauri/src/capture.rs:10-18`: `Captured::Text` transporta `text`, `html` e `rtf`.
- `src-tauri/src/capture.rs:231-267`: a captura lê `CF_UNICODETEXT`, o formato HTML e o formato registrado `Rich Text Format`, respeitando limites de tamanho.
- `src-tauri/src/capture.rs:637-673`: a entrada mantém `html` e `rtf`.
- `src-tauri/src/store.rs:60-64` e `79-130`: `Entry` e a tabela `entries` persistem HTML/RTF como texto.
- `src-tauri/src/capture.rs:377`: `RTF_BASE64_PREFIX` identifica o armazenamento reversível dos bytes RTF em Base64 na coluna TEXT existente.
- `src-tauri/src/capture.rs:806-886`: `write_entry` publica primeiro `CF_UNICODETEXT`, depois CF_HTML via `formats::Html` (serializador da crate `clipboard-win`, com cabeçalho/offsets em bytes UTF-8) e RTF como bytes no formato registrado. Os formatos ricos são ignorados quando `plain_text=true`; falhas mantêm o fallback Unicode.
- `src-tauri/src/capture.rs:869-885`: captura nova preserva bytes RTF não UTF-8 com Base64; entradas legadas/importadas continuam aceitas como texto.
- `src-tauri/src/lib.rs:3427-3432`: salvar como `.rtf` decodifica os bytes originais quando a entrada usa o novo prefixo.
- `src-tauri/src/lib.rs:2664-2695`: `copy_entry_inner` chama `capture::write_entry` e registra a sequência final do clipboard para impedir recaptura.

**Impacto original:** o conteúdo rico era armazenado, mas não era oferecido ao aplicativo de destino. O backend agora publica HTML/RTF junto com Unicode, mantendo o texto simples como fallback.

**Implementação realizada:**
1. O CF_HTML é escrito pelo serializador `clipboard-win::formats::Html`, que monta o cabeçalho e os offsets de acordo com a implementação da crate; não publicamos HTML cru no formato registrado.
2. RTF capturado agora é armazenado como Base64 com prefixo interno na coluna TEXT já existente, preservando bytes arbitrários sem migração de schema nem conversão `from_utf8_lossy`. A leitura aceita tanto o novo formato como strings legadas/importadas.
3. A colagem publica `CF_UNICODETEXT` primeiro e acrescenta HTML/RTF sem limpar os formatos anteriores. Se o registro ou a escrita de um formato rico falhar, o texto Unicode permanece disponível.
4. A opção existente de texto puro (`plain_text=true`) continua publicando somente Unicode. A exportação `.rtf` decodifica os bytes originais quando disponíveis.

**Ainda pendente:**
1. Testar colagem real em Word/Outlook, WordPad ou alternativa, Chrome/Edge, Firefox, Discord e Notepad; verificar prioridade de formato e conteúdo com emoji/acentos/tabelas.
2. Decidir após esses testes se vale criar uma ação explícita **Paste as…** para HTML/RTF/plain text. O caminho atual já preserva a opção de texto puro existente.

**Validação automatizada atual:** round-trip de bytes RTF contendo bytes não UTF-8, leitura de RTF legado e rejeição de Base64 malformado; suíte Rust 131/131, `cargo check`, `cargo fmt --check`, `npm test` 10/10, `npm run build`, `git diff --check` e build Tauri Release sem bundle aprovados. O executável isolado foi recompilado após as melhorias de privacidade; veja o SHA-256 atual na seção 23 do histórico técnico. A escrita efetiva no clipboard e a colagem em aplicativos de terceiros ainda exigem teste manual no Windows.

### 4.2 P0 — busca integral em textos e OCR longos

**Achado confirmado e correção P0 implementada em 12/12/2026.**

Arquivos e pontos relevantes:
- `src-tauri/src/lib.rs:1141-1160`: `LIST_TEXT_MAX` é 4 KiB; o comentário diz que o restante é carregado sob demanda por `entry_text`.
- `src-tauri/src/lib.rs:1484-1521`: `entries_now` cria uma projeção leve e corta `text` e `ocr_text` em 4 KiB.
- `src-tauri/src/lib.rs:2515-2575`: `search_entries` agora monta referências às entradas completas, executa a busca antes da projeção e só chama `projeta_entry` nos resultados da página solicitada.
- `src-tauri/src/lib.rs:2576-2606`: `projeta_entry` também corta texto e OCR em `LIST_TEXT_MAX`.
- `src-tauri/src/search.rs:91-197`: `BUSCA_MAX` foi removido; texto e OCR são normalizados integralmente. O cache tem orçamento de 32 MiB e 6.000 entradas; documentos acima do orçamento não são armazenados no cache.
- `src-tauri/src/search.rs:199-216`: o aquecimento inicial pula documentos acima de 64 KiB, deixando a normalização desses conteúdos para quando houver uma consulta.
- `src-tauri/src/search.rs:268-310`: `filtrar` recebe referências e devolve referências, evitando clonar todo o conteúdo pesquisável.
- `src/components/DetailsPane.tsx:229-246`: ao selecionar imagem, a interface busca OCR completo sob demanda.
- `src-tauri/src/lib.rs:1705-1717`: OCR integral é salvo na entrada; a projeção da lista limita o IPC.

**Impacto original:** uma palavra depois dos primeiros 4 KiB não era encontrada. A limitação foi removida no backend; o limite visual/IPC continua deliberadamente intacto.

**Importante:** não remover `LIST_TEXT_MAX` nem enviar textos integrais para todas as linhas da lista. O corte atual reduz serialização IPC e cópias de memória. A correção deve manter a projeção curta e fazer a pesquisa integral no backend.

**Implementação realizada:**
1. `search_entries` pesquisa as entradas completas enquanto usa referências ao `Store`; não clona o histórico inteiro e não projeta/corta os campos antes da comparação.
2. A página final continua passando por `projeta_entry`, preservando `LIST_TEXT_MAX = 4 KiB` para texto e OCR no IPC.
3. `search::filtrar` trabalha com referências, mantém filtro, ranking, fixados, recência e paginação existentes.
4. O cache de normalização é limitado a 32 MiB/6.000 entradas; um documento que excede o orçamento é pesquisado integralmente, mas não é mantido no cache. O aquecimento inicial ignora documentos maiores que 64 KiB.
5. Foram adicionados testes para texto após 4 KiB, OCR após 4 KiB com Unicode multibyte, retorno da entrada integral pela filtragem e manutenção do limite de 4 KiB na projeção da lista.

**Cuidados e trabalho restante:**
1. A busca integral ocorre em `spawn_blocking`, mas mantém o mutex do `Store` durante a varredura para evitar clonar textos/OCR longos. Medir se consultas a documentos muito grandes atrasam a captura/persistência; se necessário, evoluir para snapshots compartilhados sem duplicar todo o histórico.
2. A tabela manual de `fold` continua limitada a Latin-1/Latin Extended-A. Avaliar normalização Unicode completa em uma alteração separada, com testes de equivalência e ranking.
3. Medir histórico no limite configurado, textos grandes e OCR longo antes de considerar FTS5. Qualquer índice futuro deve permanecer dentro do SQLCipher ou ser reconstruível sem cópias em claro.

**Validação atual:** testes automatizados confirmam correspondência após 4 KiB em texto e OCR, ranking/paginação e limite de 4 KiB da projeção. Testes automatizados completos passaram (Rust 131/131; Node 10/10; `cargo check`, `cargo fmt --check`, `npm run build`, build Tauri Release sem bundle e `git diff --check`). Ainda falta teste manual com o histórico real e medição de latência/bloqueio de captura em textos/OCR excepcionalmente grandes.

### 4.3 P1 — coleções, pastas e tags

**Achado confirmado por inspeção do modelo atual.**

- `src-tauri/src/store.rs:25-77`: `Entry` contém tipo, texto, caminhos, metadados, HTML/RTF, datas, pin e hash; não há `collection_id`, lista de tags ou entidade equivalente.
- `src-tauri/src/store.rs:79-115`: schema atual possui `entries`, `blobs` e `meta`; não há tabelas de coleções ou tags.
- `src/lib/types.ts:30-53`: tipo frontend `Entry` também não expõe coleção/tag.
- `src/components/NavBar.tsx:19-33`: filtros disponíveis são tipo do conteúdo (texto, imagem, vídeo, arquivo, link, e-mail e cor), não coleções.

**Proposta:**
- Criar tabelas `collections` e `entry_collections` (N:N) ou relação equivalente, com chaves estrangeiras e índices.
- Criar `tags` e `entry_tags` para permitir múltiplas tags por entrada.
- Definir comportamento de coleção padrão/inbox, coleção manual e coleções inteligentes (filtros salvos) sem duplicar o conteúdo dos itens.
- Permitir mover, adicionar/remover e filtrar itens por coleção/tag; manter fixados como estado independente.
- Preservar histórico atual durante migração: todas as entradas existentes devem permanecer acessíveis na coleção padrão/inbox.
- Fazer operações em lote transacionais e testar remoção de coleção sem apagar itens inadvertidamente.

**UX sugerida:** manter a janela de histórico compacta. Coleções podem ficar em um seletor lateral/aba recolhível, sem ocupar a área principal permanentemente. Não transformar o Rayclip em um gerenciador documental pesado.

### 4.4 P1 — QR Code em imagens

**Achado confirmado:** não foi localizada implementação de decodificação QR no código pesquisado (`src-tauri/src`, `src`, componentes e tipos). A dependência `windows` inclui OCR WinRT, mas OCR de texto não é decodificação de QR.

Referência de paridade: a documentação do Raycast lista a ação **Copy Text from QR Code** para extrair texto ou URL de imagens no histórico: https://manual.raycast.com/clipboard-history e changelog Windows v0.63: https://www.raycast.com/changelog/windows/0-63.

**Proposta:** adicionar ação contextual em entradas `image`: `Copy Text from QR Code`. Decodificar diretamente dos bytes da imagem guardados no banco, em memória; não gravar imagem temporária em claro. Considerar mais de um QR por imagem, orientação, imagens grandes, baixa resolução e payloads que não sejam URLs. A ação deve informar ausência de código e permitir copiar o resultado sem abrir navegador automaticamente.

**Critérios de aceite:** QR com URL, texto simples, Wi-Fi/vCard quando suportado, mais de um código, imagem rotacionada, imagem sem QR, QR ilegível e imagem no limite de tamanho. Testar custo CPU/memória e não executar uma fila ilimitada automaticamente em cada captura.

### 4.5 P1 — snippets

**Achado confirmado:** não há entidade ou fluxo dedicado de snippets no modelo/schema e tipos atuais. Renomear e fixar uma entrada não equivale a snippet reutilizável.

O Raycast oferece `Save as Snippet` a partir de uma entrada de clipboard, conforme https://manual.raycast.com/clipboard-history. CopyQ também demonstra que comandos e itens organizados podem servir para fluxos reutilizáveis: https://copyq.readthedocs.io/en/latest/writing-commands-and-adding-functionality.html.

**Proposta:**
- Criar entidade persistente `Snippet` separada do histórico efêmero, com id, nome, conteúdo, atalho/keyword opcional, datas e campos de expansão.
- Ação `Save as Snippet` a partir de uma entrada de texto.
- Busca e inserção rápida por keyword/atalho; evitar registrar a expansão como uma nova captura duplicada quando for cópia interna do Rayclip.
- Importar/exportar snippets com formato documentado e sem incluir histórico sigiloso por acidente.
- Definir suporte futuro a placeholders (data, cursor, seleção) separadamente; não misturar na primeira versão.

### 4.6 P1 — regras configuráveis de privacidade por aplicativo

**O que já existia:**
- `src-tauri/src/capture.rs:46-69`: lista interna de gerenciadores de senhas.
- `src-tauri/src/capture.rs:74-110`: marcadores de clipboard que pedem para não monitorar/registrar conteúdo.
- `ignore_password_managers` permanece ligado por padrão e `capture_sensitive` desligado por padrão.

**Implementação realizada em 12/12/2026:**
- `src-tauri/src/settings.rs:8`: schema de preferências atualizado para v3; `excluded_apps` é opcional em arquivos antigos e começa vazio.
- `src-tauri/src/settings.rs:396-419`: nomes são normalizados para `basename.exe`, aceitam nome/caminho, ficam em minúsculas, rejeitam curingas/caracteres inválidos, removem duplicatas e limitam a 128 itens.
- `src-tauri/src/capture.rs:122-160`: `read_current` recebe a lista e compara o processo dono do clipboard por nome exato, sem substring. As exclusões personalizadas continuam valendo mesmo com `capture_sensitive` ligado.
- `src-tauri/src/lib.rs:4981-4997`: snapshot das preferências é obtido antes de ler o clipboard; a mudança passa a valer no próximo evento, sem reiniciar.
- `src/components/SettingsPage.tsx:996-1045`: Configurações → Privacidade tem uma caixa multilinha, uma aplicação por linha, salva ao sair do campo; aceita `app`, `app.exe` ou caminho completo.
- `src/lib/types.ts:98-112` e `src/lib/i18n.ts:379-393`: tipo e tradução PT-BR adicionados.

**Política de segurança:** a lista personalizada é uma regra explícita do usuário e nunca é ignorada pelo toggle `captureSensitive`. O toggle continua afetando apenas marcadores de conteúdo protegido e a lista interna de gerenciadores de senha. A proteção fail-closed dos marcadores de clipboard não foi alterada. A correspondência é pelo processo que possui o clipboard; não há regra para toda a árvore de processos/filhos.

**Validação automatizada:** nomes/caminhos normalizados (inclusive Unicode), comparação exata sem falsos positivos por substring, limite de 128, lista vazia para settings antigos e exclusão customizada mesmo com captura sensível ligada. Suíte Rust 131/131, Node 10/10, `cargo check`, `cargo fmt --check`, build frontend, build Tauri Release sem bundle e `git diff --check` aprovados.

**Teste manual pendente:** adicionar `notepad.exe`, copiar texto no Notepad e confirmar que não entra no histórico; remover a regra e confirmar que a captura volta; repetir com um app real e com `captureSensitive` ligado para confirmar que a exclusão explícita prevalece.

### 4.7 P2 — indexação e escalabilidade da busca

O projeto já tem uma boa base de performance:
- Busca e paginação no Rust (`lib.rs:2509-2574`).
- Cache dos campos normalizados (`search.rs:95-179`).
- Lista virtualizada no frontend (registrada na documentação existente).
- Projeção IPC limitada (`lib.rs:1141-1160`, `1484-1521`, `2576-2606`).

Ainda assim, a busca atual percorre entradas em memória e usa cache de strings normalizadas; não foi identificado índice FTS persistente no schema `store.rs:79-115`. O limite padrão do store é `MAX_ENTRIES = 300` em `store.rs:13`, com limite configurável nas configurações. Isso torna um índice FTS uma decisão a medir, não uma necessidade presumida.

**Proposta:** primeiro resolver busca integral e coletar métricas em históricos realistas. Depois comparar busca linear com cache, índice invertido em memória e FTS5 dentro do SQLCipher. Medir tempo de digitação, tempo de atualização do OCR, memória privada e tempo de inicialização. Evitar indexar em claro fora do banco protegido.

### 4.8 P2 — sincronização opcional entre dispositivos

**Achado confirmado:** não foi encontrada implementação de sincronização no código atual. O desenho de chave também é local ao perfil Windows: `src-tauri/src/key.rs` protege a chave com DPAPI; o comentário explica que outro usuário/perfil não consegue abrir a chave protegida.

**Comparação correta:** ClipboardFusion anuncia sincronização entre computadores/dispositivos (https://www.clipboardfusion.com/features). Ditto, por outro lado, declara abordagem local, sem login e sem cloud (https://ditto-cp.sourceforge.io/). CopyQ documenta extensibilidade e sincronização com documentos/soluções próprias, mas não deve ser descrito como serviço cloud integrado por padrão (https://copyq.readthedocs.io/en/latest/).

**Recomendação:** não implementar sincronização como prioridade imediata. Se aprovada no futuro, deve ser opcional, desligada por padrão, com criptografia ponta a ponta, autenticação independente do DPAPI local, gestão/revogação de dispositivos, resolução de conflitos, retenção e exclusão remota, limites de tamanho e exclusão de entradas sensíveis. Não enviar histórico para servidor em texto claro e não reutilizar a chave DPAPI como chave de transporte.

## 5. Pontos fortes existentes que devem ser preservados

### 5.1 Proteção do armazenamento

- SQLCipher no banco principal (`store.rs` e `sqlite.rs`).
- Chave aleatória de 32 bytes, gerada pelo RNG do sistema e protegida com DPAPI (`key.rs`).
- Política fail-closed: se não for possível proteger/abrir a chave, o banco não abre em modo inseguro; o app sinaliza estado degradado.
- `secure_delete = ON`, `journal_mode = DELETE` e `synchronous = FULL` (`store.rs:191-200`).
- Imagens e blobs armazenados no banco, e OCR em memória (`ocr.rs:19-58`).

Não confundir criptografia em repouso com proteção contra malware/processos autorizados que leiam o clipboard enquanto o conteúdo está publicado no Windows.

### 5.2 OCR existente

`src-tauri/src/ocr.rs` usa `Windows.Media.Ocr` via WinRT, limita bytes e pixels, reduz imagens grandes e usa `InMemoryRandomAccessStream`, sem PNG temporário em claro. `lib.rs:1550-1665` implementa fila limitada, deduplicação de IDs e worker único; `OCR_QUEUE_MAX` é 512. `lib.rs:1769-1781` limita trabalhos pesados simultâneos a dois. Não substituir esse fluxo por uma thread por imagem.

### 5.3 Suspensão visual ao minimizar

Preservar o comportamento documentado em `docs/ARQUITETURA_SUSPENSAO_UI.md`: manter React/WebView2 montados, preservar seleção/rolagem/estado, pausar somente mídia que estava tocando e foi pausada pelo Rayclip, consolidar refresh visual enquanto minimizado e manter o backend ativo. Não usar desmontagem do frontend como atalho para economizar GPU.

### 5.4 Diálogos nativos do Windows

Preservar `DialogGuard` e o processo auxiliar isolado descritos em `docs/ARQUITETURA_DIALOGOS_WINDOWS.md`: esconder janela principal, executar IFileSaveDialog/IFileOpenDialog no auxiliar sem inicializar Tauri/WebView2, sem HWND owner, retornar caminho por stdout e restaurar janela. Não substituir por um fluxo improvisado do Explorer.

### 5.5 Busca, seleção e colagem múltipla

Preservar busca no Rust, paginação, controle de respostas fora de ordem, seleção múltipla com ordem definida pelo usuário e `paste_many`. A melhoria da busca integral não deve regredir ranking, seleção, paginação nem refresh gate.

## 6. Correções de precisão em relação à avaliação comparativa anterior

Para evitar perpetuar conclusões imprecisas:

1. **Ditto não deve ser listado como concorrente com sincronização cloud integrada.** A página oficial declara explicitamente “No login / No cloud / No telemetry”.
2. **O limite de 4 KiB foi confirmado no caminho da busca**, pois `search_entries` passa por `projeta_entry` antes de `search::filtrar`; não é apenas uma hipótese baseada no componente visual.
3. **O limite padrão do histórico identificado no código é 300 entradas** (`store.rs:13`), embora a configuração permita ajustar o limite. Não descrever o limite padrão como milhares.
4. **A colagem múltipla ordenada do Rayclip não é idêntica à sequência incremental do Raycast.** Ambas são úteis, mas são fluxos diferentes.
5. **A nota geral 8,4/10 e as notas por dimensão da avaliação anterior são julgamentos qualitativos**, não medições comparativas de laboratório. Não usar como evidência objetiva de superioridade.
6. **OCR já está implementado e tem proteções de memória/fila.** A melhoria sugerida é complementar (QR Code e busca integral do OCR), não reimplementar OCR.
7. **A ausência de coleções, tags, snippets, QR e sincronização foi inferida pela inspeção do modelo, schema, UI e busca textual do código.** Antes de iniciar implementação, repetir a busca no branch atualizado para confirmar que outra alteração ainda não introduziu esses recursos.

## 7. Roteiro recomendado de implementação

### Fase 0 — especificação e testes de caracterização

- Criar testes automatizados para o comportamento atual de captura/colagem de texto puro, HTML e RTF.
- Criar fixtures de clipboard com CF_HTML válido, RTF com Unicode, HTML com fragmento e textos maiores que 4 KiB.
- Criar benchmark de busca com consulta no início, meio e final de texto/OCR longo.
- Registrar tempos e memória antes de alterar algoritmos.

### Fase 1 — corrigir fidelidade e busca (P0)

- [x] Pesquisar texto/OCR integralmente no backend, mantendo 4 KiB como limite de payload da lista.
- [x] Adicionar testes automatizados para texto/OCR após 4 KiB e para a projeção leve.
- [ ] Medir latência e impacto do mutex com histórico grande e validar manualmente a busca no aplicativo.
- [x] Implementar publicação backend de CF_HTML/RTF com fallback Unicode e preservação dos bytes RTF.
- [ ] Validar colagem real de HTML/RTF em aplicativos Windows e decidir se precisa de seletor explícito de formato.

### Fase 2 — organização e privacidade (P1)

- Projetar migração SQLCipher para coleções e tags.
- [x] Implementar regras configuráveis de exclusão por aplicativo (até 128 nomes de executáveis).
- [ ] Validar manualmente exclusão/inclusão em processos Windows reais.
- Implementar snippets como entidade separada do histórico.
- Não introduzir sincronização nesta fase.

### Fase 3 — QR Code e busca escalável (P1/P2)

- Implementar ação de QR Code em memória.
- Medir a busca após remover a limitação semântica de 4 KiB.
- Só adotar FTS/indexador persistente se os benchmarks justificarem.

### Fase 4 — avaliar sincronização (P2, decisão separada)

- Fazer threat model, desenho criptográfico, UX de dispositivos e política de exclusão.
- Apresentar proposta separada antes de implementar rede/servidor.

## 8. Plano de testes de regressão

| Área | Cenários obrigatórios |
|---|---|
| HTML/RTF | Word, Outlook, navegador, Discord, editor simples; formatação, links, tabelas, acentos, emoji, plain text |
| CF_HTML | Offsets em bytes UTF-8, fragmento, documento completo, HTML malformado, payload grande |
| Busca | Termo depois de 4 KiB, texto longo, OCR longo, acentos, Unicode não latino, paginação e ranking |
| Cache | Renomear, editar texto, atualizar OCR, excluir entrada, reutilizar entrada e invalidar cache |
| Coleções/tags | Migração de banco antigo, mover em lote, excluir coleção, reiniciar, banco degradado e recuperação |
| Privacidade | Senhas, janela privada, marcador sensível, exclusão configurada, modo offline e logs sem conteúdo |
| QR | Um/múltiplos QR, rotação, URL, texto, sem QR, imagem grande e código ilegível |
| Snippets | Criar, renomear, editar, apagar, expandir keyword, duplicatas e import/export |
| Desempenho | CPU, memória privada, GPU, tempo de abertura, captura contínua e janela minimizada |
| Regressão geral | Win+V, instância única, seleção/ordem, arrastar/soltar, diálogos nativos e suspensão/restauração |

## 9. Critérios de engenharia para qualquer implementação futura

- Ler este documento e `docs/AUDITORIA_TECNICA_E_HISTORICO_2026-11-30.md` antes de modificar os módulos envolvidos.
- Conferir `git status` e preservar todas as alterações locais e não rastreadas.
- Não fazer reset/clean/checkout, commit, push ou publicação sem solicitação explícita.
- Fazer mudanças pequenas, localizadas e cobertas por testes.
- Não executar `cargo fmt` global sem necessidade; respeitar a preferência por formatação localizada.
- Não aumentar o payload de cada item da lista para resolver busca longa.
- Não armazenar texto indexado em claro fora do SQLCipher.
- Não enfraquecer os marcadores de conteúdo sensível, a proteção DPAPI ou o modo offline.
- Não alterar a arquitetura validada de suspensão da UI e diálogos nativos sem testes de regressão específicos.
- Registrar resultados reais, separando testes automatizados, testes manuais do usuário e hipóteses ainda não verificadas.

## 10. Fontes externas

Fontes oficiais consultadas em 11/12/2026:

1. Raycast Clipboard History: https://manual.raycast.com/clipboard-history
2. Raycast Windows changelog: https://www.raycast.com/changelog/windows
3. Raycast Windows v0.63 (QR Code): https://www.raycast.com/changelog/windows/0-63
4. Ditto Clipboard Manager: https://ditto-cp.sourceforge.io/
5. CopyQ documentação: https://copyq.readthedocs.io/en/latest/
6. CopyQ Tabs and Items: https://copyq.readthedocs.io/en/latest/tabs-and-items.html
7. CopyQ Commands and Extensibility: https://copyq.readthedocs.io/en/latest/writing-commands-and-adding-functionality.html
8. CopyQ Security: https://copyq.readthedocs.io/en/latest/security.html
9. ClipboardFusion Features: https://www.clipboardfusion.com/features
10. ClipboardFusion Triggers: https://www.clipboardfusion.com/Features/Triggers/
11. ClipboardFusion Help: https://www.clipboardfusion.com/Help/
12. ClipClip Features: https://www.clipclip.com/features

---

**Resultado da auditoria original:** comparação, achados e roteiro registrados. **Atualização de 12/12/2026:** primeira melhoria P0 de busca integral implementada e testada; a publicação dos formatos ricos HTML/RTF e as fases P1/P2 continuam pendentes. A implementação está local e não foi publicada nesta rodada.
