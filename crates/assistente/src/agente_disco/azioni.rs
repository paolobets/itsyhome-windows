//! Le azioni sui file, ordinate da isola: un ordine per volta, a un processo che si avvia apposta ([`processi`](super::processi)).
//!
//! **Un thread solo** apre e scrive il [`Registro`], e segue il processo. Prima si scrive che si comincia, e solo dopo parte
//! l'ordine; a ogni `Comincio` si scrive `Toccata`, e solo dopo parte la conferma. Se il registro non si scrive si chiude lo
//! stdin: il file non si tocca. Il registro sta in memoria solo mentre serve.
//!
//! **Il processo non si termina mai**: può avere un file in mano. Si chiude il suo stdin, e si aspetta che finisca quel file.
//!
//! All'avvio si guarda com'è finita un'azione rimasta a metà, ma solo quando il processo che la faceva non c'è più: lo dice il
//! suo file di blocco. Finché è preso si aspetta.

use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use disco::indice::Blocco;
use disco::scorri::Controllo;
use disco_azioni::ARGOMENTO;
use disco_protocollo::azioni::{evento_azione_da_riga, riga_da_ordine, riga_da_risposta, EventoAzione, GenereLotto, Lotto, Ordine, Risposta};
use disco_protocollo::{Codice, Richiesta, RIGA_MASSIMA, VERSIONE};

use super::processi::{blocca, filo, prossima, Avviatore, Chi, NonParte, Turno, Vivo};
use super::registro::{guarda, Azione, Genere, Nuova, Registro, StatoAzione};
use super::Sistema;

/// Ogni quanto si riguarda se un processo rimasto da prima è finito.
pub const RIPROVA: Duration = Duration::from_secs(30);

/// Ciò che serve per lavorare.
pub struct Mezzi {
    /// La cartella di [`cartella_dati`](super::cartella_dati).
    pub dati: PathBuf,
    /// Si crea sul thread che lo usa.
    pub sistema: Box<dyn FnOnce() -> Box<dyn Sistema> + Send>,
    pub avviatore: Arc<dyn Avviatore>,
    pub turno: Turno,
    /// L'ora, in secondi Unix.
    pub adesso: fn() -> i64,
    /// [`RIPROVA`].
    pub riprova: Duration,
}

/// Perché un ordine accettato non è stato eseguito. Nessun file è stato toccato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PercheNo {
    NonParte(NonParte),
    /// Il registro non si legge o non si scrive.
    Registro,
    /// Uno dei file da rimettere non è fra quelli che si possono rimettere.
    NonSiRimette,
    /// Fermato prima di cominciare.
    Fermato,
}

impl From<NonParte> for PercheNo {
    fn from(n: NonParte) -> Self {
        Self::NonParte(n)
    }
}

/// Ciò che succede. Di ogni ordine accettato l'ultima è `Finita` o `NonPartita`: da lì se ne può dare un altro.
#[derive(Debug, Clone, PartialEq)]
pub enum NovitaAzioni {
    /// La risposta a [`Azioni::elenco`]. `None` = il registro non si legge.
    Elenco(Option<Vec<Azione>>),
    /// Com'è adesso un'azione. `evento` è ciò che ha detto il processo, con tutto ciò che il registro non tiene: il motivo di
    /// un file di cui non si sa più niente, o che si è perso un altro file. `None` = l'ha capito isola.
    Cambiata { azione: Box<Azione>, evento: Option<EventoAzione> },
    /// L'ordine è finito, e di ogni file si è detto com'è andata. `intera` = il processo è arrivato in fondo.
    Finita { intera: bool },
    NonPartita(PercheNo),
}

/// Che cosa fare.
enum Cosa {
    Nel(GenereLotto, Lotto),
    Sposta(Lotto, String),
    Rimetti(Vec<u64>, Richiesta),
}

/// Ciò che arriva al thread delle azioni.
enum Arrivo {
    // Da isola.
    Fai(Cosa),
    Elenco,
    Ferma,
    Chiudi,
    // Dal processo.
    Detto(EventoAzione),
    /// Non si capisce.
    Storto,
    /// Lo stdout è finito: di questo processo è l'ultimo.
    Zitto,
}

/// Il thread è finito.
#[derive(Default)]
struct Fine(Mutex<bool>, Condvar);

struct AllaFine(Arc<Fine>);

impl Drop for AllaFine {
    fn drop(&mut self) {
        *blocca(&self.0 .0) = true;
        self.0 .1.notify_all();
    }
}

/// Si smette di leggere i file per capire dove sono.
struct Finche(Arc<AtomicBool>);

impl Controllo for Finche {
    fn prosegui(&self) -> bool {
        !self.0.load(Ordering::SeqCst)
    }
}

/// Le azioni di isola: una sola di queste per isola. Lasciandola cadere si finisce solo il file già cominciato.
pub struct Azioni {
    invio: Sender<Arrivo>,
    occupata: Arc<AtomicBool>,
    smetti: Arc<AtomicBool>,
    fine: Arc<Fine>,
}

impl Azioni {
    /// Comincia a lavorare: prima di tutto guarda le azioni rimaste a metà. `al_novita` gira sul thread delle azioni: deve
    /// tornare subito.
    pub fn avvia(m: Mezzi, al_novita: impl Fn(NovitaAzioni) + Send + 'static) -> Result<Self, NonParte> {
        let (invio, arrivi) = mpsc::channel();
        let (occupata, smetti, fine): (Arc<AtomicBool>, Arc<AtomicBool>, Arc<Fine>) = Default::default();
        let alla_fine = AllaFine(fine.clone());
        let (manda, libera, basta) = (invio.clone(), occupata.clone(), smetti.clone());
        filo("disco-azioni", move || {
            let _alla_fine = alla_fine;
            let Mezzi { dati, sistema, avviatore, turno, adesso, riprova } = m;
            let sistema = sistema();
            Attore { dati, sistema, avviatore, turno, adesso, riprova, arrivi, manda, occupata: libera, smetti: basta, dille: Box::new(al_novita), a_meta: Vec::new() }.lavora();
        })?;
        Ok(Self { invio, occupata, smetti, fine })
    }

    /// Mette i file nel Cestino. I perimetri sono quelli di [`prepara`](super::processi::prepara), fatti adesso.
    pub fn cestina(&self, genere: GenereLotto, lotto: Lotto) -> Result<(), NonParte> {
        self.chiedi(Cosa::Nel(genere, lotto))
    }

    /// Sposta i file nella cartella `dove`.
    pub fn sposta(&self, lotto: Lotto, dove: String) -> Result<(), NonParte> {
        self.chiedi(Cosa::Sposta(lotto, dove))
    }

    /// Riporta dov'erano i file di queste azioni.
    pub fn rimetti(&self, id: Vec<u64>, perimetro: Richiesta) -> Result<(), NonParte> {
        self.chiedi(Cosa::Rimetti(id, perimetro))
    }

    /// Un ordine per volta: di uno rifiutato qui non arriva nessuna novità.
    fn chiedi(&self, cosa: Cosa) -> Result<(), NonParte> {
        if self.smetti.load(Ordering::SeqCst) {
            return Err(NonParte::Chiuso);
        }
        if self.occupata.swap(true, Ordering::SeqCst) {
            return Err(NonParte::Occupato(Chi::Azioni));
        }
        self.invio.send(Arrivo::Fai(cosa)).map_err(|_| NonParte::Chiuso)
    }

    /// Se un ordine accettato non è ancora finito.
    pub fn occupata(&self) -> bool {
        self.occupata.load(Ordering::SeqCst)
    }

    /// Chiede tutte le azioni del registro: arrivano con [`NovitaAzioni::Elenco`].
    pub fn elenco(&self) {
        let _ = self.invio.send(Arrivo::Elenco);
    }

    /// Finisce il file già cominciato, e non passa agli altri.
    pub fn ferma(&self) {
        let _ = self.invio.send(Arrivo::Ferma);
    }

    /// Come [`ferma`](Self::ferma), e poi aspetta. `true` = finito, registro compreso. `false` = c'è ancora un file in mano: si
    /// aspetta ancora, richiamandola.
    pub fn chiudi(&self, entro: Duration) -> bool {
        self.smetti.store(true, Ordering::SeqCst);
        let _ = self.invio.send(Arrivo::Chiudi);
        let finito = blocca(&self.fine.0);
        *self.fine.1.wait_timeout_while(finito, entro, |f| !*f).unwrap_or_else(PoisonError::into_inner).0
    }
}

impl Drop for Azioni {
    fn drop(&mut self) {
        self.chiudi(Duration::ZERO);
    }
}

/// Il thread delle azioni.
struct Attore {
    dati: PathBuf,
    sistema: Box<dyn Sistema>,
    avviatore: Arc<dyn Avviatore>,
    turno: Turno,
    adesso: fn() -> i64,
    riprova: Duration,
    arrivi: Receiver<Arrivo>,
    /// Per chi legge lo stdout del processo.
    manda: Sender<Arrivo>,
    occupata: Arc<AtomicBool>,
    smetti: Arc<AtomicBool>,
    dille: Box<dyn Fn(NovitaAzioni) + Send>,
    /// Le azioni di cui guardare ancora dov'è il file.
    a_meta: Vec<u64>,
}

impl Attore {
    fn lavora(mut self) {
        if let Ok(mut r) = self.apri() {
            self.a_meta = r.azioni().iter().filter(|a| a.stato == StatoAzione::NonSiSa).map(|a| a.id).collect();
            self.sciogli(&mut r);
        }
        while !self.smetti.load(Ordering::SeqCst) {
            // Solo finché un processo di prima è ancora vivo si guarda ogni tanto; se no si dorme.
            let arrivo = if self.a_meta.is_empty() { self.arrivi.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { self.arrivi.recv_timeout(self.riprova) };
            match arrivo {
                Ok(Arrivo::Fai(cosa)) => {
                    let com_e_finita = match self.svolgi(cosa) {
                        Ok(intera) => NovitaAzioni::Finita { intera },
                        Err(no) => NovitaAzioni::NonPartita(no),
                    };
                    self.occupata.store(false, Ordering::SeqCst);
                    (self.dille)(com_e_finita);
                }
                Ok(Arrivo::Elenco) => self.elenco(),
                Err(RecvTimeoutError::Timeout) => {
                    if let Ok(mut r) = self.apri() {
                        self.sciogli(&mut r);
                    }
                }
                Ok(Arrivo::Chiudi) | Err(RecvTimeoutError::Disconnected) => return,
                // Non c'è niente da fermare, e nessun processo che parli.
                Ok(Arrivo::Ferma | Arrivo::Detto(_) | Arrivo::Storto | Arrivo::Zitto) => {}
            }
        }
    }

    fn apri(&self) -> std::io::Result<Registro> {
        Registro::apri(&self.dati, (self.adesso)())
    }

    fn elenco(&self) {
        (self.dille)(NovitaAzioni::Elenco(self.apri().ok().map(|r| r.azioni().to_vec())));
    }

    /// Guarda dove sono i file di `a_meta`, se nessun processo delle azioni è ancora vivo. Tenendo il suo blocco non ne può
    /// partire un altro. Ciò che non si capisce resta «non si sa» fino alla prossima apertura.
    fn sciogli(&mut self, r: &mut Registro) {
        if self.a_meta.is_empty() {
            return;
        }
        let _blocco = match Blocco::delle_azioni(&self.dati) {
            Ok(b) => b,
            Err(Codice::MotoreGiaAperto) => return,
            Err(_) => {
                self.a_meta.clear();
                return;
            }
        };
        for id in std::mem::take(&mut self.a_meta) {
            let Some(a) = r.azioni().iter().find(|a| a.id == id && a.stato == StatoAzione::NonSiSa).cloned() else { continue };
            let Some(dove) = guarda(&a, &*self.sistema, &Finche(self.smetti.clone())) else { continue };
            // Se non si scrive vale finché isola è aperta: lo si rifà alla prossima apertura.
            let _ = r.verificata(id, dove);
            self.cambiata(r, id, None);
        }
    }

    fn cambiata(&self, r: &Registro, id: u64, evento: Option<EventoAzione>) {
        if let Some(a) = r.azioni().iter().find(|a| a.id == id) {
            (self.dille)(NovitaAzioni::Cambiata { azione: Box::new(a.clone()), evento });
        }
    }

    /// Un ordine, dall'inizio alla fine. `true` = il processo è arrivato in fondo.
    fn svolgi(&mut self, cosa: Cosa) -> Result<bool, PercheNo> {
        // Uno rimasto da un'altra apertura di isola non lo conosce nessun turno.
        match Blocco::delle_azioni(&self.dati) {
            Ok(_) => {}
            Err(Codice::MotoreGiaAperto) => return Err(NonParte::Occupato(Chi::Azioni).into()),
            Err(_) => return Err(NonParte::NonAvviato.into()),
        }
        let mut r = self.apri().map_err(|_| PercheNo::Registro)?;
        let (ordine, da_fare) = self.prepara(cosa, &r)?;
        let ordine = riga_da_ordine(&ordine);
        if ordine.len() > RIGA_MASSIMA {
            return Err(NonParte::TroppoLunga.into());
        }
        let (vivo, stdout) = self.turno.prendi(Chi::Azioni, &*self.avviatore, ARGOMENTO)?;
        let manda = self.manda.clone();
        if let Err(e) = filo("disco-esiti", move || ascolta(stdout, &manda)) {
            // Non ha ancora ricevuto niente: esce da solo.
            chiuso(&vivo);
            return Err(e.into());
        }
        let cominciate = self.pronto(&vivo).and_then(|()| da_fare.comincia(&mut r, (self.adesso)()).map_err(|_| PercheNo::Registro));
        let id = match cominciate {
            Ok(id) => id,
            Err(no) => {
                vivo.chiudi_stdin();
                self.fino_in_fondo();
                chiuso(&vivo);
                return Err(no);
            }
        };
        id.iter().for_each(|id| self.cambiata(&r, *id, None));
        vivo.manda(ordine);
        let intera = self.segui(&vivo, &mut r, &id);
        vivo.raccogli(None);
        // Il processo non c'è più e si è letto tutto: di chi è rimasto senza esito si dice che cosa se ne sa.
        let senza_esito: Vec<u64> = r.azioni().iter().filter(|a| id.contains(&a.id) && matches!(a.stato, StatoAzione::Cominciata | StatoAzione::Toccata)).map(|a| a.id).collect();
        let _ = r.finito(&id);
        chiuso(&vivo);
        senza_esito.iter().for_each(|id| self.cambiata(&r, *id, None));
        self.a_meta.extend(r.azioni().iter().filter(|a| id.contains(&a.id) && a.stato == StatoAzione::NonSiSa).map(|a| a.id));
        self.sciogli(&mut r);
        Ok(intera)
    }

    /// L'ordine per il processo, e ciò che se ne scrive nel registro, nello stesso ordine.
    fn prepara(&self, cosa: Cosa, r: &Registro) -> Result<(Ordine, DaFare), PercheNo> {
        let nuove = |l: &Lotto, genere: Genere, a: &dyn Fn(&str) -> String| {
            let una = |p: &disco_protocollo::azioni::Prova| Nuova { genere, da: p.percorso.clone(), a: a(&p.percorso), byte: p.byte, impronta: p.impronta.clone().unwrap_or_default() };
            DaFare::Nuove(l.file.iter().map(una).collect())
        };
        // Il blocco del processo e il nostro devono essere lo stesso file.
        let dati = self.dati.to_string_lossy().into_owned();
        Ok(match cosa {
            Cosa::Nel(genere, mut lotto) => {
                lotto.perimetro.dati = dati;
                let come = match genere {
                    GenereLotto::Doppioni => Genere::Doppioni,
                    GenereLotto::Installer => Genere::Installer,
                };
                let da_fare = nuove(&lotto, come, &|_| String::new());
                (Ordine::Cestina { genere, lotto }, da_fare)
            }
            Cosa::Sposta(mut lotto, dove) => {
                lotto.perimetro.dati = dati;
                // Il file d'arrivo intero: con la sola cartella, dopo un'interruzione non lo si ritroverebbe.
                let arrivo = |da: &str| Path::new(&dove).join(Path::new(da).file_name().unwrap_or_default()).to_string_lossy().into_owned();
                let da_fare = nuove(&lotto, Genere::Sposta, &arrivo);
                (Ordine::Sposta { lotto, dove }, da_fare)
            }
            Cosa::Rimetti(id, mut perimetro) => {
                perimetro.dati = dati;
                let voce = |id: &u64| r.azioni().iter().find(|a| a.id == *id)?.da_rimettere();
                let voci = id.iter().map(voce).collect::<Option<Vec<_>>>().ok_or(PercheNo::NonSiRimette)?;
                (Ordine::Rimetti { voci, perimetro }, DaFare::Indietro(id))
            }
        })
    }

    /// Aspetta che il processo dica che è lui, della versione giusta. Finché non lo dice non gli si chiede niente.
    fn pronto(&self, vivo: &Vivo) -> Result<(), PercheNo> {
        loop {
            match self.arrivi.recv() {
                Ok(Arrivo::Detto(EventoAzione::Pronto { versione: VERSIONE })) if vivo.aperto() => return Ok(()),
                Ok(Arrivo::Elenco) => self.elenco(),
                Ok(Arrivo::Ferma | Arrivo::Chiudi) => return Err(PercheNo::Fermato),
                Ok(Arrivo::Fai(_)) => {}
                Ok(Arrivo::Zitto) => {
                    // Chi aspetta la fine la deve trovare ancora.
                    let _ = self.manda.send(Arrivo::Zitto);
                    return Err(if vivo.aperto() { NonParte::NonAvviato.into() } else { PercheNo::Fermato });
                }
                Ok(Arrivo::Detto(_) | Arrivo::Storto) | Err(_) => return Err(NonParte::NonAvviato.into()),
            }
        }
    }

    /// Il processo sta uscendo senza aver ricevuto niente: ciò che dice ancora non conta.
    fn fino_in_fondo(&self) {
        loop {
            match self.arrivi.recv() {
                Ok(Arrivo::Zitto) | Err(_) => return,
                Ok(Arrivo::Elenco) => self.elenco(),
                Ok(_) => {}
            }
        }
    }

    /// Segue il processo finché parla. `true` = ha detto di aver finito.
    fn segui(&self, vivo: &Vivo, r: &mut Registro, id: &[u64]) -> bool {
        let mut intera = false;
        loop {
            match self.arrivi.recv() {
                Ok(Arrivo::Detto(EventoAzione::Finito)) => intera = true,
                Ok(Arrivo::Detto(e)) => {
                    if !self.detto(vivo, r, id, e) {
                        // Non si conferma più niente; ciò che dice ancora si scrive lo stesso.
                        vivo.chiudi_stdin();
                    }
                }
                Ok(Arrivo::Elenco) => (self.dille)(NovitaAzioni::Elenco(Some(r.azioni().to_vec()))),
                Ok(Arrivo::Ferma | Arrivo::Chiudi | Arrivo::Storto) => vivo.chiudi_stdin(),
                Ok(Arrivo::Fai(_)) => {}
                Ok(Arrivo::Zitto) | Err(_) => return intera,
            }
        }
    }

    /// Scrive ciò che ha detto il processo, e solo dopo conferma. `false` = meglio non andare avanti.
    fn detto(&self, vivo: &Vivo, r: &mut Registro, id: &[u64], e: EventoAzione) -> bool {
        let (EventoAzione::Comincio { indice, .. } | EventoAzione::Fatto { indice, .. } | EventoAzione::Rifiutato { indice, .. }) = e else { return false };
        let Some(id) = id.get(indice as usize).copied() else { return false };
        let comincia = matches!(e, EventoAzione::Comincio { .. });
        // Con lo stdin chiuso la conferma non partirebbe: il file non si tocca, e non si scrive che si può.
        if comincia && !vivo.aperto() {
            return false;
        }
        let scritto = r.esito(id, &e).is_ok();
        let toccata = r.azioni().iter().any(|a| a.id == id && a.stato == StatoAzione::Toccata);
        if comincia && scritto && toccata {
            vivo.manda(riga_da_risposta(&Risposta::Conferma { indice }));
        }
        self.cambiata(r, id, Some(e));
        scritto && (!comincia || toccata)
    }
}

/// Il processo è uscito, o esce da solo: il posto è libero solo quando non c'è più.
fn chiuso(vivo: &Vivo) {
    vivo.chiudi_stdin();
    vivo.raccogli(None);
    vivo.segna_finito();
}

/// Ciò che si scrive nel registro prima di ordinare.
enum DaFare {
    Nuove(Vec<Nuova>),
    Indietro(Vec<u64>),
}

impl DaFare {
    fn comincia(self, r: &mut Registro, ora: i64) -> std::io::Result<Vec<u64>> {
        match self {
            Self::Nuove(n) => r.comincia(n, ora),
            Self::Indietro(id) => r.comincia_a_rimettere(&id).map(|()| id),
        }
    }
}

/// Passa ciò che dice il processo, fino in fondo.
fn ascolta(stdout: Box<dyn Read + Send>, manda: &Sender<Arrivo>) {
    let (mut stdout, mut riga) = (BufReader::new(stdout), Vec::new());
    while let Some(letta) = prossima(&mut stdout, &mut riga) {
        let _ = manda.send(letta.and_then(evento_azione_da_riga).map_or(Arrivo::Storto, Arrivo::Detto));
    }
    let _ = manda.send(Arrivo::Zitto);
}

#[cfg(test)]
mod tests {
    use super::super::processi::prove::{Finti, Novita, Parte, LARGO};
    use super::super::prove::Banco;
    use super::*;
    use disco_protocollo::azioni::{ordine_da_riga, riga_da_evento_azione, risposta_da_riga, Motivo, Prova};
    use std::fs;

    const ORA: i64 = 1_800_000_000;
    /// SHA-256 di «prova».
    const IMPRONTA: &str = "6258a5e0eb772911d4f92be5b5db0e14511edbe01d1d0ddd1d5a2cb9db9a56ba";
    const CESTINATO: &str = r"C:\$Recycle.Bin\S-1-5-21-0\$RABCDEF.txt";
    const PRONTO: EventoAzione = EventoAzione::Pronto { versione: VERSIONE };

    fn comincio(indice: u32) -> EventoAzione {
        EventoAzione::Comincio { indice, impronta: Some(IMPRONTA.into()) }
    }

    fn fatto(indice: u32, ora_in: &str) -> EventoAzione {
        EventoAzione::Fatto { indice, ora_in: ora_in.into(), impronta: IMPRONTA.into() }
    }

    fn no(indice: u32, motivo: Motivo) -> EventoAzione {
        EventoAzione::Rifiutato { indice, motivo, ora_in: None, impronta: None, byte: None, perso: false }
    }

    fn lotto(file: &[String]) -> Lotto {
        let prova = |p: &String| Prova { percorso: p.clone(), byte: 5, modificato: 1, impronta: Some(IMPRONTA.into()) };
        Lotto { file: file.iter().map(prova).collect(), resta: None, perimetro: super::super::richiesta(vec![]) }
    }

    fn vere(nomi: &[&str]) -> Vec<String> {
        nomi.iter().map(|n| format!(r"C:\inventata\{n}")).collect()
    }

    /// Le azioni con un processo finto e i file in una cartella temporanea.
    struct Scena {
        dati: tempfile::TempDir,
        finti: Arc<Finti>,
        turno: Turno,
        base: PathBuf,
        azioni: Azioni,
        novita: Novita<NovitaAzioni>,
    }

    impl Scena {
        fn nuova() -> Self {
            Self::dopo(|_, _| ())
        }

        /// `prima` prepara file e registro, che il thread trova all'avvio.
        fn dopo(prima: impl FnOnce(&Banco, &Path) + Send + 'static) -> Self {
            let (dati, finti, turno) = (tempfile::tempdir().unwrap(), Arc::new(Finti::default()), Turno::default());
            let (al_novita, novita) = Novita::nuove();
            let (manda, base) = mpsc::channel();
            let qui = dati.path().to_owned();
            let sistema = move || {
                // Si crea lì: non può passare da un thread all'altro.
                let b = Banco::nuovo();
                prima(&b, &qui);
                manda.send(b.base.clone()).unwrap();
                Box::new(b) as Box<dyn Sistema>
            };
            let m = Mezzi { dati: dati.path().to_owned(), sistema: Box::new(sistema), avviatore: finti.clone(), turno: turno.clone(), adesso: || ORA, riprova: Duration::from_millis(1) };
            let azioni = Azioni::avvia(m, al_novita).unwrap();
            let base = base.recv_timeout(LARGO).unwrap();
            Self { dati, finti, turno, base, azioni, novita }
        }

        fn registro(&self) -> String {
            fs::read_to_string(self.dati.path().join("disco-registro.jsonl")).unwrap_or_default()
        }

        /// Quante righe dicono questo stato.
        fn scritte(&self, stato: &str) -> usize {
            self.registro().matches(&format!(r#""stato":"{stato}""#)).count()
        }

        fn sola_lettura(&self, si: bool) {
            let file = self.dati.path().join("disco-registro.jsonl");
            let mut permessi = fs::metadata(&file).unwrap().permissions();
            permessi.set_readonly(si);
            fs::set_permissions(file, permessi).unwrap();
        }

        /// Un processo a cui è arrivato l'ordine di cestinare questi file.
        fn cestina(&self, file: &[String]) -> Parte {
            let a = self.finti.nuovo();
            self.azioni.cestina(GenereLotto::Installer, lotto(file)).unwrap();
            dice(&a, &PRONTO);
            assert!(matches!(ordine_da_riga(&a.riceve().unwrap()), Ok(Ordine::Cestina { .. })));
            file.iter().for_each(|_| assert_eq!(self.stato(), (StatoAzione::Cominciata, None)));
            a
        }

        /// La prossima novità, che è il cambiamento di un'azione.
        #[track_caller]
        fn stato(&self) -> (StatoAzione, Option<EventoAzione>) {
            match self.novita.prossima() {
                NovitaAzioni::Cambiata { azione, evento } => (azione.stato, evento),
                altro => panic!("{altro:?}"),
            }
        }

        fn elenco(&self) -> Vec<Azione> {
            self.azioni.elenco();
            match self.novita.prossima() {
                NovitaAzioni::Elenco(Some(e)) => e,
                altro => panic!("{altro:?}"),
            }
        }
    }

    fn dice(a: &Parte, e: &EventoAzione) {
        a.dice(&riga_da_evento_azione(e));
    }

    /// Dice che comincia un file, e aspetta la conferma.
    fn comincia(a: &Parte, indice: u32) {
        dice(a, &comincio(indice));
        assert_eq!(risposta_da_riga(&a.riceve().unwrap()), Ok(Risposta::Conferma { indice }));
    }

    /// Prima si scrive e poi si ordina, prima si scrive e poi si conferma.
    #[test]
    fn registro_prima_dell_ordine_e_della_conferma() {
        let s = Scena::nuova();
        let a = s.finti.nuovo();
        s.azioni.cestina(GenereLotto::Installer, lotto(&vere(&["a", "b", "c"]))).unwrap();
        assert!(a.in_ascolto() && s.registro().is_empty(), "prima deve dire chi è");
        dice(&a, &PRONTO);
        let Ok(Ordine::Cestina { genere: GenereLotto::Installer, lotto }) = ordine_da_riga(&a.riceve().unwrap()) else { panic!() };
        assert_eq!((lotto.file.len(), Path::new(&lotto.perimetro.dati)), (3, s.dati.path()));
        assert_eq!((s.scritte("cominciata"), s.scritte("toccata")), (3, 0));
        comincia(&a, 0);
        assert_eq!(s.scritte("toccata"), 1);
        let perso_un_altro = EventoAzione::Rifiutato { indice: 1, motivo: Motivo::EliminatoPerSempre, ora_in: Some(CESTINATO.into()), impronta: Some("f00d".into()), byte: Some(9), perso: false };
        for e in [&fatto(0, CESTINATO), &perso_un_altro, &no(2, Motivo::SenzaCestino), &EventoAzione::Finito] {
            dice(&a, e);
        }
        a.esce();
        for _ in 0..3 {
            assert_eq!(s.stato(), (StatoAzione::Cominciata, None));
        }
        assert_eq!(s.stato(), (StatoAzione::Toccata, Some(comincio(0))));
        assert_eq!(s.stato(), (StatoAzione::Fatta, Some(fatto(0, CESTINATO))));
        // Il motivo arriva con tutto ciò che lo accompagna.
        assert_eq!(s.stato(), (StatoAzione::Rifiutata(Motivo::EliminatoPerSempre), Some(perso_un_altro)));
        assert_eq!(s.stato(), (StatoAzione::Rifiutata(Motivo::SenzaCestino), Some(no(2, Motivo::SenzaCestino))));
        assert_eq!(s.novita.prossima(), NovitaAzioni::Finita { intera: true });
        assert!(!s.azioni.occupata() && s.turno.in_corso().is_none() && !a.terminato());
        assert_eq!(*blocca(&s.finti.argomenti), ["--azioni-disco"]);
    }

    /// Se non si può scrivere che un file si può toccare, non si dà il permesso.
    #[test]
    fn senza_registro_niente_conferma() {
        let s = Scena::nuova();
        let a = s.cestina(&vere(&["a", "b"]));
        s.sola_lettura(true);
        dice(&a, &comincio(0));
        assert_eq!(a.riceve(), None, "lo stdin si chiude senza conferma");
        s.sola_lettura(false);
        a.esce();
        assert_eq!(s.stato(), (StatoAzione::Cominciata, Some(comincio(0))));
        for _ in 0..2 {
            assert_eq!(s.stato(), (StatoAzione::Rifiutata(Motivo::NonRiuscito), None));
        }
        assert_eq!(s.novita.prossima(), NovitaAzioni::Finita { intera: false });
    }

    #[test]
    fn senza_registro_niente_ordine() {
        let s = Scena::nuova();
        fs::write(s.dati.path().join("disco-registro.jsonl"), "").unwrap();
        s.sola_lettura(true);
        let a = s.finti.nuovo();
        s.azioni.cestina(GenereLotto::Installer, lotto(&vere(&["a"]))).unwrap();
        dice(&a, &PRONTO);
        assert_eq!(a.riceve(), None);
        assert_eq!(s.turno.in_corso(), Some(Chi::Azioni), "finché non è uscito");
        a.esce();
        assert_eq!(s.novita.prossima(), NovitaAzioni::NonPartita(PercheNo::Registro));
        s.sola_lettura(false);
    }

    #[test]
    fn versione_diversa_niente_ordine() {
        for primo in [riga_da_evento_azione(&EventoAzione::Pronto { versione: VERSIONE + 1 }), riga_da_evento_azione(&comincio(0)), "?".into()] {
            let s = Scena::nuova();
            let a = s.finti.nuovo();
            s.azioni.cestina(GenereLotto::Installer, lotto(&vere(&["a"]))).unwrap();
            a.dice(&primo);
            assert_eq!(a.riceve(), None, "{primo}");
            a.esce();
            assert_eq!(s.novita.prossima(), NovitaAzioni::NonPartita(NonParte::NonAvviato.into()));
            assert!(s.registro().is_empty());
        }
        // Morto prima di parlare, e mai partito.
        let s = Scena::nuova();
        s.finti.nuovo().esce();
        for _ in 0..2 {
            s.azioni.cestina(GenereLotto::Installer, lotto(&vere(&["a"]))).unwrap();
            assert_eq!(s.novita.prossima(), NovitaAzioni::NonPartita(NonParte::NonAvviato.into()));
        }
        assert!(s.registro().is_empty());
    }

    #[test]
    fn una_sola_azione_per_volta_e_mai_col_motore() {
        let s = Scena::nuova();
        let a = s.cestina(&vere(&["a"]));
        assert_eq!(s.azioni.sposta(lotto(&vere(&["b"])), "x".into()), Err(NonParte::Occupato(Chi::Azioni)));
        assert_eq!(s.turno.in_corso(), Some(Chi::Azioni));
        // Intanto l'elenco si può chiedere.
        assert_eq!(s.elenco().len(), 1);
        dice(&a, &no(0, Motivo::InUso));
        dice(&a, &EventoAzione::Finito);
        a.esce();
        assert_eq!(s.stato().0, StatoAzione::Rifiutata(Motivo::InUso));
        assert_eq!(s.novita.prossima(), NovitaAzioni::Finita { intera: true });

        let _m = s.finti.nuovo();
        let _motore = s.turno.prendi(Chi::Motore, &*s.finti, "x").unwrap();
        s.azioni.cestina(GenereLotto::Installer, lotto(&vere(&["a"]))).unwrap();
        assert_eq!(s.novita.prossima(), NovitaAzioni::NonPartita(NonParte::Occupato(Chi::Motore).into()));
        assert_eq!(s.elenco().len(), 1, "non si è scritto niente");
    }

    #[test]
    fn ferma_finisce_solo_il_file_cominciato() {
        let s = Scena::nuova();
        let a = s.cestina(&vere(&["a", "b"]));
        comincia(&a, 0);
        s.azioni.ferma();
        assert_eq!(a.riceve(), None);
        dice(&a, &fatto(0, CESTINATO));
        // Se cominciasse lo stesso, niente permesso e niente `Toccata`.
        dice(&a, &comincio(1));
        a.esce();
        assert_eq!(s.stato().0, StatoAzione::Toccata);
        assert_eq!(s.stato().0, StatoAzione::Fatta);
        assert_eq!(s.stato(), (StatoAzione::Rifiutata(Motivo::NonRiuscito), None));
        assert_eq!(s.novita.prossima(), NovitaAzioni::Finita { intera: false });
        assert_eq!(s.scritte("toccata"), 1);
        assert!(!a.terminato());
    }

    #[test]
    fn fermato_prima_di_cominciare() {
        let s = Scena::nuova();
        let a = s.finti.nuovo();
        s.azioni.cestina(GenereLotto::Installer, lotto(&vere(&["a"]))).unwrap();
        s.azioni.ferma();
        assert_eq!(a.riceve(), None);
        dice(&a, &PRONTO);
        a.esce();
        assert_eq!(s.novita.prossima(), NovitaAzioni::NonPartita(PercheNo::Fermato));
        assert!(s.registro().is_empty());
    }

    /// Nota 5: `false` finché un file è in mano, e il processo non si termina mai.
    #[test]
    fn chiudi_dice_il_vero_e_si_richiama() {
        let s = Scena::nuova();
        let a = s.cestina(&vere(&["a"]));
        comincia(&a, 0);
        for _ in 0..3 {
            assert!(!s.azioni.chiudi(Duration::from_millis(1)) && !s.turno.chiudi(Duration::from_millis(1)));
        }
        assert_eq!(a.riceve(), None);
        dice(&a, &fatto(0, CESTINATO));
        assert!(!s.azioni.chiudi(Duration::from_millis(1)), "ha finito il file, ma non è uscito");
        a.esce();
        assert!(s.azioni.chiudi(LARGO) && s.turno.chiudi(Duration::ZERO) && !a.terminato());
        assert_eq!(s.scritte("fatta"), 1, "il registro è a posto");
        assert_eq!(s.azioni.cestina(GenereLotto::Installer, lotto(&vere(&["a"]))), Err(NonParte::Chiuso));
    }

    /// Righe che non si capiscono: non si conferma più niente, ma di ciò che è già cominciato si scrive l'esito.
    #[test]
    fn righe_storte() {
        for storta in [&b"?\n"[..], b"\xff\xfe\n"] {
            let s = Scena::nuova();
            let a = s.cestina(&vere(&["a", "b"]));
            comincia(&a, 0);
            a.dice_grezzo(storta.to_vec());
            assert_eq!(a.riceve(), None);
            dice(&a, &fatto(0, CESTINATO));
            a.esce();
            assert_eq!([s.stato().0, s.stato().0, s.stato().0], [StatoAzione::Toccata, StatoAzione::Fatta, StatoAzione::Rifiutata(Motivo::NonRiuscito)]);
        }
        // Una voce che non c'è, o già finita: nessun permesso.
        for (prima, indice) in [(None, 7), (Some(no(0, Motivo::InUso)), 0)] {
            let s = Scena::nuova();
            let a = s.cestina(&vere(&["a"]));
            prima.iter().for_each(|e| dice(&a, e));
            dice(&a, &comincio(indice));
            assert_eq!(a.riceve(), None);
        }
    }

    /// Il processo muore dopo la conferma: finito lui, si guarda dov'è il file.
    #[test]
    fn morto_a_meta_si_guarda() {
        let s = Scena::nuova();
        let file = s.base.join("qui.txt");
        fs::write(&file, "prova").unwrap();
        let a = s.cestina(&[file.to_str().unwrap().into(), r"C:\inventata\b".into()]);
        comincia(&a, 0);
        a.esce();
        assert_eq!(s.stato().0, StatoAzione::Toccata);
        assert_eq!(s.stato(), (StatoAzione::NonSiSa, None));
        assert_eq!(s.stato(), (StatoAzione::Rifiutata(Motivo::NonRiuscito), None), "il secondo non è mai stato toccato");
        assert_eq!(s.stato(), (StatoAzione::Rifiutata(Motivo::NonRiuscito), None), "il primo è ancora al suo posto");
        assert_eq!(s.novita.prossima(), NovitaAzioni::Finita { intera: false });
        assert!(s.elenco().iter().all(|a| a.stato == StatoAzione::Rifiutata(Motivo::NonRiuscito)));
    }

    /// Nota 3: finché il processo di prima ha il suo file di blocco non si guarda e non si ordina.
    #[test]
    fn all_avvio_si_aspetta_il_processo_di_prima() {
        let (manda, blocco) = mpsc::channel();
        let s = Scena::dopo(move |b, dati| {
            let file = b.percorso("qui.txt");
            fs::write(&file, "prova").unwrap();
            let mut r = Registro::apri(dati, ORA).unwrap();
            let id = r.comincia(vec![Nuova { genere: Genere::Installer, da: file, a: String::new(), byte: 5, impronta: IMPRONTA.into() }], ORA).unwrap();
            r.esito(id[0], &comincio(0)).unwrap();
            manda.send(Blocco::delle_azioni(dati).unwrap()).unwrap();
        });
        let blocco = blocco.recv_timeout(LARGO).unwrap();
        assert_eq!(s.elenco()[0].stato, StatoAzione::NonSiSa);
        s.azioni.cestina(GenereLotto::Installer, lotto(&vere(&["a"]))).unwrap();
        assert_eq!(s.novita.prossima(), NovitaAzioni::NonPartita(NonParte::Occupato(Chi::Azioni).into()));
        assert!(blocca(&s.finti.argomenti).is_empty());
        drop(blocco);
        assert_eq!(s.stato(), (StatoAzione::Rifiutata(Motivo::NonRiuscito), None));
        assert_eq!(s.elenco()[0].stato, StatoAzione::Rifiutata(Motivo::NonRiuscito));
    }

    #[test]
    fn sposta_e_rimetti() {
        let s = Scena::nuova();
        let a = s.finti.nuovo();
        s.azioni.sposta(lotto(&vere(&["a.txt"])), r"C:\inventata\dove".into()).unwrap();
        dice(&a, &PRONTO);
        let Ok(Ordine::Sposta { dove, .. }) = ordine_da_riga(&a.riceve().unwrap()) else { panic!() };
        assert_eq!(dove, r"C:\inventata\dove");
        comincia(&a, 0);
        dice(&a, &fatto(0, r"C:\inventata\dove\a.txt"));
        dice(&a, &EventoAzione::Finito);
        a.esce();
        let _ = [s.stato(), s.stato(), s.stato()];
        assert_eq!(s.novita.prossima(), NovitaAzioni::Finita { intera: true });
        let fatta = s.elenco().remove(0);
        assert_eq!((fatta.genere, fatta.a.as_str()), (Genere::Sposta, r"C:\inventata\dove\a.txt"), "il file, non la cartella");

        // Uno che non c'è ferma tutto, e non parte niente.
        s.azioni.rimetti(vec![fatta.id, fatta.id + 1], super::super::richiesta(vec![])).unwrap();
        assert_eq!(s.novita.prossima(), NovitaAzioni::NonPartita(PercheNo::NonSiRimette));
        assert_eq!(blocca(&s.finti.argomenti).len(), 1);

        let a = s.finti.nuovo();
        s.azioni.rimetti(vec![fatta.id], super::super::richiesta(vec![])).unwrap();
        dice(&a, &PRONTO);
        let Ok(Ordine::Rimetti { voci, perimetro }) = ordine_da_riga(&a.riceve().unwrap()) else { panic!() };
        assert!(voci == [fatta.da_rimettere().unwrap()] && Path::new(&perimetro.dati) == s.dati.path());
        comincia(&a, 0);
        dice(&a, &fatto(0, r"C:\inventata\a.txt"));
        dice(&a, &EventoAzione::Finito);
        a.esce();
        assert_eq!([s.stato().0, s.stato().0, s.stato().0], [StatoAzione::Cominciata, StatoAzione::Toccata, StatoAzione::Rimessa]);
        assert_eq!(s.novita.prossima(), NovitaAzioni::Finita { intera: true });
    }

    #[test]
    fn troppi_file_non_partono() {
        let s = Scena::nuova();
        s.azioni.cestina(GenereLotto::Installer, lotto(&vec![format!(r"C:\{}", "x".repeat(1024)); 1024])).unwrap();
        assert_eq!(s.novita.prossima(), NovitaAzioni::NonPartita(NonParte::TroppoLunga.into()));
        assert!(s.registro().is_empty() && blocca(&s.finti.argomenti).is_empty());
    }
}
