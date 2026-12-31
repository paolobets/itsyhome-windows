//! Il registro delle azioni sui file (`disco-registro.jsonl`): una riga JSON per ogni cambio di stato, e vale l'ultima.
//!
//! Prima si scrive l'intenzione, sul disco davvero, e solo poi si ordina: qualunque cosa succeda in mezzo, resta scritto quale
//! file si stava toccando. Un'azione cominciata e senza esito diventa [`StatoAzione::NonSiSa`], e si scioglie solo guardando
//! dove sta il file ([`guarda`]). Ciò che non si legge non si butta, e non fa perdere il resto.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use casa_core::config::{leggi_riprovando, scrivi_atomico, Extra};
use disco::impronte::{completa, esadecimale, Lettura};
use disco::perimetro::componenti;
use disco::scorri::{Controllo, Trovato};
use disco_azioni::luogo::nel_cestino;
use disco_protocollo::azioni::{DaRimettere, EventoAzione, Motivo};
use disco_protocollo::Nuvola;
use serde::{Deserialize, Serialize};

use super::Sistema;

const FILE: &str = "disco-registro.jsonl";
/// Dodici mesi, contando anche l'anno bisestile.
const TENUTA: i64 = 366 * 24 * 3600;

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
    Cominciata,
    Fatta,
    Rifiutata(Motivo),
    Rimessa,
    /// Cominciata, ma com'è finita non si sa.
    NonSiSa,
}

impl StatoAzione {
    fn senza_esito(self) -> bool {
        matches!(self, Self::Cominciata | Self::NonSiSa)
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
    /// Lo si sta riportando in `da`: riguarda `Cominciata` e `NonSiSa`.
    #[serde(default)]
    pub indietro: bool,
    #[serde(flatten)]
    pub extra: Extra,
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
    /// Le azioni di cui è uscito `Comincio`: il file può non essere più al suo posto.
    toccate: HashSet<u64>,
}

impl Registro {
    /// Legge il registro di `dati`, la cartella di [`cartella_dati`](super::cartella_dati), e toglie le azioni finite da più
    /// di dodici mesi. Con un errore non si comincia nessuna azione. `ora` è in secondi Unix.
    pub fn apri(dati: &Path, ora: i64) -> io::Result<Self> {
        /// Di una riga che non si capisce, almeno il numero: non va dato a un'altra.
        #[derive(Deserialize)]
        struct SoloId {
            id: u64,
        }
        let file = dati.join(FILE);
        let byte = leggi_riprovando(|| fs::read(&file))?.unwrap_or_default();
        let righe: Vec<(&[u8], Option<Azione>)> =
            byte.split(|b| *b == b'\n').filter(|r| !r.trim_ascii().is_empty()).map(|r| (r, serde_json::from_slice(r).ok())).collect();
        let (mut azioni, mut dove): (Vec<Azione>, HashMap<u64, usize>) = Default::default();
        // I numeri partono dall'ora: non tornano nemmeno se il registro sparisce, o se una riga rovinata nasconde il suo.
        let mut prossimo = u64::try_from(ora).unwrap_or(0);
        for (riga, letta) in &righe {
            let id = letta.as_ref().map(|a| a.id).or_else(|| Some(serde_json::from_slice::<SoloId>(riga).ok()?.id));
            prossimo = prossimo.max(id.map_or(0, |id| id.saturating_add(1)));
            let Some(a) = letta else { continue };
            let posto = *dove.entry(a.id).or_insert(azioni.len());
            match azioni.get_mut(posto) {
                Some(prima) => *prima = a.clone(),
                None => azioni.push(a.clone()),
            }
        }
        let vecchie: HashSet<u64> = azioni.iter().filter(|a| !a.stato.senza_esito() && a.quando < ora.saturating_sub(TENUTA)).map(|a| a.id).collect();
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
        for a in azioni.iter_mut().filter(|a| a.stato == StatoAzione::Cominciata) {
            a.stato = StatoAzione::NonSiSa;
        }
        Ok(Self { file, azioni, prossimo, a_meta, toccate: HashSet::new() })
    }

    pub fn azioni(&self) -> &[Azione] {
        &self.azioni
    }

    /// Scrive che si stanno per fare queste azioni, e dà i loro numeri nello stesso ordine. Si ordina solo dopo un `Ok`: le
    /// righe sono già sul disco.
    pub fn comincia(&mut self, nuove: Vec<Nuova>, ora: i64) -> io::Result<Vec<u64>> {
        let da = self.prossimo;
        // Anche se la scrittura non riesce: qualche riga può essere arrivata sul disco.
        self.prossimo = da.saturating_add(nuove.len() as u64);
        let nuove: Vec<Azione> = (da..)
            .zip(nuove)
            .map(|(id, Nuova { genere, da, a, byte, impronta })| Azione {
                id,
                quando: ora,
                genere,
                da,
                a,
                byte,
                impronta,
                stato: StatoAzione::Cominciata,
                ora_in: None,
                indietro: false,
                extra: Extra::new(),
            })
            .collect();
        self.aggiungi(&nuove)?;
        let id = nuove.iter().map(|a| a.id).collect();
        self.azioni.extend(nuove);
        Ok(id)
    }

    /// Lo stesso per riportare dei file dov'erano. Rifiuta tutto se uno non si può rimettere. Le voci dell'ordine sono i loro
    /// [`Azione::da_rimettere`], chiesti prima.
    pub fn comincia_a_rimettere(&mut self, id: &[u64]) -> io::Result<()> {
        let nuove = id
            .iter()
            .map(|id| {
                let a = self.azioni.iter().find(|a| a.id == *id).filter(|a| a.da_rimettere().is_some())?;
                Some(Azione { stato: StatoAzione::Cominciata, indietro: true, ..a.clone() })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(io::ErrorKind::InvalidInput)?;
        self.aggiungi(&nuove)?;
        nuove.into_iter().for_each(|a| self.metti(a));
        Ok(())
    }

    /// Segna ciò che ha detto il processo delle azioni di una cominciata; tutto il resto non cambia niente. Con un errore
    /// l'esito vale finché isola è aperta, poi torna [`StatoAzione::NonSiSa`].
    pub fn esito(&mut self, id: u64, evento: &EventoAzione) -> io::Result<()> {
        let Some(a) = self.azioni.iter().find(|a| a.id == id && a.stato == StatoAzione::Cominciata) else { return Ok(()) };
        let mut a = a.clone();
        match evento {
            EventoAzione::Pronto { .. } | EventoAzione::Finito => return Ok(()),
            EventoAzione::Comincio { .. } => {
                self.toccate.insert(id);
                return Ok(());
            }
            EventoAzione::Fatto { ora_in, impronta, .. } => {
                a.stato = if a.indietro { StatoAzione::Rimessa } else { StatoAzione::Fatta };
                a.ora_in = Some(ora_in.clone()).filter(|p| *p != a.da);
                a.impronta = impronta.clone();
            }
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
            EventoAzione::Rifiutato { motivo: Motivo::NonRiuscito, .. } if self.toccate.contains(&id) => a.stato = StatoAzione::NonSiSa,
            EventoAzione::Rifiutato { motivo, .. } => a.stato = ferma(&a, *motivo),
        }
        self.cambia(a)
    }

    /// Il processo delle azioni è finito e se n'è letto tutto lo stdout. Di quelle ancora senza esito, chi non ha dato nemmeno
    /// `Comincio` non è stata toccata; delle altre non si sa.
    pub fn finito(&mut self, id: &[u64]) -> io::Result<()> {
        let mut esito = Ok(());
        for a in self.azioni.clone().into_iter().filter(|a| id.contains(&a.id) && a.stato == StatoAzione::Cominciata) {
            let stato = if self.toccate.contains(&a.id) { StatoAzione::NonSiSa } else { ferma(&a, Motivo::NonRiuscito) };
            esito = esito.and(self.cambia(Azione { stato, ..a }));
        }
        esito
    }

    /// Scioglie un'azione [`StatoAzione::NonSiSa`] con ciò che ha visto [`guarda`]. Se intanto è cambiata non fa niente.
    pub fn verificata(&mut self, id: u64, dove: Dove) -> io::Result<()> {
        let Some(mut a) = self.azioni.iter().find(|a| a.id == id && a.stato == StatoAzione::NonSiSa).cloned() else { return Ok(()) };
        (a.stato, a.ora_in) = match (dove, a.indietro) {
            (Dove::AlSuoPosto, false) => (StatoAzione::Rifiutata(Motivo::NonRiuscito), None),
            (Dove::AlSuoPosto, true) => (StatoAzione::Rimessa, None),
            (Dove::Altrove, false) => (StatoAzione::Fatta, Some(a.a.clone())),
            (Dove::Altrove, true) => (StatoAzione::Fatta, a.ora_in),
        };
        self.cambia(a)
    }

    fn cambia(&mut self, mut a: Azione) -> io::Result<()> {
        a.indietro &= a.stato.senza_esito();
        self.toccate.remove(&a.id);
        let scritta = self.aggiungi(std::slice::from_ref(&a));
        self.metti(a);
        scritta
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
        let mut file = File::options().append(true).create(true).open(&self.file)?;
        // Finché non si sa che è andata, l'ultima riga può essere a metà.
        self.a_meta = true;
        file.write_all(&righe)?;
        file.sync_all()?;
        self.a_meta = false;
        Ok(())
    }
}

/// Lo stato di un'azione che non ha mosso il file: se lo si riportava indietro è ancora dov'era finito.
fn ferma(a: &Azione, motivo: Motivo) -> StatoAzione {
    if a.indietro { StatoAzione::Fatta } else { StatoAzione::Rifiutata(motivo) }
}

/// Dove si è trovato il file di un'azione.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dove {
    /// In `da`.
    AlSuoPosto,
    /// Dove lo si mandava, o da dove lo si riportava indietro.
    Altrove,
}

/// Guarda dov'è il file di un'azione [`StatoAzione::NonSiSa`], dalla dimensione e dall'impronta. `None` = non basta: è in
/// tutti e due i posti, in nessuno, non se ne sa l'impronta, non si legge o qualcuno lo tiene aperto. Legge tutto il file: va
/// chiamata fuori dal thread dell'interfaccia, e mai con un processo delle azioni avviato da isola ancora in corso.
pub fn guarda(a: &Azione, s: &dyn Sistema, c: &dyn Controllo) -> Option<Dove> {
    if a.impronta.is_empty() {
        return None;
    }
    let altrove = if a.indietro { a.ora_in.as_deref()? } else { &a.a };
    let la = if altrove.is_empty() { Trovata::No } else { cerca(altrove, a, s, c) };
    match (cerca(&a.da, a, s, c), la) {
        (Trovata::Si, Trovata::No) => Some(Dove::AlSuoPosto),
        (Trovata::No, Trovata::Si) => Some(Dove::Altrove),
        _ => None,
    }
}

enum Trovata {
    Si,
    /// Lì non c'è niente, o c'è un altro file.
    No,
    NonSiSa,
}

fn cerca(percorso: &str, a: &Azione, s: &dyn Sistema, c: &dyn Controllo) -> Trovata {
    let l = s.luoghi();
    let p = Path::new(percorso);
    // Mai un percorso in rete: il registro è un file, e chiunque lo può scrivere.
    if componenti(p).is_none() || !p.ancestors().last().is_some_and(l.fissa) {
        return Trovata::NonSiSa;
    }
    match (l.esiste)(p) {
        Ok(true) => {}
        Ok(false) => return Trovata::No,
        Err(_) => return Trovata::NonSiSa,
    }
    let Ok(m) = fs::symlink_metadata(p) else { return Trovata::NonSiSa };
    if !m.is_file() || m.len() != a.byte {
        return Trovata::No;
    }
    let Ok(modificato) = m.modified() else { return Trovata::NonSiSa };
    let t = Trovato { percorso: p.to_owned(), byte: a.byte, modificato, nuvola: Nuvola::No, nascosto: false };
    let Lettura::Fatta(i) = completa(&t, c) else { return Trovata::NonSiSa };
    if esadecimale(&i) != a.impronta {
        return Trovata::No;
    }
    // Un processo delle azioni rimasto da prima finisce il file che ha in mano, e lo tiene aperto.
    if File::options().read(true).share_mode(0).open(p).is_err() {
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
        EventoAzione::Rifiutato { indice: 0, motivo, ora_in: None, impronta: None, byte: None }
    }

    const COMINCIO: EventoAzione = EventoAzione::Comincio { indice: 0 };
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
        // Quali posti hanno il file, e che cosa se ne deve capire. `x` = lì ce n'è un altro, della stessa misura.
        for (da, a, atteso) in [
            ("si", "no", Some(StatoAzione::Rifiutata(Motivo::NonRiuscito))),
            ("si", "x", Some(StatoAzione::Rifiutata(Motivo::NonRiuscito))),
            ("no", "si", Some(StatoAzione::Fatta)),
            ("x", "si", Some(StatoAzione::Fatta)),
            ("si", "si", None),
            ("no", "no", None),
            ("x", "x", None),
        ] {
            let _ = fs::remove_file(b.dati().join(FILE));
            let (qui, la) = (b.percorso("da/f.txt"), b.percorso("a/f.txt"));
            for (dove, che_cosa) in [(&qui, da), (&la, a)] {
                let _ = fs::remove_file(dove);
                if che_cosa != "no" {
                    fs::write(dove, if che_cosa == "si" { "prova" } else { "altro" }).unwrap();
                }
            }
            apri(&b).comincia(vec![nuova(&qui, &la)], ORA).unwrap();
            // Isola si è fermata lì; alla riapertura non si sa.
            let mut r = apri(&b);
            let id = r.azioni()[0].id;
            assert_eq!(r.azioni()[0].stato, StatoAzione::NonSiSa);
            let dove = guarda(&r.azioni()[0], &b, &Sempre);
            if let Some(dove) = dove {
                r.verificata(id, dove).unwrap();
            }
            assert_eq!(r.azioni()[0].stato, atteso.unwrap_or(StatoAzione::NonSiSa), "{da} {a}");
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
        let a = r.azioni()[0].clone();
        assert_eq!(guarda(&a, &b, &Sempre), Some(Dove::AlSuoPosto));
        assert_eq!(guarda(&Azione { impronta: String::new(), ..a.clone() }, &b, &Sempre), None);
        for in_rete in [r"R:\f.txt", r"\\server\f.txt", "f.txt"] {
            assert_eq!(guarda(&Azione { a: in_rete.into(), ..a.clone() }, &b, &Sempre), None);
        }
        // Un processo delle azioni ce l'ha ancora in mano.
        let tenuto = File::options().read(true).share_mode(1).open(&qui).unwrap();
        assert_eq!(guarda(&a, &b, &Sempre), None);
        drop(tenuto);
        // Nel Cestino il nome lo sceglie Windows: se non è al suo posto non si sa dov'è.
        fs::remove_file(&qui).unwrap();
        assert_eq!(guarda(&a, &b, &Sempre), None);
    }

    #[test]
    fn rifiutato_ma_finito_altrove() {
        let b = Banco::nuovo();
        let mut r = apri(&b);
        let id = r.comincia(vec![nuova(r"C:\a", ""), nuova(r"C:\b", "")], ORA).unwrap();
        let altrove = |impronta: Option<&str>, byte| EventoAzione::Rifiutato { indice: 0, motivo: Motivo::Cambiato, ora_in: Some(CESTINATO.into()), impronta: impronta.map(Into::into), byte };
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
            let mut r = apri(&b);
            let dove = guarda(r.azioni().last().unwrap(), &b, &Sempre).unwrap();
            r.verificata(id, dove).unwrap();
            let a = r.azioni().last().unwrap();
            assert_eq!((a.stato, a.ora_in.is_some(), a.indietro), (stato, resta, false));
            fs::remove_file(b.percorso(nome)).unwrap();
        }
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
        fs::write(b.dati().join(FILE), format!("{}non si legge\n", testo(&b))).unwrap();
        // Se non si può riscrivere, non si perde niente.
        let tmp = b.dati().join(format!("{FILE}.tmp"));
        fs::create_dir(&tmp).unwrap();
        let prima = testo(&b);
        assert_eq!(apri(&b).azioni().len(), 4);
        assert_eq!(testo(&b), prima);
        fs::remove_dir(&tmp).unwrap();
        let r = apri(&b);
        assert_eq!(r.azioni().iter().map(|a| a.id).collect::<Vec<_>>(), [id[1], id[2], recente]);
        assert!(!testo(&b).contains("finita") && testo(&b).contains("non si legge"));
        assert_eq!(testo(&b).lines().filter(|l| l.contains("recente")).count(), 2, "tutta la sua storia");
        assert_eq!(nomi(&b.dati()), [FILE], "nessun temporaneo");
        // Con l'orologio indietro non si butta niente.
        assert_eq!(Registro::apri(&b.dati(), 0).unwrap().azioni().len(), 3);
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
