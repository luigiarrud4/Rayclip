#![windows_subsystem = "windows"]

/// O executável debug usa `devUrl` (http://localhost:1420), não o frontend
/// empacotado. Quando iniciado diretamente pelo Explorer, fora de `tauri dev`,
/// o Vite não está rodando e o WebView mostra `ERR_CONNECTION_REFUSED`.
/// Espera o Vite terminar de subir e intercepta a ausência dele antes de abrir
/// a janela. Assim o WebView nunca chega a mostrar ERR_CONNECTION_REFUSED por
/// causa de uma inicialização mais lenta ou de um executável debug aberto à mão.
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

    let title: Vec<u16> = "Rayclip — servidor de desenvolvimento ausente\0"
        .encode_utf16()
        .collect();
    let message: Vec<u16> = concat!(
        "O Rayclip de desenvolvimento depende do servidor Vite em http://127.0.0.1:1420, ",
        "mas não está entregando a interface corretamente.\n\n",
        "Para abrir corretamente:\n",
        "1. Abra a pasta do projeto Rayclip.\n",
        "2. Execute: npm run app:dev\n\n",
        "Não abra target\\debug\\rayclip.exe diretamente.\n",
        "Para usar sem servidor local, compile e abra a versão de release (tauri build)."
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
