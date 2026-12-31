//! Quanta memoria usa un giro grande: al più 150 MB privati. Non gira da sola, crea fino a 450.000 file. A mano,
//! con almeno 4 GB liberi e senza compilazioni in corso, un caso per volta:
//!
//! ```text
//! cargo build --workspace --release --locked --example motore
//! cargo test --workspace --release --locked --test memoria --no-run
//! <l'eseguibile che dice la riga sopra> --ignored --exact --nocapture tanti_file
//! ```
//!
//! Con l'antivirus acceso `tanti_file` dura circa 20 minuti, i due terzi per cancellare i file.
//!
//! Il motore è l'esempio `motore --prova`, dello stesso profilo: il secondo comando non lo ricostruisce. Gira in un
//! processo suo, con la priorità bassa vera. La cartella temporanea si cancella anche se la prova fallisce.
//!
//! `PROCESS_MEMORY_COUNTERS` (https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters,
//! letta il 30/12/2026): `PeakPagefileUsage` è «the peak value in bytes of the Commit Charge during the lifetime
//! of this process», cioè la memoria privata, anche quella che Windows ha tolto dalla RAM.
#![cfg(windows)]

use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

use disco_protocollo::{evento_da_riga, riga_da_comando, Comando, Esito, Evento, Richiesta, FILE_PER_GRUPPO, GRUPPI_MASSIMI, ORE_RECENTE, SCARICATI_MASSIMI};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};

const MEMORIA_MASSIMA: usize = 150 * 1024 * 1024;
/// Oltre, il giro non finisce più.
const ATTESA: Duration = Duration::from_secs(30 * 60);
/// Quante impronte tiene l'indice: `VOCI_MASSIME` in `indice.rs`.
const INDICE_PIENO: usize = 450_000;

/// Quanti file nella cartella degli scaricati, oltre a quelli del caso: finti programmi, ognuno col suo sito.
const SCARICATI: usize = 2_000;

struct Caso {
    file: usize,
    per_cartella: usize,
    /// Voci di file che non ci sono più, già nell'indice.
    voci: usize,
    /// In quanti gruppi di doppioni si dividono i file.
    gruppi: usize,
    /// Quanti giri di fila sugli stessi file: dal secondo le impronte sono già nell'indice.
    giri: usize,
}

/// Se la prova si ferma prima, il processo si chiude.
struct Figlio(Child);

impl Drop for Figlio {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Figlio {
    /// Vale anche dopo l'uscita, finché la maniglia è aperta: i picchi restano.
    fn memoria(&self) -> PROCESS_MEMORY_COUNTERS {
        // SAFETY: una struttura di soli numeri, per cui zero va bene.
        let mut m: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        m.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        // SAFETY: la maniglia è quella del figlio, aperta; `m` è valida e grande quanto dice `cb`.
        let letta = unsafe { K32GetProcessMemoryInfo(self.0.as_raw_handle() as _, &mut m, m.cb) };
        assert_ne!(letta, 0, "{}", std::io::Error::last_os_error());
        m
    }
}

/// L'esempio `motore`: vedi `processo.rs`.
fn esempio() -> PathBuf {
    let prova = std::env::current_exe().unwrap();
    let trovato = prova.ancestors().skip(1).map(|c| c.join("examples").join("motore.exe")).find(|p| p.is_file());
    trovato.expect("manca l'esempio `motore`: lo costruisce `cargo test --workspace`")
}

/// Da 40 a 60 caratteri, come i nomi veri. Il numero sta davanti, così non sembrano versioni.
fn nome(n: usize) -> String {
    const COSE: [&str; 4] = ["documento finto della prova", "un altro documento inventato di prova", "elenco inventato per la prova qui", "tabella inventata per questa prova"];
    format!("{n:06} {} firmato.pdf", COSE[n % COSE.len()])
}

/// Quanti file creare o togliere insieme: con l'antivirus uno per volta sarebbe lentissimo.
const INSIEME: usize = 8;

/// Da `c.file` in poi sono gli scaricati.
fn percorso(radice: &Path, c: &Caso, n: usize) -> PathBuf {
    if n >= c.file {
        return radice.join("scaricati").join(nome(n)).with_extension("exe");
    }
    radice.join(format!("cartella {:03}", n / c.per_cartella)).join(nome(n))
}

fn insieme(c: &Caso, fai: impl Fn(usize) + Sync) {
    let fai = &fai;
    std::thread::scope(|s| {
        for parte in 0..INSIEME {
            s.spawn(move || (parte..c.file + SCARICATI).step_by(INSIEME).for_each(fai));
        }
    });
}

/// File da un byte, tutti uguali: è il gruppo più grande possibile. Se i gruppi sono di più, ognuno ha la sua lunghezza e gli
/// scaricati ne fanno uno loro. La data è vecchia, se no si salterebbero.
fn crea_file(radice: &Path, c: &Caso) {
    let vecchia = SystemTime::now() - Duration::from_secs(72 * 3600);
    for inizio in (0..c.file).step_by(c.per_cartella) {
        fs::create_dir(percorso(radice, c, inizio).parent().unwrap()).unwrap();
    }
    fs::create_dir(radice.join("scaricati")).unwrap();
    insieme(c, |n| {
        let p = percorso(radice, c, n);
        let mut f = File::create_new(&p).unwrap();
        let lungo = if n >= c.file || c.gruppi == 1 { 1 } else { 2 + n % c.gruppi };
        f.write_all(&vec![b'x'; lungo]).unwrap();
        if n >= c.file {
            let mut zona = p.into_os_string();
            zona.push(":Zone.Identifier");
            fs::write(zona, "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://scaricamenti.inventati.example/x\r\n").unwrap();
        }
        f.set_modified(vecchia).unwrap();
    });
}

/// Le righe che scriverebbe il motore, per file che non ci sono.
fn crea_indice(dati: &Path, voci: usize) {
    let mut f = BufWriter::new(File::create_new(dati.join("disco-indice.jsonl")).unwrap());
    for n in 0..voci {
        let percorso = format!(r"C:\inventata\non c'è\cartella {:03}\{}", n / 1000, nome(n));
        let riga = serde_json::json!({
            "percorso": percorso,
            "byte": 200_000 + n,
            "modificato": 1_700_000_000_000_000_000_i64 + n as i64,
            "cambio": 133_000_000_000_000_000_i64 + n as i64,
            "impronta": format!("{n:064x}"),
        });
        writeln!(f, "{riga}").unwrap();
    }
    f.into_inner().unwrap();
}

fn mb(byte: usize) -> f64 {
    byte as f64 / 1024.0 / 1024.0
}

fn misura(c: Caso) {
    let t = tempfile::tempdir().unwrap();
    let (file, dati) = (t.path().join("file"), t.path().join("dati"));
    fs::create_dir(&file).unwrap();
    fs::create_dir(&dati).unwrap();
    let da = Instant::now();
    crea_file(&file, &c);
    crea_indice(&dati, c.voci);
    let lunghezza = percorso(&file, &c, 0).as_os_str().len();
    println!("{} file e {SCARICATI} scaricati, {} per cartella, {} voci: creati in {:.0?}, percorsi di circa {lunghezza} caratteri", c.file, c.per_cartella, c.voci, da.elapsed());

    // Il limite si guarda alla fine: se il primo giro lo supera servono lo stesso i numeri degli altri.
    let mut picchi = Vec::new();
    for n in 1..=c.giri {
        println!("giro {n} di {}", c.giri);
        picchi.push(giro(&file, &dati, &c, n));
    }
    // Se la prova si ferma prima li toglie `TempDir`, uno per volta.
    let da = Instant::now();
    insieme(&c, |n| fs::remove_file(percorso(&file, &c, n)).unwrap());
    t.close().unwrap();
    println!("cancellati in {:.0?}", da.elapsed());
    assert!(picchi.iter().all(|p| (1..=MEMORIA_MASSIMA).contains(p)), "picchi: {:.1?} MB", picchi.iter().map(|p| mb(*p)).collect::<Vec<_>>());
}

/// Restituisce il picco di memoria privata.
fn giro(file: &Path, dati: &Path, c: &Caso, numero: usize) -> usize {
    let exe = esempio();
    let costruito = fs::metadata(&exe).unwrap().modified().unwrap().elapsed().unwrap_or_default();
    println!("{} costruito {:.0} minuti fa", exe.display(), costruito.as_secs_f64() / 60.0);
    let mut comando = Command::new(exe);
    comando.arg("--prova").stdin(Stdio::piped()).stdout(Stdio::piped());
    for nome in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        comando.env_remove(nome);
    }
    let mut figlio = Figlio(comando.spawn().unwrap());
    let (manda, eventi) = mpsc::channel();
    let stdout = figlio.0.stdout.take().unwrap();
    std::thread::spawn(move || {
        for riga in BufReader::new(stdout).lines() {
            let _ = manda.send(evento_da_riga(&riga.unwrap()).unwrap());
        }
    });
    // Dove stanno davvero: `dati` non può essere scritta con un nome corto.
    let testo = |p: &Path| fs::canonicalize(p).unwrap().to_str().unwrap().trim_start_matches(r"\\?\").to_owned();
    let avvia = Comando::Avvia(Richiesta {
        radici: vec![testo(file)],
        escluse: vec![],
        dati: testo(dati),
        minimo_byte: 1,
        cloud: vec![],
        parole_versione: vec![],
        ore_recente: ORE_RECENTE,
        scaricati: vec![testo(&file.join("scaricati"))],
    });
    // Lo stdin resta aperto fino alla fine: chiuderlo interromperebbe il giro.
    let mut stdin = figlio.0.stdin.take().unwrap();
    writeln!(stdin, "{}", riga_da_comando(&avvia)).unwrap();

    let (da, mut esito) = (Instant::now(), None::<(Esito, Duration)>);
    loop {
        assert!(da.elapsed() < ATTESA, "il giro non finisce");
        match eventi.recv_timeout(Duration::from_secs(5)) {
            Ok(Evento::Pronto { .. }) | Err(RecvTimeoutError::Timeout) => {}
            // `file` arriva a tutti i file con la prima visita e al doppio con la seconda: poi si confronta.
            Ok(Evento::Avanzamento { file, .. }) => {
                let m = figlio.memoria();
                println!("{:>5.0?} s  file {file:>6}  privata {:>5.1} MB  in RAM {:>5.1} MB", da.elapsed().as_secs(), mb(m.PagefileUsage), mb(m.WorkingSetSize));
            }
            Ok(Evento::Esito(e)) => esito = Some((e, da.elapsed())),
            Ok(altro) => panic!("{altro:?}"),
            // Uscito, dopo aver riscritto l'indice.
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let codice = figlio.0.wait().unwrap().code();
    let (durata, m) = (da.elapsed(), figlio.memoria());
    let (e, all_esito) = esito.expect("nessun esito");
    println!(
        "picco: privata {:.1} MB, in RAM {:.1} MB; {} page fault; esito dopo {:.1} s, uscita dopo {:.1} s",
        mb(m.PeakPagefileUsage), mb(m.PeakWorkingSetSize), m.PageFaultCount, all_esito.as_secs_f64(), durata.as_secs_f64()
    );
    let righe = BufReader::new(File::open(dati.join("disco-indice.jsonl")).unwrap()).lines().count();
    // Se il giro avesse saltato qualcosa, la misura non varrebbe.
    assert_eq!(codice, Some(0));
    assert!(e.completo && e.versioni.is_empty(), "{e:?}");
    let n = e.contatori;
    assert_eq!((n.file, n.solo_cloud, n.negati, n.recenti, n.cambiati, n.nomi_illeggibili), ((c.file + SCARICATI) as u64, 0, 0, 0, 0, 0));
    assert_eq!((e.scaricati.len(), e.scaricati_fuori), (SCARICATI_MASSIMI, (SCARICATI - SCARICATI_MASSIMI) as u64));
    assert!(e.scaricati.iter().all(|s| s.sito.as_deref() == Some("scaricamenti.inventati.example")));
    let gruppi = if c.gruppi == 1 { 1 } else { (c.gruppi + 1).min(GRUPPI_MASSIMI) };
    assert_eq!(e.doppioni.iter().map(|g| g.file.len()).collect::<Vec<_>>(), vec![FILE_PER_GRUPPO; gruppi]);
    assert_eq!(e.doppioni_fuori, (c.file + SCARICATI - gruppi * FILE_PER_GRUPPO) as u64);
    // Durante il giro le voci dei file spariti tengono il posto; alla fine si dimenticano.
    let spariti = if numero == 1 { c.voci } else { 0 };
    assert_eq!(righe, (c.file + SCARICATI).min(INDICE_PIENO - spariti));
    m.PeakPagefileUsage
}

/// Per vedere in pochi secondi che la misura funziona.
#[test]
#[ignore = "si lancia a mano"]
fn pochi_file() {
    misura(Caso { file: 3_000, per_cartella: 1_000, voci: 2_000, gruppi: 1, giri: 2 });
    misura(Caso { file: 1_000, per_cartella: 1_000, voci: 2_000, gruppi: 10, giri: 1 });
}

/// Il cancello: tutti da confrontare, tutti uguali, e l'indice già pieno.
#[test]
#[ignore = "si lancia a mano, con 4 GB liberi"]
fn tanti_file() {
    misura(Caso { file: 200_000, per_cartella: 1_000, voci: INDICE_PIENO, gruppi: 1, giri: 1 });
}

#[test]
#[ignore = "si lancia a mano, con 4 GB liberi"]
fn una_cartella_sola() {
    misura(Caso { file: 100_000, per_cartella: 100_000, voci: 0, gruppi: 1, giri: 1 });
}

#[test]
#[ignore = "si lancia a mano, con 4 GB liberi"]
fn indice_pieno() {
    misura(Caso { file: 50_000, per_cartella: 1_000, voci: INDICE_PIENO, gruppi: 1, giri: 1 });
}

/// L'esito più grande: tutti i gruppi che ci stanno, tutti pieni, con l'impronta di ogni file, e l'indice già pieno.
#[test]
#[ignore = "si lancia a mano, con 4 GB liberi"]
fn molti_gruppi() {
    misura(Caso { file: 50_000, per_cartella: 1_000, voci: INDICE_PIENO, gruppi: GRUPPI_MASSIMI, giri: 1 });
}

/// Il giro di ogni giorno (R37): le impronte dei file ci sono già tutte, e riempiono l'indice.
#[test]
#[ignore = "si lancia a mano, con 4 GB liberi: crea 450.000 file e dura un'ora"]
fn secondo_giro() {
    misura(Caso { file: INDICE_PIENO - SCARICATI, per_cartella: 1_000, voci: 0, gruppi: 1, giri: 2 });
}
