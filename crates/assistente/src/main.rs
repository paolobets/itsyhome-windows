// In release niente console: l'assistente vive solo nella pillola.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod agente_disco;
mod arbitro;
mod attenzione;
mod avvio;
mod avvisi;
mod claude;
mod coda;
mod collegamenti;
#[cfg(any(windows, test))]
mod connessioni;
mod delicata;
mod diagnosi;
mod dispositivi;
mod finestra_impostazioni;
mod finestre;
mod gestione;
mod impostazioni;
mod lati;
mod moduli;
mod orologio;
mod ottimismo;
mod pannello;
mod pc_stats;
mod pillola;
mod ponte;
mod ricerca;
mod sistema;
mod sorgenti_lati;
mod stanze;
#[cfg(any(windows, test))]
mod storico;
mod umore;
#[cfg(test)]
mod test_ui;

use casa_core::config::ConfigStore;
use casa_core::segreti::{KeyringSegreti, Segreti};
use casa_core::servizio::CasaService;
use slint::winit_030::WinitWindowAccessor;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use umore::{Cervello, Umore};

slint::include_modules!();

/// Titolo della finestra della pillola: dice al gancio di winit quale finestra non deve
/// prendersi il fuoco quando ricompare.
const TITOLO_PILLOLA: &str = "ItsyHome";

/// `--umore <calm|think|alert|happy|sleep>`: forza un umore (solo per prova).
fn umore_forzato(mut argomenti: impl Iterator<Item = String>) -> Option<Umore> {
    while let Some(a) = argomenti.next() {
        if a == "--umore" {
            return match argomenti.next()?.as_str() {
                "calm" => Some(Umore::Tranquillo),
                "think" => Some(Umore::Pensa),
                "alert" => Some(Umore::TiCerca),
                "happy" => Some(Umore::Contento),
                "sleep" => Some(Umore::Dorme),
                _ => None,
            };
        }
    }
    None
}

/// Se questo processo è il motore dell'agente disco e non isola. Vale solo il primo argomento, dopo il nome
/// dell'eseguibile; uno non Unicode non è lui.
fn e_il_motore(mut argomenti: impl Iterator<Item = std::ffi::OsString>) -> bool {
    argomenti.nth(1).is_some_and(|a| a == disco::motore::ARGOMENTO)
}

/// Lo stesso per il processo che esegue un'azione sui file.
fn sono_le_azioni(mut argomenti: impl Iterator<Item = std::ffi::OsString>) -> bool {
    argomenti.nth(1).is_some_and(|a| a == disco_azioni::ARGOMENTO)
}

fn main() -> Result<(), slint::PlatformError> {
    use sistema::aggiorna::{self, Inizio};
    // L'agente disco (I1) è un altro processo dello stesso eseguibile: prima di tutto il resto, perché non deve
    // prendere l'istanza di isola né aprire niente. Parla con le pipe di chi l'ha avviato; se non ci sono, esce.
    if e_il_motore(std::env::args_os()) {
        std::process::exit(disco::motore::esegui(std::io::BufReader::new(std::io::stdin()), std::io::stdout().lock()));
    }
    // Anche le azioni (I2) sono un processo a parte: un ordine, e poi esce.
    if sono_le_azioni(std::env::args_os()) {
        std::process::exit(disco_azioni::esegui(std::io::BufReader::new(std::io::stdin()), std::io::stdout().lock()));
    }
    let avviata = Instant::now();
    let argomenti: Vec<String> = std::env::args().skip(1).collect();
    let cartella_prova = std::env::var_os(avvio::VAR_CARTELLA);
    // Istanza unica: se ce n'è già una, la si avvisa (apre il pannello) e si esce subito.
    let nome_istanza = sistema::istanza::nome(cartella_prova.as_deref());
    let Some(istanza) = aggiorna::prendi_istanza(&nome_istanza, &argomenti, aggiorna::ATTESA_ISTANZA) else {
        return Ok(());
    };
    // L'aggiornamento (H4), prima di ogni finestra: uno scambio rimasto a metà, o la versione lasciata
    // per questo avvio. `Err`: questa copia non si aggiorna, e da qui in poi non cambia niente.
    let aggiornamento = aggiorna::Contesto::di_questa_copia(cartella_prova.as_deref());
    let installa = |v, lascia: &mut dyn FnMut()| aggiornamento.as_ref().expect("si installa solo con un contesto").installa(v, lascia);
    let di_nuovo = |comunque| aggiorna::di_nuovo(&nome_istanza, comunque);
    // Un'azione sui file di un'altra apertura di isola può non essere finita: sta usando lo stesso programma.
    #[cfg(windows)]
    let al_lavoro = || disco::indice::Blocco::azioni_in_corso(&avvio::cartella_locale(cartella_prova.clone()));
    #[cfg(not(windows))]
    let al_lavoro = || false;
    let Inizio::Parti { mut istanza, non_riuscito } = aggiorna::inizia(aggiornamento.as_ref().ok(), &argomenti, istanza, al_lavoro, installa, di_nuovo) else {
        return Ok(());
    };
    let sano = Rc::new(aggiorna::Sano::nuovo(&argomenti, cartella_prova.as_deref()));

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("skia-software".into())
        .with_winit_window_attributes_hook(|attributi| {
            // Pillola e pannello fuori dalla barra delle applicazioni; la finestra delle
            // Impostazioni no: è una finestra normale, che si può perdere dietro alle altre.
            #[cfg(windows)]
            let attributi = {
                use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
                let skip = attributi.title != finestra_impostazioni::TITOLO;
                attributi.with_skip_taskbar(skip)
            };
            // La pillola ricompare quando il pannello si chiude (spesso per un clic su un'altra
            // finestra): non deve rubare il fuoco a quella finestra. La card del velo del guardiano
            // nemmeno: il primo piano lo prova una volta sola `sistema::velo` (D17).
            let senza_fuoco = attributi.title == TITOLO_PILLOLA;
            #[cfg(windows)]
            let senza_fuoco = senza_fuoco || attributi.title == sistema::velo::TITOLO;
            if senza_fuoco {
                attributi.with_active(false)
            } else {
                attributi
            }
        })
        .select()?;

    // Configurazione: cartella di prova se c'è la variabile (e allora niente import dalla v2),
    // altrimenti quella vera; al primo avvio si importa la v2 e si salva subito.
    let (cartella, v2) = avvio::cartelle(std::env::var_os(avvio::VAR_CARTELLA));
    let segreti: Arc<dyn Segreti> = Arc::new(KeyringSegreti);
    // Prima dell'import e di ogni scrittura: dopo, `assistente.json` c'è sempre (H4, D17).
    let nuova = avvio::installazione_nuova(&cartella);
    let errore_import = avvio::importa_se_serve(&cartella, v2.as_deref(), segreti.as_ref());
    if let Some(e) = &errore_import {
        eprintln!("{e}");
    }
    // Registro diagnostico (solo contatori), acceso con `ITSYHOME_DIAGNOSI=1`: `diagnosi.log`
    // accanto alla configurazione.
    let registro = Arc::new(casa_core::diagnosi::Diagnosi::new(diagnosi::acceso(
        std::env::var_os(diagnosi::VARIABILE).as_deref(),
    )));
    if registro.acceso() {
        diagnosi::avvia(registro.clone(), &cartella);
    }
    let casa = Rc::new(CasaService::avvia_con_diagnosi(
        Arc::new(ConfigStore::apri(&cartella)),
        segreti.clone(),
        ponte::ascoltatore(),
        registro,
    ));
    // Prove locali: avvio con il sistema in una chiave di prova; identificativo dei toast solo se
    // la prova lo chiede (`ITSYHOME_PROVA_NOTIFICHE=1`).
    let in_prova = std::env::var_os(avvio::VAR_CARTELLA).is_some_and(|v| !v.is_empty());
    if in_prova {
        sistema::autoavvio::usa_chiavi_di_prova();
    }
    if !in_prova || std::env::var_os("ITSYHOME_PROVA_NOTIFICHE").is_some_and(|v| v == "1") {
        if let Err(e) = sistema::notifiche::registra(&cartella) {
            eprintln!("{e}");
        }
    }
    // Il giro di benvenuto (H4, D17): da solo su un'installazione nuova, o se l'ultima volta non è finito.
    let dopo_aggiornamento = aggiorna::avvio(&argomenti) == aggiorna::Avvio::DopoAggiornamento;
    let benvenuto = ponte::con_benvenuto::all_avvio(&casa, nuova, errore_import.is_none(), in_prova, dopo_aggiornamento)
        || argomenti.iter().any(|a| a == "--benvenuto");
    // Avvio con il sistema: si legge com'è davvero (anche spento da Gestione attività) e la
    // configurazione lo segue; non si riaccende mai da solo (al più si aggiorna il percorso).
    sincronizza_avvio(&casa);

    let pillola = Pillola::new()?;
    pillola.global::<Movimento>().set_ridotto(sistema::movimento::ridotto());
    // Le misure della pillola in Rust (finestre.rs) e in Slint coincidono: lo controlla il test
    // `test_ui::misure_slint_e_rust`, in `cargo test` e senza finestre.

    let forzato = umore_forzato(argomenti.iter().cloned());
    let cervello = Rc::new(RefCell::new(Cervello::new(Instant::now())));
    let ponte = ponte::collega(casa.clone(), segreti, &pillola, cervello, forzato, errore_import);
    let ponte_servizi = ponte.clone();
    let ponte_focus = ponte.clone();
    // Il velo del guardiano (G3.4, solo Windows): fondo Win32 + card Slint, creati solo alla
    // corrispondenza. Prima di questo il guardiano non ferma nulla.
    #[cfg(windows)]
    ponte.guardiano_usa_velo(Rc::new(sistema::velo::VeloVero::nuovo(&cartella)));
    // Lo storico dei lavori di Claude (H1, Task 8, solo Windows): nei dati locali (o nella cartella
    // di prova) e gli appunti veri per «Copia richiesta».
    #[cfg(windows)]
    ponte.storico_usa(
        avvio::cartella_locale(std::env::var_os(avvio::VAR_CARTELLA)),
        Box::new(sistema::appunti::AppuntiWin),
    );
    // L'account Google (H3, Task 4, solo Windows): cassaforte nei dati locali, scelta del file con la
    // finestra di Windows, attese e rete su un thread loro.
    #[cfg(windows)]
    ponte.google_usa(
        std::sync::Arc::new(sistema::cassaforte::CassaforteWindows::nuova(&avvio::cartella_locale(std::env::var_os(avvio::VAR_CARTELLA)))),
        Box::new(sistema::scegli_file::scegli_json),
        Box::new(ponte::con_google::avvia_lavoro),
    );
    // In prova, un Google finto su 127.0.0.1 (H3, Task 5): fuori dalla prova le variabili non contano.
    #[cfg(windows)]
    ponte.google_usa_ambiente(|nome| std::env::var(nome).ok());
    // L'Agenda (H3, Task 5, solo Windows), se è accesa: la prima lettura al primo giro dei servizi.
    #[cfg(windows)]
    ponte.avvia_agenda();
    // La Mail (H3, Task 7, solo Windows): come l'Agenda.
    #[cfg(windows)]
    ponte.avvia_mail();
    // L'agente disco (I2, solo Windows): da spento non parte niente.
    #[cfg(windows)]
    {
        ponte.disco_usa(ponte::con_disco::Mezzi::veri());
        ponte.avvia_disco();
    }
    // La Musica (G1.4, solo Windows): il servizio media parte ora se è accesa nelle Impostazioni.
    #[cfg(windows)]
    ponte.avvia_musica();
    // Claude Code (M3): se è collegato, l'ascolto degli hook parte ora.
    ponte::con_claude::avvia_se_collegato(&ponte);
    // Chiave da amministratore (M3, Task 8): se c'è, la prima lettura fra 60 s e poi ogni 3 ore.
    ponte.avvia_api();
    // Se `settings.json` non dice più ciò che serve, una voce informativa: mai scritture da sole.
    ponte.controlla_all_avvio(&ponte::con_claude::Contesto::reale());
    // L'aggiornamento (H4, Task 5, solo Windows): il primo controllo dopo un minuto, dal giro dei servizi.
    #[cfg(windows)]
    {
        use ponte::con_aggiornamento::{self, Mezzi};
        let prova = cartella_prova.as_deref().filter(|c| !c.is_empty()).map(std::path::Path::new);
        let finto = std::env::var(con_aggiornamento::VAR_FINTO).ok();
        match con_aggiornamento::uso(aggiornamento.as_ref().map_err(|perche| *perche), prova, finto) {
            Ok(uso) => {
                let sano = sano.clone();
                ponte.aggiornamento_usa(Mezzi {
                    uso: Arc::new(uso),
                    scrivere: Box::new(move || sano.si_puo_scrivere(Instant::now())),
                    avvia: Box::new(con_aggiornamento::avvia_lavoro),
                    chiudi: Box::new(|| {
                        let _ = slint::quit_event_loop();
                    }),
                });
            }
            Err(frase) => ponte.aggiornamento_inerte(frase),
        }
        ponte.aggiornamento_non_riuscito(non_riuscito);
    }
    // Fuori da Windows non ci si aggiorna: non c'è niente che possa non essere riuscito.
    #[cfg(not(windows))]
    let _ = non_riuscito;
    let ponte_prova = ponte.clone();
    // `--prova-avviso <bloccante|attenzione|informazione> [--dopo <s>] [--lungo]`: una voce finta
    // con 2 pulsanti finti, subito o dopo `s` secondi (per provarla mentre la pillola è ritirata);
    // `--lungo`: titolo tagliato nella pillola e testo da scorrere nel pannello.
    if let Some(livello) = attenzione::avviso_di_prova(argomenti.iter().cloned()) {
        let lungo = argomenti.iter().any(|a| a == "--lungo");
        match attenzione::secondi_dopo(argomenti.iter().cloned()) {
            Some(s) => slint::Timer::single_shot(std::time::Duration::from_secs(s), move || {
                if let Some(p) = ponte::ponte() {
                    p.prova_avviso(livello, lungo);
                }
            }),
            None => ponte.prova_avviso(livello, lungo),
        }
    }
    // `--prova-avanzamento <s>`: un avanzamento da 0 a 1 in `s` secondi, per vedere la linea della
    // ritirata che si riempie.
    if let Some(s) = attenzione::avanzamento_di_prova(argomenti.iter().cloned()) {
        ponte_prova.prova_avanzamento(s);
    }
    // La batteria si controlla ogni 60 s anche a pannello chiuso (unica eccezione al campionamento
    // solo a pannello aperto): un thread che dorme, niente su senza batteria.
    pc_stats::sorveglia_batteria(|lettura| {
        slint::invoke_from_event_loop(move || ponte::batteria(lettura)).is_ok()
    });

    let apertura = pannello::Apertura::collega(&pillola, ponte);
    finestre::segui_schermo(&pillola, pillola::al_cambio_schermo);
    sistema::servizi::avvia(&pillola, apertura.clone(), ponte_servizi);
    // Il Focus (G2.3) dopo i servizi (gli effetti di una corsa ripresa li trovano accesi) e dopo
    // che la finestra della pillola esiste (revisione finale G2, I1): la ritirata di un Gioco
    // ripreso deve trovare una finestra vera a cui dare i clic passanti. Parte in ogni caso, anche
    // se l'attesa fallisce; se non si riesce nemmeno ad aspettare, subito.
    {
        let debole = pillola.as_weak();
        let ponte_avvio = ponte_focus.clone();
        let avvio = async move {
            let pillola = debole.upgrade();
            let finestra = async {
                if let Some(p) = &pillola {
                    let _ = p.window().winit_window().await;
                }
            };
            ponte::con_focus::dopo(finestra, || ponte_avvio.avvia_focus()).await;
        };
        if slint::spawn_local(avvio).is_err() {
            ponte_focus.avvia_focus();
        }
    }
    // Un secondo avvio suona il campanello: qui si apre il pannello.
    istanza.su_richiamo(|| {
        let _ = slint::invoke_from_event_loop(|| {
            sistema::servizi::apri();
            // Chi suona può essere un'isola che non ha potuto installare e sta uscendo: scrive il perché
            // subito dopo aver suonato.
            #[cfg(windows)]
            slint::Timer::single_shot(std::time::Duration::from_secs(2), || {
                if let Some(p) = ponte::ponte() {
                    p.aggiornamento_esito_lasciato();
                }
            });
        });
    });

    // `--apri`: pannello aperto all'avvio e fisso, cioè non si chiude perdendo il fuoco
    // (misure e foto mentre il PC si usa); Esc e gli occhi lo chiudono.
    if argomenti.iter().any(|a| a == "--apri") {
        let debole = pillola.as_weak();
        let apertura = apertura.clone();
        let _ = slint::spawn_local(async move {
            let Some(p) = debole.upgrade() else { return };
            if p.window().winit_window().await.is_ok() {
                apertura.apri_fisso();
            }
        });
    }

    // Il giro di benvenuto: al primo avvio, o con `--benvenuto` (foto e prove).
    if benvenuto {
        let debole = pillola.as_weak();
        let _ = slint::spawn_local(async move {
            let Some(p) = debole.upgrade() else { return };
            if p.window().winit_window().await.is_ok() {
                if let Some(ponte) = ponte::ponte() {
                    ponte.benvenuto_apri();
                }
            }
        });
    }

    // `--prova-gestione`: la finestra di gestione con una mail di prova (aperta, chiusa, riaperta);
    // `--prova-gestione-cicli <n>`: n aperture e chiusure, alla fine chiusa.
    // Un numero mancante o non valido lo si dice (la prova non parte), invece di ignorarlo.
    let cicli = argomenti.iter().position(|a| a == "--prova-gestione-cicli").and_then(|i| {
        let valore = argomenti.get(i + 1).map(String::as_str).unwrap_or("");
        let numero = valore.parse::<u32>().ok();
        if numero.is_none() {
            eprintln!("--prova-gestione-cicli vuole un numero di cicli (es. 5), non «{valore}»: prova non avviata");
        }
        numero
    });
    if cicli.is_some() || argomenti.iter().any(|a| a == "--prova-gestione") {
        gestione::prova(&cartella, cicli);
    }

    casa.connetti_attivo();
    // Il ciclo eventi vive anche senza finestre visibili (pillola nascosta da uno schermo intero
    // a pannello chiuso): finisce solo con «Esci» (menu «⋯» del pannello o della tray).
    let esito = pillola.show().and_then(|_| {
        // Dopo un aggiornamento: da qui a 20 secondi la versione nuova dice di essere sana, appena lo è.
        aggiorna::controlla(sano.clone(), avviata.elapsed(), || ponte::ponte().is_some_and(|p| ponte::con_claude::sta_bene_in_prova(&p)));
        slint::run_event_loop_until_quit()
    });
    // Il ciclo eventi finisce senza errori solo con «Esci», che durante quella prova vale «sana».
    if esito.is_ok() {
        sano.all_uscita();
        // Con una versione pronta la si lascia per il prossimo avvio (solo un segno: nessun file cambia).
        #[cfg(windows)]
        ponte_focus.aggiornamento_all_uscita();
    }
    // Sempre, anche se mostrare la pillola o il ciclo eventi non sono riusciti. In ordine:
    // servizi (tray, scorciatoie), finestra di gestione (processo raccolto), ponte, pannello; il `CasaService` si chiude qui, con il suo
    // thread ancora vivo, quando `casa` esce di scena.
    // Prima il velo del guardiano, se è aperto: si distrugge (fondo e card) e il sorvegliante si
    // ferma, senza contare nulla; così nessun velo resta aperto mentre si tolgono gli effetti e si
    // spengono i servizi, e il sorvegliante non scatta durante l'uscita (G3.4).
    #[cfg(windows)]
    ponte_focus.guardiano_chiudi_senza_scelta();
    // Gli effetti del Focus si tolgono prima di spegnere i servizi (T4); la corsa resta sul disco.
    ponte_focus.focus_all_uscita();
    drop(ponte_focus);
    // Con ponte e servizi ancora in piedi: il pannello li avvisa mentre si chiude.
    finestre::nascondi_tutte(&apertura, &pillola);
    sistema::servizi::spegni();
    gestione::spegni();
    ponte::con_claude::spegni();
    ponte::spegni();
    sorgenti_lati::spegni();
    // Prima le azioni, che scrivono nel registro com'è andata: un'azione finisce il file che ha in mano, anche dopo che isola
    // si è chiusa. Poi il motore dell'agente disco.
    #[cfg(windows)]
    ponte::con_disco::chiudi_azioni(agente_disco::processi::PAZIENZA);
    #[cfg(windows)]
    agente_disco::processi::turno().chiudi(agente_disco::processi::PAZIENZA);
    drop(apertura);
    // «Installa»: può durare più di 90 secondi. Le finestre sono già nascoste e i servizi fermi; qui si
    // lasciano ponte, pillola e casa, e l'istanza unica appena lo scambio è nostro. Se la versione nuova
    // non resta, si riavvia quella che c'è nella cartella.
    if let (Some(v), Ok(aggiornamento)) = (aggiorna::richiesta(), &aggiornamento) {
        drop(ponte_prova);
        drop(pillola);
        drop(casa);
        let installa = |v, lascia: &mut dyn FnMut()| aggiornamento.installa(v, lascia);
        #[cfg(windows)]
        let chiudi = |resta: std::time::Duration| {
            let entro = agente_disco::processi::PAZIENZA.min(resta);
            ponte::con_disco::chiudi_azioni(entro) && agente_disco::processi::turno().chiudi(entro) && !al_lavoro()
        };
        #[cfg(not(windows))]
        let chiudi = |_| !al_lavoro();
        aggiorna::installa_all_uscita(v, istanza, aggiorna::ATTESA_PROCESSI, chiudi, installa, |v, motivo| aggiornamento.annota(v, motivo), |argomenti| aggiornamento.riavvia(argomenti));
    }
    esito
}

/// L'interruttore dell'avvio con Windows segue il registro (vedi `sistema::autoavvio`). Solo in memoria: si rilegge
/// a ogni avvio, e salvarlo qui farebbe nascere `assistente.json` anche dopo un import dalla v2 non riuscito, che
/// non si ritenterebbe più.
fn sincronizza_avvio(casa: &CasaService) {
    match sistema::autoavvio::all_avvio() {
        Ok(attivo) => casa.ricorda_config(|c| c.launch_at_login = attivo),
        Err(e) => eprintln!("{e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn motore_solo_col_primo_argomento() {
        let e = |argomenti: &[&str]| e_il_motore(argomenti.iter().map(OsString::from));
        assert!(e(&["isola", disco::motore::ARGOMENTO]));
        assert!(e(&["isola", "--motore-disco", "--umore"]));
        for no in [&[][..], &["isola"], &["--motore-disco"], &["isola", "--umore", "--motore-disco"], &["isola", "--motore-disco=1"], &["isola", "--Motore-Disco"]] {
            assert!(!e(no), "{no:?}");
        }
        #[cfg(windows)]
        let strano: OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0xD800, 0x2D]);
        #[cfg(not(windows))]
        let strano: OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![0xFF, 0x2D]);
        assert!(!e_il_motore(["isola".into(), strano.clone(), "--motore-disco".into()].into_iter()));
        assert!(e_il_motore(["isola".into(), "--motore-disco".into(), strano].into_iter()));
    }

    /// Il motore parte prima di qualunque cosa di isola: niente istanza unica, aggiornamento, finestre,
    /// configurazione o registro.
    #[test]
    fn motore_prima_dell_istanza() {
        let sorgente = include_str!("main.rs").replace('\r', "");
        let ramo = sorgente.find("motore::ARGOMENTO").expect("il ramo del motore");
        assert!(ramo < sorgente.find("aggiorna::prendi_istanza(").unwrap());
        let (_, corpo) = sorgente.split_once("\nfn main() -> Result<(), slint::PlatformError> {\n").unwrap();
        // Un `use` non esegue niente.
        let prima = corpo.lines().map(str::trim).find(|r| !r.is_empty() && !r.starts_with("//") && !r.starts_with("use ")).unwrap();
        assert_eq!(prima, "if e_il_motore(std::env::args_os()) {");
        let dentro = corpo.split_once(prima).unwrap().1.split_once("\n    }\n").unwrap().0;
        assert!(dentro.trim_start().starts_with("std::process::exit(disco::motore::esegui("), "{dentro}");
    }

    #[test]
    fn azioni_solo_col_primo_argomento() {
        let sono = |argomenti: &[&str]| sono_le_azioni(argomenti.iter().map(OsString::from));
        assert!(sono(&["isola", disco_azioni::ARGOMENTO]) && sono(&["isola", "--azioni-disco", "--umore"]));
        for no in [&[][..], &["isola"], &["--azioni-disco"], &["isola", "--umore", "--azioni-disco"], &["isola", "--azioni-disco=1"], &["isola", "--motore-disco"]] {
            assert!(!sono(no), "{no:?}");
        }
        assert!(!e_il_motore(["isola", disco_azioni::ARGOMENTO].map(OsString::from).into_iter()));
    }

    /// Subito dopo il ramo del motore, e prima di tutto il resto.
    #[test]
    fn azioni_prima_dell_istanza() {
        let sorgente = include_str!("main.rs").replace('\r', "");
        let (_, corpo) = sorgente.split_once("\nfn main() -> Result<(), slint::PlatformError> {\n").unwrap();
        let (_, dopo) = corpo.split_once("\n    }\n").unwrap();
        let mut righe = dopo.lines().map(str::trim).filter(|r| !r.is_empty() && !r.starts_with("//"));
        assert_eq!(righe.next(), Some("if sono_le_azioni(std::env::args_os()) {"));
        assert!(righe.next().unwrap().starts_with("std::process::exit(disco_azioni::esegui("));
    }
}
