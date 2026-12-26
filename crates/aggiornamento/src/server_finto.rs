//! Un server HTTP finto su 127.0.0.1 che registra ogni richiesta. Viene da quello di `api-google`;
//! in più serve byte, può andare a goccia, tardare o non finire mai. Solo nei test.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Richiesta {
    pub metodo: String,
    /// Percorso e query come sono arrivati, senza decodifica.
    pub bersaglio: String,
    pub intestazioni: Vec<(String, String)>,
}

impl Richiesta {
    pub fn intestazione(&self, nome: &str) -> Option<&str> {
        self.intestazioni.iter().find(|(k, _)| k == nome).map(|(_, v)| v.as_str())
    }
}

/// Come si manda il corpo.
pub enum Andatura {
    Intero,
    /// Un byte per volta, con questa pausa.
    Goccia(Duration),
    /// Il corpo ripetuto finché il client non chiude.
    SenzaFine,
}

pub struct Risposta {
    pub codice: u16,
    pub corpo: Vec<u8>,
    pub intestazioni: Vec<(String, String)>,
    /// Il `Content-Length` dichiarato; `None` non lo manda e la risposta finisce con la connessione.
    pub lunghezza: Option<u64>,
    /// Quanto si aspetta prima di rispondere.
    pub attesa: Duration,
    pub andatura: Andatura,
}

impl Risposta {
    pub fn nuova(codice: u16, corpo: impl Into<Vec<u8>>) -> Risposta {
        let corpo = corpo.into();
        Risposta { codice, lunghezza: Some(corpo.len() as u64), corpo, intestazioni: Vec::new(), attesa: Duration::ZERO, andatura: Andatura::Intero }
    }

    pub fn ok(corpo: impl Into<Vec<u8>>) -> Risposta {
        Risposta::nuova(200, corpo)
    }

    pub fn rinvio(dove: &str) -> Risposta {
        Risposta { intestazioni: vec![("location".to_owned(), dove.to_owned())], ..Risposta::nuova(302, "") }
    }

    pub fn senza_fine() -> Risposta {
        Risposta { lunghezza: None, andatura: Andatura::SenzaFine, ..Risposta::ok(vec![b' '; 64 * 1024]) }
    }
}

type Gestore = dyn Fn(&Richiesta) -> Risposta + Send + Sync + 'static;

pub struct ServerFinto {
    porta: u16,
    registro: Arc<Mutex<Vec<Richiesta>>>,
    ferma: Arc<AtomicBool>,
}

impl ServerFinto {
    /// In ascolto su una porta libera di 127.0.0.1.
    pub fn avvia(gestore: impl Fn(&Richiesta) -> Risposta + Send + Sync + 'static) -> ServerFinto {
        let ascolto = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).expect("porta locale");
        ascolto.set_nonblocking(true).expect("non bloccante");
        let porta = ascolto.local_addr().expect("indirizzo").port();
        let registro = Arc::new(Mutex::new(Vec::new()));
        let ferma = Arc::new(AtomicBool::new(false));
        let gestore: Arc<Gestore> = Arc::new(gestore);
        let (r, f) = (registro.clone(), ferma.clone());
        std::thread::spawn(move || {
            while !f.load(Ordering::Relaxed) {
                match ascolto.accept() {
                    Ok((flusso, _)) => {
                        let (r, g) = (r.clone(), gestore.clone());
                        std::thread::spawn(move || servi(flusso, &r, g.as_ref()));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        ServerFinto { porta, registro, ferma }
    }

    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.porta)
    }

    pub fn richieste(&self) -> Vec<Richiesta> {
        self.registro.lock().unwrap().clone()
    }

    /// I bersagli delle richieste arrivate finora, e il registro torna vuoto.
    pub fn bersagli(&self) -> Vec<String> {
        std::mem::take(&mut *self.registro.lock().unwrap()).into_iter().map(|r| r.bersaglio).collect()
    }
}

impl Drop for ServerFinto {
    fn drop(&mut self) {
        self.ferma.store(true, Ordering::Relaxed);
    }
}

fn servi(mut flusso: TcpStream, registro: &Mutex<Vec<Richiesta>>, gestore: &Gestore) {
    let _ = flusso.set_nonblocking(false);
    let _ = flusso.set_nodelay(true);
    let _ = flusso.set_read_timeout(Some(Duration::from_secs(5)));
    let mut letto = Vec::new();
    let mut buf = [0u8; 2048];
    while !letto.ends_with(b"\r\n\r\n") {
        match flusso.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => letto.extend_from_slice(&buf[..n]),
        }
        if letto.len() > 64 * 1024 {
            return;
        }
    }
    let testa = String::from_utf8_lossy(&letto).into_owned();
    let mut righe = testa.split("\r\n");
    let mut parti = righe.next().unwrap_or("").split(' ');
    let metodo = parti.next().unwrap_or("").to_owned();
    let bersaglio = parti.next().unwrap_or("").to_owned();
    let intestazioni = righe
        .filter_map(|r| r.split_once(':').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned())))
        .collect();
    let richiesta = Richiesta { metodo, bersaglio, intestazioni };
    registro.lock().unwrap().push(richiesta.clone());
    let r = gestore(&richiesta);
    std::thread::sleep(r.attesa);
    let mut testa = format!("HTTP/1.1 {} X\r\nconnection: close\r\n", r.codice);
    for (nome, valore) in &r.intestazioni {
        testa += &format!("{nome}: {valore}\r\n");
    }
    if let Some(n) = r.lunghezza {
        testa += &format!("content-length: {n}\r\n");
    }
    testa += "\r\n";
    let _ = flusso.write_all(testa.as_bytes());
    match r.andatura {
        Andatura::Intero => {
            let _ = flusso.write_all(&r.corpo);
        }
        Andatura::Goccia(pausa) => {
            for byte in &r.corpo {
                if flusso.write_all(&[*byte]).is_err() {
                    return;
                }
                std::thread::sleep(pausa);
            }
        }
        // La pausa tiene basso il flusso: un client senza tetto riempirebbe poco, non la memoria.
        Andatura::SenzaFine => {
            while flusso.write_all(&r.corpo).is_ok() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}
