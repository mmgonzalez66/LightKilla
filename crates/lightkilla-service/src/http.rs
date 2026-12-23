//! Descargas de internet con WinHTTP, que viene con Windows: solo `https` y con topes de tamaño y de
//! tiempo.

use std::ffi::c_void;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use lightkilla_core::windows::wide;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_SECURE_FAILURE, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_FLAG_NUMBER64,
    WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
};
use windows_sys::core::{BOOL, w};

/// Lo más que se espera a saber adónde manda una dirección. Con los dos textos de una versión, cabe en los
/// 90 segundos que espera la app.
pub const REDIRECT_TIME: Duration = Duration::from_secs(15);
/// Lo más que se espera a un texto.
pub const TEXT_TIME: Duration = Duration::from_secs(35);
/// Lo más que se espera a un archivo.
pub const DOWNLOAD_TIME: Duration = Duration::from_secs(10 * 60);
/// Lo que se espera por operación: encontrar el servidor, conectar, mandar la petición y recibir cada
/// trozo.
const STEP: Duration = Duration::from_secs(30);

/// El servicio corre con la cuenta del sistema, que no tiene por qué ver el proxy que se pone el usuario.
const UNREACHABLE: &str = "Comprueba la conexión a internet y vuelve a intentarlo. Si usas un proxy, \
                           LightKilla puede no verlo: instala tú la versión nueva.";

/// Cuánto se espera como mucho.
#[derive(Clone, Copy)]
struct Limits {
    /// Por operación.
    step: Duration,
    /// Por todo junto.
    total: Duration,
}

/// Dónde está lo que se pide.
struct Address {
    host: String,
    port: u16,
    path: String,
    /// Falso solo en las pruebas, que usan un servidor de este mismo PC.
    secure: bool,
}

impl Address {
    /// Solo `https`. Las redirecciones las sigue WinHTTP, que de serie tampoco pasa de ahí a `http`.
    fn new(url: &str) -> Result<Self, String> {
        let (host, path) = url
            .strip_prefix("https://")
            .and_then(|rest| rest.split_once('/'))
            .ok_or_else(|| format!("LightKilla no descarga nada de «{url}»: solo usa https."))?;
        Ok(Self {
            host: host.into(),
            port: INTERNET_DEFAULT_HTTPS_PORT,
            path: format!("/{path}"),
            secure: true,
        })
    }
}

/// El contenido de `url`, o `None` si no existe (404). Más de `limit` bytes es un error.
pub fn text(url: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
    let limits = Limits {
        step: STEP,
        total: TEXT_TIME,
    };
    text_from(Address::new(url)?, limit, limits)
}

/// Adónde manda `url`, sin llegar a ir. `None` si no manda a ningún sitio o no se ha podido saber. Solo es
/// un error si GitHub pide que se le deje tranquilo.
pub fn redirect(url: &str) -> Result<Option<String>, String> {
    let limits = Limits {
        step: STEP,
        total: REDIRECT_TIME,
    };
    redirect_from(Address::new(url)?, limits)
}

/// Guarda el contenido de `url` en `to`. Más de `limit` bytes es un error, y con un error no queda
/// ningún archivo.
pub fn download(url: &str, to: &Path, limit: u64) -> Result<(), String> {
    let limits = Limits {
        step: STEP,
        total: DOWNLOAD_TIME,
    };
    download_from(Address::new(url)?, to, limit, limits)
}

fn text_from(address: Address, limit: usize, limits: Limits) -> Result<Option<Vec<u8>>, String> {
    within(limits.total, move || {
        let mut body = Vec::new();
        let found = fetch(&address, limits.step, limit as u64, &mut body)?;
        Ok(found.then_some(body))
    })
}

fn redirect_from(address: Address, limits: Limits) -> Result<Option<String>, String> {
    let answer = within(limits.total, move || {
        let response = Response::open(&address, limits.step, Ask::Redirect)?;
        Ok((response.status()?, response.location()))
    });
    match answer {
        Ok((300..=399, there)) => Ok(there),
        Ok((status @ (429 | 503), _)) => Err(refused(status)),
        _ => Ok(None),
    }
}

fn download_from(address: Address, to: &Path, limit: u64, limits: Limits) -> Result<(), String> {
    let mut file = File::create(to).map_err(|error| not_saved(&error))?;
    let downloaded = within(limits.total, move || {
        match fetch(&address, limits.step, limit, &mut file)? {
            true => Ok(()),
            false => Err(refused(404)),
        }
    });
    if downloaded.is_err() {
        // El fallo que importa es el de descargar, no el de limpiar.
        let _ = fs::remove_file(to);
    }
    downloaded
}

/// Hace `work` en otro hilo y lo espera como mucho `limit`: una operación de WinHTTP no se puede
/// cortar a medias. Si se pasa, el hilo se abandona y acaba cuando acabe el programa.
fn within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (done, wait) = mpsc::channel();
    thread::Builder::new()
        .spawn(move || done.send(work()))
        .map_err(|error| {
            format!("Windows no ha dejado empezar la descarga: {error}. Vuelve a intentarlo.")
        })?;
    wait.recv_timeout(limit)
        .unwrap_or_else(|_| Err(format!("GitHub ha tardado demasiado. {UNREACHABLE}")))
}

/// Escribe en `out` lo que haya en `address`. Falso si no existe (404).
fn fetch(
    address: &Address,
    step: Duration,
    limit: u64,
    out: &mut dyn Write,
) -> Result<bool, String> {
    let response = Response::open(address, step, Ask::Content)?;
    match response.status()? {
        200 => {}
        404 => return Ok(false),
        status => return Err(refused(status)),
    }
    let too_big =
        || "GitHub ha mandado algo demasiado grande. Vuelve a intentarlo más tarde.".into();
    let announced = response.length();
    if announced.is_some_and(|size| size > limit) {
        return Err(too_big());
    }
    let mut buffer = vec![0; 64 * 1024];
    let mut size = 0;
    loop {
        let read = response.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        if size > limit {
            return Err(too_big());
        }
        out.write_all(&buffer[..read])
            .map_err(|error| not_saved(&error))?;
    }
    // Si la conexión se corta antes de tiempo, WinHTTP lo da por terminado y no avisa.
    if announced.is_some_and(|announced| announced != size) {
        return Err(
            "La descarga se ha cortado. Comprueba la conexión a internet y vuelve a intentarlo."
                .into(),
        );
    }
    Ok(true)
}

fn refused(status: u32) -> String {
    format!(
        "GitHub no ha dado lo que se le pedía (respuesta {status}). Vuelve a intentarlo más tarde."
    )
}

fn not_saved(error: &std::io::Error) -> String {
    format!(
        "No se ha podido guardar la descarga: {error}. Comprueba que queda espacio en el disco y \
         vuelve a intentarlo."
    )
}

/// El código con el que ha fallado una función de WinHTTP.
struct Failure(u32);

impl From<Failure> for String {
    fn from(Failure(code): Failure) -> Self {
        let advice = match code {
            // El certificado no es de GitHub, o su fecha no cuadra con la del PC.
            ERROR_WINHTTP_SECURE_FAILURE => {
                "Comprueba la fecha y la hora del PC y, si tu red pide iniciar sesión en una página, \
                 hazlo. Después vuelve a intentarlo."
            }
            _ => UNREACHABLE,
        };
        format!("No se ha podido conectar con GitHub (error {code}). {advice}")
    }
}

/// Lo que ha devuelto una función de Windows recién llamada: si es falso, ha fallado.
fn check(done: BOOL) -> Result<(), Failure> {
    match done {
        // SAFETY: solo lee el código del último error de este hilo.
        0 => Err(Failure(unsafe { GetLastError() })),
        _ => Ok(()),
    }
}

/// Un manejador de WinHTTP, que se cierra al soltarlo.
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, Failure> {
        check(BOOL::from(!raw.is_null()))?;
        Ok(Self(raw))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: es válido, solo se cierra aquí y ya no lo usa ninguna llamada.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Qué se pide.
#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Content,
    /// Solo adónde manda.
    Redirect,
}

/// Una petición ya contestada. Al soltarla, los manejadores se cierran en este orden.
struct Response {
    request: Handle,
    _connection: Handle,
    _session: Handle,
}

impl Response {
    /// Hace la petición y espera a que lleguen las cabeceras.
    fn open(address: &Address, step: Duration, ask: Ask) -> Result<Self, Failure> {
        let agent = wide(concat!("LightKilla/", env!("CARGO_PKG_VERSION")));
        let (host, path) = (wide(&address.host), wide(&address.path));
        let step = step.as_millis() as i32;
        let flags = match address.secure {
            true => WINHTTP_FLAG_SECURE,
            false => 0,
        };
        // SAFETY: los textos acaban en cero y viven hasta el final, y cada manejador se comprueba
        // antes de usarlo.
        unsafe {
            let session = Handle::new(WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            ))?;
            check(WinHttpSetTimeouts(session.0, step, step, step, step))?;
            let connection =
                Handle::new(WinHttpConnect(session.0, host.as_ptr(), address.port, 0))?;
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                match ask {
                    Ask::Content => w!("GET"),
                    Ask::Redirect => w!("HEAD"),
                },
                path.as_ptr(),
                null(),
                null(),
                null(),
                flags,
            ))?;
            if ask == Ask::Redirect {
                let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
                check(WinHttpSetOption(
                    request.0,
                    WINHTTP_OPTION_REDIRECT_POLICY,
                    (&raw const never).cast(),
                    size_of_val(&never) as u32,
                ))?;
            }
            check(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
            check(WinHttpReceiveResponse(request.0, null_mut()))?;
            Ok(Self {
                request,
                _connection: connection,
                _session: session,
            })
        }
    }

    /// El código con el que ha contestado, como 200 o 404. Solo se puede pedir de 32 bits, y en ese
    /// hueco justo: en lo que sobre, WinHTTP deja basura.
    fn status(&self) -> Result<u32, Failure> {
        let mut status = 0u32;
        let mut size = size_of_val(&status) as u32;
        // SAFETY: la petición está contestada y `size` es el tamaño en bytes de `status`.
        check(unsafe {
            WinHttpQueryHeaders(
                self.request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &mut size,
                null_mut(),
            )
        })?;
        Ok(status)
    }

    /// Adónde manda, si lo dice y cabe.
    fn location(&self) -> Option<String> {
        let mut text = [0u16; 1024];
        let mut size = size_of_val(&text) as u32;
        // SAFETY: la petición está contestada y `size` es el tamaño en bytes de `text`.
        let found = check(unsafe {
            WinHttpQueryHeaders(
                self.request.0,
                WINHTTP_QUERY_LOCATION,
                null(),
                text.as_mut_ptr().cast(),
                &mut size,
                null_mut(),
            )
        });
        let text = text.get(..size as usize / 2)?;
        found.is_ok().then(|| String::from_utf16(text).ok())?
    }

    /// Los bytes que dice que ocupa el cuerpo, si lo dice.
    fn length(&self) -> Option<u64> {
        let mut length = 0u64;
        let mut size = size_of_val(&length) as u32;
        // SAFETY: la petición está contestada y `size` es el tamaño en bytes de `length`.
        let found = check(unsafe {
            WinHttpQueryHeaders(
                self.request.0,
                WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
                null(),
                (&raw mut length).cast(),
                &mut size,
                null_mut(),
            )
        });
        found.is_ok().then_some(length)
    }

    /// Pone en `buffer` lo siguiente del cuerpo y da cuánto es: 0 si no queda nada.
    fn read(&self, buffer: &mut [u8]) -> Result<usize, Failure> {
        let mut read = 0;
        // SAFETY: la petición está contestada y se da el tamaño de `buffer`.
        check(unsafe {
            WinHttpReadData(
                self.request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            )
        })?;
        Ok(read as usize)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{ErrorKind, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::thread;
    use std::time::Instant;

    use lightkilla_core::testing::Folder;

    use super::*;

    /// Bastante para lo que tiene que salir bien.
    const PATIENT: Limits = Limits {
        step: Duration::from_secs(20),
        total: Duration::from_secs(20),
    };
    const NOW: Duration = Duration::ZERO;
    /// Más de lo que esperan las pruebas.
    const NEVER: Duration = Duration::from_secs(60);

    fn local(port: u16) -> Address {
        Address {
            host: "127.0.0.1".into(),
            port,
            path: "/carpeta/archivo".into(),
            secure: false,
        }
    }

    /// Lee la petición y contesta con esos trozos, cada uno tras una pausa. Da la petición.
    fn attend(mut client: TcpStream, pause: Duration, pieces: &[impl AsRef<[u8]>]) -> String {
        let mut request = String::new();
        let mut byte = [0];
        while !request.ends_with("\r\n\r\n") && client.read_exact(&mut byte).is_ok() {
            request.push(byte[0].into());
        }
        for piece in pieces {
            thread::sleep(pause);
            // Puede que quien preguntaba ya se haya cansado.
            let _ = client.write_all(piece.as_ref());
        }
        request
    }

    /// Un servidor de este PC que contesta así a todas las peticiones.
    fn server(pause: Duration, pieces: Vec<Vec<u8>>) -> Address {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for client in listener.incoming() {
                let pieces = pieces.clone();
                thread::spawn(move || attend(client.unwrap(), pause, &pieces));
            }
        });
        local(port)
    }

    /// Esos trozos y, después, diez segundos sin mandar nada ni cortar.
    fn unfinished(pieces: &[Vec<u8>]) -> Vec<Vec<u8>> {
        [pieces, &vec![vec![]; 200]].concat()
    }

    fn says(answer: &str) -> Address {
        server(NOW, vec![answer.into()])
    }

    /// Las tres maneras de mandar un cuerpo.
    fn bodies(body: &str) -> [String; 3] {
        let size = body.len();
        [
            format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n{body}"),
            format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{body}"),
            format!(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{size:x}\r\n{body}\r\n0\r\n\r\n"
            ),
        ]
    }

    /// Lo pide como texto y como archivo: las dos cosas tienen que fallar igual, y sin dejar archivo.
    fn fails(test: &str, limits: Limits, address: impl Fn() -> Address) -> String {
        let error = text_from(address(), 5, limits).unwrap_err();
        let folder = Folder::new(test);
        let to = folder.0.join("archivo");
        assert_eq!(download_from(address(), &to, 5, limits), Err(error.clone()));
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0, "{error}");
        error
    }

    #[test]
    fn da_el_contenido() {
        let folder = Folder::new("http-contenido");
        let to = folder.0.join("archivo");
        for answer in bodies("hello") {
            let body = text_from(says(&answer), 5, PATIENT);
            assert_eq!(body, Ok(Some(b"hello".to_vec())), "{answer}");
            fs::write(&to, "algo de antes, y más largo").unwrap();
            assert_eq!(download_from(says(&answer), &to, 5, PATIENT), Ok(()));
            assert_eq!(fs::read(&to).unwrap(), b"hello", "{answer}");
        }
        let empty = text_from(says(&bodies("")[0]), 5, PATIENT);
        assert_eq!(empty, Ok(Some(vec![])));
    }

    #[test]
    fn un_archivo_grande_llega_entero() {
        let body: Vec<u8> = (0..1_000_003u32).map(|n| (n % 251) as u8).collect();
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
        let folder = Folder::new("http-grande");
        let to = folder.0.join("archivo");
        let mut pieces = vec![head.into_bytes()];
        pieces.extend(body.chunks(300_000).map(Into::into));
        let address = server(Duration::from_millis(5), pieces);
        assert_eq!(download_from(address, &to, 1_000_003, PATIENT), Ok(()));
        assert!(fs::read(&to).unwrap() == body);
    }

    #[test]
    fn pide_lo_que_se_le_dice_y_dice_quien_es() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = local(listener.local_addr().unwrap().port());
        let asked = thread::spawn(move || attend(listener.accept().unwrap().0, NOW, &bodies("")));
        text_from(address, 5, PATIENT).unwrap();
        let request = asked.join().unwrap();
        assert!(
            request.starts_with("GET /carpeta/archivo HTTP/1.1\r\n"),
            "{request}"
        );
        let agent = format!(
            "\r\nUser-Agent: LightKilla/{}\r\n",
            env!("CARGO_PKG_VERSION")
        );
        assert!(request.contains(&agent), "{request}");
    }

    #[test]
    fn lo_que_no_existe_no_es_un_fallo_al_leer_un_texto() {
        let missing = "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\nNot Found";
        assert_eq!(text_from(says(missing), 5, PATIENT), Ok(None));
        let folder = Folder::new("http-404");
        let error = download_from(says(missing), &folder.0.join("archivo"), 5, PATIENT);
        assert!(error.unwrap_err().contains("404"));
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
    }

    #[test]
    fn otra_respuesta_es_un_fallo() {
        for status in [
            "500 Internal Server Error",
            "403 Forbidden",
            "206 Partial Content",
        ] {
            let answer = format!("HTTP/1.1 {status}\r\nContent-Length: 5\r\n\r\nhello");
            let error = fails("http-respuesta", PATIENT, || says(&answer));
            assert!(error.contains(&status[..3]), "{error}");
        }
    }

    #[test]
    fn pasarse_del_tope_es_un_fallo() {
        for answer in bodies("hello!") {
            let error = fails("http-tope", PATIENT, || says(&answer));
            assert!(error.contains("grande"), "{answer}: {error}");
        }
    }

    /// Ni siquiera espera a que llegue.
    #[test]
    fn si_dice_que_se_pasa_del_tope_no_lo_descarga() {
        let head = "HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\n";
        let start = Instant::now();
        let error = fails("http-anunciado", PATIENT, || {
            server(Duration::from_millis(50), unfinished(&[head.into()]))
        });
        assert!(error.contains("grande"), "{error}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn un_cuerpo_cortado_es_un_fallo() {
        for (cut, end) in [
            ("Content-Length: 5\r\n\r\nhell", "cortado"),
            ("Content-Length: 5\r\n\r\n", "cortado"),
            (
                "Transfer-Encoding: chunked\r\n\r\n4\r\nhell\r\n",
                "conexión",
            ),
            ("Transfer-Encoding: chunked\r\n\r\n5\r\nhell", "conexión"),
        ] {
            let answer = format!("HTTP/1.1 200 OK\r\n{cut}");
            let error = fails("http-cortado", PATIENT, || says(&answer));
            assert!(error.contains(end), "{cut}: {error}");
        }
    }

    #[test]
    fn sigue_las_redirecciones() {
        let there = says(&bodies("hello")[0]).port;
        let answer = format!(
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{there}/otro\r\nContent-Length: 0\r\n\r\n"
        );
        let body = text_from(says(&answer), 5, PATIENT);
        assert_eq!(body, Ok(Some(b"hello".to_vec())));
    }

    #[test]
    fn dice_adonde_manda_sin_ir() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let there = format!("http://{}/otro", listener.local_addr().unwrap());
        for status in ["301 Moved", "302 Found", "307 Temporary Redirect"] {
            let answer =
                format!("HTTP/1.1 {status}\r\nLocation: {there}\r\nContent-Length: 0\r\n\r\n");
            assert_eq!(
                redirect_from(says(&answer), PATIENT),
                Ok(Some(there.clone()))
            );
        }
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }

    #[test]
    fn si_no_manda_a_ningun_sitio_no_es_un_fallo() {
        let long = format!("302 Found\r\nLocation: https://a/{}", "b".repeat(2000));
        let asked = |head: &str| {
            let answer = format!("HTTP/1.1 {head}\r\nContent-Length: 0\r\n\r\n");
            redirect_from(says(&answer), PATIENT)
        };
        for head in [
            "200 OK",
            "404 Not Found",
            "302 Found",
            &long,
            // No admite este tipo de petición.
            "403 Forbidden",
            "405 Method Not Allowed",
            "501 Not Implemented",
        ] {
            assert_eq!(asked(head), Ok(None), "{head}");
        }
        for head in ["429 Too Many Requests", "503 Service Unavailable"] {
            assert!(asked(head).unwrap_err().contains(&head[..3]), "{head}");
        }
    }

    /// Solo ahorra trabajo. Si contara como un fallo, donde algo no deje pasar este tipo de petición no se
    /// actualizaría nunca.
    #[test]
    fn si_no_contesta_adonde_manda_tampoco_es_un_fallo() {
        let hurried = Limits {
            total: Duration::from_millis(300),
            ..PATIENT
        };
        assert_eq!(
            redirect_from(server(NEVER, vec![vec![]]), hurried),
            Ok(None)
        );
        assert_eq!(redirect_from(says("nada"), PATIENT), Ok(None));
    }

    /// Con un plazo tan corto, Windows tarda entre dos y cuatro segundos en darse cuenta.
    #[test]
    fn no_espera_para_siempre_a_un_servidor_que_no_contesta() {
        let hurried = Limits {
            step: Duration::from_millis(100),
            ..PATIENT
        };
        let start = Instant::now();
        let error = text_from(server(NEVER, vec![vec![]]), 5, hurried).unwrap_err();
        assert!(
            error.contains("Comprueba la conexión a internet"),
            "{error}"
        );
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    /// Cada trozo llega a tiempo, pero nunca llega el último.
    #[test]
    fn todo_junto_tambien_tiene_un_tope_de_tiempo() {
        let hurried = Limits {
            total: Duration::from_millis(300),
            ..PATIENT
        };
        let head = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n";
        let drops = |text: &str| text.bytes().map(|b| vec![b]).collect::<Vec<_>>();
        for pieces in [drops(head), [vec![head.into()], drops("hell")].concat()] {
            let start = Instant::now();
            let error = fails("http-lento", hurried, || {
                server(Duration::from_millis(50), unfinished(&pieces))
            });
            assert!(error.contains("tardado demasiado"), "{error}");
            assert!(error.contains("proxy"), "{error}");
            assert!(start.elapsed() < Duration::from_secs(5));
        }
    }

    #[test]
    fn si_no_hay_nadie_lo_dice() {
        // El de una conexión ya hecha: ahí no escucha nadie, y no se lo pueden dar a otra prueba.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let taken = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let port = taken.local_addr().unwrap().port();
        let error = fails("http-nadie", PATIENT, || local(port));
        assert!(error.contains("12029"), "{error}");
        assert!(
            error.contains("Comprueba la conexión a internet"),
            "{error}"
        );
        assert!(error.contains("proxy"), "{error}");
    }

    #[test]
    fn si_no_puede_guardarlo_lo_dice() {
        let folder = Folder::new("http-sin-carpeta");
        let to = folder.0.join("no-existe").join("archivo");
        let error = download_from(says(&bodies("hello")[0]), &to, 5, PATIENT).unwrap_err();
        assert!(error.contains("No se ha podido guardar"), "{error}");
    }

    #[test]
    fn solo_https() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let here = listener.local_addr().unwrap();
        let folder = Folder::new("http-solo-https");
        for url in [
            format!("http://{here}/archivo"),
            format!("HTTP://{here}/archivo"),
            format!("{here}/archivo"),
            format!("//{here}/archivo"),
            "file:///C:/Windows/win.ini".into(),
            "https://github.com".into(),
            String::new(),
        ] {
            let error = text(&url, 5).unwrap_err();
            assert!(error.contains("solo usa https"), "{url}: {error}");
            assert_eq!(download(&url, &folder.0.join("archivo"), 5), Err(error));
        }
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
        // Ni siquiera lo ha intentado.
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }

    #[test]
    fn una_direccion_https_se_separa_bien() {
        let address = Address::new("https://github.com/a/b?c").unwrap();
        assert_eq!((address.host.as_str(), address.port), ("github.com", 443));
        assert_eq!((address.path.as_str(), address.secure), ("/a/b?c", true));
    }
}
