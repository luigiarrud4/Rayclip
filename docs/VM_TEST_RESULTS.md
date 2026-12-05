# Rayclip 0.1.74 — validação em VM Windows 11

**Data da rodada:** 2026-12-04  
**VM:** `C:\Users\Lugia\Documents\Virtual Machines\Windows 11 x64\Windows 11 x64.vmx`  
**Conta convidada:** `gpt`  
**Ferramenta:** VMware Workstation `vmrun.exe` + VMware Tools

> Este relatório separa resultados observados de etapas pendentes. A cópia dos
> arquivos e a extração do projeto foram verificadas dentro do convidado. A
> instalação e a execução funcional do Rayclip ainda **não** foram comprovadas;
> não tratar um processo `setup.exe` ou um código de saída como prova de sucesso.

## Estado resumido

| Etapa | Estado | Evidência / observação |
|---|---|---|
| VM ligada | APROVADO | `vmrun -T ws list` lista a VM indicada |
| VMware Tools | APROVADO | `checkToolsState` retornou `running` |
| Autenticação no convidado | APROVADO | `listProcessesInGuest` retornou 155 processos na rodada de 01:38; usuário `gpt` aparece na sessão interativa |
| Pacote do projeto transferido | APROVADO | `fileExistsInGuest` confirmou `C:\Users\gpt\Desktop\Rayclip-VM-test.zip` |
| Projeto extraído | APROVADO | `listDirectoryInGuest C:\Users\gpt\Rayclip` mostrou 24 entradas, incluindo `package.json`, `src`, `src-tauri`, `tests`, `docs` e `_ref` |
| Instalador 0.1.74 transferido | APROVADO | `fileExistsInGuest` confirmou `C:\Users\gpt\Desktop\Rayclip_0.1.74_x64-setup.exe` |
| Dependências de build no convidado | NÃO EXECUTADO | Ainda não foi possível verificar/instalar toolchain dentro da VM |
| Instalação NSIS silenciosa | NÃO COMPROVADO | Uma tentativa anterior com `/S` foi iniciada; não há evidência suficiente de instalação concluída |
| Rayclip abre e funciona | NÃO EXECUTADO | Nenhuma captura válida da janela do app nem teste funcional confirmado |
| Regressões funcionais da VM | NÃO EXECUTADO | Ver matriz abaixo |

## Artefatos e integridade no host

| Artefato | Caminho | Tamanho | SHA-256 |
|---|---|---:|---|
| Pacote de projeto enviado | `C:\Users\Lugia\Downloads\Rayclip-VM-test.zip` | 8.213.798 bytes | `BDC3D919FA096BA096E23BDDE88E3261AFD5B8814987A84CDD5EF40CA9EA7385` |
| Instalador NSIS v0.1.74 | `src-tauri\target\release\bundle\nsis\Rayclip_0.1.74_x64-setup.exe` | 5.809.852 bytes | `C6BA9EDAD7E2216AEECBC92A49EB3DA0E0E2E85BF045E79E28DE9BA43EC735AC` |
| Executável release v0.1.74 | `src-tauri\target\release\rayclip.exe` | 12.347.904 bytes | coletar hash nesta rodada |

O arquivo ZIP foi criado a partir de `/rayclip`, excluindo `.git`, `node_modules`,
`src-tauri/target`, `dist` e logs de build. A listagem interna contém 24 itens de
primeiro nível e inclui os fontes e scripts de teste. A cópia de retorno do ZIP
para comparação byte a byte ainda não foi concluída; portanto, a integridade no
convidado está comprovada por existência e extração/listagem, não por hash
recalculado no convidado.

## Configuração do aplicativo relevante para os testes

Fonte: `src-tauri/tauri.conf.json` e `package.json` do projeto.

- Versão declarada: `0.1.74` em ambos os arquivos.
- Tauri 2; frontend React 19 + Vite 8.
- Bundle alvo: NSIS.
- Instalação configurada como `perMachine`.
- Janela principal: 900×570, redimensionável, mínimo 520×340, sem decorações,
  transparente, oculta inicialmente e sempre no topo.
- WebView2 configurado com `embedBootstrapper` silencioso.

O modo `perMachine` pode exigir elevação. Não foi observado nem comprovado um
diálogo UAC nesta rodada; não atribuir a falha a uma janela inexistente e não
desativar o UAC para contornar o problema.

## Testes executados no host (não substituem os testes da VM)

| Comando | Resultado | Evidência |
|---|---|---|
| `npm run build` | APROVADO | `tsc --noEmit` e Vite 8.3.8 concluíram com exit code 0; 45 módulos transformados |
| `cargo test --lib` | APROVADO | 105 testes passaram, 0 falharam, 0 ignorados; compilação de teste terminou em 54,73 s |

## Matriz de testes no convidado

Todos os itens abaixo permanecem **NÃO EXECUTADOS** até que haja evidência
observável do comportamento real do aplicativo:

| Área | Verificação exigida | Estado |
|---|---|---|
| UAC / privilégios | Identificar nível de integridade do processo; confirmar comportamento de elevação e tarefa `RayclipElevated` | NÃO EXECUTADO |
| Instalação silenciosa | Executar NSIS `/S`; verificar arquivos instalados, registro, atalhos e logs; confirmar ausência de prompts | NÃO COMPROVADO |
| Desinstalação | Executar desinstalador; verificar remoção dos binários e limpeza/restauração de associações/atalhos | NÃO EXECUTADO |
| Inicialização automática | Verificar entradas Run/tarefa agendada e comportamento após logon | NÃO EXECUTADO |
| Persistência | Alterar configurações, fechar/abrir, reiniciar e comparar valores | NÃO EXECUTADO |
| Atalhos globais / Win+V | Testar captura e devolução do atalho ao desinstalar | NÃO EXECUTADO |
| DPI / redimensionamento | Medir 100/125/150%, redimensionar e maximizar/restaurar | NÃO EXECUTADO |
| Moldura / transparência | Conferir ausência de faixa nativa, transparência real e degradação com efeitos do Windows desligados | NÃO EXECUTADO |
| Clipboard | Copiar/colar texto, imagens e arquivos; validar conteúdo e bytes | NÃO EXECUTADO |
| Arrasto de arquivos | Arrastar arquivos de tamanhos e tipos variados; comparar SHA-256 do destino e responsividade | NÃO EXECUTADO |
| Reinicialização | Reiniciar o convidado e validar autostart, estado, atalhos e logs | NÃO EXECUTADO |

## Bloqueio atual e próximo passo técnico

O acesso autenticado funcionou em pelo menos uma chamada recente de
`listProcessesInGuest` e `checkToolsState`. Em seguida, novas chamadas que
tentavam executar scripts/programas no convidado e copiar arquivos de volta
foram recusadas pelo executor de comandos antes de retornar uma resposta do
`vmrun`. Consultas ao estado da VM no host continuam funcionando. Isso é uma
limitação do canal de execução atual, não evidência de senha incorreta, UAC ou
falha do Rayclip.

Retomar por uma chamada autenticada simples de `vmrun` e obter saída de
`whoami /all`, versão do Windows, versões Node/Rust/MSVC/SDK e inventário do
instalador. Só então instalar dependências faltantes, executar `/S`, verificar
o aplicativo visualmente e preencher a matriz com evidências. Não apagar dados
do perfil convidado nem restaurar snapshots sem autorização.

## Histórico de evidências

- `vmrun -T ws list`: uma VM ativa, a Windows 11 x64 indicada acima.
- `vmrun -T ws checkToolsState`: `running`.
- `vmrun -T ws listProcessesInGuest`: 155 processos na coleta de 01:38; sessão
  `DESKTOP-OIUN8JU\gpt` presente; `setup.exe` e `winget.exe` apareciam nesse
  instante, sem linha de comando suficiente para atribuir função ou concluir
  instalação.
- `vmrun -T ws listDirectoryInGuest C:\Users\gpt\Rayclip`: 24 entradas do
  pacote extraído.
- Consulta posterior de processos filtrada por nome encontrou `winget.exe`
  (PID 592) e dois `cmd.exe` (PIDs 9944 e 3096), sem processo identificado como
  Rayclip. Isso não permite concluir o estado de instalação nem encerrar com
  segurança esses processos sem conhecer suas linhas de comando.
- Captura anterior `vm-after-install-attempt.png` (4.727 bytes) foi preta e não
  serve como evidência visual do Rayclip.
- A VM não tem snapshot de teste: `listSnapshots` retornou `Total snapshots: 0`.
- `npm run build`: `tsc --noEmit` e Vite concluídos com exit code 0; Vite
  transformou 45 módulos.
- `cargo test --lib`: `105 passed; 0 failed; 0 ignored`.

