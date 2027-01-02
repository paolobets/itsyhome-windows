//! Un ordine, un file alla volta: controlli, `Comincio`, conferma, di nuovo i controlli legati al posto, azione, esito. Il
//! file resta aperto dal primo controllo alla fine, e se qualcosa non torna non si tocca.

use std::cell::Cell;
use std::path::{Path, PathBuf};

use disco::perimetro::componenti;
use disco_protocollo::azioni::{DaRimettere, EventoAzione, GenereLotto, Lotto, Motivo, Ordine};
use disco_protocollo::Richiesta;

use crate::cestino::{self, Detto};
use crate::ciclo::{Attesa, Canale};
use crate::controlli::{ancora_permesso, filo, prendi_da_rimettere, prendi_provato, si_riprende_da, Ambiente, Presa, Preso, Rifiuto};
use crate::luogo::arrivo;
use crate::shell::{Fallita, Mossa};
use crate::sposta;

/// Perché un file non si è mosso.
enum Fermo {
    No(Rifiuto),
    /// isola non c'è più, o non legge: il file non è stato toccato, e non si va avanti.
    Smetti,
    /// isola non ha confermato in tempo: lo stesso, ma lo si dice.
    Scaduto,
}

impl From<Motivo> for Fermo {
    fn from(m: Motivo) -> Self {
        Self::No(m.into())
    }
}

impl From<Rifiuto> for Fermo {
    fn from(r: Rifiuto) -> Self {
        Self::No(r)
    }
}

/// Dove sta adesso il file, e la sua impronta.
type Esito = Result<(PathBuf, String), Fermo>;

/// `true` = arrivato in fondo.
pub(crate) fn esegui(ordine: &Ordine, a: &Ambiente, canale: &mut Canale<'_>) -> bool {
    match ordine {
        Ordine::Cestina { genere: GenereLotto::Doppioni, lotto } if !sono_doppioni(lotto) => canale.rifiuta_da(0, lotto.file.len(), Motivo::Cambiato),
        Ordine::Cestina { lotto, .. } => un_lotto(a, lotto, canale, Presa::Cestino, &|preso, i, canale, ancora| cestina(a, preso, i, canale, ancora)),
        Ordine::Sposta { lotto, dove } => {
            let dove = Path::new(dove);
            un_lotto(a, lotto, canale, Presa::Sposta, &|preso, i, canale, ancora| in_cartella(a, &lotto.perimetro, preso, dove, i, canale, ancora))
        }
        Ordine::Rimetti { voci, perimetro } => uno_per_volta(voci, canale, &|voce, i, canale| rimetti(a, perimetro, voce, i, canale)),
    }
}

/// Se chi resta c'è, e tutti dichiarano il suo contenuto. Le impronte vere si rileggono poi, una per una.
fn sono_doppioni(l: &Lotto) -> bool {
    let Some(resta) = &l.resta else { return false };
    resta.impronta.is_some() && l.file.iter().all(|f| f.impronta == resta.impronta && f.byte == resta.byte)
}

/// Se il file è ancora da toccare, chiesto dopo la conferma.
type Ancora<'a> = &'a dyn Fn(&Preso) -> Result<(), Motivo>;

/// Un'azione sola su un file già controllato: `Comincio`, la conferma, i controlli che nell'attesa possono essere cambiati, e
/// poi lo sposta.
type Azione<'a> = &'a dyn Fn(Preso, usize, &mut Canale<'_>, Ancora<'_>) -> Esito;

fn un_lotto(a: &Ambiente, l: &Lotto, canale: &mut Canale<'_>, presa: Presa, agisci: Azione<'_>) -> bool {
    // Resta aperto fino in fondo: nessuno lo può scrivere, spostare né eliminare.
    let resta = match l.resta.as_ref().map(|p| prendi_provato(a, &l.perimetro, p, Presa::Resta, None)).transpose() {
        Ok(r) => r,
        Err(m) => return canale.rifiuta_da(0, l.file.len(), m),
    };
    let e_lei = || resta.as_ref().map_or(Ok(()), Preso::ancora_lui);
    let non_lui = resta.as_ref().map(|r| r.stato.identita);
    uno_per_volta(&l.file, canale, &|prova, i, canale| {
        let preso = prendi_provato(a, &l.perimetro, prova, presa, non_lui)?;
        e_lei()?;
        agisci(preso, i, canale, &|preso| ancora_permesso(a, &l.perimetro, preso).and_then(|()| e_lei()))
    })
}

fn uno_per_volta<T>(voci: &[T], canale: &mut Canale<'_>, fai: &dyn Fn(&T, usize, &mut Canale<'_>) -> Esito) -> bool {
    for (i, voce) in voci.iter().enumerate() {
        if !canale.avanti() {
            return false;
        }
        let indice = i as u32;
        match fai(voce, i, canale) {
            Ok((dove, impronta)) => _ = canale.scrivi(&EventoAzione::Fatto { indice, ora_in: dove.to_string_lossy().into_owned(), impronta }),
            Err(Fermo::No(r)) => {
                let ora_in = r.ora_in.map(|p| p.to_string_lossy().into_owned());
                let (byte, impronta) = r.misura.unzip();
                canale.scrivi(&EventoAzione::Rifiutato { indice, motivo: r.motivo, ora_in, impronta, byte, perso: r.perso });
                // Il Cestino non ha fatto ciò che prometteva, o il file non si trova più: gli altri non si toccano. Se la shell può
                // essere ancora ferma conta quello, qui sotto.
                if r.motivo == Motivo::EliminatoPerSempre && !canale.smesso() {
                    return canale.rifiuta_da(i + 1, voci.len(), Motivo::SenzaCestino);
                }
                if r.perso && !canale.smesso() {
                    return canale.rifiuta_da(i + 1, voci.len(), Motivo::NonRiuscito);
                }
            }
            Err(Fermo::Smetti) => return false,
            Err(Fermo::Scaduto) => {
                canale.rifiuta_da(i, i + 1, Motivo::NonRiuscito);
                return false;
            }
        }
        if canale.smesso() {
            canale.rifiuta_da(i + 1, voci.len(), Motivo::SenzaRisposta);
            return false;
        }
        // Agli altri Windows chiederebbe la stessa cosa.
        if canale.detto_di_no() {
            return canale.rifiuta_da(i + 1, voci.len(), Motivo::SenzaRisposta);
        }
    }
    true
}

/// Da quando torna, isola ha scritto che questo file si può toccare.
fn comincio(canale: &mut Canale<'_>, i: usize, preso: &Preso) -> Result<(), Fermo> {
    match canale.comincio(i, &preso.impronta) {
        Attesa::Confermata => Ok(()),
        Attesa::Scaduta => Err(Fermo::Scaduto),
        Attesa::Chiusa => Err(Fermo::Smetti),
    }
}

fn cestina(a: &Ambiente, mut preso: Preso, i: usize, canale: &mut Canale<'_>, ancora: Ancora<'_>) -> Esito {
    let p = preso.com_era.percorso.clone();
    (a.posto)(&p, preso.com_era.byte)?;
    comincio(canale, i, &preso)?;
    ancora(&preso)?;
    (a.posto)(&p, preso.com_era.byte)?;
    // Per ultimo: finché si aspetta, il file non lo può muovere nessuno.
    preso.allenta()?;
    let (in_tempo, no) = (Cell::new(false), Cell::new(false));
    let nel_cestino = |ora: &Path| cestino::nel_cestino(a, ora);
    let chiama = |preso: &Preso, atteso: &_| {
        let detto = cestino::aspetta(&*a.shell.cestina(&p, atteso), a.attesa_shell, preso, &nel_cestino, &*a.tieni);
        in_tempo.set(matches!(detto, Detto::InTempo(_)));
        no.set(matches!(detto, Detto::InTempo(Err(Fallita { motivo: Motivo::SenzaRisposta, .. }))));
        detto
    };
    // Finché non risponde può essere ferma, anche se qui qualcosa va in panico. Se non risponde in tempo, comunque sia andata a
    // questo file, gli altri si rifiutano senza toccarli.
    canale.smetti();
    let esito = cestino::con_la_shell(&mut preso, Mossa::Cestina, &chiama, &nel_cestino);
    if in_tempo.get() {
        canale.ha_risposto(no.get());
    }
    let ora = esito?;
    canale.mosso(i, &ora);
    cestino::riguarda(&preso, &ora, true)?;
    Ok((ora, preso.impronta))
}

/// Se il file può andare in quella cartella con quel nome. Non crea niente.
fn si_puo_mettere(a: &Ambiente, r: &Richiesta, preso: &Preso, cartella: &Path, verso: &Path) -> Result<(), Motivo> {
    let dove = arrivo(a, r, cartella)?;
    let volume = filo(&dove.esistente).ok().and_then(|f| (a.volume)(&f)).ok_or(Motivo::NonRiuscito)?;
    if (a.volume)(&preso.filo).ok_or(Motivo::NonRiuscito)? != volume {
        return Err(Motivo::AltroDisco);
    }
    match (a.esiste)(verso) {
        Ok(false) => Ok(()),
        Ok(true) => Err(Motivo::EsisteGia),
        Err(_) => Err(Motivo::NonRiuscito),
    }
}

fn in_cartella(a: &Ambiente, r: &Richiesta, preso: Preso, dove: &Path, i: usize, canale: &mut Canale<'_>, ancora: Ancora<'_>) -> Esito {
    let nome = preso.com_era.percorso.file_name().ok_or(Motivo::FuoriPerimetro)?;
    si_puo_mettere(a, r, &preso, dove, &dove.join(nome))?;
    comincio(canale, i, &preso)?;
    ancora(&preso)?;
    si_puo_mettere(a, r, &preso, dove, &dove.join(nome))?;
    let cartella = sposta::prepara(a, r, dove)?;
    let ora = sposta::sposta(&preso.file, &preso.com_era.percorso, &cartella.dove.join(nome))?;
    Ok((ora, preso.impronta))
}

fn rimetti(a: &Ambiente, r: &Richiesta, voce: &DaRimettere, i: usize, canale: &mut Canale<'_>) -> Esito {
    let (ora, era) = (Path::new(&voce.ora_in), Path::new(&voce.era_in));
    let (Some(_), Some(dove), Some(nome)) = (componenti(era), era.parent(), era.file_name()) else { return Err(Motivo::FuoriPerimetro.into()) };
    let mut preso = prendi_da_rimettere(a, ora, voce.byte, &voce.impronta, voce.nel_cestino, r)?;
    si_puo_mettere(a, r, &preso, dove, era)?;
    comincio(canale, i, &preso)?;
    si_riprende_da(a, ora, voce.nel_cestino, r)?;
    preso.ancora_lui()?;
    si_puo_mettere(a, r, &preso, dove, era)?;
    if voce.nel_cestino {
        preso.allenta()?;
    }
    let cartella = sposta::prepara(a, r, dove)?;
    let verso = cartella.dove.join(nome);
    let arrivato = if voce.nel_cestino {
        // Il nome può non essere quello, la cartella sì.
        let arrivato = cestino::con_la_shell(&mut preso, Mossa::Rimetti, &|_, atteso| Detto::InTempo(a.shell.rimetti(ora, &verso, atteso)), &|p| p.parent() == Some(&cartella.dove))?;
        canale.mosso(i, &arrivato);
        // Nel Cestino, senza le sue note, non lo si vedrebbe più: se è cambiato resta qui, e lo si dice.
        cestino::riguarda(&preso, &arrivato, false)?;
        arrivato
    } else {
        sposta::sposta(&preso.file, ora, &verso)?
    };
    Ok((arrivato, preso.impronta))
}
