#![allow(dead_code)]
//! Un server HTTP finto su 127.0.0.1 che REGISTRA ogni richiesta (metodo, bersaglio, parametri,
//! intestazioni, corpo). Copia di quello di `api-claude`, che in più legge il corpo delle POST e
//! lascia scegliere le intestazioni e la lunghezza dichiarata. Non è compilato nell'assistente.
//!
//! Il registro tiene anche `Authorization` e i moduli, solo in memoria: il server non stampa nulla.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct Richiesta {
    pub metodo: String,
    /// Percorso e query come sono arrivati, senza decodifica.
    pub bersaglio: String,
    pub percorso: String,
    pub query: Vec<(String, String)>,
    pub intestazioni: Vec<(String, String)>,
    pub corpo: String,
}

impl Richiesta {
    pub fn parametro(&self, nome: &str) -> Option<&str> {
        self.query.iter().find(|(k, _)| k == nome).map(|(_, v)| v.as_str())
    }

    pub fn intestazione(&self, nome: &str) -> Option<&str> {
        self.intestazioni.iter().find(|(k, _)| k == nome).map(|(_, v)| v.as_str())
    }

    /// I campi del modulo di una POST, nell'ordine in cui sono arrivati.
    pub fn modulo(&self) -> Vec<(String, String)> {
        coppie(&self.corpo)
    }
}

pub struct Risposta {
    pub codice: u16,
    pub corpo: String,
    pub intestazioni: Vec<(String, String)>,
    /// Il `Content-Length` dichiarato; `None` non lo manda e la risposta finisce con la connessione.
    pub lunghezza: Option<usize>,
}

impl Risposta {
    pub fn nuova(codice: u16, corpo: impl Into<String>) -> Risposta {
        let corpo = corpo.into();
        Risposta { codice, lunghezza: Some(corpo.len()), corpo, intestazioni: Vec::new() }
    }

    pub fn ok(corpo: impl Into<String>) -> Risposta {
        Risposta::nuova(200, corpo)
    }
}

type Gestore = dyn Fn(&Richiesta) -> Risposta + Send + Sync + 'static;

pub struct ServerFinto {
    pub porta: u16,
    registro: Arc<Mutex<Vec<Richiesta>>>,
    ferma: Arc<AtomicBool>,
}

impl ServerFinto {
    /// In ascolto su una porta libera di 127.0.0.1.
    pub fn avvia(gestore: impl Fn(&Richiesta) -> Risposta + Send + Sync + 'static) -> ServerFinto {
        Self::avvia_su(0, gestore)
    }

    pub fn avvia_su(porta: u16, gestore: impl Fn(&Richiesta) -> Risposta + Send + Sync + 'static) -> ServerFinto {
        let ascolto = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], porta))).expect("porta locale");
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
}

impl Drop for ServerFinto {
    fn drop(&mut self) {
        self.ferma.store(true, Ordering::Relaxed);
    }
}

fn coppie(s: &str) -> Vec<(String, String)> {
    url::form_urlencoded::parse(s.as_bytes()).into_owned().collect()
}

fn servi(mut flusso: TcpStream, registro: &Mutex<Vec<Richiesta>>, gestore: &Gestore) {
    let _ = flusso.set_nonblocking(false);
    let _ = flusso.set_read_timeout(Some(Duration::from_secs(5)));
    let mut letto = Vec::new();
    let mut buf = [0u8; 2048];
    let fine_testa = loop {
        if let Some(i) = letto.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        match flusso.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => letto.extend_from_slice(&buf[..n]),
        }
        if letto.len() > 64 * 1024 {
            return;
        }
    };
    let testa = String::from_utf8_lossy(&letto[..fine_testa]).into_owned();
    let mut righe = testa.split("\r\n");
    let mut parti = righe.next().unwrap_or("").split(' ');
    let metodo = parti.next().unwrap_or("").to_owned();
    let bersaglio = parti.next().unwrap_or("").to_owned();
    let (percorso, query) = bersaglio.split_once('?').unwrap_or((&bersaglio, ""));
    let (percorso, query) = (percorso.to_owned(), coppie(query));
    let intestazioni: Vec<(String, String)> = righe
        .take_while(|r| !r.is_empty())
        .filter_map(|r| r.split_once(':').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned())))
        .collect();
    // Il corpo intero prima di rispondere: chiudere con dati non letti azzererebbe la connessione.
    let lungo = intestazioni.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    let mut corpo = letto.split_off(fine_testa);
    while corpo.len() < lungo {
        match flusso.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => corpo.extend_from_slice(&buf[..n]),
        }
    }
    let corpo = String::from_utf8_lossy(&corpo).into_owned();
    let richiesta = Richiesta { metodo, bersaglio, percorso, query, intestazioni, corpo };
    registro.lock().unwrap().push(richiesta.clone());
    let r = gestore(&richiesta);
    let mut testa = format!("HTTP/1.1 {} X\r\ncontent-type: application/json\r\nconnection: close\r\n", r.codice);
    for (nome, valore) in &r.intestazioni {
        testa += &format!("{nome}: {valore}\r\n");
    }
    if let Some(n) = r.lunghezza {
        testa += &format!("content-length: {n}\r\n");
    }
    testa += "\r\n";
    let _ = flusso.write_all(testa.as_bytes());
    let _ = flusso.write_all(r.corpo.as_bytes());
    let _ = flusso.flush();
}
