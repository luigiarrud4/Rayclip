# Build rápido do Rayclip

O perfil oficial `[profile.release]` continua preservado para gerar a versão final:

- `lto = true`
- `codegen-units = 1`
- `opt-level = "s"`
- `strip = true`

Para testes locais, existe o perfil separado `[profile.fast-release]`, que herda o
release e desativa LTO, usa 16 unidades de geração de código, `opt-level = 2` e
compilação incremental. O `build.rs` mantém o manifesto de elevação também nesse
perfil, para que o executável de teste continue solicitando administrador.

## Como compilar

Na raiz do repositório:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build-fast.ps1
```

O executável de teste fica em `src-tauri\target\fast-release\rayclip.exe`.
O script usa sccache quando disponível, com cache local de até 5 GB em
`%LOCALAPPDATA%\RayclipBuildCache\sccache`. Se sccache não estiver instalado,
o perfil rápido ainda compila normalmente, sem cache.

## Por que sccache

O `build.rs` compila SQLCipher e libtomcrypt por meio de `cc-rs`. A pasta `src/`
do crate Rust não precisa ser observada pelo build script: o próprio Cargo já
acompanha os fontes Rust. Antes, essa observação extra fazia cada edição Rust
reexecutar o build script e chamar novamente o compilador C.

Agora, o build script guarda um fingerprint em `OUT_DIR` que cobre fontes e
headers do SQLCipher, `Cargo.toml`, `Cargo.lock`, compilador, target e flags. Se
o frontend mudar e o Tauri precisar reexecutar o build script, os arquivos
nativos são reutilizados quando o fingerprint e as bibliotecas estáticas
continuam válidos. Alterações reais nos fontes C, headers, compilador ou flags
invalidam essa reutilização e recompilam as bibliotecas.

O `cc-rs` não mantém sozinho um cache incremental dos objetos C; sccache também
atua como segunda camada de cache para as chamadas do compilador. O wrapper pode
reutilizar crates Rust compatíveis, respeitando as limitações de cache de crates
incrementais e tipos que fazem linkagem de sistema.

O script define `SCCACHE_ALLOW_INCREMENTAL=1`: nesse modo, os crates Rust que
usam compilação incremental podem não ser armazenados no cache, mas as chamadas
de compilador C continuam elegíveis. O cache é apenas uma otimização local; não
é necessário para compilar ou executar o Rayclip.

## Relatórios

O Cargo gera o relatório de tempos em
`src-tauri\target\cargo-timings\cargo-timing.html`. O script também mostra as
estatísticas do sccache ao terminar.

## Medições iniciais (16/12/2026)

| Cenário | Tempo |
| --- | ---: |
| Primeira compilação do perfil `fast-release` | 3 min 03 s |
| Rebuild após alteração de timestamp em um fonte Rust (forçando o build script) | 27,87 s |
| Rebuild após `npm run build` atualizar `dist` e disparar o build script | 14,69 s |
| Build sem alterações | 1,41 s |
| Frontend/dist alterado, SQLCipher reutilizado | 7,93 s |
| Fonte Rust alterado, sem reexecutar o build script | 3,30 s |
| Build final após ajustes no cache nativo | 15,28 s |

O sccache registrou 816 hits C/C++, 100% de acerto nas chamadas elegíveis e zero
erros. O cache ocupava 372 MiB. A primeira compilação continua sendo o custo de
compilar todas as dependências daquele perfil; as medições seguintes mostram o
ganho nas recompilações. Os tempos variam conforme o que foi alterado e não são
uma comparação perfeitamente controlada com o perfil oficial `release`.

O relatório da primeira compilação fria (`cargo-timing-20261216T175341487Z-*.html`)
mostrou os maiores itens: `windows v0.62.2` levou 84,6 s, o build script do
Rayclip 69,8 s, a biblioteca Rust do Rayclip 45,2 s e `windows v0.52.0` 36,5 s.
Esses tempos se sobrepõem por causa do paralelismo (pico de 22 unidades); não
devem ser somados. A árvore de features confirmou que `default` de `windows`
também é solicitado por Tauri/tao/wry, então desligá-lo apenas na dependência
direta do Rayclip não eliminaria essas features.

## Validação

- `npm run build`: sucesso.
- `npm test`: 10/10 testes passaram.
- `cargo test --lib --profile fast-release`: 131/131 testes passaram.
- Executável `fast-release` iniciado; processo permaneceu responsivo e criou o
  ícone da bandeja. O comportamento normal de inicialização mantém a janela
  principal oculta até a ativação pelo atalho ou pela bandeja.

O perfil `release` não é alterado pelo script e deve continuar sendo usado para
builds finais e publicação.
