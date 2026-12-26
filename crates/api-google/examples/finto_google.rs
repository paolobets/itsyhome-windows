//! Un server finto che fa da Google su 127.0.0.1, per provare e misurare l'assistente senza un account:
//! 3 calendari con 40 impegni in tutto e le quattro etichette di Gmail. Non fa TLS.
//!
//!   cargo run --example finto_google            (porta 18766)
//!   cargo run --example finto_google -- 19001   (porta a scelta)
//!
//! Poi si avvia l'assistente di prova con `ITSYHOME_ASSISTENTE_DIR=<cartella>`,
//! `ITSYHOME_GOOGLE_BASE=http://127.0.0.1:<porta>`, `ITSYHOME_GOOGLE_TOKEN=finta-...` e, per leggere la
//! Mail anche a schermo bloccato, `ITSYHOME_GOOGLE_PRESENTE=1`. In `assistente.json` serve
//! `"google":{"collegato":true,"agenda":true,"mail":true}`.
//!
//! Gli impegni vanno da domani, e i numeri della Mail non cambiano mai: l'isola resta a riposo, senza
//! avvisi né pillola larga. Di ogni richiesta si stampano solo metodo e percorso, mai le intestazioni:
//! quindi mai il token.

#[path = "../src/server_finto.rs"]
mod server_finto;

use api_google::{Etichetta, Segreto};
use chrono::{DateTime, Days, Local, NaiveTime, TimeDelta, Utc};
use serde_json::{json, Value};
use server_finto::{Richiesta, Risposta, ServerFinto};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const CALENDARI: [&str; 3] = ["lavoro", "famiglia", "personale"];
const GIORNI: u64 = 5;
const AL_GIORNO: u32 = 8;

/// Gli impegni di ogni calendario, a turno: da domani, alle 9 e poi ogni ora, mezz'ora l'uno.
fn impegni() -> [Vec<Value>; 3] {
    let mut tutti: [Vec<Value>; 3] = Default::default();
    let oggi = Local::now().date_naive();
    let ore = (1..=GIORNI).flat_map(|g| (0..AL_GIORNO).map(move |o| (g, 9 + o)));
    for (n, (giorno, ora)) in ore.enumerate() {
        let quando = (oggi + Days::new(giorno)).and_time(NaiveTime::from_hms_opt(ora, 0, 0).expect("ora"));
        let inizio = quando.and_local_timezone(Local).earliest().expect("ora locale");
        tutti[n % 3].push(json!({
            "id": format!("finto{n}"),
            "summary": format!("Impegno finto {n}"),
            "status": "confirmed",
            "eventType": "default",
            "htmlLink": format!("https://www.google.com/calendar/event?eid=finto{n}"),
            "start": { "dateTime": inizio.to_rfc3339() },
            "end": { "dateTime": (inizio + TimeDelta::minutes(30)).to_rfc3339() },
        }));
    }
    tutti
}

fn gestore(impegni: &[Vec<Value>; 3], r: &Richiesta) -> Risposta {
    let percorso: Vec<&str> = r.percorso.trim_start_matches('/').split('/').collect();
    let corpo = match (r.metodo.as_str(), percorso.as_slice()) {
        ("GET", ["calendar", "v3", "users", "me", "calendarList"]) => {
            let voce = |id: &&str| json!({ "id": id, "summary": id, "selected": true, "primary": *id == CALENDARI[0] });
            json!({ "items": CALENDARI.iter().map(voce).collect::<Vec<_>>() })
        }
        ("GET", ["calendar", "v3", "calendars", id, "events"]) => match CALENDARI.iter().position(|c| c == id) {
            Some(i) => json!({ "items": impegni[i] }),
            None => return Risposta::nuova(404, "{}"),
        },
        ("GET", ["gmail", "v1", "users", "me", "labels", quale]) => match *quale {
            "INBOX" => json!({ "threadsUnread": 5 }),
            "CATEGORY_PERSONAL" => json!({ "threadsUnread": 2 }),
            "CATEGORY_UPDATES" => json!({ "threadsUnread": 2 }),
            "CATEGORY_PROMOTIONS" => json!({ "threadsUnread": 1 }),
            _ => return Risposta::nuova(404, "{}"),
        },
        _ => return Risposta::nuova(404, "{}"),
    };
    Risposta::ok(corpo.to_string())
}

/// Ciò che ne legge il client vero: calendari, impegni nei prossimi giorni, etichette col numero.
fn rilegge(base: &str) -> Result<(usize, usize, usize), Box<dyn std::error::Error>> {
    let (rete, token) = (api_google::finto(base)?, Segreto::nuovo(b"finta-prova".to_vec()));
    let (da, a): (DateTime<Utc>, _) = (Utc::now(), Utc::now() + TimeDelta::days(GIORNI as i64 + 1));
    let calendari = rete.calendari(&token)?;
    let mut impegni = 0;
    for c in &calendari {
        impegni += rete.eventi(&token, &c.id, da, a)?.len();
    }
    let mut etichette = 0;
    for e in [Etichetta::Inbox, Etichetta::Personal, Etichetta::Updates, Etichetta::Promotions] {
        etichette += usize::from(rete.non_lette(&token, e)?.is_some());
    }
    Ok((calendari.len(), impegni, etichette))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let porta: u16 = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(18766);
    let (impegni, stampa) = (impegni(), Arc::new(AtomicBool::new(false)));
    let si_stampa = stampa.clone();
    let server = ServerFinto::avvia_su(porta, move |r| {
        if si_stampa.load(Ordering::Relaxed) {
            println!("{} {}", r.metodo, r.percorso);
        }
        gestore(&impegni, r)
    });
    // Una risposta nel formato sbagliato si scarterebbe in silenzio, e la misura sarebbe a vuoto.
    let letti = rilegge(&server.base())?;
    if letti != (3, 40, 4) {
        return Err(format!("calendari, impegni ed etichette letti: {letti:?}, attesi (3, 40, 4)").into());
    }
    stampa.store(true, Ordering::Relaxed);
    println!("Google finto su {}: 3 calendari, 40 impegni, 4 etichette (Ctrl+C per fermare)", server.base());
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}
