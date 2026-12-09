#![windows_subsystem = "windows"]

/// O executável debug usa `devUrl` (Vite) para hot reload. Espera o servidor
/// entregar o frontend correto antes de abrir o WebView. Se o debug for aberto
/// diretamente, fora de `tauri dev`, encaminha para a Release independente
/// quando ela existir, em vez de expor `ERR_CONNECTION_REFUSED` ao usuário.
#[cfg(all(debug_assertions, windows))]
fn ensure_dev_server() -> bool {
    use std::{
        io::{Read, Write},
        net::{SocketAddr, TcpStream},
        time::Duration,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK};

    let address = SocketAddr::from(([127, 0, 0, 1], 1420));
    // `tauri dev` pode levar alguns segundos para iniciar o Vite. Uma única
    // tentativa TCP aceitava qualquer processo na porta, mesmo antes de ele
    // conseguir entregar o HTML; o WebView então abria numa página recusada.
    // Confirma uma resposta HTTP 200 com a estrutura do frontend do Rayclip.
    fn vite_pronto(address: &SocketAddr) -> bool {
        let Ok(mut stream) = TcpStream::connect_timeout(address, Duration::from_millis(350)) else {
            return false;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(700)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        if stream
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1:1420\r\nConnection: close\r\n\r\n")
            .is_err()
        {
            return false;
        }

        let mut response = Vec::with_capacity(4096);
        let mut chunk = [0_u8; 1024];
        while response.len() < 16 * 1024 {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    response.extend_from_slice(&chunk[..n]);
                    let body = response
                        .windows(4)
                        .position(|window| window == b"\r\n\r\n")
                        .map(|i| &response[i + 4..]);
                    if let Some(body) = body {
                        if body.windows(9).any(|w| w == b"id=\"root\"")
                            && body.windows(13).any(|w| w == b"/src/main.tsx")
                        {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }

        let Ok(response) = std::str::from_utf8(&response) else {
            return false;
        };
        response.starts_with("HTTP/1.1 200 ")
            && response.contains("id=\"root\"")
            && response.contains("/src/main.tsx")
    }

    // O primeiro start do Vite e o plugin React podem demorar em máquinas
    // ocupadas. Só abrimos o WebView depois que o HTML correto estiver pronto.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
        if vite_pronto(&address) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    // Abrir `target/debug/rayclip.exe` pelo Explorer é um caminho comum durante
    // testes. Não deixe esse executável mostrar uma página localhost recusada:
    // se a Release independente já existe, encaminhe a abertura para ela.
    // O fluxo `tauri dev` continua usando Vite/hot reload normalmente.
    if let Ok(debug_exe) = std::env::current_exe() {
        if let Some(target_dir) = debug_exe.parent().and_then(|p| p.parent()) {
            let release_exe = target_dir.join("release").join("rayclip.exe");
            if release_exe.is_file() {
                let args: Vec<_> = std::env::args_os().skip(1).collect();
                if std::process::Command::new(&release_exe)
                    .args(args)
                    .spawn()
                    .is_ok()
                {
                    return false;
                }
            }
        }
    }

    let title: Vec<u16> = "Rayclip — abra a versão independente\0"
        .encode_utf16()
        .collect();
    let message: Vec<u16> = concat!(
        "Este executável de desenvolvimento não contém a interface: ela é servida pelo Vite.\n\n",
        "Não foi encontrada uma versão independente compilada para abrir automaticamente.\n",
        "Para uso normal, execute npm start na pasta do projeto ou instale o Rayclip.\n",
        "A versão Release inclui a interface e não precisa de servidor local, Node.js ou Vite.\n\n",
        "Para desenvolver com hot reload, execute npm run app:agent."
    )
    .encode_utf16()
    .chain(std::iter::once(0))
    .collect();

    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
    false
}

fn main() {
    // Os diálogos são executados numa instância auxiliar do mesmo binário.
    // Ela não deve inicializar Tauri, WebView2, banco nem single-instance.
    if rayclip_lib::run_dialog_helper() {
        return;
    }

    #[cfg(all(debug_assertions, windows))]
    if !ensure_dev_server() {
        return;
    }

    rayclip_lib::run()
}
