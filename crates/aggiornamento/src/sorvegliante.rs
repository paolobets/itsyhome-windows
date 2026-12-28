//! Il sorvegliante (spec §5.5, punti 4e e 4f): scambia i file, avvia la versione nuova e aspetta che
//! dica di essere sana. Se non lo fa la ferma e rimette quella di prima.
//!
//! Isola nuova lo dice accendendo un evento con nome, che il sorvegliante crea prima di toccare i
//! file. Che Windows lasci rinominare l'eseguibile di un processo vivo, quello del sorvegliante
//! compreso, non è scritto in nessuna pagina ufficiale trovata: lo dimostra la prova
//! `rinomina_mentre_gira`.
//!
//! Fuori da Windows l'evento non si può creare, quindi `installa` non tocca nulla.

use crate::lucchetto::{Lucchetto, NonPreso};
use crate::scambio::{conferma, scambia, torna_indietro, EsitoInstalla, ErroreScambio, Installazione};
use crate::stato::ScambioInCorso;
use crate::versione::FILE;
use std::io;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// L'argomento con cui parte la versione nuova. Lo legge isola, che da qui prende il nome.
pub const ARGOMENTO: &str = "--dopo-aggiornamento";
/// Quanto si aspetta che la versione nuova si fermi, dopo averglielo imposto.
const FERMARSI: Duration = Duration::from_secs(10);

/// Verifica di nuovo i file pronti, li scambia, avvia la versione nuova e aspetta il suo esito. Dopo
/// `TornatoIndietro` e `NonFatto` riavviare isola spetta a chi chiama.
///
/// Tiene il lucchetto dello scambio fino alla fine, prova della versione nuova compresa. `lascia` libera
/// l'istanza unica di isola per la versione nuova: si chiama al più una volta, quando il lucchetto è già
/// nostro. Chi prendesse l'istanza da lì in poi troverebbe lo scambio in corso e uscirebbe; lasciata
/// prima, potrebbe partire davvero e tenerla alla versione nuova, che passerebbe per rotta.
pub fn installa(i: &Installazione, lascia: &mut dyn FnMut()) -> EsitoInstalla {
    installa_con(i, lascia, parte)
}

/// `installa` con l'avvio della versione nuova passato: le prove non avviano niente.
fn installa_con(i: &Installazione, lascia: &mut dyn FnMut(), parte: impl FnOnce(&Installazione, EventoSano) -> Avvio) -> EsitoInstalla {
    // Prima di tutto il resto: chi parte adesso deve trovarlo occupato.
    let _lucchetto = match Lucchetto::prendi(i.dati) {
        Ok(mio) => mio,
        Err(NonPreso::Occupato) => return EsitoInstalla::NonFatto(ErroreScambio::InCorso),
        Err(NonPreso::Errore) => return EsitoInstalla::NonFatto(ErroreScambio::Registro),
    };
    let Ok(evento) = EventoSano::crea(i.evento) else {
        return EsitoInstalla::NonFatto(ErroreScambio::Sorvegliante);
    };
    lascia();
    match scambia(i) {
        Ok(registro) => concludi(i, &registro, parte(i, evento)),
        Err(e) => EsitoInstalla::NonFatto(e),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Avvio {
    Sana,
    /// Non ha detto di essere sana.
    Ritirata {
        /// È colpa sua: non è partita, è uscita o è rimasta muta. Falso se si è guastata l'attesa, e
        /// di lei non si sa niente.
        sua: bool,
        /// Non si è lasciata fermare.
        viva: bool,
    },
}

/// Dall'avvio della versione nuova all'esito: tiene lei, o rimette quella di prima.
fn concludi(i: &Installazione, registro: &ScambioInCorso, avvio: Avvio) -> EsitoInstalla {
    match avvio {
        Avvio::Sana => {
            conferma(i.dati);
            EsitoInstalla::Sano
        }
        // Anche con la nuova ancora viva: un eseguibile che gira si lascia rinominare.
        Avvio::Ritirata { sua, viva } => match torna_indietro(i, registro, sua) {
            Ok(esclusa) => EsitoInstalla::TornatoIndietro { esclusa, viva },
            Err(_) => EsitoInstalla::NonFatto(ErroreScambio::RitornoIncompleto { viva }),
        },
    }
}

/// Avvia la versione nuova, ne aspetta l'esito e, se non è sana, la ferma.
fn parte(i: &Installazione, evento: EventoSano) -> Avvio {
    let avviata = Command::new(i.cartelle.app().join(FILE[2]))
        .arg(ARGOMENTO)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut nuova) = avviata else { return Avvio::Ritirata { sua: true, viva: false } };
    let sua = match evento.prima_del_processo(&nuova, i.limite) {
        Attesa::Sana => return Avvio::Sana,
        Attesa::NonSana => true,
        Attesa::Guasta => false,
    };
    // Con la sua maniglia, mai per nome. Che sia ferma lo dice lei, non l'esito di `kill`; e non la si
    // aspetta all'infinito.
    let _ = nuova.kill();
    let inizio = Instant::now();
    while !matches!(nuova.try_wait(), Ok(Some(_))) {
        if inizio.elapsed() > FERMARSI {
            return Avvio::Ritirata { sua, viva: true };
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Avvio::Ritirata { sua, viva: false }
}

/// Come è finita l'attesa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// Fuori da Windows non si aspetta niente: resta solo `Guasta`.
#[cfg_attr(not(windows), allow(dead_code))]
enum Attesa {
    Sana,
    /// È uscita, o è passato il limite.
    NonSana,
    /// L'attesa non è riuscita: della versione nuova non si sa niente.
    Guasta,
}

/// L'evento con cui la versione nuova dice di essere sana.
pub struct EventoSano {
    #[cfg(windows)]
    maniglia: isize,
}

#[cfg(windows)]
impl EventoSano {
    /// Lo crea, spento. Uno con lo stesso nome che c'è già è un errore: potrebbe essere acceso, o di
    /// un altro sorvegliante.
    pub fn crea(nome: &str) -> io::Result<EventoSano> {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateEventW;
        let largo = largo(nome);
        // SAFETY: nome terminato da zero; ripristino manuale (acceso resta acceso), spento.
        let maniglia = unsafe { CreateEventW(std::ptr::null(), 1, 0, largo.as_ptr()) };
        // SAFETY: letto subito dopo, nessun'altra chiamata in mezzo.
        let errore = unsafe { GetLastError() };
        if maniglia == 0 {
            return Err(io::Error::from_raw_os_error(errore as i32));
        }
        // Da qui la maniglia si chiude comunque, col `Drop`.
        let evento = EventoSano { maniglia };
        if errore == ERROR_ALREADY_EXISTS {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(evento)
    }

    /// Se è acceso, senza aspettare.
    pub fn acceso(&self) -> bool {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        // SAFETY: maniglia nostra, valida finché vive `self`.
        unsafe { WaitForSingleObject(self.maniglia, 0) == WAIT_OBJECT_0 }
    }

    /// Lo accende; falso se nessuno lo aspetta.
    pub fn segnala(nome: &str) -> bool {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
        let largo = largo(nome);
        // SAFETY: nome terminato da zero; la maniglia aperta è nostra e si chiude una volta.
        unsafe {
            let evento = OpenEventW(EVENT_MODIFY_STATE, 0, largo.as_ptr());
            if evento == 0 {
                return false;
            }
            let acceso = SetEvent(evento) != 0;
            CloseHandle(evento);
            acceso
        }
    }

    /// Aspetta che si accenda, che `figlio` esca o che passi `limite`.
    fn prima_del_processo(self, figlio: &Child, limite: Duration) -> Attesa {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: la maniglia di `figlio` è valida per tutta l'attesa: è in prestito.
        unsafe { self.prima_di(figlio.as_raw_handle() as isize, limite) }
    }

    /// L'evento finisce con l'attesa, prima che qualcuno fermi o tolga la versione nuova: da lì
    /// `segnala` le dice falso.
    ///
    /// # Safety
    /// `processo` non si chiude durante l'attesa.
    unsafe fn prima_di(self, processo: isize, limite: Duration) -> Attesa {
        // SAFETY: `self` vive fino al ritorno; per `processo` lo assicura chi chiama.
        unsafe { aspetta(self.maniglia, processo, limite) }
    }
}

/// # Safety
/// Nessuna delle due maniglie si chiude durante l'attesa.
#[cfg(windows)]
unsafe fn aspetta(evento: isize, processo: isize, limite: Duration) -> Attesa {
    use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::WaitForMultipleObjects;
    const USCITA: u32 = WAIT_OBJECT_0 + 1;
    // L'evento per primo: se tutti e due sono pronti Windows dà l'indice più basso, e chi ha detto di
    // essere sano e poi è uscito resta sano (D10).
    let maniglie = [evento, processo];
    // `u32::MAX` vorrebbe dire senza limite.
    let millis = u32::try_from(limite.as_millis()).unwrap_or(u32::MAX).min(u32::MAX - 1);
    // SAFETY: due maniglie valide per tutta l'attesa, lo assicura chi chiama.
    match unsafe { WaitForMultipleObjects(2, maniglie.as_ptr(), 0, millis) } {
        WAIT_OBJECT_0 => Attesa::Sana,
        USCITA | WAIT_TIMEOUT => Attesa::NonSana,
        _ => Attesa::Guasta,
    }
}

#[cfg(windows)]
impl Drop for EventoSano {
    fn drop(&mut self) {
        // SAFETY: maniglia nostra, valida, chiusa solo qui.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.maniglia) };
    }
}

#[cfg(windows)]
fn largo(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[cfg(not(windows))]
impl EventoSano {
    pub fn crea(_nome: &str) -> io::Result<EventoSano> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn acceso(&self) -> bool {
        false
    }

    pub fn segnala(_nome: &str) -> bool {
        false
    }

    fn prima_del_processo(self, _figlio: &Child, _limite: Duration) -> Attesa {
        Attesa::Guasta
    }
}

/// La decisione dopo l'avvio, senza avviare niente: gira su ogni sistema.
#[cfg(test)]
mod test_esito {
    use super::*;
    use crate::scambio::banco::{di, Banco};
    use crate::scambio::RinominaVera;
    use crate::stato::Stato;

    /// Scambia, poi conclude come se l'avvio fosse andato così.
    fn dopo(b: &Banco, avvio: Avvio) -> EsitoInstalla {
        let i = b.installazione(&RinominaVera);
        let registro = scambia(&i).unwrap();
        assert!(b.app() == di(&b.nuovo));
        concludi(&i, &registro, avvio)
    }

    #[test]
    fn esito_di_ogni_avvio() {
        let b = Banco::nuovo();
        assert_eq!(dopo(&b, Avvio::Sana), EsitoInstalla::Sano);
        assert!(b.app() == di(&b.nuovo));
        assert_eq!(b.stato(), Stato { pronta: None, ..b.stato_prima() });
        for viva in [false, true] {
            let b = Banco::nuovo();
            assert_eq!(dopo(&b, Avvio::Ritirata { sua: true, viva }), EsitoInstalla::TornatoIndietro { esclusa: true, viva });
            assert!(b.app() == b.vecchi());
            assert!(b.stato().escluse.contains(&b.nuovo.versione) && b.stato().pronta.is_none());
            // Un guasto nostro non condanna la versione: resta pronta com'era.
            let b = Banco::nuovo();
            assert_eq!(dopo(&b, Avvio::Ritirata { sua: false, viva }), EsitoInstalla::TornatoIndietro { esclusa: false, viva });
            assert!(b.app() == b.vecchi() && b.pronta() == di(&b.nuovo));
            assert_eq!(b.stato(), b.stato_prima());
            // Non si riesce a tornare: che sia ancora viva si deve sapere lo stesso.
            let b = Banco::nuovo();
            let i = b.installazione(&RinominaVera);
            let registro = scambia(&i).unwrap();
            std::fs::remove_file(b.cartelle.precedente().join(FILE[2])).unwrap();
            let incompleto = EsitoInstalla::NonFatto(ErroreScambio::RitornoIncompleto { viva });
            assert_eq!(concludi(&i, &registro, Avvio::Ritirata { sua: true, viva }), incompleto);
        }
    }

    /// Uno scambio per volta: chi trova il lucchetto occupato non tocca niente, nemmeno per rimettere a
    /// posto lo scambio aperto dell'altro.
    #[test]
    fn lucchetto_occupato() {
        let b = Banco::nuovo();
        let i = b.installazione(&RinominaVera);
        scambia(&i).unwrap();
        let foto = || (b.app(), b.pronta(), b.precedente());
        let (prima, stato) = (foto(), b.stato());
        let altrui = crate::lucchetto::Lucchetto::prendi(&b.dati).unwrap();
        let mai = |_: &Installazione, _: EventoSano| -> Avvio { panic!("avvia la versione nuova") };
        let mut lasciata = false;
        assert_eq!(installa_con(&i, &mut || lasciata = true, mai), EsitoInstalla::NonFatto(ErroreScambio::InCorso));
        assert!(!lasciata, "l'istanza serve ancora a chi la tiene");
        assert!(foto() == prima);
        assert_eq!(b.stato(), stato);
        drop(altrui);
        // Se il lucchetto non si può prendere non si comincia.
        let b = Banco::nuovo();
        std::fs::create_dir(b.dati.join("aggiornamento.lock")).unwrap();
        assert_eq!(installa_con(&b.installazione(&RinominaVera), &mut || lasciata = true, mai), EsitoInstalla::NonFatto(ErroreScambio::Registro));
        assert!(!lasciata);
        assert!(b.app() == b.vecchi());
    }
}

#[cfg(all(test, windows))]
mod test {
    use super::*;
    use crate::scambio::banco::{dentro, di, vuota, Banco};
    use crate::scambio::{scambia, Rinomina, RinominaVera};
    use crate::stato::Stato;
    use crate::processi_di_prova::{avvia, evento_unico, nuovo_finto, solo_su_github};
    use crate::versione::FILE;
    use std::path::{Path, PathBuf};
    use std::time::Instant;

    /// Quanto si aspetta ciò che deve arrivare: il primo avvio di un eseguibile nuovo può essere lento.
    const LARGO: Duration = Duration::from_secs(20);

    const NON_PARTITA: EsitoInstalla = EsitoInstalla::TornatoIndietro { esclusa: true, viva: false };

    /// Windows non apre in scrittura l'eseguibile di un processo vivo (errore 32).
    fn in_esecuzione(exe: &Path) -> bool {
        std::fs::OpenOptions::new().write(true).open(exe).is_err_and(|e| e.raw_os_error() == Some(32))
    }

    /// Aspetta al più 10 secondi: chi controlla i file (un antivirus) può tenerli per un attimo. Il
    /// finto vive più a lungo, quindi uno rimasto vivo si vede lo stesso.
    fn entro_poco(mut vero: impl FnMut() -> bool) -> bool {
        let inizio = Instant::now();
        while !vero() {
            if inizio.elapsed() > Duration::from_secs(10) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// Un eseguibile appena scritto, avviato o fermato può non lasciarsi spostare per un attimo: qui si
    /// insiste. Nel prodotto ci pensano i tentativi del ritorno, che nelle prove durano pochissimo.
    struct Paziente;

    impl Rinomina for Paziente {
        fn rinomina(&self, da: &Path, a: &Path) -> io::Result<()> {
            let mut esito = std::fs::rename(da, a);
            entro_poco(|| {
                if esito.is_err() {
                    esito = std::fs::rename(da, a);
                }
                esito.is_ok()
            });
            esito
        }
    }

    /// Un banco la cui versione nuova è `nuovo_finto`, coi tre nomi. Alla fine, anche se la prova
    /// fallisce, dice basta al processo finto e aspetta che sia finito davvero.
    struct Prova {
        b: Banco,
    }

    impl Prova {
        fn nuova(comportamento: &str) -> Option<Prova> {
            let exe = nuovo_finto()?;
            // Un byte in coda non cambia che cosa fa un eseguibile, ma i tre file sono diversi.
            let nuovi = [1, 2, 3].map(|n| [exe.as_slice(), &[n]].concat());
            let mut b = Banco::con([vec![21; 30], vec![22; 4_000], vec![23; 90_000]], nuovi);
            b.evento = evento_unico();
            std::fs::write(b.cartelle.app().join("comportamento.txt"), comportamento.replace("EVENTO", &b.evento)).unwrap();
            Some(Prova { b })
        }

        fn argomenti(&self) -> String {
            std::fs::read_to_string(self.b.cartelle.app().join("argomenti.txt")).unwrap()
        }

        fn tornata_indietro(&self) {
            let b = &self.b;
            assert!(b.app() == b.vecchi(), "i file di prima");
            // In `.scartata`; o ancora fra le pronte, se lì per lì non si sono lasciati spostare: li
            // toglie poi `pulisci`.
            let posti = [b.cartelle.scartata(), b.cartelle.pronta(b.nuovo.versione)];
            let da_parte = || {
                let [scartati, pronti] = posti.each_ref().map(|p| dentro(p));
                scartati.into_iter().zip(pronti).map(|(s, p)| s.or(p)).eq(di(&b.nuovo))
            };
            assert!(entro_poco(da_parte), "i nuovi da parte");
            assert!(entro_poco(|| !posti.iter().any(|p| in_esecuzione(&p.join(FILE[2])))), "la versione nuova gira ancora");
            let mut escluse = b.stato_prima().escluse;
            escluse.push(b.nuovo.versione);
            assert_eq!(b.stato(), Stato { pronta: None, escluse, non_partite: vec![b.nuovo.versione], ..b.stato_prima() });
        }
    }

    impl Drop for Prova {
        fn drop(&mut self) {
            let c = &self.b.cartelle;
            let _ = std::fs::write(c.app().join("basta.txt"), "");
            let posti = [c.app().to_owned(), c.scartata(), c.precedente(), c.pronta(self.b.nuovo.versione)];
            let inizio = Instant::now();
            // Da solo il finto finisce in 30 secondi.
            while posti.iter().any(|p| in_esecuzione(&p.join(FILE[2]))) && inizio.elapsed() < Duration::from_secs(35) {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    #[test]
    fn nuovo_sano() {
        let Some(mut p) = Prova::nuova("sano\nEVENTO") else { return };
        p.b.limite = LARGO;
        let b = &p.b;
        assert_eq!(installa(&b.installazione(&Paziente), &mut || ()), EsitoInstalla::Sano);
        assert!(b.app() == di(&b.nuovo));
        assert!(b.precedente() == b.vecchi());
        assert_eq!(b.stato(), Stato { pronta: None, ..b.stato_prima() });
        assert_eq!(p.argomenti(), "--dopo-aggiornamento");
        assert!(in_esecuzione(&b.cartelle.app().join(FILE[2])), "la versione sana resta aperta");
    }

    #[test]
    fn nuovo_che_esce() {
        for codice in [1, 0] {
            let Some(mut p) = Prova::nuova(&format!("esce\n{codice}")) else { return };
            p.b.limite = LARGO;
            let inizio = Instant::now();
            assert_eq!(installa(&p.b.installazione(&Paziente), &mut || ()), NON_PARTITA, "{codice}");
            assert!(inizio.elapsed() < LARGO, "{codice}: ha aspettato il limite invece dell'uscita");
            assert_eq!(p.argomenti(), "--dopo-aggiornamento");
            p.tornata_indietro();
        }
    }

    #[test]
    fn nuovo_muto() {
        let Some(p) = Prova::nuova("muto") else { return };
        let inizio = Instant::now();
        assert_eq!(installa(&p.b.installazione(&Paziente), &mut || ()), NON_PARTITA);
        let durata = inizio.elapsed();
        assert!(p.b.limite <= durata && durata < LARGO, "{durata:?}");
        p.tornata_indietro();
    }

    #[test]
    fn nuovo_non_eseguibile() {
        if solo_su_github().is_none() {
            return;
        }
        let mut b = Banco::con([vec![21; 30], vec![22; 4_000], vec![23; 90_000]], [vec![1; 9], vec![2; 9], b"non sono un programma".to_vec()]);
        b.evento = evento_unico();
        b.limite = LARGO;
        let p = Prova { b };
        let inizio = Instant::now();
        assert_eq!(installa(&p.b.installazione(&Paziente), &mut || ()), NON_PARTITA);
        assert!(inizio.elapsed() < LARGO);
        p.tornata_indietro();
    }

    /// L'unica dimostrazione che Windows lascia rinominare un eseguibile mentre gira (nessuna pagina
    /// ufficiale lo dice): è quello che fa isola con se stessa.
    #[test]
    fn rinomina_mentre_gira() {
        let Some(exe) = nuovo_finto() else { return };
        let vecchi = [4, 5, 6].map(|n| [exe.as_slice(), &[n]].concat());
        let p = Prova { b: Banco::con(vecchi, [vec![1; 9], vec![2; 9], vec![3; 9]]) };
        let b = &p.b;
        std::fs::write(b.cartelle.app().join("comportamento.txt"), "muto").unwrap();
        // Tutti e tre girano, come isola, la gestione e un aiutante in attesa.
        let mut vivi = FILE.map(|nome| avvia(&b.cartelle.app().join(nome)));
        // Appena avviato, uno può non lasciarsi spostare per un attimo: lo scambio dà `File`, rimette
        // tutto com'era, e si ritenta. Con la rinomina vera: è lei che si vuole dimostrare.
        assert!(entro_poco(|| match scambia(&b.installazione(&RinominaVera)) {
            Ok(_) => true,
            Err(e) => {
                assert_eq!(e, ErroreScambio::File);
                assert!(b.app() == b.vecchi() && b.pronta() == di(&b.nuovo), "non è tornato com'era");
                assert_eq!(b.stato(), b.stato_prima());
                // Se uno è stato rimesso in copia, quello installato non gira più: si riavvia.
                for (nome, vivo) in FILE.iter().zip(&mut vivi) {
                    let installato = b.cartelle.app().join(nome);
                    if !in_esecuzione(&installato) {
                        *vivo = avvia(&installato);
                    }
                }
                false
            }
        }));
        assert!(b.app() == di(&b.nuovo));
        let precedente: PathBuf = b.cartelle.precedente();
        for (nome, vivo) in FILE.iter().zip(&mut vivi) {
            assert!(vivo.0.try_wait().unwrap().is_none(), "{nome} non gira più: la prova non dimostra niente");
            assert!(in_esecuzione(&precedente.join(nome)), "{nome}");
        }
        assert!(b.precedente() == b.vecchi());
    }

    /// Come `rinomina_mentre_gira`, al contrario: D12, un aiutante che gira ancora da `.precedente`.
    #[test]
    fn precedente_che_gira_va_in_scartata() {
        let Some(exe) = nuovo_finto() else { return };
        let p = Prova { b: Banco::nuovo() };
        let c = &p.b.cartelle;
        let fermo = c.precedente();
        std::fs::create_dir_all(&fermo).unwrap();
        std::fs::write(fermo.join(FILE[0]), exe).unwrap();
        std::fs::write(fermo.join("comportamento.txt"), "muto").unwrap();
        let vivo = avvia(&fermo.join(FILE[0]));
        assert!(scambia(&p.b.installazione(&RinominaVera)).is_ok());
        // In `.precedente`, o in `.precedente-2` se l'aiutante lì per lì non si è lasciato spostare.
        assert!(p.b.precedente() == p.b.vecchi());
        // Con lo scambio ancora aperto non pulirebbe niente.
        conferma(&p.b.dati);
        // Prima o poi ci va, e finché gira ci resta: si riprova al prossimo avvio.
        assert!(entro_poco(|| {
            crate::scambio::pulisci(c, &p.b.dati, None);
            in_esecuzione(&c.scartata().join(FILE[0]))
        }));
        assert!(p.b.precedente() == p.b.vecchi());
        drop(vivo);
        assert!(entro_poco(|| {
            crate::scambio::pulisci(c, &p.b.dati, None);
            !c.scartata().exists()
        }));
    }

    /// D10: chi ha detto di essere sano e poi è uscito resta sano, anche se le due cose si vedono
    /// insieme.
    #[test]
    fn sano_e_poi_uscito_vale_sano() {
        let Some(p) = Prova::nuova("esce\n0") else { return };
        let app = p.b.cartelle.app();
        std::fs::write(app.join(FILE[2]), nuovo_finto().unwrap()).unwrap();
        let mut finito = avvia(&app.join(FILE[2]));
        finito.0.wait().unwrap();
        let evento = EventoSano::crea(&p.b.evento).unwrap();
        assert_eq!(evento.prima_del_processo(&finito.0, LARGO), Attesa::NonSana, "uscito senza dire nulla");
        let evento = EventoSano::crea(&p.b.evento).unwrap();
        assert!(EventoSano::segnala(&p.b.evento));
        assert_eq!(evento.prima_del_processo(&finito.0, LARGO), Attesa::Sana);
    }

    /// L'attesa senza avviare niente: al posto del processo c'è un altro evento, acceso = uscito.
    #[test]
    fn esiti_dell_attesa() {
        let nomi = [evento_unico(), evento_unico()];
        let [evento, processo] = [&nomi[0], &nomi[1]].map(|n| EventoSano::crea(n).unwrap());
        // SAFETY: le maniglie vere restano aperte fino alla fine della prova; quella nulla non è di
        // nessuno, e Windows la rifiuta.
        let attesa = |e: isize, limite| unsafe { aspetta(e, processo.maniglia, limite) };
        let poco = Duration::from_millis(30);
        assert_eq!(attesa(evento.maniglia, poco), Attesa::NonSana, "muta");
        assert_eq!(attesa(0, poco), Attesa::Guasta, "non è colpa sua");
        assert!(EventoSano::segnala(&nomi[1]));
        let inizio = Instant::now();
        assert_eq!(attesa(evento.maniglia, LARGO), Attesa::NonSana, "uscita");
        assert!(inizio.elapsed() < LARGO);
        assert!(EventoSano::segnala(&nomi[0]));
        assert_eq!(attesa(evento.maniglia, LARGO), Attesa::Sana, "sana, e poi uscita (D10)");
    }

    /// Chi ha smesso di aspettare non si lascia più dire «sono sana»: la versione nuova, se risponde mentre
    /// la si ferma o la si toglie, deve sapere che non la ascolta nessuno.
    #[test]
    fn chi_ha_rinunciato_non_ascolta_piu() {
        let nomi = [evento_unico(), evento_unico()];
        let [evento, processo] = [&nomi[0], &nomi[1]].map(|n| EventoSano::crea(n).unwrap());
        // SAFETY: `processo` resta aperto fino alla fine della prova.
        assert_eq!(unsafe { evento.prima_di(processo.maniglia, Duration::from_millis(30)) }, Attesa::NonSana);
        assert!(!EventoSano::segnala(&nomi[0]));
        let evento = EventoSano::crea(&nomi[0]).expect("il nome è libero");
        assert!(EventoSano::segnala(&nomi[0]));
        // SAFETY: come sopra.
        assert_eq!(unsafe { evento.prima_di(processo.maniglia, LARGO) }, Attesa::Sana);
    }

    /// Il lucchetto è preso alla prima rinomina e ancora mentre si aspetta la versione nuova; dopo, no:
    /// chi riavvia la vecchia la farebbe uscire subito.
    #[test]
    fn lucchetto_per_tutta_l_installazione() {
        struct Guarda<'a>(&'a Path, std::cell::Cell<u32>);
        impl Rinomina for Guarda<'_> {
            fn rinomina(&self, da: &Path, a: &Path) -> io::Result<()> {
                assert_eq!(Lucchetto::prendi(self.0).unwrap_err(), NonPreso::Occupato);
                self.1.set(self.1.get() + 1);
                std::fs::rename(da, a)
            }
        }
        for sana in [true, false] {
            let mut b = Banco::nuovo();
            b.evento = evento_unico();
            let guarda = Guarda(&b.dati, Default::default());
            let i = b.installazione(&guarda);
            let mut lasciata = 0;
            let mut lascia = || {
                assert_eq!(Lucchetto::prendi(&b.dati).unwrap_err(), NonPreso::Occupato, "l'istanza lasciata prima del lucchetto");
                assert_eq!(guarda.1.get(), 0, "i file si scambiano a istanza lasciata");
                lasciata += 1;
            };
            let esito = installa_con(&i, &mut lascia, |_, _| {
                assert_eq!(crate::scambio::riprendi(&b.cartelle, &b.dati, b.nuovo.versione, &RinominaVera), crate::scambio::Ripresa::InCorso);
                if sana { Avvio::Sana } else { Avvio::Ritirata { sua: true, viva: false } }
            });
            assert_eq!(esito, if sana { EsitoInstalla::Sano } else { NON_PARTITA });
            assert!(guarda.1.get() >= 10);
            assert_eq!(lasciata, 1);
            assert!(Lucchetto::prendi(&b.dati).is_ok(), "non l'ha lasciato");
        }
    }

    /// Con uno scambio di prima rimasto aperto: `installa` lo rimette a posto col lucchetto già suo,
    /// senza scambiarlo per quello di un altro.
    #[test]
    fn installa_dopo_uno_scambio_rimasto_aperto() {
        let mut b = Banco::nuovo();
        b.evento = evento_unico();
        let i = b.installazione(&RinominaVera);
        scambia(&i).unwrap();
        assert_eq!(installa_con(&i, &mut || (), |_, _| Avvio::Sana), EsitoInstalla::Sano);
        assert!(b.app() == di(&b.nuovo) && b.precedente() == b.vecchi());
    }

    /// Un evento che c'è già potrebbe essere già acceso, o di un altro sorvegliante: non si scambia.
    #[test]
    fn evento_solo_se_nostro() {
        let nome = evento_unico();
        assert!(!EventoSano::segnala(&nome), "non c'è nessuno");
        let evento = EventoSano::crea(&nome).unwrap();
        assert!(EventoSano::crea(&nome).is_err());
        assert!(!evento.acceso());
        assert!(EventoSano::segnala(&nome));
        assert!(evento.acceso() && evento.acceso(), "guardarlo non lo spegne");
        let mut b = Banco::nuovo();
        b.evento = nome.clone();
        assert_eq!(installa(&b.installazione(&RinominaVera), &mut || ()), EsitoInstalla::NonFatto(ErroreScambio::Sorvegliante));
        assert!(b.app() == b.vecchi() && b.precedente() == vuota());
        drop(evento);
        assert!(!EventoSano::segnala(&nome));
        assert!(EventoSano::crea(&nome).is_ok());
    }
}
