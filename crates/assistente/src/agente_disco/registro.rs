//! Il registro delle azioni sui file (`disco-registro.jsonl`): una riga JSON per ogni cambio di stato, e vale l'ultima.
//!
//! Prima si scrive l'intenzione, sul disco davvero, e solo poi si ordina. Quando `disco-azioni` dice `Comincio` si scrive
//! [`StatoAzione::Toccata`], e solo poi gli si dà la conferma: il registro non resta mai indietro rispetto ai file. Un'azione
//! senza esito diventa [`StatoAzione::NonSiSa`], e si scioglie solo guardando dove sta il file ([`guarda`]); senza `Toccata`
//! non è mai avvenuta. Ciò che non si legge non si butta, e non fa perdere il resto.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use casa_core::config::{leggi_riprovando, scrivi_atomico, Extra};
use disco::impronte::{completa, esadecimale, Lettura};
use disco::perimetro::componenti;
use disco::scorri::{Controllo, Trovato};
use disco_azioni::luogo::nel_cestino;
use disco_protocollo::azioni::{ricevuta_da_riga, DaRimettere, EventoAzione, Motivo, Ricevuta, RICEVUTA};
use disco_protocollo::Nuvola;
use serde::{Deserialize, Serialize};

use super::Sistema;

const FILE: &str = "disco-registro.jsonl";
/// Dodici mesi, contando anche l'anno bisestile.
const TENUTA: i64 = 366 * 24 * 3600;
/// Se dall'ultima azione è passato più tempo di così, può essere l'orologio: non si butta niente.
pub(super) const SALTO: i64 = 60 * 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Genere {
    /// Nel Cestino, perché ne resta una copia.
    Doppioni,
    /// Nel Cestino, perché il programma è già installato o ce n'è uno più nuovo.
    Installer,
    Sposta,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatoAzione {
    /// Scritta, ma `disco-azioni` non ha ancora avuto il permesso di toccare il file.
    Cominciata,
    /// I controlli sono passati e il permesso sta per partire: da qui il file può non essere più al suo posto.
    Toccata,
    Fatta,
    Rifiutata(Motivo),
    Rimessa,
    /// Cominciata, ma com'è finita non si sa.
    NonSiSa,
}

impl StatoAzione {
    fn senza_esito(self) -> bool {
        matches!(self, Self::Cominciata | Self::Toccata | Self::NonSiSa)
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Azione {
    pub id: u64,
    /// Quando è cominciata, in secondi Unix.
    pub quando: i64,
    pub genere: Genere,
    pub da: String,
    /// Dove deve andare. Vuoto = nel Cestino, dove il nome lo sceglie Windows.
    pub a: String,
    /// Con [`impronta`](Self::impronta), il contenuto: quello di ciò che sta in `ora_in`, se è pieno.
    pub byte: u64,
    /// Vuota se non si sa.
    pub impronta: String,
    pub stato: StatoAzione,
    /// Dove sta il file, se non è in `da`.
    #[serde(default)]
    pub ora_in: Option<String>,
    /// Dove l'ha visto arrivare il processo delle azioni prima di rileggerlo, se poi non ha detto com'è andata. Che là ci sia
    /// proprio lui è da verificare: finché non lo fa [`guarda`] non si può rimettere.
    #[serde(default)]
    pub mosso_in: Option<String>,
    /// Lo si sta riportando in `da`: riguarda `Cominciata`, `Toccata` e `NonSiSa`.
    #[serde(default)]
    pub indietro: bool,
    /// Se in questa mossa si è passati da [`StatoAzione::Toccata`]: senza, il file non l'ha mosso isola.
    #[serde(default)]
    pub toccata: bool,
    /// Il numero dell'ultimo ordine di cui ha fatto parte, e il suo posto lì: gli esiti si riconoscono da questi. 0 = nessuno.
    #[serde(default)]
    pub ordine: u64,
    #[serde(default)]
    pub voce: u32,
    /// Ciò di cui la persona è già stata avvisata a modulo spento. Manca nelle righe di prima, e dopo ogni ordine nuovo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detto: Option<Saputo>,
    /// Com'erano i posti quando li si è letti senza capire dov'è il file ([`traccia`]): finché restano così non si rileggono.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guardata: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Ciò che si sa di un file: se cambia, un avviso già dato non basta più.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saputo {
    stato: StatoAzione,
    #[serde(default)]
    ora_in: Option<String>,
    #[serde(default)]
    mosso_in: Option<String>,
}

impl fmt::Debug for Azione {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Azione")
            .field("id", &self.id)
            .field("genere", &self.genere)
            .field("byte", &self.byte)
            .field("stato", &self.stato)
            .field("indietro", &self.indietro)
            .finish_non_exhaustive()
    }
}

impl Azione {
    fn saputo(&self) -> Saputo {
        Saputo { stato: self.stato, ora_in: self.ora_in.clone(), mosso_in: self.mosso_in.clone() }
    }

    /// Se la persona deve andare a vedere, e non gliel'ha ancora detto nessuno.
    pub fn da_avvisare(&self) -> bool {
        let da_controllare = match self.stato {
            StatoAzione::NonSiSa | StatoAzione::Rifiutata(Motivo::EliminatoPerSempre) => true,
            StatoAzione::Rifiutata(_) => self.ora_in.is_some(),
            // `ora_in` c'è anche se è riuscita: da solo non vuol dire niente.
            StatoAzione::Cominciata | StatoAzione::Toccata | StatoAzione::Fatta | StatoAzione::Rimessa => false,
        };
        da_controllare && self.detto.as_ref() != Some(&self.saputo())
    }

    /// L'ordine per riportare il file dov'era. `None` se non è altrove, o se non si sa che cosa c'è là.
    pub fn da_rimettere(&self) -> Option<DaRimettere> {
        let ora_in = self.ora_in.clone()?;
        if self.impronta.is_empty() || !matches!(self.stato, StatoAzione::Fatta | StatoAzione::Rifiutata(_)) {
            return None;
        }
        let nel_cestino = nel_cestino(&componenti(Path::new(&ora_in))?);
        Some(DaRimettere { ora_in, era_in: self.da.clone(), byte: self.byte, impronta: self.impronta.clone(), nel_cestino })
    }
}

/// Un'azione da cominciare: i campi sono quelli di [`Azione`].
#[derive(Clone)]
pub struct Nuova {
    pub genere: Genere,
    pub da: String,
    pub a: String,
    pub byte: u64,
    pub impronta: String,
}

/// Uno solo per processo, e un solo isola per volta.
pub struct Registro {
    file: PathBuf,
    /// Come stanno adesso, nell'ordine in cui sono cominciate.
    azioni: Vec<Azione>,
    prossimo: u64,
    /// L'ultima riga del file non è finita: prima della prossima si va a capo.
    a_meta: bool,
    /// Aggiunge in fondo al file, e torna quando è sul disco.
    accoda: Accoda,
}

type Accoda = Box<dyn Fn(&Path, &[u8]) -> io::Result<()> + Send>;

fn accoda_sul_disco(file: &Path, righe: &[u8]) -> io::Result<()> {
    let mut file = File::options().append(true).create(true).open(file)?;
    file.write_all(righe)?;
    file.sync_all()
}

impl Registro {
    /// Legge il registro di `dati`, la cartella di [`cartella_dati`](super::cartella_dati), e toglie le azioni finite da più
    /// di dodici mesi, se l'orologio sembra giusto. Con un errore non si comincia nessuna azione. `ora` è in secondi Unix.
    pub fn apri(dati: &Path, ora: i64) -> io::Result<Self> {
        /// Di una riga che non si capisce, almeno il numero: non va dato a un'altra.
        #[derive(Deserialize)]
        struct SoloId {
            id: u64,
            #[serde(default)]
            ordine: u64,
        }
        let file = dati.join(FILE);
        let byte = leggi_riprovando(|| fs::read(&file))?.unwrap_or_default();
        let righe: Vec<(&[u8], Option<Azione>)> =
            byte.split(|b| *b == b'\n').filter(|r| !r.trim_ascii().is_empty()).map(|r| (r, serde_json::from_slice(r).ok())).collect();
        let (mut azioni, mut dove): (Vec<Azione>, HashMap<u64, usize>) = Default::default();
        // I numeri partono dall'ora: non tornano nemmeno se il registro sparisce, o se una riga rovinata nasconde il suo.
        let mut prossimo = u64::try_from(ora).unwrap_or(0);
        for (riga, letta) in &righe {
            // Anche il numero di un ordine non torna.
            let preso = letta.as_ref().map(|a| a.id.max(a.ordine)).or_else(|| serde_json::from_slice::<SoloId>(riga).ok().map(|s| s.id.max(s.ordine)));
            prossimo = prossimo.max(preso.map_or(0, |n| n.saturating_add(1)));
            let Some(a) = letta else { continue };
            let posto = *dove.entry(a.id).or_insert(azioni.len());
            match azioni.get_mut(posto) {
                Some(prima) => *prima = a.clone(),
                None => azioni.push(a.clone()),
            }
        }
        // Un orologio sbagliato farebbe sembrare vecchio tutto, insieme ai posti da cui rimettere i file.
        let ultima = azioni.iter().map(|a| a.quando).max().unwrap_or(ora);
        let credibile = (ultima..=ultima.saturating_add(SALTO)).contains(&ora);
        let vecchie: HashSet<u64> = azioni.iter().filter(|a| credibile && !a.stato.senza_esito() && a.quando < ora.saturating_sub(TENUTA)).map(|a| a.id).collect();
        let mut a_meta = byte.last().is_some_and(|b| *b != b'\n');
        if !vecchie.is_empty() {
            let restano = righe.iter().filter(|(_, a)| a.as_ref().is_none_or(|a| !vecchie.contains(&a.id)));
            let nuovo: Vec<u8> = restano.flat_map(|(riga, _)| riga.iter().copied().chain(*b"\n")).collect();
            // Se non riesce restano dov'erano: si riprova alla prossima apertura.
            if scrivi_atomico(&file, &nuovo).is_ok() {
                a_meta = false;
                azioni.retain(|a| !vecchie.contains(&a.id));
            }
        }
        for a in azioni.iter_mut().filter(|a| a.stato.senza_esito()) {
            a.stato = StatoAzione::NonSiSa;
        }
        Ok(Self { file, azioni, prossimo, a_meta, accoda: Box::new(accoda_sul_disco) })
    }

    pub fn azioni(&self) -> &[Azione] {
        &self.azioni
    }

    /// Scrive che si stanno per fare queste azioni, e dà i loro numeri nello stesso ordine. Si ordina solo dopo un `Ok`: le
    /// righe sono già sul disco. Con un errore quelle arrivate si chiudono come mai ordinate; se non si può nemmeno quello, lo
    /// fa [`guarda`] alla prossima apertura.
    pub fn comincia(&mut self, nuove: Vec<Nuova>, ora: i64) -> io::Result<Vec<u64>> {
        let da = self.prossimo;
        // Anche se la scrittura non riesce: qualche riga può essere arrivata sul disco.
        self.prossimo = da.saturating_add(nuove.len() as u64);
        let ordine = da;
        let nuove: Vec<Azione> = (0..)
            .zip(nuove)
            .map(|(voce, Nuova { genere, da, a, byte, impronta })| Azione {
                id: ordine + u64::from(voce),
                quando: ora,
                genere,
                da,
                a,
                byte,
                impronta,
                stato: StatoAzione::Cominciata,
                ora_in: None,
                mosso_in: None,
                indietro: false,
                toccata: false,
                ordine,
                voce,
                detto: None,
                guardata: None,
                extra: Extra::new(),
            })
            .collect();
        if let Err(e) = self.aggiungi(&nuove) {
            let mai: Vec<Azione> = nuove.into_iter().map(|a| Azione { stato: StatoAzione::Rifiutata(Motivo::NonRiuscito), ..a }).collect();
            if self.aggiungi(&mai).is_ok() {
                self.azioni.extend(mai);
            }
            return Err(e);
        }
        let id = nuove.iter().map(|a| a.id).collect();
        self.azioni.extend(nuove);
        Ok(id)
    }

    /// Lo stesso per riportare dei file dov'erano. Rifiuta tutto se uno non si può rimettere, o se c'è due volte. Le voci
    /// dell'ordine sono i loro [`Azione::da_rimettere`], chiesti prima.
    pub fn comincia_a_rimettere(&mut self, id: &[u64]) -> io::Result<()> {
        if ripetuto(id) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let ordine = self.prossimo;
        self.prossimo = ordine.saturating_add(1);
        let nuove = (0..)
            .zip(id)
            .map(|(voce, id)| {
                let a = self.azioni.iter().find(|a| a.id == *id).filter(|a| a.da_rimettere().is_some())?;
                Some(Azione { stato: StatoAzione::Cominciata, mosso_in: None, indietro: true, toccata: false, ordine, voce, detto: None, guardata: None, ..a.clone() })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(io::ErrorKind::InvalidInput)?;
        if let Err(e) = self.aggiungi(&nuove) {
            // Com'erano prima.
            let prima: Vec<Azione> = self.azioni.iter().filter(|a| id.contains(&a.id)).cloned().collect();
            let _ = self.aggiungi(&prima);
            return Err(e);
        }
        nuove.into_iter().for_each(|a| self.metti(a));
        Ok(())
    }

    /// Segna ciò che ha detto il processo delle azioni di una cominciata; tutto il resto non cambia niente.
    ///
    /// Per `Comincio` la conferma si manda **solo dopo un `Ok`**, quando [`StatoAzione::Toccata`] è sul disco; con un errore si
    /// chiude lo stdin, e il file non si tocca. Per gli altri, con un errore resta tutto com'era: si richiama, o si passa da
    /// [`dalla_ricevuta`](Self::dalla_ricevuta).
    pub fn esito(&mut self, id: u64, evento: &EventoAzione) -> io::Result<()> {
        let Some(a) = self.azioni.iter().find(|a| a.id == id && matches!(a.stato, StatoAzione::Cominciata | StatoAzione::Toccata)) else { return Ok(()) };
        con_evento(a.clone(), evento).map_or(Ok(()), |a| self.cambia(a))
    }

    /// Il processo delle azioni è finito e se n'è letto tutto lo stdout. Di quelle ancora senza esito, chi non ha dato nemmeno
    /// `Comincio`, o non ha avuto la conferma, non è stata toccata; delle altre non si sa.
    pub fn finito(&mut self, id: &[u64]) -> io::Result<()> {
        let mut esito = Ok(());
        for a in self.azioni.clone().into_iter().filter(|a| id.contains(&a.id) && a.stato.senza_esito() && a.stato != StatoAzione::NonSiSa) {
            let stato = if a.toccata { StatoAzione::NonSiSa } else { ferma(&a, Motivo::NonRiuscito) };
            esito = esito.and(self.cambia(Azione { stato, ..a }));
        }
        esito
    }

    /// Segna gli esiti della ricevuta che il registro non ha ancora, e dà quelli scritti. Si ferma al primo errore: gli altri
    /// restano da scrivere. Un esito di un altro ordine non conta, e senza [`StatoAzione::Toccata`] vale solo un rifiuto che
    /// lascia il file dov'è.
    ///
    /// Di chi ha solo `Mosso` si segna dove guardare: non è un esito, e fra quelli scritti non c'è.
    pub fn dalla_ricevuta(&mut self, righe: &[Ricevuta]) -> (Vec<(u64, EventoAzione)>, io::Result<()>) {
        let mut scritte = Vec::new();
        let (mut con_esito, mut mossi) = (HashSet::new(), Vec::new());
        for Ricevuta { ordine, evento } in righe {
            let (indice, resta_li) = match evento {
                EventoAzione::Fatto { indice, .. } => (*indice, false),
                EventoAzione::Rifiutato { indice, ora_in, perso, .. } => (*indice, ora_in.is_none() && !perso),
                EventoAzione::Mosso { indice, ora_in } => {
                    mossi.push(((*ordine, *indice), ora_in));
                    continue;
                }
                EventoAzione::Pronto { .. } | EventoAzione::Comincio { .. } | EventoAzione::Finito => continue,
            };
            con_esito.insert((*ordine, indice));
            let sua = |a: &&Azione| *ordine != 0 && (a.ordine, a.voce) == (*ordine, indice) && a.stato.senza_esito() && (a.toccata || resta_li);
            let Some(prima) = self.azioni.iter().find(sua) else { continue };
            // Un esito che dice solo «non si sa» può esserci già.
            let Some(dopo) = con_evento(prima.clone(), evento).filter(|dopo| dopo != prima) else { continue };
            let id = dopo.id;
            if let Err(e) = self.cambia(dopo) {
                return (scritte, Err(e));
            }
            scritte.push((id, evento.clone()));
        }
        for (voce, ora_in) in mossi.into_iter().filter(|(voce, _)| voce.0 != 0 && !con_esito.contains(voce)) {
            let sua = |a: &&Azione| (a.ordine, a.voce) == voce && a.stato.senza_esito() && a.toccata && a.mosso_in.as_ref() != Some(ora_in);
            let Some(a) = self.azioni.iter().find(sua).cloned() else { continue };
            if let Err(e) = self.cambia(Azione { mosso_in: Some(ora_in.clone()), ..a }) {
                return (scritte, Err(e));
            }
        }
        (scritte, Ok(()))
    }

    /// Scioglie un'azione [`StatoAzione::NonSiSa`] con ciò che ha visto [`guarda`]. Se intanto è cambiata non fa niente.
    pub fn verificata(&mut self, id: u64, dove: Dove) -> io::Result<()> {
        let Some(mut a) = self.azioni.iter().find(|a| a.id == id && a.stato == StatoAzione::NonSiSa).cloned() else { return Ok(()) };
        // Il file si è mosso, ma isola non aveva il permesso: non è stata lei.
        if !a.toccata && (dove == Dove::Altrove) != a.indietro {
            return Ok(());
        }
        (a.stato, a.ora_in) = match (dove, a.indietro) {
            (Dove::AlSuoPosto, false) => (StatoAzione::Rifiutata(Motivo::NonRiuscito), None),
            // Il nome può non essere quello di prima.
            (Dove::AlSuoPosto, true) => (StatoAzione::Rimessa, a.mosso_in.take().filter(|p| *p != a.da)),
            (Dove::Altrove, false) => (StatoAzione::Fatta, Some(a.mosso_in.take().unwrap_or_else(|| a.a.clone()))),
            (Dove::Altrove, true) => (StatoAzione::Fatta, a.ora_in),
        };
        self.cambia(a)
    }

    /// Segna che la persona è stata avvisata di ciò che si vedeva in `vista`. Se intanto è cambiato non segna niente.
    pub fn avvisata(&mut self, vista: &Azione) -> io::Result<()> {
        let Some(a) = self.azioni.iter().find(|a| a.id == vista.id && a.saputo() == vista.saputo()).cloned() else { return Ok(()) };
        self.annota(Azione { detto: Some(a.saputo()), ..a })
    }

    /// Segna che il file di un'azione [`StatoAzione::NonSiSa`] si è guardato senza capire, coi posti in questo stato.
    pub fn guardata(&mut self, id: u64, traccia: String) -> io::Result<()> {
        let Some(a) = self.azioni.iter().find(|a| a.id == id && a.stato == StatoAzione::NonSiSa).cloned() else { return Ok(()) };
        self.annota(Azione { guardata: Some(traccia), ..a })
    }

    /// Da qui in poi non scrive più sul disco: serve a sapere come sarebbe, quando il registro non si scrive.
    pub fn solo_in_memoria(mut self) -> Self {
        self.accoda = Box::new(|_, _| Ok(()));
        self
    }

    /// Finché non è sul disco non vale nemmeno qui: il registro si riapre a ogni ordine, e direbbe un'altra cosa.
    fn cambia(&mut self, mut a: Azione) -> io::Result<()> {
        a.indietro &= a.stato.senza_esito();
        a.mosso_in = a.mosso_in.filter(|_| a.stato.senza_esito());
        a.guardata = None;
        self.annota(a)
    }

    fn annota(&mut self, a: Azione) -> io::Result<()> {
        self.aggiungi(std::slice::from_ref(&a))?;
        self.metti(a);
        Ok(())
    }

    fn metti(&mut self, a: Azione) {
        if let Some(prima) = self.azioni.iter_mut().find(|p| p.id == a.id) {
            *prima = a;
        }
    }

    /// Aggiunge le righe in fondo, e torna quando sono sul disco.
    fn aggiungi(&mut self, azioni: &[Azione]) -> io::Result<()> {
        if azioni.is_empty() {
            return Ok(());
        }
        let mut righe = if self.a_meta { vec![b'\n'] } else { Vec::new() };
        for a in azioni {
            serde_json::to_writer(&mut righe, a).map_err(|_| io::ErrorKind::InvalidData)?;
            righe.push(b'\n');
        }
        // Finché non si sa che è andata, l'ultima riga può essere a metà.
        self.a_meta = true;
        (self.accoda)(&self.file, &righe)?;
        self.a_meta = false;
        Ok(())
    }
}

/// Come diventa un'azione dopo ciò che ne ha detto il processo. `None` = non ne ha detto niente.
fn con_evento(mut a: Azione, evento: &EventoAzione) -> Option<Azione> {
    match evento {
        EventoAzione::Pronto { .. } | EventoAzione::Mosso { .. } | EventoAzione::Finito => return None,
        EventoAzione::Comincio { impronta, .. } => {
            a.stato = StatoAzione::Toccata;
            a.toccata = true;
            a.mosso_in = None;
            a.impronta = impronta.clone().unwrap_or(a.impronta);
        }
        EventoAzione::Fatto { ora_in, impronta, .. } => {
            a.stato = if a.indietro { StatoAzione::Rimessa } else { StatoAzione::Fatta };
            a.ora_in = Some(ora_in.clone()).filter(|p| *p != a.da);
            a.impronta = impronta.clone();
        }
        // Non si sa dov'è: nessun motivo dice che è al suo posto.
        EventoAzione::Rifiutato { perso: true, .. } => a.stato = StatoAzione::NonSiSa,
        // Non è più dov'era, e là può esserci altro: vale solo ciò che si è misurato.
        EventoAzione::Rifiutato { motivo, ora_in: Some(ora_in), impronta, byte, .. } => {
            a.stato = StatoAzione::Rifiutata(*motivo);
            a.ora_in = Some(ora_in.clone());
            (a.byte, a.impronta) = byte.zip(impronta.clone()).unwrap_or((a.byte, String::new()));
        }
        EventoAzione::Rifiutato { motivo: Motivo::EliminatoPerSempre, .. } => {
            a.stato = StatoAzione::Rifiutata(Motivo::EliminatoPerSempre);
            a.ora_in = None;
        }
        EventoAzione::Rifiutato { motivo: Motivo::NonRiuscito, .. } if a.toccata => a.stato = StatoAzione::NonSiSa,
        EventoAzione::Rifiutato { motivo, .. } => a.stato = ferma(&a, *motivo),
    }
    a.indietro &= a.stato.senza_esito();
    Some(a)
}

/// Gli esiti lasciati dal processo delle azioni. `None` = non ce ne sono. Una riga a metà, o che non si capisce, non conta.
pub fn leggi_ricevuta(dati: &Path) -> io::Result<Option<Vec<Ricevuta>>> {
    let byte = leggi_riprovando(|| fs::read(dati.join(RICEVUTA)))?;
    let riga = |r: &[u8]| ricevuta_da_riga(std::str::from_utf8(r).ok()?).ok();
    Ok(byte.map(|b| b.split(|b| *b == b'\n').filter_map(riga).collect()))
}

/// Toglie la ricevuta: solo quando il registro ha tutto, e nessun processo delle azioni è vivo.
pub fn togli_ricevuta(dati: &Path) -> io::Result<()> {
    fs::remove_file(dati.join(RICEVUTA))
}

/// Se un'azione c'è due volte.
pub(super) fn ripetuto(id: &[u64]) -> bool {
    let mut visti = HashSet::new();
    !id.iter().all(|id| visti.insert(id))
}

/// Lo stato di un'azione che non ha mosso il file: se lo si riportava indietro è ancora dov'era finito.
fn ferma(a: &Azione, motivo: Motivo) -> StatoAzione {
    if a.indietro { StatoAzione::Fatta } else { StatoAzione::Rifiutata(motivo) }
}

/// Dove si è trovato il file di un'azione.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dove {
    /// In `da`, o dove il processo delle azioni ha detto di averlo riportato.
    AlSuoPosto,
    /// Dove lo si mandava, o da dove lo si riportava indietro.
    Altrove,
}

/// Guarda dov'è il file di un'azione [`StatoAzione::NonSiSa`], dalla dimensione e dall'impronta. `None` = non basta: è in
/// tutti e due i posti, in nessuno, non se ne sa l'impronta, non si legge o qualcuno lo tiene aperto. Che si sia mosso lo dice
/// solo se dov'era non c'è più niente. Dove è arrivato lo dice [`Azione::mosso_in`], se c'è.
///
/// Se non si era arrivati a [`StatoAzione::Toccata`] non si è mosso niente: basta che sia ancora dov'era, e il posto dove
/// doveva andare non si guarda, perché una copia uguale può esserci già da prima. Se dov'era non c'è più, resta `None`: non è
/// stata isola.
///
/// Legge tutto il file: va chiamata fuori dal thread dell'interfaccia, e mai con un processo delle azioni avviato da isola
/// ancora in corso.
///
/// Insieme dice se si è potuto guardare davvero: falso se un posto non si legge o qualcuno lo tiene, e allora si può riprovare.
pub fn guarda(a: &Azione, s: &dyn Sistema, c: &dyn Controllo) -> (Option<Dove>, bool) {
    let Some((partenza, arrivo)) = posti(a) else { return (None, true) };
    let (fermo, mosso) = if a.indietro { (Dove::Altrove, Dove::AlSuoPosto) } else { (Dove::AlSuoPosto, Dove::Altrove) };
    let qui = cerca(partenza, a, s, c);
    if !a.toccata {
        return ((qui == Trovata::Si).then_some(fermo), qui != Trovata::NonSiSa);
    }
    if a.impronta.is_empty() {
        return (None, true);
    }
    let la = if arrivo.is_empty() { Trovata::Niente } else { cerca(arrivo, a, s, c) };
    let dove = match (&qui, &la) {
        (Trovata::Si, Trovata::Niente | Trovata::Altro) => Some(fermo),
        (Trovata::Niente, Trovata::Si) => Some(mosso),
        _ => None,
    };
    (dove, qui != Trovata::NonSiSa && la != Trovata::NonSiSa)
}

/// Da dove parte e dove arriva questa mossa. `None` = non è scritto da dove.
fn posti(a: &Azione) -> Option<(&str, &str)> {
    let (partenza, arrivo) = if a.indietro { (a.ora_in.as_deref()?, a.da.as_str()) } else { (a.da.as_str(), a.a.as_str()) };
    Some((partenza, a.mosso_in.as_deref().unwrap_or(arrivo)))
}

/// Che cosa c'è nei posti di un'azione, senza leggere i file: dimensioni e date. `None` = non si riesce a saperlo.
pub fn traccia(a: &Azione, s: &dyn Sistema) -> Option<String> {
    let uno = |percorso: &str| {
        let p = Path::new(percorso);
        if percorso.is_empty() || manca(p, s)? {
            return Some("-".into());
        }
        let m = fs::symlink_metadata(p).ok()?;
        let data = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(format!("{}:{}", m.len(), data.as_nanos()))
    };
    let (partenza, arrivo) = posti(a)?;
    Some(format!("{} {}", uno(partenza)?, uno(arrivo)?))
}

/// Se lì non c'è niente. `None` = non si sa, o è un posto dove non si va a guardare.
fn manca(p: &Path, s: &dyn Sistema) -> Option<bool> {
    let l = s.luoghi();
    // Mai un percorso in rete: il registro è un file, e chiunque lo può scrivere.
    if componenti(p).is_none() || !p.ancestors().last().is_some_and(l.fissa) {
        return None;
    }
    (l.esiste)(p).ok().map(|c_e| !c_e)
}

#[derive(PartialEq, Eq)]
enum Trovata {
    Si,
    Niente,
    /// C'è qualcos'altro.
    Altro,
    NonSiSa,
}

/// Se lì c'è il file dell'azione. Senza impronta basta la dimensione.
fn cerca(percorso: &str, a: &Azione, s: &dyn Sistema, c: &dyn Controllo) -> Trovata {
    let p = Path::new(percorso);
    match manca(p, s) {
        Some(false) => {}
        Some(true) => return Trovata::Niente,
        None => return Trovata::NonSiSa,
    }
    let Ok(m) = fs::symlink_metadata(p) else { return Trovata::NonSiSa };
    if !m.is_file() || m.len() != a.byte {
        return Trovata::Altro;
    }
    let Ok(modificato) = m.modified() else { return Trovata::NonSiSa };
    // Un processo delle azioni rimasto da prima finisce il file che ha in mano, e lo tiene aperto. Si guarda anche prima di
    // leggere: di un file preso si leggerebbe tutto per niente, a ogni apertura.
    let preso = || File::options().read(true).share_mode(0).open(p).is_err();
    if preso() {
        return Trovata::NonSiSa;
    }
    let t = Trovato { percorso: p.to_owned(), byte: a.byte, modificato, nuvola: Nuvola::No, nascosto: false };
    let Lettura::Fatta(i) = completa(&t, c) else { return Trovata::NonSiSa };
    if !a.impronta.is_empty() && esadecimale(&i) != a.impronta {
        return Trovata::Altro;
    }
    if preso() {
        return Trovata::NonSiSa;
    }
    Trovata::Si
}

#[cfg(test)]
mod tests {
    use super::super::prove::{nomi, Banco};
    use super::*;

    const ORA: i64 = 1_800_000_000;
    const GIORNO: i64 = 24 * 3600;
    /// SHA-256 di «prova».
    const IMPRONTA: &str = "6258a5e0eb772911d4f92be5b5db0e14511edbe01d1d0ddd1d5a2cb9db9a56ba";

    struct Sempre;

    impl Controllo for Sempre {
        fn prosegui(&self) -> bool {
            true
        }
    }

    fn nuova(da: &str, a: &str) -> Nuova {
        Nuova { genere: if a.is_empty() { Genere::Doppioni } else { Genere::Sposta }, da: da.into(), a: a.into(), byte: 5, impronta: IMPRONTA.into() }
    }

    /// Le righe di prima non hanno i campi degli avvisi, e restano leggibili. Dopo un avviso si avvisa solo se cambia ciò che
    /// si sa, e un ordine nuovo ricomincia da capo.
    #[test]
    fn avvisata_finche_non_cambia() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", "")], ORA).unwrap()[0];
        assert!(!testo(&b).contains("detto") && !testo(&b).contains("guardata"));
        let come = |b: &Banco| apri(b).azioni()[0].clone();
        assert!(come(&b).da_avvisare(), "rimasta a metà");
        let mut r = apri(&b);
        r.avvisata(&come(&b)).unwrap();
        assert!(!come(&b).da_avvisare());
        // Chi arriva con ciò che si sapeva prima non segna niente.
        let prima = come(&b);
        let conta = testo(&b).lines().count();
        r.avvisata(&Azione { stato: StatoAzione::Fatta, ..prima.clone() }).unwrap();
        assert_eq!(testo(&b).lines().count(), conta);
        for (stato, ora_in, avvisa) in [
            (StatoAzione::Fatta, Some(CESTINATO), false),
            (StatoAzione::Rimessa, None, false),
            (StatoAzione::Rifiutata(Motivo::InUso), None, false),
            (StatoAzione::Rifiutata(Motivo::Cambiato), Some(CESTINATO), true),
            (StatoAzione::Rifiutata(Motivo::EliminatoPerSempre), None, true),
            (StatoAzione::NonSiSa, Some(CESTINATO), true),
        ] {
            assert_eq!(Azione { stato, ora_in: ora_in.map(Into::into), ..prima.clone() }.da_avvisare(), avvisa, "{stato:?}");
        }
        assert!(Azione { mosso_in: Some(CESTINATO.into()), ..prima }.da_avvisare(), "si sa un posto in più");
        // Un «Rimetti» rimasto a metà due volte sono due cose diverse.
        let mut r = apri(&b);
        r.cambia(Azione { stato: StatoAzione::Fatta, ora_in: Some(CESTINATO.into()), ..come(&b) }).unwrap();
        for _ in 0..2 {
            r.comincia_a_rimettere(&[id]).unwrap();
            r = apri(&b);
            assert!(r.azioni()[0].da_avvisare());
            let vista = r.azioni()[0].clone();
            r.avvisata(&vista).unwrap();
            assert!(!come(&b).da_avvisare());
            r.cambia(Azione { stato: StatoAzione::Fatta, ..come(&b) }).unwrap();
        }
    }

    fn apri(b: &Banco) -> Registro {
        Registro::apri(&b.dati(), ORA).unwrap()
    }

    fn testo(b: &Banco) -> String {
        String::from_utf8_lossy(&fs::read(b.dati().join(FILE)).unwrap()).into_owned()
    }

    fn fatto(ora_in: &str) -> EventoAzione {
        EventoAzione::Fatto { indice: 0, ora_in: ora_in.into(), impronta: IMPRONTA.into() }
    }

    fn rifiutato(motivo: Motivo) -> EventoAzione {
        EventoAzione::Rifiutato { indice: 0, motivo, ora_in: None, impronta: None, byte: None, perso: false }
    }

    const COMINCIO: EventoAzione = EventoAzione::Comincio { indice: 0, impronta: None };
    const CESTINATO: &str = r"C:\$Recycle.Bin\S-1-5-21-0\$RABCDEF.txt";

    #[test]
    fn scritta_prima_di_ordinare_e_dopo_l_esito() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        assert!(nomi(&b.dati()).is_empty(), "aprire non scrive");
        let id = r.comincia(vec![nuova(r"C:\a", r"C:\d\a"), nuova(r"C:\b", r"C:\d\b")], ORA).unwrap();
        assert_eq!((id.len(), testo(&b).lines().count()), (2, 2));
        r.esito(id[0], &fatto(r"C:\d\a")).unwrap();
        r.esito(id[1], &rifiutato(Motivo::InUso)).unwrap();
        assert_eq!(testo(&b).lines().count(), 4);
        let riletto = apri(&b);
        assert_eq!(riletto.azioni(), r.azioni());
        assert_eq!(riletto.azioni().iter().map(|a| a.stato).collect::<Vec<_>>(), [StatoAzione::Fatta, StatoAzione::Rifiutata(Motivo::InUso)]);
        assert_eq!(riletto.azioni()[0].ora_in.as_deref(), Some(r"C:\d\a"));
        assert_eq!((riletto.azioni()[0].quando, riletto.azioni()[0].genere), (ORA, Genere::Sposta));
        // I numeri non tornano, e un esito in più non cambia niente.
        r.esito(id[0], &rifiutato(Motivo::Sparito)).unwrap();
        r.esito(99, &COMINCIO).unwrap();
        assert_eq!(testo(&b).lines().count(), 4);
        assert!(!id.contains(&apri(&b).comincia(vec![nuova(r"C:\c", "")], ORA).unwrap()[0]));
    }

    #[test]
    fn se_non_si_scrive_non_si_comincia() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        fs::create_dir(b.dati().join(FILE)).unwrap();
        assert!(r.comincia(vec![nuova(r"C:\a", "")], ORA).is_err());
        assert!(r.azioni().is_empty());
        assert!(Registro::apri(&b.dati(), ORA).is_err(), "un registro che non si legge non è vuoto");
    }

    #[test]
    fn registro_riga_a_meta() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", ""), nuova(r"C:\b", "")], ORA).unwrap();
        r.esito(id[0], &fatto(CESTINATO)).unwrap();
        // Spento mentre scriveva l'esito della seconda.
        let mut byte = fs::read(b.dati().join(FILE)).unwrap();
        byte.extend_from_slice(br#"{"id":1800000001,"quan"#);
        fs::write(b.dati().join(FILE), &byte).unwrap();
        let mut r = apri(&b);
        assert_eq!(r.azioni().iter().map(|a| a.stato).collect::<Vec<_>>(), [StatoAzione::Fatta, StatoAzione::NonSiSa]);
        // La prossima riga non si attacca a quella rotta.
        let altra = r.comincia(vec![nuova(r"C:\c", "")], ORA).unwrap()[0];
        r.esito(altra, &rifiutato(Motivo::Recente)).unwrap();
        assert_eq!(apri(&b).azioni()[2].stato, StatoAzione::Rifiutata(Motivo::Recente));
        assert!(testo(&b).contains("{\"id\":1800000001,\"quan\n"));
    }

    #[test]
    fn riga_illeggibile_in_mezzo() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", ""), nuova(r"C:\b", "")], ORA).unwrap();
        let buone = testo(&b);
        let (una, due) = buone.split_once('\n').unwrap();
        // Byte a caso, una riga vuota, e una di domani: il suo numero è preso.
        let mut byte = format!("{una}\n").into_bytes();
        byte.extend_from_slice(b"\xff\xfe\0\0\n\r\n");
        byte.extend_from_slice(format!("{{\"id\":{},\"stato\":\"di domani\"}}\n{due}", id[1] + 50).as_bytes());
        fs::write(b.dati().join(FILE), byte).unwrap();
        let mut r = apri(&b);
        assert_eq!(r.azioni().iter().map(|a| a.id).collect::<Vec<_>>(), id);
        assert_eq!(r.comincia(vec![nuova(r"C:\c", "")], ORA).unwrap(), [id[1] + 51]);
    }

    #[test]
    fn cominciata_senza_esito() {
        let b = Banco::nuovo();
        b.cartella("da");
        b.cartella("a");
        const MAI: Option<StatoAzione> = Some(StatoAzione::Rifiutata(Motivo::NonRiuscito));
        // Se si era arrivati a `Toccata`, quali posti hanno il file, e che cosa se ne deve capire. `x` = lì ce n'è un altro,
        // della stessa misura.
        for (toccata, da, a, atteso) in [
            (true, "si", "no", MAI),
            (true, "si", "x", MAI),
            (true, "no", "si", Some(StatoAzione::Fatta)),
            (true, "x", "si", None),
            (true, "si", "si", None),
            (true, "no", "no", None),
            (true, "x", "x", None),
            // Mai avvenuta, qualunque cosa ci sia dall'altra parte; se da qui è sparito, non è stato isola.
            (false, "si", "no", MAI),
            (false, "si", "si", MAI),
            (false, "no", "si", None),
            (false, "x", "si", None),
            (false, "no", "no", None),
        ] {
            let _ = fs::remove_file(b.dati().join(FILE));
            let (qui, la) = (b.percorso("da/f.txt"), b.percorso("a/f.txt"));
            for (dove, che_cosa) in [(&qui, da), (&la, a)] {
                let _ = fs::remove_file(dove);
                if che_cosa != "no" {
                    fs::write(dove, if che_cosa == "si" { "prova" } else { "altro" }).unwrap();
                }
            }
            let mut r = apri(&b);
            let id = r.comincia(vec![nuova(&qui, &la)], ORA).unwrap()[0];
            if toccata {
                r.esito(id, &COMINCIO).unwrap();
            }
            // Isola si è fermata lì; alla riapertura non si sa.
            let mut r = apri(&b);
            assert_eq!(r.azioni()[0].stato, StatoAzione::NonSiSa);
            let dove = guarda(&r.azioni()[0], &b, &Sempre).0;
            if let Some(dove) = dove {
                r.verificata(id, dove).unwrap();
            }
            assert_eq!(r.azioni()[0].stato, atteso.unwrap_or(StatoAzione::NonSiSa), "{toccata} {da} {a}");
            assert!(atteso != MAI || r.azioni()[0].da_rimettere().is_none());
            assert_eq!(r.azioni()[0].ora_in, (atteso == Some(StatoAzione::Fatta)).then_some(la));
            assert_eq!(apri(&b).azioni(), r.azioni());
            assert!(Path::new(&qui).exists() == (da != "no"), "guardare non tocca niente");
        }
    }

    /// Quando guardare non basta non si indovina.
    #[test]
    fn non_si_sa_resta() {
        let b = Banco::nuovo();
        b.cartella("da");
        let qui = b.percorso("da/f.txt");
        fs::write(&qui, "prova").unwrap();
        let mut r = apri(&b);
        r.comincia(vec![nuova(&qui, "")], ORA).unwrap();
        let a = Azione { toccata: true, ..r.azioni()[0].clone() };
        assert_eq!(guarda(&a, &b, &Sempre).0, Some(Dove::AlSuoPosto));
        assert_eq!(guarda(&Azione { impronta: String::new(), ..a.clone() }, &b, &Sempre).0, None);
        for in_rete in [r"R:\f.txt", r"\\server\f.txt", "f.txt"] {
            assert_eq!(guarda(&Azione { a: in_rete.into(), ..a.clone() }, &b, &Sempre).0, None);
        }
        // Un processo delle azioni ce l'ha ancora in mano.
        let tenuto = File::options().read(true).share_mode(1).open(&qui).unwrap();
        assert_eq!(guarda(&a, &b, &Sempre).0, None);
        drop(tenuto);
        // Nel Cestino il nome lo sceglie Windows: se non è al suo posto non si sa dov'è.
        fs::remove_file(&qui).unwrap();
        assert_eq!(guarda(&a, &b, &Sempre).0, None);
    }

    #[test]
    fn rifiutato_ma_finito_altrove() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", ""), nuova(r"C:\b", "")], ORA).unwrap();
        let altrove = |impronta: Option<&str>, byte| EventoAzione::Rifiutato { indice: 0, motivo: Motivo::Cambiato, ora_in: Some(CESTINATO.into()), impronta: impronta.map(Into::into), byte, perso: false };
        r.esito(id[0], &altrove(Some("f00d"), Some(9))).unwrap();
        r.esito(id[1], &altrove(None, None)).unwrap();
        let r = apri(&b);
        let [una, due] = r.azioni() else { panic!() };
        assert_eq!(una.stato, StatoAzione::Rifiutata(Motivo::Cambiato));
        // Con la misura di ciò che c'è là, non di ciò che si credeva.
        assert_eq!(una.da_rimettere(), Some(DaRimettere { ora_in: CESTINATO.into(), era_in: r"C:\a".into(), byte: 9, impronta: "f00d".into(), nel_cestino: true }));
        // Se non si è potuto misurare si sa dov'è, ma non si rimette.
        assert_eq!((due.ora_in.as_deref(), due.da_rimettere()), (Some(CESTINATO), None));
    }

    /// Windows si è fermato a chiedere, o al posto del file ce n'è un altro: non resta niente da controllare, nemmeno per gli altri.
    #[test]
    fn senza_risposta_o_sostituito() {
        for (motivo, nome) in [(Motivo::SenzaRisposta, r#""senza_risposta""#), (Motivo::Sostituito, r#""sostituito""#)] {
            let b = Banco::nuovo();
            let mut r = apri(&b);
            let id = r.comincia(vec![nuova(r"C:\a", ""), nuova(r"C:\b", "")], ORA).unwrap();
            r.esito(id[0], &COMINCIO).unwrap();
            r.esito(id[0], &rifiutato(motivo)).unwrap();
            // Gli altri, mai cominciati.
            r.esito(id[1], &rifiutato(Motivo::SenzaRisposta)).unwrap();
            assert!(testo(&b).contains(nome));
            let riletto = apri(&b);
            let visti: Vec<_> = riletto.azioni().iter().map(|a| (a.stato, a.ora_in.as_deref(), a.da_avvisare())).collect();
            assert_eq!(visti, [motivo, Motivo::SenzaRisposta].map(|m| (StatoAzione::Rifiutata(m), None, false)));
        }
    }

    #[test]
    fn rimettere() {
        let b = Banco::nuovo();
        for (evento, stato, ora_in) in [
            (fatto(r"C:\a"), StatoAzione::Rimessa, None),
            (fatto(r"C:\a (2)"), StatoAzione::Rimessa, Some(r"C:\a (2)")),
            (rifiutato(Motivo::EsisteGia), StatoAzione::Fatta, Some(CESTINATO)),
            (rifiutato(Motivo::NonRiuscito), StatoAzione::NonSiSa, Some(CESTINATO)),
            (rifiutato(Motivo::EliminatoPerSempre), StatoAzione::Rifiutata(Motivo::EliminatoPerSempre), None),
        ] {
            let mut r = apri(&b);
            let id = r.comincia(vec![nuova(r"C:\a", "")], ORA).unwrap()[0];
            assert!(r.comincia_a_rimettere(&[id]).is_err(), "non è ancora altrove");
            r.esito(id, &fatto(CESTINATO)).unwrap();
            assert!(r.azioni().last().unwrap().da_rimettere().is_some());
            r.comincia_a_rimettere(&[id]).unwrap();
            assert!(r.comincia_a_rimettere(&[id]).is_err(), "due volte no");
            // Chi legge a questo punto sa da che parte andava.
            let sospesa = apri(&b).azioni().last().unwrap().clone();
            assert_eq!((sospesa.stato, sospesa.indietro, sospesa.ora_in.as_deref()), (StatoAzione::NonSiSa, true, Some(CESTINATO)));
            r.esito(id, &COMINCIO).unwrap();
            r.esito(id, &evento).unwrap();
            let a = r.azioni().last().unwrap();
            assert_eq!((a.stato, a.ora_in.as_deref()), (stato, ora_in));
            assert_eq!(apri(&b).azioni().last(), Some(a));
        }
    }

    #[test]
    fn rimettere_e_guardare() {
        let b = Banco::nuovo();
        b.cartella("da");
        b.cartella("a");
        for (nome, stato, resta) in [("da/f.txt", StatoAzione::Rimessa, false), ("a/f.txt", StatoAzione::Fatta, true)] {
            let (qui, la) = (b.percorso("da/f.txt"), b.percorso("a/f.txt"));
            let mut r = apri(&b);
            let id = r.comincia(vec![nuova(&qui, &la)], ORA).unwrap()[0];
            r.esito(id, &fatto(&la)).unwrap();
            r.comincia_a_rimettere(&[id]).unwrap();
            fs::write(b.percorso(nome), "prova").unwrap();
            // Senza il permesso di toccarlo, è ancora dov'era finito; se è in `da`, non ce l'ha riportato isola.
            assert_eq!(guarda(apri(&b).azioni().last().unwrap(), &b, &Sempre).0, resta.then_some(Dove::Altrove));
            r.esito(id, &COMINCIO).unwrap();
            let mut r = apri(&b);
            let dove = guarda(r.azioni().last().unwrap(), &b, &Sempre).0.unwrap();
            r.verificata(id, dove).unwrap();
            let a = r.azioni().last().unwrap();
            assert_eq!((a.stato, a.ora_in.is_some(), a.indietro), (stato, resta, false));
            fs::remove_file(b.percorso(nome)).unwrap();
        }
    }

    /// `Toccata` è sul disco, con l'impronta, prima che parta il permesso; se non si riesce a scrivere, il permesso non parte.
    #[test]
    fn toccata_scritta_prima_del_permesso() {
        let b = Banco::nuovo();
        b.cartella("da");
        let qui = b.percorso("da/setup.exe");
        fs::write(&qui, "prova").unwrap();
        let mut r = apri(&b);
        // Un installer: l'impronta non la dà il motore.
        let nuova = || Nuova { genere: Genere::Installer, impronta: String::new(), ..nuova(&qui, "") };
        let id = r.comincia(vec![nuova(), nuova()], ORA).unwrap();
        let comincio = EventoAzione::Comincio { indice: 0, impronta: Some(IMPRONTA.into()) };
        r.esito(id[0], &comincio).unwrap();
        let ultima: Azione = serde_json::from_str(testo(&b).lines().last().unwrap()).unwrap();
        assert_eq!((ultima.id, ultima.stato, ultima.toccata, ultima.impronta.as_str()), (id[0], StatoAzione::Toccata, true, IMPRONTA));
        let guarda_tutte = |r: &Registro| r.azioni().iter().map(|a| guarda(a, &b, &Sempre).0).collect::<Vec<_>>();
        assert_eq!(guarda_tutte(&apri(&b)), [Some(Dove::AlSuoPosto); 2]);
        fs::write(&qui, "altro").unwrap();
        assert_eq!(guarda_tutte(&apri(&b))[0], None, "con l'impronta si vede che è un altro");
        r.accoda = Box::new(|_, _| Err(io::ErrorKind::StorageFull.into()));
        assert!(r.esito(id[1], &comincio).is_err());
    }

    /// Senza il permesso di toccarlo, nemmeno chi dice che il file si è mosso fa passare l'azione per avvenuta.
    #[test]
    fn mai_toccata_mai_avvenuta() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", r"C:\b"), nuova(r"C:\c", "")], ORA).unwrap();
        r.esito(id[1], &fatto(CESTINATO)).unwrap();
        r.comincia_a_rimettere(&id[1..]).unwrap();
        let mut r = apri(&b);
        r.verificata(id[0], Dove::Altrove).unwrap();
        r.verificata(id[1], Dove::AlSuoPosto).unwrap();
        assert!(r.azioni().iter().all(|a| a.stato == StatoAzione::NonSiSa), "{:?}", r.azioni());
        r.verificata(id[0], Dove::AlSuoPosto).unwrap();
        r.verificata(id[1], Dove::Altrove).unwrap();
        assert_eq!(r.azioni().iter().map(|a| a.stato).collect::<Vec<_>>(), [StatoAzione::Rifiutata(Motivo::NonRiuscito), StatoAzione::Fatta]);
    }

    /// Perso di vista non è «al suo posto», qualunque sia il motivo.
    #[test]
    fn perso_di_vista() {
        for motivo in [Motivo::InUso, Motivo::Cambiato, Motivo::NonRiuscito, Motivo::EliminatoPerSempre] {
            for indietro in [false, true] {
                let b = Banco::nuovo();
                let mut r = apri(&b);
                let id = r.comincia(vec![nuova(r"C:\a", "")], ORA).unwrap()[0];
                r.esito(id, &COMINCIO).unwrap();
                if indietro {
                    r.esito(id, &fatto(CESTINATO)).unwrap();
                    r.comincia_a_rimettere(&[id]).unwrap();
                    r.esito(id, &COMINCIO).unwrap();
                }
                r.esito(id, &EventoAzione::Rifiutato { indice: 0, motivo, ora_in: None, impronta: None, byte: None, perso: true }).unwrap();
                let a = &r.azioni()[0];
                assert_eq!((a.stato, a.da_rimettere()), (StatoAzione::NonSiSa, None), "{motivo:?} {indietro}");
                assert_eq!(apri(&b).azioni()[0], *a);
            }
        }
    }

    /// Il disco si riempie a metà di `comincia`: le righe arrivate si chiudono, e se non si può ci pensa la ripresa.
    #[test]
    fn comincia_fallita_a_meta() {
        for guasti in [1, 2] {
            let b = Banco::nuovo();
            b.cartella("da");
            let nuove = ["uno", "due"].map(|n| {
                let p = b.percorso(&format!("da/{n}"));
                fs::write(&p, "prova").unwrap();
                nuova(&p, "")
            });
            let mut r = apri(&b);
            let restano = std::sync::Mutex::new(guasti);
            r.accoda = Box::new(move |file, righe| {
                let mut restano = restano.lock().unwrap();
                if *restano == 0 {
                    return accoda_sul_disco(file, righe);
                }
                *restano -= 1;
                // La prima riga intera e un pezzo della seconda.
                let fine = righe.iter().position(|b| *b == b'\n').unwrap() + 9;
                accoda_sul_disco(file, &righe[..fine])?;
                Err(io::ErrorKind::StorageFull.into())
            });
            assert!(r.comincia(nuove.into(), ORA).is_err());
            assert!(r.azioni().iter().all(|a| !a.stato.senza_esito()));
            let mut r = apri(&b);
            let id: Vec<u64> = r.azioni().iter().map(|a| a.id).collect();
            if guasti == 2 {
                for id in &id {
                    let a = r.azioni().iter().find(|a| a.id == *id).unwrap();
                    let dove = guarda(a, &b, &Sempre).0.unwrap();
                    r.verificata(*id, dove).unwrap();
                }
            }
            assert!(!r.azioni().is_empty());
            assert!(r.azioni().iter().all(|a| a.stato == StatoAzione::Rifiutata(Motivo::NonRiuscito)), "{:?}", r.azioni());
        }
    }

    /// Lo stesso con `comincia_a_rimettere`: il file resta «altrove», e si può riprovare.
    #[test]
    fn rimettere_fallita_a_meta() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", "")], ORA).unwrap()[0];
        r.esito(id, &fatto(CESTINATO)).unwrap();
        let guasto = std::sync::atomic::AtomicBool::new(true);
        r.accoda = Box::new(move |file, righe| {
            accoda_sul_disco(file, righe)?;
            if guasto.swap(false, std::sync::atomic::Ordering::SeqCst) { Err(io::ErrorKind::StorageFull.into()) } else { Ok(()) }
        });
        assert!(r.comincia_a_rimettere(&[id]).is_err());
        for r in [&r, &apri(&b)] {
            assert_eq!(r.azioni()[0].stato, StatoAzione::Fatta);
            assert!(r.azioni()[0].da_rimettere().is_some());
        }
        r.comincia_a_rimettere(&[id]).unwrap();
    }

    /// Un esito che non si scrive non vale nemmeno in memoria: se no la pagina direbbe «fatta», e riaprendo non si saprebbe.
    #[test]
    fn esito_non_scritto_non_vale() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", ""), nuova(r"C:\b", "")], ORA).unwrap();
        r.esito(id[0], &COMINCIO).unwrap();
        r.accoda = Box::new(|_, _| Err(io::ErrorKind::StorageFull.into()));
        assert!(r.esito(id[0], &fatto(CESTINATO)).is_err() && r.finito(&id).is_err());
        assert_eq!(r.azioni().iter().map(|a| a.stato).collect::<Vec<_>>(), [StatoAzione::Toccata, StatoAzione::Cominciata]);
        r.accoda = Box::new(accoda_sul_disco);
        r.esito(id[0], &fatto(CESTINATO)).unwrap();
        assert_eq!(apri(&b).azioni()[0].ora_in.as_deref(), Some(CESTINATO));
    }

    /// R40: ogni riga va all'azione del suo ordine, e solo se può essere vera.
    #[test]
    fn ricevuta_solo_al_suo_ordine() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", ""), nuova(r"C:\b", ""), nuova(r"C:\c", ""), nuova(r"C:\d", "")], ORA).unwrap();
        for id in &id[..3] {
            r.esito(*id, &COMINCIO).unwrap();
        }
        let riga = |ordine, indice, e: &EventoAzione| {
            let mut evento = e.clone();
            let (EventoAzione::Fatto { indice: i, .. } | EventoAzione::Rifiutato { indice: i, .. } | EventoAzione::Comincio { indice: i, .. }) = &mut evento else { panic!() };
            *i = indice;
            Ricevuta { ordine, evento }
        };
        let ordine = r.azioni()[0].ordine;
        assert!(ordine != 0 && r.azioni().iter().zip(0..).all(|(a, i)| (a.ordine, a.voce) == (ordine, i)));
        let mut r = apri(&b);
        let righe = [
            riga(ordine, 0, &fatto(CESTINATO)),
            riga(ordine, 0, &rifiutato(Motivo::Cambiato)),
            riga(ordine + 1, 1, &fatto(CESTINATO)),
            riga(0, 1, &fatto(CESTINATO)),
            riga(ordine, 9, &fatto(CESTINATO)),
            riga(ordine, 2, &rifiutato(Motivo::InUso)),
            // Senza il permesso non si è mosso; e un `Comincio` non è un esito.
            riga(ordine, 3, &COMINCIO),
            riga(ordine, 3, &fatto(CESTINATO)),
        ];
        let (scritte, esito) = r.dalla_ricevuta(&righe);
        esito.unwrap();
        assert_eq!(scritte.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [id[0], id[2]]);
        let stati = |r: &Registro| r.azioni().iter().map(|a| a.stato).collect::<Vec<_>>();
        assert_eq!(stati(&r), [StatoAzione::Fatta, StatoAzione::NonSiSa, StatoAzione::Rifiutata(Motivo::InUso), StatoAzione::NonSiSa]);
        assert_eq!(stati(&apri(&b)), stati(&r));
        assert!(r.azioni()[0].da_rimettere().is_some());
        // Rimessa con un altro ordine: le righe di prima non sono più sue, e il numero non torna nemmeno riaprendo.
        r.comincia_a_rimettere(&id[..1]).unwrap();
        let altro = r.azioni()[0].ordine;
        assert!(altro > ordine);
        r.esito(id[0], &COMINCIO).unwrap();
        assert!(r.dalla_ricevuta(&righe).0.is_empty());
        let mut r = apri(&b);
        assert!(r.comincia(vec![nuova(r"C:\e", "")], ORA).unwrap()[0] > altro);
        assert_eq!(r.dalla_ricevuta(&[riga(altro, 0, &fatto(r"C:\a"))]).0.len(), 1);
        assert_eq!(r.azioni()[0].stato, StatoAzione::Rimessa);
    }

    /// Si ferma al primo errore; una riga a metà non conta, e chi non si può leggere non è vuoto.
    #[test]
    fn ricevuta_letta_e_scritta() {
        let b = Banco::nuovo();
        assert!(leggi_ricevuta(&b.dati()).unwrap().is_none());
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", ""), nuova(r"C:\b", "")], ORA).unwrap();
        id.iter().for_each(|id| r.esito(*id, &COMINCIO).unwrap());
        let intera = disco_protocollo::azioni::riga_da_ricevuta(&Ricevuta { ordine: id[0], evento: fatto(CESTINATO) });
        fs::write(b.dati().join(RICEVUTA), format!("\n{intera}\n\n{}\n\n{intera}", &intera[..intera.len() / 2])).unwrap();
        let righe = leggi_ricevuta(&b.dati()).unwrap().unwrap();
        assert_eq!(righe.len(), 2);
        r.accoda = Box::new(|_, _| Err(io::ErrorKind::StorageFull.into()));
        let (scritte, esito) = r.dalla_ricevuta(&righe);
        assert!(scritte.is_empty() && esito.is_err() && r.azioni()[0].stato == StatoAzione::Toccata);
        togli_ricevuta(&b.dati()).unwrap();
        assert!(leggi_ricevuta(&b.dati()).unwrap().is_none());
        fs::create_dir(b.dati().join(RICEVUTA)).unwrap();
        assert!(leggi_ricevuta(&b.dati()).is_err());
    }

    /// R42: della voce c'è solo `Mosso`. Il posto si tiene, ma vale solo se là c'è proprio lui.
    #[test]
    fn mosso_e_da_verificare() {
        let b = Banco::nuovo();
        b.cartella("da");
        b.cartella("cestino");
        let (qui, la, accanto) = (b.percorso("da/f.txt"), b.percorso("cestino/$Rf.txt"), b.percorso("da/f (2).txt"));
        // Se lo si riporta indietro, dove è arrivato, che cosa c'è lì, e che cosa se ne capisce.
        for (indietro, arrivo, contenuto, atteso) in [
            (false, &la, Some("prova"), Some((StatoAzione::Fatta, Some(&la)))),
            (false, &la, Some("altro"), None),
            (false, &la, None, None),
            (true, &qui, Some("prova"), Some((StatoAzione::Rimessa, None))),
            (true, &accanto, Some("prova"), Some((StatoAzione::Rimessa, Some(&accanto)))),
            (true, &accanto, Some("altro"), None),
        ] {
            for p in [&qui, &la, &accanto] {
                let _ = fs::remove_file(p);
            }
            let _ = fs::remove_file(b.dati().join(FILE));
            let mut r = apri(&b);
            let id = r.comincia(vec![nuova(&qui, "")], ORA).unwrap()[0];
            r.esito(id, &COMINCIO).unwrap();
            if indietro {
                r.esito(id, &fatto(&la)).unwrap();
                r.comincia_a_rimettere(&[id]).unwrap();
                r.esito(id, &COMINCIO).unwrap();
            }
            if let Some(c) = contenuto {
                fs::write(arrivo, c).unwrap();
            }
            let riga = Ricevuta { ordine: r.azioni()[0].ordine, evento: EventoAzione::Mosso { indice: 0, ora_in: arrivo.clone() } };
            assert!(r.dalla_ricevuta(std::slice::from_ref(&riga)).0.is_empty(), "non è un esito");
            // La ricevuta adesso si può togliere: il posto è nel registro.
            let mut r = apri(&b);
            let a = r.azioni()[0].clone();
            assert_eq!((a.stato, a.mosso_in.as_ref(), a.da_rimettere()), (StatoAzione::NonSiSa, Some(arrivo), None));
            let dove = guarda(&a, &b, &Sempre).0;
            assert_eq!(dove.is_some(), atteso.is_some(), "{indietro} {contenuto:?}");
            if let (Some(dove), Some((stato, ora_in))) = (dove, atteso) {
                r.verificata(id, dove).unwrap();
                let a = &r.azioni()[0];
                assert_eq!((a.stato, a.ora_in.as_ref(), &a.mosso_in), (stato, ora_in, &None));
                assert_eq!(a.da_rimettere().is_some(), stato == StatoAzione::Fatta);
            } else {
                assert_eq!(r.azioni()[0].mosso_in.as_ref(), Some(arrivo), "dove guardare si sa ancora");
            }
        }
    }

    /// Con l'esito, `Mosso` non conta, comunque siano in fila; e senza il permesso non conta mai.
    #[test]
    fn mosso_solo_senza_esito() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", ""), nuova(r"C:\b", ""), nuova(r"C:\c", "")], ORA).unwrap();
        id[..2].iter().for_each(|id| r.esito(*id, &COMINCIO).unwrap());
        let perso = EventoAzione::Rifiutato { indice: 1, motivo: Motivo::NonRiuscito, ora_in: None, impronta: None, byte: None, perso: true };
        let riga = |evento| Ricevuta { ordine: id[0], evento };
        let mosso = |indice| riga(EventoAzione::Mosso { indice, ora_in: CESTINATO.into() });
        let righe = [mosso(0), riga(fatto(CESTINATO)), mosso(1), riga(perso), mosso(2)];
        assert_eq!(r.dalla_ricevuta(&righe).0.len(), 2);
        let scritto = testo(&b);
        assert!(r.azioni().iter().all(|a| a.mosso_in.is_none()));
        let mut r = apri(&b);
        assert!(r.dalla_ricevuta(&righe).0.is_empty());
        assert_eq!(testo(&b), scritto, "una seconda lettura non scrive niente");
    }

    /// n3: una voce sola per azione, se no un esito non troverebbe più la sua.
    #[test]
    fn rimettere_due_volte_la_stessa() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", "")], ORA).unwrap()[0];
        r.esito(id, &fatto(CESTINATO)).unwrap();
        let scritto = testo(&b);
        assert_eq!(r.comincia_a_rimettere(&[id, id]).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!((testo(&b), r.azioni()[0].stato), (scritto, StatoAzione::Fatta));
    }

    /// Il processo è finito senza dire tutto.
    #[test]
    fn processo_finito_a_meta() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia((0..4).map(|n| nuova(&format!(r"C:\{n}"), "")).collect(), ORA).unwrap();
        r.esito(id[0], &COMINCIO).unwrap();
        r.esito(id[0], &fatto(CESTINATO)).unwrap();
        r.esito(id[1], &COMINCIO).unwrap();
        r.finito(&id[..3]).unwrap();
        let attesi = [StatoAzione::Fatta, StatoAzione::NonSiSa, StatoAzione::Rifiutata(Motivo::NonRiuscito), StatoAzione::Cominciata];
        assert_eq!(r.azioni().iter().map(|a| a.stato).collect::<Vec<_>>(), attesi);
        // Dopo un `Comincio`, «non riuscito» vuol dire che conviene guardare.
        r.esito(id[3], &COMINCIO).unwrap();
        r.esito(id[3], &rifiutato(Motivo::NonRiuscito)).unwrap();
        assert_eq!(r.azioni()[3].stato, StatoAzione::NonSiSa);
    }

    #[test]
    fn dodici_mesi() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let vecchio = ORA - 400 * GIORNO;
        let id = r.comincia(vec![nuova(r"C:\finita", ""), nuova(r"C:\sospesa", ""), nuova(r"C:\non si sa", "")], vecchio).unwrap();
        r.esito(id[0], &fatto(CESTINATO)).unwrap();
        r.esito(id[2], &COMINCIO).unwrap();
        r.finito(&id[2..]).unwrap();
        let recente = r.comincia(vec![nuova(r"C:\recente", "")], ORA - 365 * GIORNO).unwrap()[0];
        r.esito(recente, &fatto(CESTINATO)).unwrap();
        // L'orologio è avanti di oltre sessanta giorni, o indietro, rispetto all'ultima riga: non si toglie niente.
        let prima = testo(&b);
        for ora in [ORA, ORA + 400 * GIORNO, vecchio] {
            assert_eq!((Registro::apri(&b.dati(), ora).unwrap().azioni().len(), testo(&b) == prima), (4, true));
        }
        let ultima = r.comincia(vec![nuova(r"C:\ultima", "")], ORA - 60 * GIORNO).unwrap()[0];
        fs::write(b.dati().join(FILE), format!("{}non si legge\n", testo(&b))).unwrap();
        // Se non si può riscrivere, non si perde niente.
        let tmp = b.dati().join(format!("{FILE}.tmp"));
        fs::create_dir(&tmp).unwrap();
        let prima = testo(&b);
        assert_eq!(apri(&b).azioni().len(), 5);
        assert_eq!(testo(&b), prima);
        fs::remove_dir(&tmp).unwrap();
        let r = apri(&b);
        assert_eq!(r.azioni().iter().map(|a| a.id).collect::<Vec<_>>(), [id[1], id[2], recente, ultima]);
        assert!(!testo(&b).contains("finita") && testo(&b).contains("non si legge"));
        assert_eq!(testo(&b).lines().filter(|l| l.contains("recente")).count(), 2, "tutta la sua storia");
        assert_eq!(nomi(&b.dati()), [FILE], "nessun temporaneo");
        // Con l'orologio indietro non si butta niente.
        assert_eq!(Registro::apri(&b.dati(), 0).unwrap().azioni().len(), 4);
    }

    /// L'orologio è tornato indietro di poco: ciò che sembra vecchio lo è per un'ora in cui non si può credere.
    #[test]
    fn orologio_indietro_non_si_pulisce() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", "")], ORA - 400 * GIORNO).unwrap()[0];
        r.esito(id, &fatto(CESTINATO)).unwrap();
        r.comincia(vec![nuova(r"C:\b", "")], ORA).unwrap();
        let restano = |ora| Registro::apri(&b.dati(), ora).unwrap().azioni().len();
        assert_eq!((restano(ORA - 1), restano(ORA)), (2, 1));
    }

    #[test]
    fn campi_di_domani_conservati() {
        let b = Banco::nuovo();
        apri(&b).comincia(vec![nuova(r"C:\a", "")], ORA).unwrap();
        fs::write(b.dati().join(FILE), testo(&b).replacen('{', r#"{"domani":[1],"#, 1)).unwrap();
        let mut r = apri(&b);
        let id = r.azioni()[0].id;
        r.verificata(id, Dove::AlSuoPosto).unwrap();
        assert!(testo(&b).lines().last().unwrap().contains(r#""domani":[1]"#));
    }

    #[test]
    fn debug_senza_percorsi() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![Nuova { impronta: "segreto".into(), ..nuova(r"C:\segreto", r"C:\segreto\a") }], ORA).unwrap()[0];
        r.esito(id, &fatto(r"C:\segreto\b")).unwrap();
        assert!(!format!("{:?}", r.azioni()).contains("segreto"));
    }
}
