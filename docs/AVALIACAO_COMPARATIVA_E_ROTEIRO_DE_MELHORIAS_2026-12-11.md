# Rayclip — avaliação comparativa, auditoria do código e roteiro de melhorias

**Data:** 11/12/2026  
**Versão identificada no workspace:** `0.1.78` (`package.json` e `src-tauri/Cargo.toml`)  
**Workspace:** `C:\Users\Lugia\Projects\rayclip` (`/rayclip`)  
**Escopo:** registrar a avaliação comparativa anterior, verificar no código os pontos citados como oportunidades e propor um roteiro técnico sem alterar o comportamento do aplicativo nesta rodada.

> Este documento é uma auditoria de estado do código, não uma declaração de que os recursos propostos já foram implementados. As referências a arquivos e linhas são pontos de partida; as linhas podem mudar em futuras alterações.

## 1. Resumo executivo

O Rayclip é um gerenciador de histórico de clipboard para Windows construído com Tauri 2, React/TypeScript e Rust. A arquitetura atual já contém decisões técnicas maduras: persistência com SQLCipher, chave protegida por DPAPI, captura nativa, OCR WinRT em memória, filas limitadas, busca/paginação no backend, lista virtualizada e integração profunda com Win32.

**Conclusão:** a base não precisa ser reescrita. A evolução deve priorizar a fidelidade dos formatos de clipboard, a cobertura da busca em conteúdos longos, a organização dos itens e recursos complementares como QR Code e snippets. Sincronização deve permanecer opcional e condicionada a um desenho de segurança próprio.

### Prioridades propostas

| Prioridade | Área | Situação confirmada | Direção |
|---|---|---|---|
| P0 | Formatos ricos | HTML/RTF são capturados e persistidos, mas a colagem textual publica apenas Unicode text | Implementar publicação segura de HTML/RTF e seleção de formato |
| P0 | Busca longa | O conteúdo enviado à busca é truncado a 4 KiB por campo | Pesquisar o conteúdo integral no backend sem aumentar o payload da lista |
| P1 | Coleções e tags | Não há entidades/relacionamentos correspondentes no modelo e schema atuais | Criar organização persistente sem mudar o histórico padrão |
| P1 | QR Code | Não foi encontrada implementação de decodificação QR | Adicionar ação explícita para extrair texto/URL de imagem |
| P1 | Snippets | Não há entidade/fluxo de snippets no modelo atual | Permitir salvar entradas como snippets reutilizáveis |
| P1 | Privacidade por aplicativo | Já há proteção de conteúdo sensível e lista de gerenciadores de senha | Evoluir para lista configurável de aplicativos excluídos |
| P2 | Busca e indexação | Busca em memória com cache, sem índice textual persistente identificado | Avaliar FTS/indexação incremental somente após benchmark |
| P2 | Sincronização | Não encontrada | Considerar apenas como recurso opcional, E2E e sem enfraquecer o modo local |

## 2. Estado do workspace e limites desta auditoria

No início da inspeção, `git status --short` apresentou alterações preexistentes que foram preservadas:

```text
 M docs/AUDITORIA_TECNICA_E_HISTORICO_2026-11-30.md
 M src-tauri/src/lib.rs
 M src-tauri/src/sysinteg.rs
 M src-tauri/src/youtube.rs
?? .work/
?? home=C#/
```

Não executar `reset`, `clean`, checkout, commit ou descarte dessas alterações. Esta rodada deve adicionar somente este documento. Os diretórios/arquivos não rastreados `.work/` e `home=C#/` também devem permanecer intocados.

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

**Achado confirmado.**

Arquivos e pontos relevantes:
- `src-tauri/src/capture.rs:10-18`: `Captured::Text` transporta `text`, `html` e `rtf`.
- `src-tauri/src/capture.rs:231-267`: a captura lê `CF_UNICODETEXT`, o formato HTML e o formato registrado `Rich Text Format`, respeitando limites de tamanho.
- `src-tauri/src/capture.rs:637-673`: a entrada mantém `html` e `rtf`.
- `src-tauri/src/store.rs:60-64` e `79-130`: `Entry` e a tabela `entries` persistem HTML/RTF como texto.
- `src-tauri/src/capture.rs:803-839`: `write_entry` escreve `CF_HDROP` para arquivos, publica imagens pelo módulo dedicado e, para texto, publica somente `formats::Unicode`. O próprio comentário explica que HTML/RTF foram deliberadamente omitidos para evitar conteúdo rico incompleto ou incompatível.
- `src-tauri/src/lib.rs:2639-2656`: `copy_entry_inner` chama `capture::write_entry`.

**Impacto:** colar uma entrada textual no Word, Outlook, editores HTML ou aplicativos que esperam `CF_HTML`/RTF pode resultar em texto sem formatação. O conteúdo original existe no banco, mas não é oferecido ao aplicativo de destino.

**Não fazer:** simplesmente voltar a anunciar os campos existentes sem validar sua codificação e estrutura. O formato HTML do Windows (CF_HTML) possui cabeçalho e offsets; não basta publicar uma string HTML arbitrária. O RTF deve preservar bytes/codificação de forma fiel; atualmente o caminho de captura converte o buffer RTF com `String::from_utf8_lossy` (`capture.rs:257-262`), o que merece revisão para não substituir bytes inválidos.

**Proposta técnica:**
1. Separar representação de texto Unicode, HTML e RTF no modelo de clipboard.
2. Preservar os bytes originais dos formatos ricos (preferencialmente BLOB/bytes, com migração compatível; avaliar também o legado já armazenado como TEXT).
3. Criar serializador CF_HTML que calcule corretamente `StartHTML`, `EndHTML`, `StartFragment` e `EndFragment` em bytes UTF-8, incluindo os marcadores de fragmento esperados.
4. Registrar/publicar o formato `Rich Text Format` usando bytes sem conversão lossily.
5. Implementar uma ação explícita **Paste as…** para escolher representação original, HTML, RTF ou texto puro; manter `Paste as Plain Text` atual.
6. Se um formato falhar, publicar fallback Unicode de forma previsível, sem deixar clipboard parcialmente preenchido.
7. Testar com Word, Outlook, WordPad/alternativa compatível, Chrome/Edge, Firefox, Discord, Notepad e editores de código.

**Critérios de aceite:** copiar texto com negrito, cores, links, listas e tabelas; colar mantendo aparência nos destinos suportados; colar como texto puro sem marcação; preservar caracteres acentuados, emoji e idiomas não latinos; validar RTF grande e HTML com Unicode; não quebrar imagens/arquivos nem a prevenção de recaptura das próprias cópias.

### 4.2 P0 — busca integral em textos e OCR longos

**Achado confirmado.**

Arquivos e pontos relevantes:
- `src-tauri/src/lib.rs:1141-1160`: `LIST_TEXT_MAX` é 4 KiB; o comentário diz que o restante é carregado sob demanda por `entry_text`.
- `src-tauri/src/lib.rs:1484-1521`: `entries_now` cria uma projeção leve e corta `text` e `ocr_text` em 4 KiB.
- `src-tauri/src/lib.rs:2509-2554`: `search_entries` projeta as entradas antes de chamar `search::filtrar`.
- `src-tauri/src/lib.rs:2576-2606`: `projeta_entry` também corta texto e OCR em `LIST_TEXT_MAX`.
- `src-tauri/src/search.rs:91-114`: `BUSCA_MAX` também é 4 KiB e `dobra_campo` corta o campo antes de normalizar.
- `src-tauri/src/search.rs:116-141`: os campos normalizados e o OCR são montados a partir da entrada já projetada.
- `src-tauri/src/search.rs:144-179`: cache em memória dos campos normalizados, com limpeza integral quando passa de 6.000 entradas.
- `src/components/DetailsPane.tsx:229-246`: ao selecionar imagem, a interface busca OCR completo sob demanda.
- `src-tauri/src/lib.rs:1705-1717`: OCR integral é salvo na entrada; a projeção da lista limita o IPC.

**Impacto:** uma palavra que aparece depois dos primeiros 4 KiB de um texto ou OCR pode não ser encontrada pela busca principal, mesmo que o conteúdo completo esteja armazenado e possa ser exibido no painel de detalhes. Isso é uma limitação funcional concreta, não apenas um limite visual.

**Importante:** não remover `LIST_TEXT_MAX` nem enviar textos integrais para todas as linhas da lista. O corte atual reduz serialização IPC e cópias de memória. A correção deve manter a projeção curta e fazer a pesquisa integral no backend.

**Proposta técnica em etapas:**
1. Criar uma API interna de busca que receba a consulta e percorra o conteúdo completo armazenado no `Store`, sem projetar/cortar o texto antes da comparação.
2. Separar claramente `EntrySummary` (payload leve para UI) de `SearchDocument`/conteúdo integral usado apenas no backend.
3. Normalizar consulta e conteúdo de forma consistente; avaliar normalização Unicode completa (NFD/combining marks) em vez da tabela manual limitada a Latin-1/Latin Extended-A em `search.rs:18-69`.
4. Preservar o ranking atual: correspondência exata/prefixo/palavra/meio, fixados e recência; OCR pode continuar em uma categoria de relevância inferior.
5. Medir o custo com histórico no limite configurado, textos grandes e OCR longo.
6. Só depois decidir se um índice persistente é necessário. Se for usado FTS5, confirmar que a build SQLCipher/SQLite do projeto inclui e habilita FTS5; não assumir isso. Qualquer índice deve permanecer dentro do banco cifrado ou ser reconstruível sem criar cópias em claro.
7. Adicionar testes com correspondência no byte/caractere após 4 KiB, texto com emoji/acentos, OCR longo, edição de conteúdo e invalidação do cache.

**Critérios de aceite:** a busca encontra termos no final do conteúdo integral; lista e IPC continuam limitados; não há regressão de ordenação, acentos, paginação ou latência; nenhum índice em texto puro é criado fora do SQLCipher.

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

**O que já existe:**
- `src-tauri/src/capture.rs:45-68`: lista de nomes de processos de gerenciadores de senhas ignorados.
- `src-tauri/src/capture.rs:70-99` (e continuação da função): leitura de marcadores de clipboard que indicam que o conteúdo não deve ser monitorado/incluído no histórico.
- `src-tauri/src/settings.rs:90-97` e `138-151`: `ignore_password_managers` ligado por padrão, `capture_sensitive` desligado por padrão.
- `src-tauri/src/lib.rs:4949-4954`: política de configuração é aplicada durante a captura.
- `src-tauri/src/settings.rs:102-107`: modo offline impede requisições de rede e hover preview é configurável.

**Lacuna:** não foi encontrada uma lista editável pelo usuário para excluir qualquer processo/aplicativo, equivalente à configuração de Disabled Applications do Raycast. A lista de gerenciadores de senhas é codificada no Rust.

**Proposta:** permitir adicionar/remover executáveis/processos em Configurações > Privacidade, com correspondência segura de nome/caminho e regras claras para processos filhos, navegadores e janelas privadas. Manter a política fail-closed para marcadores de conteúdo sensível: uma lista de exclusão customizada não deve substituir os marcadores fornecidos pelo produtor do clipboard.

**Critérios de aceite:** exclusão por processo validada, regra persistente, logs sem conteúdo copiado, mudança de configuração aplicada sem reinício quando seguro, e preferência `captureSensitive` explicitamente separada e com aviso de risco.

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

- Implementar formatos ricos de ponta a ponta, com preservação de bytes e fallback.
- Separar resumo de lista e documento integral de busca.
- Manter 4 KiB como limite de payload da lista, mas não como limite de conteúdo pesquisável.
- Adicionar testes de regressão e executar testes manuais em aplicativos Windows reais.

### Fase 2 — organização e privacidade (P1)

- Projetar migração SQLCipher para coleções e tags.
- Implementar regras configuráveis de exclusão por aplicativo.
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

**Resultado desta rodada:** auditoria e roteiro documentados. Nenhum código de produção foi alterado; este arquivo é o único arquivo novo intencional desta tarefa. As alterações preexistentes listadas na seção 2 foram preservadas.
