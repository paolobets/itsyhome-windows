//! Le azioni sui file, ordinate da isola: un ordine per volta, a un processo che si avvia apposta ([`processi`](super::processi)).
//!
//! **Un thread solo** apre e scrive il [`Registro`], e segue il processo. Prima si scrive che si comincia, e solo dopo parte
//! l'ordine; a ogni `Comincio` si scrive `Toccata`, e solo dopo parte la conferma. Se il registro non si scrive si chiude lo
//! stdin: il file non si tocca. Il registro sta in memoria solo mentre serve.
//!
//! **Il processo non si termina mai**: può avere un file in mano. Si chiude il suo stdin, e si aspetta che finisca quel file.
//!
//! **Un esito non si perde**: il processo lo scrive nella sua ricevuta prima di dirlo. Se il registro non si lascia scrivere si
//! insiste, poi l'esito resta qui e si ritenta ogni tanto; se isola intanto si è chiusa, c'è la ricevuta. Si toglie solo quando
//! il registro ha tutto.
//!
//! All'avvio si guarda com'è finita un'azione rimasta a metà, ma solo quando il processo che la faceva non c'è più: lo dice il
//! suo file di blocco. Finché è preso si aspetta. Prima si legge la ricevuta; i posti si guardano solo per chi lì non c'è.

use std::collections::HashMap;
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use disco::indice::Blocco;
use disco::scorri::Controllo;
use disco_azioni::ARGOMENTO;
use disco_protocollo::azioni::{evento_azione_da_riga, riga_da_incarico, riga_da_risposta, EventoAzione, GenereLotto, Incarico, Lotto, Ordine, Ricevuta, Risposta, RICEVUTA};
use disco_protocollo::{Codice, Richiesta, RIGA_MASSIMA, VERSIONE};

use super::processi::{blocca, filo, prossima, Avviatore, Chi, FinoAllUscita, NonParte, Turno, Vivo, RIGA_DEL_FIGLIO};
use super::registro::{guarda, leggi_ricevuta, ripetuto, togli_ricevuta, traccia, Azione, Dove, Genere, Nuova, Registro, StatoAzione};
use super::Sistema;

/// Ogni quanto si ritenta ciò che è rimasto: un processo di prima ancora vivo, un esito da scrivere.
pub const RIPROVA: Duration = Duration::from_secs(30);

/// Fra due prove di scrittura.
const FRA_DUE_PROVE: Duration = Duration::from_millis(50);
/// Quanto si insiste per scrivere un esito nel registro.
pub const INSISTI: Duration = Duration::from_secs(3);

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
    /// [`INSISTI`].
    pub insisti: Duration,
}

/// Perché un ordine accettato non è stato eseguito. Nessun file è stato toccato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PercheNo {
    NonParte(NonParte),
    /// Il registro non si legge o non si scrive.
    Registro,
    /// La ricevuta del processo delle azioni non si legge: può dire dove sono finiti dei file, e prima di muoverne altri serve.
    Ricevuta,
    /// Uno dei file da rimettere non è fra quelli che si possono rimettere, o è chiesto due volte.
    NonSiRimette,
    /// Fermato prima di cominciare.
    Fermato,
}

impl From<NonParte> for PercheNo {
    fn from(n: NonParte) -> Self {
        Self::NonParte(n)
    }
}

/// Ciò che succede. Un ordine accettato finisce con `Finita` o `NonPartita`: da lì se ne può dare un altro.
#[derive(Debug, Clone, PartialEq)]
pub enum NovitaAzioni {
    /// La risposta a [`Azioni::elenco`]. `None` = il registro non si legge.
    Elenco(Option<Vec<Azione>>),
    /// La risposta a [`Azioni::da_avvisare`].
    DaAvvisare(Vec<Azione>),
    /// Com'è adesso un'azione. `evento` è ciò che ha detto il processo, con tutto ciò che il registro non tiene: il motivo di
    /// un file di cui non si sa più niente, o che si è perso un altro file. `None` = l'ha capito isola.
    Cambiata { azione: Box<Azione>, evento: Option<EventoAzione> },
    /// Com'è andata si sa, ma il registro non si riesce a scrivere: `azione` è com'era. Si riprova da soli, e quando riesce
    /// arriva `Cambiata`, anche dopo la fine dell'ordine. `evento` è come lì.
    RegistroNonSiScrive { azione: Box<Azione>, evento: Option<EventoAzione> },
    /// Com'è andata potrebbe dirlo la ricevuta del processo delle azioni, ma non si legge. Si riprova da soli, come sopra.
    RicevutaNonSiLegge(Box<Azione>),
    /// Si sta guardando dov'è il file di un'azione rimasta a metà: può volerci un po', e gli ordini aspettano. Poi arriva
    /// `Cambiata`, anche se non si è capito.
    Verifico(Box<Azione>),
    /// L'ordine è finito, e di ogni file si è detto com'è andata, o che il registro non si scrive. `intera` = il processo è
    /// arrivato in fondo.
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
    DaAvvisare,
    Avvisate(Vec<Azione>),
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
    /// Comincia a lavorare: prima di tutto scioglie le azioni rimaste a metà. `al_novita` gira sul thread delle azioni: deve
    /// tornare subito.
    pub fn avvia(m: Mezzi, al_novita: impl Fn(NovitaAzioni) + Send + 'static) -> Result<Self, NonParte> {
        let (invio, arrivi) = mpsc::channel();
        let (occupata, smetti, fine): (Arc<AtomicBool>, Arc<AtomicBool>, Arc<Fine>) = Default::default();
        let alla_fine = AllaFine(fine.clone());
        let (manda, libera, basta) = (invio.clone(), occupata.clone(), smetti.clone());
        filo("disco-azioni", move || {
            let _alla_fine = alla_fine;
            let Mezzi { dati, sistema, avviatore, turno, adesso, riprova, insisti } = m;
            let sistema = sistema();
            Attore {
                dati,
                sistema,
                avviatore,
                turno,
                adesso,
                riprova,
                insisti,
                arrivi,
                manda,
                occupata: libera,
                smetti: basta,
                dille: Box::new(al_novita),
                da_riguardare: false,
                da_scrivere: Vec::new(),
                guardate: HashMap::new(),
            }
            .lavora();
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
        if self.smetti.load(Ordering::SeqCst) || self.uscita() {
            return Err(NonParte::Chiuso);
        }
        if self.occupata.swap(true, Ordering::SeqCst) {
            return Err(NonParte::Occupato(Chi::Azioni));
        }
        self.invio.send(Arrivo::Fai(cosa)).map_err(|_| NonParte::Chiuso)
    }

    /// Se un ordine accettato non è ancora finito. Senza il suo thread non finirebbe mai.
    pub fn occupata(&self) -> bool {
        self.occupata.load(Ordering::SeqCst) && !self.uscita()
    }

    /// Chiede tutte le azioni del registro: arrivano con [`NovitaAzioni::Elenco`].
    pub fn elenco(&self) {
        let _ = self.invio.send(Arrivo::Elenco);
    }

    /// Chiede le azioni di cui la persona non sa ancora niente e dovrebbe: arrivano con [`NovitaAzioni::DaAvvisare`], dopo che
    /// si è guardato com'è finito ciò che era a metà. Solo senza ordini in corso.
    pub fn da_avvisare(&self) {
        let _ = self.invio.send(Arrivo::DaAvvisare);
    }

    /// La persona è stata avvisata di queste: finché non cambia ciò che se ne sa non tornano in [`da_avvisare`](Self::da_avvisare).
    /// Se il registro non si scrive tornano. Solo senza ordini in corso.
    pub fn avvisate(&self, azioni: Vec<Azione>) {
        let _ = self.invio.send(Arrivo::Avvisate(azioni));
    }

    /// Il suo thread non c'è più.
    pub fn uscita(&self) -> bool {
        *blocca(&self.fine.0)
    }

    /// Finisce il file già cominciato, e non passa agli altri.
    #[allow(dead_code)] // tolto in I2, Task 8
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
    insisti: Duration,
    arrivi: Receiver<Arrivo>,
    /// Per chi legge lo stdout del processo.
    manda: Sender<Arrivo>,
    occupata: Arc<AtomicBool>,
    smetti: Arc<AtomicBool>,
    dille: Box<dyn Fn(NovitaAzioni) + Send>,
    /// È rimasto qualcosa da scrivere o da guardare: si ritenta ogni [`riprova`](Self::riprova).
    da_riguardare: bool,
    /// Gli esiti che il registro non ha voluto. Se isola si chiude prima, sono anche nella ricevuta.
    da_scrivere: Vec<Ricevuta>,
    /// Dov'è il file delle azioni a metà già guardate. `None` = non si capisce, e non lo si rilegge fino alla prossima apertura.
    guardate: HashMap<u64, Option<Dove>>,
}

impl Attore {
    fn lavora(mut self) {
        self.finche_serve();
        // Un ordine arrivato mentre si chiudeva: chi l'ha dato deve sapere che non si fa.
        while let Ok(arrivo) = self.arrivi.try_recv() {
            if matches!(arrivo, Arrivo::Fai(_)) {
                self.occupata.store(false, Ordering::SeqCst);
                (self.dille)(NovitaAzioni::NonPartita(PercheNo::Fermato));
            }
        }
    }

    fn finche_serve(&mut self) {
        self.riguarda();
        while !self.smetti.load(Ordering::SeqCst) {
            // Se non è rimasto niente si dorme.
            let arrivo = if self.da_riguardare { self.arrivi.recv_timeout(self.riprova) } else { self.arrivi.recv().map_err(|_| RecvTimeoutError::Disconnected) };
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
                Ok(Arrivo::DaAvvisare) => (self.dille)(NovitaAzioni::DaAvvisare(self.da_avvisare().unwrap_or_default())),
                Ok(Arrivo::Avvisate(azioni)) => self.avvisate(&azioni),
                Err(RecvTimeoutError::Timeout) => self.riguarda(),
                Ok(Arrivo::Chiudi) | Err(RecvTimeoutError::Disconnected) => return,
                // Non c'è niente da fermare, e nessun processo che parli.
                Ok(Arrivo::Ferma | Arrivo::Detto(_) | Arrivo::Storto | Arrivo::Zitto) => {}
            }
        }
    }

    fn apri(&self) -> io::Result<Registro> {
        Registro::apri(&self.dati, (self.adesso)())
    }

    fn elenco(&self) {
        (self.dille)(NovitaAzioni::Elenco(self.apri().ok().map(|r| r.azioni().to_vec())));
    }

    /// Conta anche ciò che si sa e non si è riusciti a scrivere. Con un processo delle azioni ancora vivo non si sa niente.
    fn da_avvisare(&self) -> io::Result<Vec<Azione>> {
        let r = self.apri()?;
        if !r.azioni().iter().any(Azione::da_avvisare) && !self.dati.join(RICEVUTA).exists() {
            return Ok(Vec::new());
        }
        let _blocco = Blocco::delle_azioni(&self.dati).map_err(|_| io::ErrorKind::Other)?;
        let mut r = r.solo_in_memoria();
        let _ = r.dalla_ricevuta(&leggi_ricevuta(&self.dati)?.unwrap_or_default()).1;
        for (id, dove) in &self.guardate {
            if let Some(dove) = dove {
                let _ = r.verificata(*id, *dove);
            }
        }
        Ok(r.azioni().iter().filter(|a| a.da_avvisare()).cloned().collect())
    }

    fn avvisate(&self, azioni: &[Azione]) {
        let Ok(mut r) = self.apri() else { return };
        for a in azioni {
            if self.insisti(|| r.avvisata(a)).is_err() {
                return;
            }
        }
    }

    fn riguarda(&mut self) {
        self.da_riguardare = self.sciogli().is_err();
    }

    /// Scrive gli esiti rimasti, e poi guarda dove sono i file delle azioni a metà. Con un errore è rimasto qualcosa: il
    /// registro o la ricevuta non si leggono o non si scrivono, o un processo delle azioni è ancora vivo. Tenendo il suo
    /// blocco non ne può partire un altro.
    fn sciogli(&mut self) -> io::Result<()> {
        let mut r = self.apri()?;
        let a_meta = |r: &Registro| r.azioni().iter().filter(|a| a.stato == StatoAzione::NonSiSa).cloned().collect::<Vec<_>>();
        let da_guardare = a_meta(&r).iter().any(|a| self.guardate.get(&a.id) != Some(&None));
        if !da_guardare && self.da_scrivere.is_empty() && !self.dati.join(RICEVUTA).exists() {
            return Ok(());
        }
        let _blocco = Blocco::delle_azioni(&self.dati).map_err(|_| io::ErrorKind::Other)?;
        // Prima ciò che si sa: i posti si guardano solo per chi non ha lasciato detto niente.
        self.esiti_rimasti(&mut r).map_err(|_| io::ErrorKind::Other)?;
        let mut tutto = Ok(());
        for a in a_meta(&r) {
            let gia = self.guardate.get(&a.id).copied();
            let dove = match gia {
                Some(dove) => dove,
                // Guardato in un'altra apertura, e da allora non è cambiato niente: non si rilegge.
                None if a.guardata.is_some() && a.guardata == traccia(&a, &*self.sistema) => None,
                None => {
                    (self.dille)(NovitaAzioni::Verifico(Box::new(a.clone())));
                    let com_era = traccia(&a, &*self.sistema);
                    let (dove, si_legge) = guarda(&a, &*self.sistema, &Finche(self.smetti.clone()));
                    if self.smetti.load(Ordering::SeqCst) {
                        return Err(io::ErrorKind::Interrupted.into());
                    }
                    if let Some(t) = com_era.filter(|_| dove.is_none() && si_legge) {
                        // Se non si scrive, alla prossima apertura si rilegge.
                        let _ = r.guardata(a.id, t);
                    }
                    dove
                }
            };
            self.guardate.insert(a.id, dove);
            match dove.map(|dove| r.verificata(a.id, dove)) {
                Some(Ok(())) => {
                    self.guardate.insert(a.id, None);
                    self.cambiata(&r, a.id, None);
                }
                Some(Err(e)) => {
                    if gia.is_none() {
                        self.non_si_scrive(&r, a.id, None);
                    }
                    tutto = Err(e);
                }
                None if gia.is_none() => self.cambiata(&r, a.id, None),
                None => {}
            }
        }
        tutto
    }

    /// Porta nel registro gli esiti che non ha ancora, quelli rimasti qui e quelli della ricevuta, e poi la toglie. Va
    /// chiamata col blocco delle azioni: nessuno ci sta scrivendo. L'errore è [`PercheNo::Ricevuta`] o [`PercheNo::Registro`].
    fn esiti_rimasti(&mut self, r: &mut Registro) -> Result<(), PercheNo> {
        let ricevuta = leggi_ricevuta(&self.dati).map_err(|_| PercheNo::Ricevuta)?;
        let c_e = ricevuta.is_some();
        let righe: Vec<Ricevuta> = self.da_scrivere.iter().cloned().chain(ricevuta.unwrap_or_default()).collect();
        let (scritte, esito) = r.dalla_ricevuta(&righe);
        scritte.into_iter().for_each(|(id, evento)| self.cambiata(r, id, Some(evento)));
        esito.map_err(|_| PercheNo::Registro)?;
        self.da_scrivere.clear();
        if c_e {
            // Se non ci riesce non fa danni: sono righe di ordini già a posto.
            let _ = togli_ricevuta(&self.dati);
        }
        Ok(())
    }

    fn cambiata(&self, r: &Registro, id: u64, evento: Option<EventoAzione>) {
        if let Some(a) = r.azioni().iter().find(|a| a.id == id) {
            (self.dille)(NovitaAzioni::Cambiata { azione: Box::new(a.clone()), evento });
        }
    }

    fn non_si_scrive(&self, r: &Registro, id: u64, evento: Option<EventoAzione>) {
        if let Some(a) = r.azioni().iter().find(|a| a.id == id) {
            (self.dille)(NovitaAzioni::RegistroNonSiScrive { azione: Box::new(a.clone()), evento });
        }
    }

    /// Riprova a scrivere per un poco: un antivirus o una copia di riserva tengono il registro per un attimo. Se isola si
    /// chiude non si aspetta.
    fn insisti(&self, mut scrivi: impl FnMut() -> io::Result<()>) -> io::Result<()> {
        let da = Instant::now();
        loop {
            match scrivi() {
                Err(_) if da.elapsed() < self.insisti && !self.smetti.load(Ordering::SeqCst) => thread::sleep(FRA_DUE_PROVE),
                esito => return esito,
            }
        }
    }

    /// Un ordine, dall'inizio alla fine. `true` = il processo è arrivato in fondo.
    fn svolgi(&mut self, cosa: Cosa) -> Result<bool, PercheNo> {
        // Uno rimasto da un'altra apertura di isola non lo conosce nessun turno.
        let blocco = Blocco::delle_azioni(&self.dati).map_err(|e| match e {
            Codice::MotoreGiaAperto => NonParte::Occupato(Chi::Azioni),
            _ => NonParte::NonAvviato,
        })?;
        let mut r = self.apri().map_err(|_| PercheNo::Registro)?;
        // Con un esito ancora da scrivere non si muove altro.
        self.esiti_rimasti(&mut r)?;
        drop(blocco);
        let (ordine, da_fare) = self.prepara(cosa, &r)?;
        // Il numero vero si sa solo dopo averla scritta: si misura col più lungo.
        let mut incarico = Incarico { id: u64::MAX, ordine };
        if riga_da_incarico(&incarico).len() > RIGA_MASSIMA {
            return Err(NonParte::TroppoLunga.into());
        }
        let (vivo, stdout) = self.turno.prendi(Chi::Azioni, &*self.avviatore, ARGOMENTO)?;
        // Il posto è libero solo quando il processo non c'è più, e non lo si termina mai.
        let uscita = FinoAllUscita { vivo: vivo.clone(), limite: None };
        let manda = self.manda.clone();
        // Se non parte, il processo non ha ancora ricevuto niente: esce da solo.
        filo("disco-esiti", move || ascolta(stdout, &manda))?;
        let cominciate = self.pronto(&vivo).and_then(|()| da_fare.comincia(&mut r, (self.adesso)()).map_err(|_| PercheNo::Registro));
        let id = match cominciate {
            Ok(id) => id,
            Err(no) => {
                vivo.chiudi_stdin();
                self.fino_in_fondo();
                return Err(no);
            }
        };
        incarico.id = r.azioni().iter().find(|a| id.first() == Some(&a.id)).map_or(0, |a| a.ordine);
        for id in &id {
            self.guardate.remove(id);
            self.cambiata(&r, *id, None);
        }
        vivo.manda(riga_da_incarico(&incarico));
        let intera = self.segui(&vivo, &mut r, &id);
        vivo.raccogli(None);
        // Il processo non c'è più e si è letto tutto: prima ciò che ha lasciato scritto, poi di chi è rimasto senza esito si
        // dice che cosa se ne sa. Se il primo passo non riesce, il secondo sarebbe un'invenzione.
        let scritto = match Blocco::delle_azioni(&self.dati) {
            Ok(_blocco) => self.esiti_rimasti(&mut r),
            Err(_) => Err(PercheNo::Registro),
        };
        let in_corso = |a: &Azione| matches!(a.stato, StatoAzione::Cominciata | StatoAzione::Toccata);
        let senza_esito: Vec<u64> = r.azioni().iter().filter(|a| id.contains(&a.id) && in_corso(a)).map(|a| a.id).collect();
        if scritto.is_ok() {
            let _ = self.insisti(|| r.finito(&id));
        }
        drop(uscita);
        for a in r.azioni().iter().filter(|a| senza_esito.contains(&a.id)) {
            if !in_corso(a) {
                self.cambiata(&r, a.id, None);
            } else if !self.da_scrivere.iter().any(|x| (x.ordine, indice(&x.evento)) == (a.ordine, Some(a.voce))) {
                if scritto == Err(PercheNo::Ricevuta) {
                    (self.dille)(NovitaAzioni::RicevutaNonSiLegge(Box::new(a.clone())));
                } else {
                    self.non_si_scrive(&r, a.id, None);
                }
            }
        }
        self.riguarda();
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
                if ripetuto(&id) {
                    return Err(PercheNo::NonSiRimette);
                }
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
                Ok(Arrivo::Fai(_) | Arrivo::DaAvvisare | Arrivo::Avvisate(_)) => {}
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
    fn segui(&mut self, vivo: &Vivo, r: &mut Registro, id: &[u64]) -> bool {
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
                Ok(Arrivo::Fai(_) | Arrivo::DaAvvisare | Arrivo::Avvisate(_)) => {}
                Ok(Arrivo::Zitto) | Err(_) => return intera,
            }
        }
    }

    /// Scrive ciò che ha detto il processo, e solo dopo conferma. `false` = meglio non andare avanti.
    fn detto(&mut self, vivo: &Vivo, r: &mut Registro, id: &[u64], e: EventoAzione) -> bool {
        let Some(indice) = indice(&e) else { return false };
        let Some(id) = id.get(indice as usize).copied() else { return false };
        if matches!(e, EventoAzione::Comincio { .. }) {
            // Con lo stdin chiuso la conferma non partirebbe: il file non si tocca, e non si scrive che si può.
            if !vivo.aperto() {
                return false;
            }
            let scritto = r.esito(id, &e).is_ok();
            let toccata = scritto && r.azioni().iter().any(|a| a.id == id && a.stato == StatoAzione::Toccata);
            if toccata {
                vivo.manda(riga_da_risposta(&Risposta::Conferma { indice }));
            }
            self.cambiata(r, id, Some(e));
            return toccata;
        }
        // Il file si è già mosso, o si sa perché no: non deve andare perso. Se uno è già rimasto fuori non si insiste ancora.
        let scritto = if self.da_scrivere.is_empty() { self.insisti(|| r.esito(id, &e)) } else { r.esito(id, &e) };
        if scritto.is_ok() {
            self.cambiata(r, id, Some(e));
            return true;
        }
        let ordine = r.azioni().iter().find(|a| a.id == id).map_or(0, |a| a.ordine);
        self.da_scrivere.push(Ricevuta { ordine, evento: e.clone() });
        self.non_si_scrive(r, id, Some(e));
        false
    }
}

/// Di quale voce dell'ordine parla.
fn indice(e: &EventoAzione) -> Option<u32> {
    match e {
        EventoAzione::Comincio { indice, .. } | EventoAzione::Fatto { indice, .. } | EventoAzione::Rifiutato { indice, .. } => Some(*indice),
        // `Mosso` sta solo nella ricevuta: detto da chi parla non è un esito.
        EventoAzione::Pronto { .. } | EventoAzione::Mosso { .. } | EventoAzione::Finito => None,
    }
}

/// Ciò che si scrive nel registro prima di ordinare.
enum DaFare {
    Nuove(Vec<Nuova>),
    Indietro(Vec<u64>),
}

impl DaFare {
    fn comincia(self, r: &mut Registro, ora: i64) -> io::Result<Vec<u64>> {
        match self {
            Self::Nuove(n) => r.comincia(n, ora),
            Self::Indietro(id) => r.comincia_a_rimettere(&id).map(|()| id),
        }
    }
}

/// Passa ciò che dice il processo, fino in fondo.
fn ascolta(stdout: Box<dyn Read + Send>, manda: &Sender<Arrivo>) {
    let (mut stdout, mut riga) = (BufReader::new(stdout), Vec::new());
    while let Some(letta) = prossima(&mut stdout, &mut riga, RIGA_DEL_FIGLIO) {
        let _ = manda.send(letta.and_then(evento_azione_da_riga).map_or(Arrivo::Storto, Arrivo::Detto));
    }
    let _ = manda.send(Arrivo::Zitto);
}

#[cfg(test)]
mod tests {
    use super::super::processi::prove::{esempio, letta, senza_onedrive, Finti, Novita, Parte, LARGO};
    use super::super::processi::{comando, prepara, Figlio};
    use super::super::prove::Banco;
    use super::*;
    use disco_protocollo::azioni::{incarico_da_riga, riga_da_evento_azione, riga_da_ricevuta, risposta_da_riga, Motivo, Prova, Ricevuta, RICEVUTA};
    use std::fs;
    use std::io::{BufRead, Write};
    use std::os::windows::fs::OpenOptionsExt;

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
            Self::che_insiste(Duration::ZERO, prima)
        }

        fn che_insiste(insisti: Duration, prima: impl FnOnce(&Banco, &Path) + Send + 'static) -> Self {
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
            let m = Mezzi { dati: dati.path().to_owned(), sistema: Box::new(sistema), avviatore: finti.clone(), turno: turno.clone(), adesso: || ORA, riprova: Duration::from_millis(1), insisti };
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

        /// Un altro programma tiene il registro: né si legge né si scrive.
        fn tieni(&self) -> fs::File {
            fs::File::options().read(true).share_mode(0).open(self.dati.path().join("disco-registro.jsonl")).unwrap()
        }

        /// Ciò che un processo delle azioni ha lasciato scritto.
        fn ricevuta(&self) -> bool {
            self.dati.path().join(RICEVUTA).exists()
        }

        #[track_caller]
        fn non_si_scrive(&self) -> (StatoAzione, Option<EventoAzione>) {
            match self.novita.prossima() {
                NovitaAzioni::RegistroNonSiScrive { azione, evento } => (azione.stato, evento),
                altro => panic!("{altro:?}"),
            }
        }

        #[track_caller]
        fn verifico(&self) {
            assert!(matches!(self.novita.prossima(), NovitaAzioni::Verifico(a) if a.stato == StatoAzione::NonSiSa));
        }

        /// Un processo a cui è arrivato l'ordine di cestinare questi file.
        fn cestina(&self, file: &[String]) -> Parte {
            let a = self.finti.nuovo();
            self.azioni.cestina(GenereLotto::Installer, lotto(file)).unwrap();
            dice(&a, &PRONTO);
            assert!(matches!(ordine(&a), Ok(Ordine::Cestina { .. })));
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

    fn ordine(a: &Parte) -> Result<Ordine, Codice> {
        incarico_da_riga(&a.riceve().unwrap()).map(|i| i.ordine)
    }

    fn riga(ordine: u64, evento: EventoAzione) -> String {
        riga_da_ricevuta(&Ricevuta { ordine, evento })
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
        let Ok(Ordine::Cestina { genere: GenereLotto::Installer, lotto }) = ordine(&a) else { panic!() };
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

    /// Chiuse mentre l'ordine aspetta ancora: non restano occupate, e lo dicono.
    #[test]
    fn chiuse_prima_di_cominciare_non_restano_occupate() {
        let dati = tempfile::tempdir().unwrap();
        let (al_novita, novita) = Novita::nuove();
        let (via, aspetta) = mpsc::channel::<()>();
        let sistema = move || {
            aspetta.recv().unwrap();
            Box::new(Banco::nuovo()) as Box<dyn Sistema>
        };
        let m = Mezzi { dati: dati.path().to_owned(), sistema: Box::new(sistema), avviatore: Arc::new(Finti::default()), turno: Turno::default(), adesso: || ORA, riprova: RIPROVA, insisti: Duration::ZERO };
        let azioni = Azioni::avvia(m, al_novita).unwrap();
        azioni.rimetti(vec![1], super::super::richiesta(vec![])).unwrap();
        assert!(!azioni.chiudi(Duration::ZERO) && azioni.occupata());
        via.send(()).unwrap();
        assert!(azioni.chiudi(LARGO));
        assert!(!azioni.occupata(), "«Installa» aspetterebbe per sempre");
        assert_eq!(novita.prossima(), NovitaAzioni::NonPartita(PercheNo::Fermato));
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
        s.verifico();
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
        s.verifico();
        assert_eq!(s.stato(), (StatoAzione::Rifiutata(Motivo::NonRiuscito), None));
        assert_eq!(s.elenco()[0].stato, StatoAzione::Rifiutata(Motivo::NonRiuscito));
    }

    /// I2: un antivirus tiene il registro per un attimo, proprio quando il file si è mosso.
    #[test]
    fn registro_preso_e_poi_libero() {
        let s = Scena::che_insiste(LARGO, |_, _| ());
        let a = s.cestina(&vere(&["a"]));
        comincia(&a, 0);
        assert_eq!(s.stato().0, StatoAzione::Toccata);
        let tenuto = s.tieni();
        dice(&a, &fatto(0, CESTINATO));
        dice(&a, &EventoAzione::Finito);
        a.esce();
        assert!(s.novita.tace(), "non si dice fatta finché non è scritto");
        drop(tenuto);
        assert_eq!(s.stato(), (StatoAzione::Fatta, Some(fatto(0, CESTINATO))));
        assert_eq!(s.novita.prossima(), NovitaAzioni::Finita { intera: true });
        assert_eq!(s.elenco()[0].ora_in.as_deref(), Some(CESTINATO));
    }

    /// Non si libera: lo si dice, ci si ferma, e l'esito resta da scrivere.
    #[test]
    fn registro_che_non_si_libera() {
        let s = Scena::nuova();
        let a = s.cestina(&vere(&["a", "b"]));
        comincia(&a, 0);
        assert_eq!(s.stato().0, StatoAzione::Toccata);
        let tenuto = s.tieni();
        dice(&a, &fatto(0, CESTINATO));
        assert_eq!(s.non_si_scrive(), (StatoAzione::Toccata, Some(fatto(0, CESTINATO))));
        assert_eq!(a.riceve(), None, "gli altri file non si toccano");
        a.esce();
        assert_eq!(s.non_si_scrive(), (StatoAzione::Cominciata, None));
        assert_eq!(s.novita.prossima(), NovitaAzioni::Finita { intera: false });
        s.azioni.cestina(GenereLotto::Installer, lotto(&vere(&["c"]))).unwrap();
        assert_eq!(s.novita.prossima(), NovitaAzioni::NonPartita(PercheNo::Registro));
        assert_eq!(blocca(&s.finti.argomenti).len(), 1);
        drop(tenuto);
        assert_eq!(s.stato(), (StatoAzione::Fatta, Some(fatto(0, CESTINATO))));
        // Dell'altro non c'è un esito: si guarda.
        s.verifico();
        assert_eq!(s.stato(), (StatoAzione::NonSiSa, None));
        assert_eq!(s.elenco()[0].ora_in.as_deref(), Some(CESTINATO));
    }

    /// I1 e R40: isola si è chiusa con un file in mano. Riaperta legge la ricevuta, e guarda i posti solo di chi non c'è.
    #[test]
    fn all_avvio_la_ricevuta_prima_dei_posti() {
        let s = Scena::dopo(|_, dati| {
            let mut r = Registro::apri(dati, ORA).unwrap();
            let nuova = |da: &str| Nuova { genere: Genere::Installer, da: da.into(), a: String::new(), byte: 5, impronta: IMPRONTA.into() };
            let id = r.comincia(vec![nuova(r"C:\inventata\a"), nuova(r"C:\inventata\b")], ORA).unwrap();
            id.iter().zip(0..).for_each(|(id, i)| r.esito(*id, &comincio(i)).unwrap());
            let ordine = r.azioni()[0].ordine;
            let monca = &riga(ordine, fatto(1, CESTINATO))[..60];
            fs::write(dati.join(RICEVUTA), format!("\n{}\n{}\n{monca}", riga(ordine + 7, fatto(1, CESTINATO)), riga(ordine, fatto(0, CESTINATO)))).unwrap();
        });
        assert_eq!(s.stato(), (StatoAzione::Fatta, Some(fatto(0, CESTINATO))));
        s.verifico();
        assert_eq!(s.stato(), (StatoAzione::NonSiSa, None));
        let e = s.elenco();
        assert!(e[0].da_rimettere().is_some() && e[1].stato == StatoAzione::NonSiSa && !s.ricevuta());
    }

    /// Ciò che il processo non è riuscito a dire si legge appena è uscito.
    #[test]
    fn esito_solo_nella_ricevuta() {
        let s = Scena::nuova();
        let a = s.finti.nuovo();
        s.azioni.cestina(GenereLotto::Installer, lotto(&vere(&["a"]))).unwrap();
        dice(&a, &PRONTO);
        let i = incarico_da_riga(&a.riceve().unwrap()).unwrap();
        comincia(&a, 0);
        fs::write(s.dati.path().join(RICEVUTA), riga(i.id, fatto(0, CESTINATO))).unwrap();
        a.esce();
        let _ = [s.stato(), s.stato()];
        assert_eq!(s.stato(), (StatoAzione::Fatta, Some(fatto(0, CESTINATO))));
        assert_eq!(s.novita.prossima(), NovitaAzioni::Finita { intera: false });
        assert_eq!(s.elenco()[0].stato, StatoAzione::Fatta);
        assert!(!s.ricevuta());
    }

    /// R42: spento mentre rileggeva il file nel Cestino. Riaperta, isola sa dove guardare, e se è lui lo può rimettere.
    #[test]
    fn mosso_senza_esito_si_guarda_la() {
        let s = Scena::dopo(|b, dati| {
            b.cartella("cestino");
            let la = b.percorso("cestino/$Rf.txt");
            fs::write(&la, "prova").unwrap();
            let mut r = Registro::apri(dati, ORA).unwrap();
            let id = r.comincia(vec![Nuova { genere: Genere::Installer, da: b.percorso("f.txt"), a: String::new(), byte: 5, impronta: IMPRONTA.into() }], ORA).unwrap();
            r.esito(id[0], &comincio(0)).unwrap();
            fs::write(dati.join(RICEVUTA), riga(id[0], EventoAzione::Mosso { indice: 0, ora_in: la })).unwrap();
        });
        s.verifico();
        assert_eq!(s.stato(), (StatoAzione::Fatta, None));
        assert!(s.elenco()[0].da_rimettere().is_some() && !s.ricevuta());
    }

    /// n2: è la ricevuta che non si legge, non il registro. Non si muove altro.
    #[test]
    fn ricevuta_che_non_si_legge() {
        let s = Scena::nuova();
        let a = s.cestina(&vere(&["a"]));
        comincia(&a, 0);
        assert_eq!(s.stato().0, StatoAzione::Toccata);
        let dove = s.dati.path().join(RICEVUTA);
        fs::create_dir(&dove).unwrap();
        a.esce();
        assert!(matches!(s.novita.prossima(), NovitaAzioni::RicevutaNonSiLegge(a) if a.stato == StatoAzione::Toccata));
        assert_eq!(s.novita.prossima(), NovitaAzioni::Finita { intera: false });
        s.azioni.cestina(GenereLotto::Installer, lotto(&vere(&["b"]))).unwrap();
        assert_eq!(s.novita.prossima(), NovitaAzioni::NonPartita(PercheNo::Ricevuta));
        assert_eq!(blocca(&s.finti.argomenti).len(), 1);
        fs::remove_dir(&dove).unwrap();
        s.verifico();
        assert_eq!(s.stato(), (StatoAzione::NonSiSa, None));
    }

    /// n3: nemmeno si avvia il processo.
    #[test]
    fn rimetti_due_volte_lo_stesso() {
        let s = Scena::dopo(|_, dati| {
            let mut r = Registro::apri(dati, ORA).unwrap();
            let id = r.comincia(vec![Nuova { genere: Genere::Installer, da: r"C:\inventata\a".into(), a: String::new(), byte: 5, impronta: IMPRONTA.into() }], ORA).unwrap();
            r.esito(id[0], &fatto(0, CESTINATO)).unwrap();
        });
        let (prima, id) = (s.registro(), s.elenco()[0].id);
        s.finti.nuovo().esce();
        s.azioni.rimetti(vec![id, id], super::super::richiesta(vec![])).unwrap();
        assert_eq!(s.novita.prossima(), NovitaAzioni::NonPartita(PercheNo::NonSiRimette));
        assert!(blocca(&s.finti.argomenti).is_empty() && s.registro() == prima);
    }

    /// m7: all'avvio il registro è tenuto da un altro programma.
    #[test]
    fn registro_preso_all_avvio_si_ritenta() {
        let (manda, tenuto) = mpsc::channel();
        let s = Scena::dopo(move |b, dati| {
            let file = b.percorso("qui.txt");
            fs::write(&file, "prova").unwrap();
            let mut r = Registro::apri(dati, ORA).unwrap();
            let id = r.comincia(vec![Nuova { genere: Genere::Installer, da: file, a: String::new(), byte: 5, impronta: IMPRONTA.into() }], ORA).unwrap();
            r.esito(id[0], &comincio(0)).unwrap();
            manda.send(fs::File::options().read(true).share_mode(0).open(dati.join("disco-registro.jsonl")).unwrap()).unwrap();
        });
        let tenuto = tenuto.recv_timeout(LARGO).unwrap();
        s.azioni.elenco();
        assert_eq!(s.novita.prossima(), NovitaAzioni::Elenco(None));
        drop(tenuto);
        s.verifico();
        assert_eq!(s.stato(), (StatoAzione::Rifiutata(Motivo::NonRiuscito), None));
    }

    /// m1: chi ascolta va in panico con un file in mano al processo: il posto resta suo, e chi chiude aspetta.
    #[test]
    fn panico_non_libera_il_posto() {
        let (dati, finti, turno) = (tempfile::tempdir().unwrap(), Arc::new(Finti::default()), Turno::default());
        let m = Mezzi { dati: dati.path().to_owned(), sistema: Box::new(|| Box::new(Banco::nuovo())), avviatore: finti.clone(), turno: turno.clone(), adesso: || ORA, riprova: LARGO, insisti: Duration::ZERO };
        let azioni = Azioni::avvia(m, |n| assert!(!matches!(n, NovitaAzioni::Cambiata { azione, .. } if azione.stato == StatoAzione::Toccata), "panico inventato")).unwrap();
        let a = finti.nuovo();
        azioni.cestina(GenereLotto::Installer, lotto(&vere(&["a"]))).unwrap();
        dice(&a, &PRONTO);
        ordine(&a).unwrap();
        comincia(&a, 0);
        assert_eq!(a.riceve(), None, "lo stdin si chiude");
        assert!(!azioni.chiudi(Duration::from_millis(200)) && turno.in_corso() == Some(Chi::Azioni));
        a.esce();
        assert!(azioni.chiudi(LARGO) && turno.in_corso().is_none() && !a.terminato());
    }

    /// L'esempio `azioni` di `disco-azioni`: un processo vero, che fuori da `base` non guarda niente.
    struct Esempio {
        base: PathBuf,
        /// Di ciò che dice dopo il `Comincio` non arriva niente: resta solo la ricevuta.
        muto: Arc<AtomicBool>,
    }

    impl Avviatore for Esempio {
        fn avvia(&self, argomento: &str) -> std::io::Result<Box<dyn Figlio>> {
            assert_eq!(argomento, ARGOMENTO);
            let figlio = senza_onedrive(comando(&esempio("azioni"), "--prova").arg(&self.base))?;
            Ok(if self.muto.load(Ordering::SeqCst) { Box::new(Muto(figlio)) } else { Box::new(figlio) })
        }
    }

    struct Muto(std::process::Child);

    impl Figlio for Muto {
        fn stdin(&mut self) -> Option<Box<dyn Write + Send>> {
            Figlio::stdin(&mut self.0)
        }
        fn stdout(&mut self) -> Option<Box<dyn Read + Send>> {
            Some(Box::new(FinoAComincio(BufReader::new(Figlio::stdout(&mut self.0)?), false)))
        }
        fn uscito(&mut self) -> std::io::Result<bool> {
            self.0.uscito()
        }
        fn termina(&mut self) {
            panic!("le azioni non si terminano mai");
        }
    }

    struct FinoAComincio(BufReader<Box<dyn Read + Send>>, bool);

    impl Read for FinoAComincio {
        fn read(&mut self, dove: &mut [u8]) -> std::io::Result<usize> {
            if self.1 {
                return Ok(0);
            }
            let mut riga = Vec::new();
            self.0.read_until(b'\n', &mut riga)?;
            self.1 = riga.windows(8).any(|p| p == b"comincio");
            dove[..riga.len()].copy_from_slice(&riga);
            Ok(riga.len())
        }
    }

    /// La catena vera: isola, processo, blocco, ricevuta, registro. Il perimetro è quello di un giro.
    struct Catena {
        b: Banco,
        azioni: Azioni,
        novita: Novita<NovitaAzioni>,
        muto: Arc<AtomicBool>,
    }

    impl Catena {
        fn nuova() -> Self {
            let (b, muto) = (Banco::nuovo(), Arc::<AtomicBool>::default());
            let (al_novita, novita) = Novita::nuove();
            let avviatore = Arc::new(Esempio { base: b.base.clone(), muto: muto.clone() });
            // Il sistema di chi guarda i posti è un altro banco: di questi file non ne vede nessuno.
            let m = Mezzi { dati: b.dati(), sistema: Box::new(|| Box::new(Banco::nuovo())), avviatore, turno: Turno::default(), adesso: || ORA, riprova: LARGO, insisti: LARGO };
            Self { azioni: Azioni::avvia(m, al_novita).unwrap(), b, novita, muto }
        }

        fn perimetro(&self) -> Richiesta {
            prepara(&letta(&self.b, |_| ()), &self.b.dati(), &self.b).richiesta
        }

        /// Un file di tre giorni fa, e il lotto che lo contiene.
        fn lotto(&self, nome: &str) -> (PathBuf, Lotto) {
            let perimetro = self.perimetro();
            let p = PathBuf::from(self.b.percorso(nome));
            fs::write(&p, "prova").unwrap();
            let quando = std::time::SystemTime::now() - Duration::from_secs(72 * 3600);
            fs::File::options().write(true).open(&p).unwrap().set_modified(quando).unwrap();
            let modificato = disco::doppioni::secondi(fs::metadata(&p).unwrap().modified().unwrap());
            let prova = Prova { percorso: p.to_str().unwrap().into(), byte: 5, modificato, impronta: Some(IMPRONTA.into()) };
            (p, Lotto { file: vec![prova], resta: None, perimetro })
        }

        /// Le novità di un ordine, fino alla fine.
        fn fino_in_fondo(&self, intera: bool) -> Vec<(Azione, Option<EventoAzione>)> {
            let mut tutte = Vec::new();
            loop {
                match self.novita.prossima() {
                    NovitaAzioni::Cambiata { azione, evento } => tutte.push((*azione, evento)),
                    altro => {
                        assert_eq!(altro, NovitaAzioni::Finita { intera }, "{tutte:?}");
                        assert!(!self.b.dati().join(RICEVUTA).exists() && !Blocco::azioni_in_corso(&self.b.dati()));
                        return tutte;
                    }
                }
            }
        }
    }

    /// R38, in locale: un ordine che si rifiuta prima di guardare un file. La shell non viene mai chiamata.
    #[test]
    fn catena_vera_con_un_ordine_rifiutato() {
        for muto in [false, true] {
            let c = Catena::nuova();
            c.muto.store(muto, Ordering::SeqCst);
            let (p, lotto) = c.lotto("prima/a.txt");
            // Doppioni senza dire chi resta.
            c.azioni.cestina(GenereLotto::Doppioni, lotto).unwrap();
            let tutte = c.fino_in_fondo(true);
            assert_eq!(tutte.iter().map(|(a, _)| a.stato).collect::<Vec<_>>(), [StatoAzione::Cominciata, StatoAzione::Rifiutata(Motivo::Cambiato)]);
            assert_eq!(tutte[1].1, Some(no(0, Motivo::Cambiato)));
            assert!(p.exists());
            // La ricevuta non si può aprire: il processo vero non comincia.
            fs::create_dir(c.b.dati().join(RICEVUTA)).unwrap();
            c.azioni.cestina(GenereLotto::Doppioni, c.lotto("prima/b.txt").1).unwrap();
            assert_eq!(c.novita.prossima(), NovitaAzioni::NonPartita(PercheNo::Ricevuta));
        }
    }

    /// R38: la catena vera fino in fondo. Usa la shell e il Cestino veri, e quindi non gira sul PC di chi sviluppa.
    #[test]
    fn catena_vera_sposta_cestina_e_rimette() {
        let gira = std::env::var_os("CI").is_some();
        let che_cosa = if gira { "GIRA" } else { "SALTATO: gira solo su GitHub Actions (usa il Cestino vero)" };
        let _ = std::io::stderr().write_all(format!("\n{che_cosa}: catena_vera_sposta_cestina_e_rimette\n").as_bytes());
        if !gira {
            return;
        }
        let c = Catena::nuova();
        let stati = |t: &[(Azione, Option<EventoAzione>)]| t.iter().map(|(a, _)| a.stato).collect::<Vec<_>>();
        let (p, lotto) = c.lotto("prima/a.txt");
        c.azioni.sposta(lotto, c.b.percorso("seconda/nuova")).unwrap();
        let tutte = c.fino_in_fondo(true);
        assert_eq!(stati(&tutte), [StatoAzione::Cominciata, StatoAzione::Toccata, StatoAzione::Fatta], "{tutte:?}");
        let arrivo = PathBuf::from(c.b.percorso("seconda/nuova/a.txt"));
        assert!(!p.exists() && fs::read(&arrivo).unwrap() == b"prova");
        assert_eq!(tutte[2].0.ora_in.as_deref(), arrivo.to_str());

        // Da qui l'esito non arriva dallo stdout: c'è solo la ricevuta.
        c.muto.store(true, Ordering::SeqCst);
        let (p, lotto) = c.lotto("prima/b.txt");
        c.azioni.cestina(GenereLotto::Installer, lotto).unwrap();
        let tutte = c.fino_in_fondo(false);
        assert_eq!(stati(&tutte), [StatoAzione::Cominciata, StatoAzione::Toccata, StatoAzione::Fatta], "{tutte:?}");
        let fatta = tutte[2].0.clone();
        let cestinato = PathBuf::from(fatta.ora_in.clone().unwrap());
        assert!(!p.exists() && cestinato.exists() && cestinato.iter().any(|n| n.eq_ignore_ascii_case("$Recycle.Bin")));
        let r = Registro::apri(&c.b.dati(), ORA).unwrap();
        assert!(r.azioni().iter().any(|a| a.id == fatta.id && a.da_rimettere().is_some()));

        c.azioni.rimetti(vec![fatta.id], c.perimetro()).unwrap();
        let tutte = c.fino_in_fondo(false);
        assert_eq!(stati(&tutte), [StatoAzione::Cominciata, StatoAzione::Toccata, StatoAzione::Rimessa], "{tutte:?}");
        assert!(fs::read(&p).unwrap() == b"prova" && !cestinato.exists());
    }

    #[test]
    fn sposta_e_rimetti() {
        let s = Scena::nuova();
        let a = s.finti.nuovo();
        s.azioni.sposta(lotto(&vere(&["a.txt"])), r"C:\inventata\dove".into()).unwrap();
        dice(&a, &PRONTO);
        let Ok(Ordine::Sposta { dove, .. }) = ordine(&a) else { panic!() };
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
        let Ok(Ordine::Rimetti { voci, perimetro }) = ordine(&a) else { panic!() };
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
