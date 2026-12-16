use std::{
    collections::hash_map::DefaultHasher,
    env, fs,
    hash::{Hash, Hasher},
    io::{self, Read},
    path::{Path, PathBuf},
};

/// Um `rerun-if-changed` explicito desliga o watch do pacote inteiro, entao
/// tudo que entra no binario precisa ser declarado a mao. Sem o dist aqui,
/// mudar o frontend nao recompilava o crate e o release embutia o index.html
/// velho (o `tauri build` parecia ter atualizado, mas nao tinha).
fn watch(p: &str) {
    println!("cargo:rerun-if-changed={p}");
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let path = e.path();
            if path.is_dir() {
                watch(&path.to_string_lossy());
            } else {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
}

fn main() {
    // O Rust em `src/` já é rastreado diretamente pelo Cargo. Observá-lo no
    // build script fazia qualquer edição Rust reexecutar também o SQLCipher.
    for p in ["../dist", "capabilities", "icons"] {
        watch(p);
    }
    println!("cargo:rerun-if-changed=tauri.conf.json");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let mut attrs = tauri_build::Attributes::new();
    // Build de release pede elevação (UAC), como um app que precisa colar em
    // janelas elevadas. Debug fica comoInvoker para não atrapalhar o dev.
    if matches!(
        std::env::var("PROFILE").as_deref(),
        Ok("release" | "fast-release")
    ) {
        attrs = attrs.windows_attributes(tauri_build::WindowsAttributes::new().app_manifest(
            r#"<?xml version="1.0" encoding="utf-8"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*" />
    </dependentAssembly>
  </dependency>
</assembly>"#,
        ));
    }
    build_sqlcipher();
    tauri_build::try_build(attrs).expect("failed to run tauri-build");
}

/// Compila o SQLCipher (amalgamação) + libtomcrypt e linka estaticamente como
/// `sqlite3`. É isso que dá o banco cifrado sem OpenSSL nem Perl no build.
fn build_sqlcipher() {
    let dir = sqlcipher_src::source_dir();
    let ltc_include = dir.join(sqlcipher_src::LIBTOMCRYPT_INCLUDE_DIR);
    // O cc-rs normalmente emite esses watches durante compile(). Precisamos
    // mantê-los também quando reutilizamos as bibliotecas já compiladas.
    watch(&dir.to_string_lossy());
    watch_cc_environment();

    // 1) libtomcrypt: cada arquivo é uma unidade de compilação própria.
    let mut ltc = cc::Build::new();
    ltc.include(&ltc_include)
        .define("LTC_SOURCE", None)
        .define("LTC_NO_PROTOTYPES", None)
        .warnings(false)
        .files(
            sqlcipher_src::LIBTOMCRYPT_SOURCES
                .iter()
                .map(|s| dir.join(s)),
        );
    // 2) Amalgamação do SQLCipher apontando para o provider libtomcrypt.
    let mut sql = cc::Build::new();
    sql.file(dir.join(sqlcipher_src::SOURCE_FILE))
        .include(dir)
        .include(&ltc_include)
        .define("SQLITE_HAS_CODEC", "1")
        .define("SQLCIPHER_CRYPTO_LIBTOMCRYPT", "1")
        .define("SQLITE_EXTRA_INIT", "sqlcipher_extra_init")
        .define("SQLITE_EXTRA_INIT_MUTEXED", "sqlcipher_extra_init")
        .define("SQLITE_EXTRA_SHUTDOWN", "sqlcipher_extra_shutdown")
        .define("SQLITE_TEMP_STORE", "2")
        .define("SQLITE_THREADSAFE", "1")
        .define("SQLITE_ENABLE_FTS5", None)
        .define("SQLITE_ENABLE_STAT4", None)
        .define("SQLITE_ENABLE_RTREE", None)
        .define("SQLITE_ENABLE_COLUMN_METADATA", None)
        .define("SQLITE_USE_URI", None)
        .define("HAVE_USLEEP", "1")
        .warnings(false);

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let target = env::var("TARGET").unwrap_or_default();
    let fingerprint = sqlcipher_fingerprint(&dir, &ltc, &sql)
        .expect("failed to fingerprint SQLCipher sources and compiler settings");
    let stamp = out_dir.join("rayclip-sqlcipher-build.fingerprint");
    let cached_fingerprint = fs::read_to_string(&stamp).ok();

    if cached_fingerprint.as_deref() == Some(fingerprint.as_str())
        && sqlcipher_artifacts_exist(&out_dir, &target)
    {
        // A pasta OUT_DIR pertence a este pacote/perfil/target. O fingerprint
        // cobre todos os fontes/headers, build.rs, Cargo.lock, compilador e flags.
        emit_sqlcipher_link_metadata(&out_dir);
        println!("cargo:warning=Reutilizando SQLCipher/libtomcrypt compilados");
        return;
    }

    ltc.compile("tomcrypt");
    sql.compile("sqlite3");

    fs::write(stamp, fingerprint).expect("failed to save SQLCipher build fingerprint");
}

fn watch_cc_environment() {
    let target = env::var("TARGET").unwrap_or_default();
    let underscored_target = target.replace('-', "_");
    for key in [
        "CC_FORCE_DISABLE",
        "CC_PREFER_CLANG_CL_OVER_MSVC",
        "CC",
        "CRATE_CC_NO_DEFAULTS",
        "CFLAGS",
        "CC_ENABLE_DEBUG_OUTPUT",
        "AR",
        "ARFLAGS",
        "LIB",
        "PATH",
    ] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    for prefix in ["CC", "CFLAGS", "AR", "ARFLAGS"] {
        println!("cargo:rerun-if-env-changed={prefix}_{target}");
        println!("cargo:rerun-if-env-changed={prefix}_{underscored_target}");
    }
}

fn sqlcipher_fingerprint(
    source_dir: &Path,
    ltc: &cc::Build,
    sql: &cc::Build,
) -> io::Result<String> {
    let mut hasher = DefaultHasher::new();
    "rayclip-sqlcipher-build-v2".hash(&mut hasher);
    for key in [
        "TARGET",
        "HOST",
        "PROFILE",
        "OPT_LEVEL",
        "DEBUG",
        "LIB",
        "PATH",
        "CC_FORCE_DISABLE",
        "CC_PREFER_CLANG_CL_OVER_MSVC",
        "CC",
        "CRATE_CC_NO_DEFAULTS",
        "CFLAGS",
        "CC_ENABLE_DEBUG_OUTPUT",
        "AR",
        "ARFLAGS",
        "CARGO_CFG_TARGET_ENV",
    ] {
        key.hash(&mut hasher);
        env::var_os(key).hash(&mut hasher);
    }

    let target = env::var("TARGET").unwrap_or_default();
    let underscored_target = target.replace('-', "_");
    for prefix in ["CC", "CFLAGS", "AR", "ARFLAGS"] {
        for key in [format!("{prefix}_{target}"), format!("{prefix}_{underscored_target}")] {
            key.hash(&mut hasher);
            env::var_os(&key).hash(&mut hasher);
        }
    }

    // Mudanças no build script/manifesto/lockfile invalidam a cache mesmo
    // quando o caminho do compilador continua igual.
    for path in [Path::new("build.rs"), Path::new("Cargo.toml"), Path::new("Cargo.lock")] {
        hash_file(path, &mut hasher)?;
    }
    hash_directory(source_dir, &mut hasher)?;
    hash_compiler(&ltc.get_compiler(), &mut hasher)?;
    hash_compiler(&sql.get_compiler(), &mut hasher)?;

    Ok(format!("{:016x}", hasher.finish()))
}

fn hash_directory(path: &Path, hasher: &mut DefaultHasher) -> io::Result<()> {
    let mut entries = fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            hash_directory(&path, hasher)?;
        } else if path.is_file() {
            hash_file(&path, hasher)?;
        }
    }
    Ok(())
}

fn hash_file(path: &Path, hasher: &mut DefaultHasher) -> io::Result<()> {
    path.to_string_lossy().hash(hasher);
    let mut file = fs::File::open(path)?;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.write(&buffer[..read]);
    }
    Ok(())
}

fn hash_compiler(tool: &cc::Tool, hasher: &mut DefaultHasher) -> io::Result<()> {
    let path = tool.path();
    path.as_os_str().hash(hasher);
    for arg in tool.args() {
        arg.hash(hasher);
    }
    if let Ok(metadata) = fs::metadata(path) {
        metadata.len().hash(hasher);
        metadata.modified().ok().hash(hasher);
    }
    Ok(())
}

fn sqlcipher_artifacts_exist(out_dir: &Path, target: &str) -> bool {
    if target.contains("msvc") {
        out_dir.join("sqlite3.lib").is_file() && out_dir.join("tomcrypt.lib").is_file()
    } else {
        out_dir.join("libsqlite3.a").is_file() && out_dir.join("libtomcrypt.a").is_file()
    }
}

fn emit_sqlcipher_link_metadata(out_dir: &Path) {
    if let Some(library_paths) = env::var_os("LIB") {
        for path in env::split_paths(&library_paths) {
            println!("cargo:rustc-link-search=native={}", path.display());
        }
    }
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=tomcrypt");
    println!("cargo:rustc-link-lib=static=sqlite3");
}
