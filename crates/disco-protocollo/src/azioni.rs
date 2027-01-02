//! Protocollo tra l'assistente e il processo che sposta i file o li mette nel Cestino (`assistente.exe --azioni-disco`).
//!
//! Una riga JSON per messaggio: su stdin un solo [`Incarico`], su stdout gli [`EventoAzione`]. Il primo è `Pronto`, con la
//! stessa [`VERSIONE`](crate::VERSIONE) del motore. Per ogni voce, nell'ordine in cui è scritta, esce `Comincio` subito
//! prima di toccare il file e poi `Fatto` o `Rifiutato`; un file che non passa i controlli dà `Rifiutato` senza
//! `Comincio`. In fondo `Finito`.
//!
//! **Dopo `Comincio` si aspetta**: il file si tocca solo quando arriva sullo stdin la sua [`Conferma`](Risposta::Conferma), e ciò che è legato al
//! percorso si ricontrolla lì. Così isola lo scrive nel registro prima che succeda. Se lo stdin si chiude al posto della
//! conferma il file non si tocca, e non esce altro. Se non arriva niente per un minuto il file non si tocca lo stesso: esce
//! `Rifiutato` con [`Motivo::NonRiuscito`], e il processo finisce senza passare alle voci dopo e senza `Finito`.
//!
//! **Lo stdin deve restare aperto**: se si chiude, si finisce il file cominciato e si esce senza `Finito`. Lo stesso se
//! nessuno legge più lo stdout. Anche Windows che non risponde mentre cestina ferma tutto: dopo due minuti, se il file è ancora al
//! suo posto, esce `Rifiutato` con [`Motivo::SenzaRisposta`]; se no lo si aspetta ancora e si dice com'è andata. Se intanto un
//! programma lo ha sostituito o rinominato non si aspettano i due minuti. In tutti questi casi le voci dopo non si toccano: esce
//! per ognuna `Rifiutato` con lo stesso motivo, e poi non esce `Finito`. Se invece la persona ha risposto «No» alla finestra di Windows
//! le voci dopo si rifiutano allo stesso modo, e `Finito` esce. Una voce di cui non è uscito niente non è stata toccata.
//!
//! **Prima di dire com'è andato un file** il processo lo scrive nella ricevuta ([`RICEVUTA`]), una [`Ricevuta`] per riga: se
//! isola intanto si è chiusa, lo legge lì quando si riapre. Dal Cestino e verso il Cestino ci scrive anche `Mosso`, appena sa
//! dov'è finito il file e prima di rileggerlo.
//!
//! `Debug` non mostra mai percorsi né impronte.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{da_riga, Codice, Richiesta, RIGA_MASSIMA};

/// Il file degli esiti, nella cartella `dati` del perimetro. Lo scrive il processo; isola lo toglie quando ha tutto nel registro.
pub const RICEVUTA: &str = "disco-azioni-esiti.jsonl";

/// Un ordine e il suo numero, che non torna mai: ogni riga della ricevuta lo ripete, così un esito non finisce a un altro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Incarico {
    pub id: u64,
    pub ordine: Ordine,
}

/// Una riga della ricevuta: solo `Mosso`, `Fatto` e `Rifiutato`. Se di una voce c'è l'esito, vale quello.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ricevuta {
    /// [`Incarico::id`].
    pub ordine: u64,
    pub evento: EventoAzione,
}

/// Che cosa fare. Uno per processo.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Ordine {
    /// Mette i file nel Cestino.
    Cestina { genere: GenereLotto, lotto: Lotto },
    /// Sposta i file nella cartella `dove`, sullo stesso volume e col loro nome. Le cartelle che mancano si creano.
    Sposta { lotto: Lotto, dove: String },
    /// Riporta i file dov'erano. Di `perimetro` valgono le escluse e le cartelle nel cloud: la cartella d'origine può
    /// non esserci più.
    Rimetti { voci: Vec<DaRimettere>, perimetro: Richiesta },
}

/// Perché i file di un lotto vanno nel Cestino.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GenereLotto {
    /// Copie di [`Lotto::resta`], che è obbligatorio come tutte le impronte.
    Doppioni,
    Installer,
}

/// I file di un ordine.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lotto {
    pub file: Vec<Prova>,
    /// La copia che non si tocca: resta aperta, e nessuno la può cambiare né togliere finché il lotto non è finito.
    #[serde(default)]
    pub resta: Option<Prova>,
    /// La richiesta del giro, con le cartelle di adesso: prima di ogni file si ricontrolla tutto.
    pub perimetro: Richiesta,
}

/// Un file com'era quando si è deciso: se è cambiato non si tocca.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prova {
    /// Il percorso dato dal motore, così com'è scritto.
    pub percorso: String,
    pub byte: u64,
    /// Secondi Unix.
    pub modificato: i64,
    /// SHA-256, 64 cifre esadecimali minuscole.
    pub impronta: Option<String>,
}

/// Un file da riportare dov'era.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaRimettere {
    /// Il posto detto da `Fatto`.
    pub ora_in: String,
    pub era_in: String,
    pub byte: u64,
    /// Quella detta da `Fatto`.
    pub impronta: String,
    /// Se `ora_in` è nel Cestino.
    pub nel_cestino: bool,
}

/// Verso l'assistente. `indice` è il posto della voce nell'ordine, da 0.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum EventoAzione {
    Pronto { versione: u32 },
    /// I controlli sono passati: si aspetta la [`Conferma`](Risposta::Conferma), e da lì in poi il file può non essere più al suo posto.
    Comincio {
        indice: u32,
        /// L'impronta appena riletta: serve a riconoscerlo, se poi non si sa com'è finita.
        #[serde(default)]
        impronta: Option<String>,
    },
    /// Solo nella ricevuta: il file si è mosso ed è in `ora_in`, ma non lo si è ancora riletto.
    Mosso { indice: u32, ora_in: String },
    /// `ora_in` è dove sta davvero. Rimettendo un file dal Cestino il nome può non essere quello chiesto, se proprio in
    /// quel momento ne è nato un altro uguale.
    Fatto { indice: u32, ora_in: String, impronta: String },
    /// `ora_in` vuoto: il file è dov'era, salvo con [`Motivo::EliminatoPerSempre`]; con [`Motivo::NonRiuscito`] dopo un
    /// `Comincio` conviene guardare. Pieno: non è più lì, e questo è il posto dove si trova. Con `EliminatoPerSempre` vuol dire
    /// che si è perso un altro file, messo al suo posto proprio in quel momento.
    Rifiutato {
        indice: u32,
        motivo: Motivo,
        #[serde(default)]
        ora_in: Option<String>,
        /// Il contenuto di ciò che c'è in `ora_in`, se si è potuto rileggere: serve a [`DaRimettere`].
        #[serde(default)]
        impronta: Option<String>,
        /// La sua dimensione: c'è se c'è `impronta`, perché sono della stessa lettura.
        #[serde(default)]
        byte: Option<u64>,
        /// Non si sa più dov'è il file, qualunque sia il motivo: `ora_in` è vuoto, ma non vuol dire che è dov'era.
        #[serde(default)]
        perso: bool,
    },
    /// L'ordine è finito.
    Finito,
}

/// Verso il processo, dopo l'ordine: isola ha scritto nel registro il `Comincio` di quella voce, che si può toccare. Ogni
/// altra riga si ignora.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Risposta {
    Conferma { indice: u32 },
}

/// Perché un file non si è toccato.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Motivo {
    /// Dimensione, data o contenuto non sono più quelli; o un lotto di doppioni senza le prove che lo sono.
    Cambiato,
    Sparito,
    /// Il file o la destinazione stanno dove non si può agire: cartella vietata o esclusa, repository git, collegamento.
    FuoriPerimetro,
    /// Sta in una cartella sincronizzata, o non si sa.
    NelCloud,
    /// Modificato nelle ultime 24 ore.
    Recente,
    /// Un altro programma lo tiene aperto.
    InUso,
    /// Il Cestino di quel disco non c'è, è spento, o non si sa.
    SenzaCestino,
    /// Nel Cestino non c'è posto: per farne, Windows eliminerebbe per sempre i file più vecchi.
    CestinoPieno,
    /// Windows lo ha eliminato invece di metterlo nel Cestino: non c'è più.
    EliminatoPerSempre,
    /// A destinazione c'è già qualcosa con quel nome.
    EsisteGia,
    AltroDisco,
    /// Ha più di un nome sul disco (collegamenti fisici), anche quando uno dei nomi è quello che resta.
    StessoFile,
    /// Porta altri dati oltre al contenuto e al segno di Windows sui file scaricati: andrebbero persi senza dirlo.
    FlussiNascosti,
    /// Windows si è fermato a chiedere e la risposta è stata no, o non è arrivata. Il file è al suo posto, salvo che `ora_in` dica
    /// dove lo ha spostato qualcun altro. Per gli altri file del lotto: non si sono toccati.
    SenzaRisposta,
    /// Il file controllato non c'è più, e con quel nome ce n'è un altro, che non si è toccato. Chi abbia tolto il primo non si sa.
    Sostituito,
    NonRiuscito,
}

impl fmt::Debug for Ordine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ordine::Cestina { genere, lotto } => f.debug_struct("Cestina").field("genere", genere).field("lotto", lotto).finish(),
            Ordine::Sposta { lotto, .. } => f.debug_struct("Sposta").field("lotto", lotto).finish_non_exhaustive(),
            Ordine::Rimetti { voci, .. } => f.debug_struct("Rimetti").field("voci", &voci.len()).finish_non_exhaustive(),
        }
    }
}

impl fmt::Debug for Lotto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lotto").field("file", &self.file.len()).field("resta", &self.resta.is_some()).finish_non_exhaustive()
    }
}

impl fmt::Debug for Prova {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Prova").field("byte", &self.byte).finish_non_exhaustive()
    }
}

impl fmt::Debug for DaRimettere {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DaRimettere").field("byte", &self.byte).field("nel_cestino", &self.nel_cestino).finish_non_exhaustive()
    }
}

impl fmt::Debug for EventoAzione {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EventoAzione::Pronto { versione } => f.debug_struct("Pronto").field("versione", versione).finish(),
            EventoAzione::Comincio { indice, .. } => f.debug_struct("Comincio").field("indice", indice).finish_non_exhaustive(),
            EventoAzione::Mosso { indice, .. } => f.debug_struct("Mosso").field("indice", indice).finish_non_exhaustive(),
            EventoAzione::Fatto { indice, .. } => f.debug_struct("Fatto").field("indice", indice).finish_non_exhaustive(),
            EventoAzione::Rifiutato { indice, motivo, ora_in, perso, .. } => {
                f.debug_struct("Rifiutato").field("indice", indice).field("motivo", motivo).field("ora_in", &ora_in.is_some()).field("perso", perso).finish_non_exhaustive()
            }
            EventoAzione::Finito => f.write_str("Finito"),
        }
    }
}

/// Legge un ordine, con le tolleranze di [`comando_da_riga`](crate::comando_da_riga) e lo stesso tetto.
pub fn incarico_da_riga(s: &str) -> Result<Incarico, Codice> {
    let riga = s.trim_end_matches(['\r', '\n']);
    if riga.len() > RIGA_MASSIMA {
        return Err(Codice::RigaNonValida);
    }
    da_riga(riga)
}

pub fn evento_azione_da_riga(s: &str) -> Result<EventoAzione, Codice> {
    da_riga(s.trim_end_matches(['\r', '\n']))
}

/// Legge una conferma.
pub fn risposta_da_riga(s: &str) -> Result<Risposta, Codice> {
    da_riga(s.trim_end_matches(['\r', '\n']))
}

/// Scrive una conferma come una sola riga, senza `\n` finale.
pub fn riga_da_risposta(r: &Risposta) -> String {
    serde_json::to_string(r).expect("conferma serializzabile")
}

/// Scrive un ordine come una sola riga, senza `\n` finale. Chi la manda controlla che stia in [`RIGA_MASSIMA`].
pub fn riga_da_incarico(i: &Incarico) -> String {
    serde_json::to_string(i).expect("ordine serializzabile")
}

/// Legge una riga della ricevuta.
pub fn ricevuta_da_riga(s: &str) -> Result<Ricevuta, Codice> {
    da_riga(s.trim_end_matches(['\r', '\n']))
}

/// Scrive una riga della ricevuta, senza `\n` finale.
pub fn riga_da_ricevuta(r: &Ricevuta) -> String {
    serde_json::to_string(r).expect("ricevuta serializzabile")
}

/// Scrive un evento come una sola riga, senza `\n` finale.
pub fn riga_da_evento_azione(e: &EventoAzione) -> String {
    serde_json::to_string(e).expect("evento serializzabile")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn richiesta() -> Richiesta {
        let testi = || vec![r"C:\segreto".to_owned()];
        Richiesta { radici: testi(), escluse: testi(), dati: "segreto".into(), minimo_byte: 0, cloud: testi(), parole_versione: testi(), ore_recente: 24, scaricati: testi() }
    }

    fn prova() -> Prova {
        Prova { percorso: "C:\\segreto\na capo.pdf".into(), byte: 7351, modificato: -1, impronta: Some("segreto".into()) }
    }

    fn ordini() -> Vec<Ordine> {
        let lotto = || Lotto { file: vec![prova(); 3], resta: Some(prova()), perimetro: richiesta() };
        let voce = DaRimettere { ora_in: r"C:\segreto\a".into(), era_in: r"C:\segreto\b".into(), byte: 7351, impronta: "segreto".into(), nel_cestino: true };
        vec![
            Ordine::Cestina { genere: GenereLotto::Doppioni, lotto: lotto() },
            Ordine::Cestina { genere: GenereLotto::Installer, lotto: Lotto { resta: None, ..lotto() } },
            Ordine::Sposta { lotto: lotto(), dove: r"C:\segreto\dove".into() },
            Ordine::Rimetti { voci: vec![voce], perimetro: richiesta() },
        ]
    }

    fn incarichi() -> Vec<Incarico> {
        ordini().into_iter().map(|ordine| Incarico { id: u64::MAX, ordine }).collect()
    }

    const MOTIVI: [(Motivo, &str); 16] = [
        (Motivo::Cambiato, "cambiato"),
        (Motivo::Sparito, "sparito"),
        (Motivo::FuoriPerimetro, "fuori_perimetro"),
        (Motivo::NelCloud, "nel_cloud"),
        (Motivo::Recente, "recente"),
        (Motivo::InUso, "in_uso"),
        (Motivo::SenzaCestino, "senza_cestino"),
        (Motivo::CestinoPieno, "cestino_pieno"),
        (Motivo::EliminatoPerSempre, "eliminato_per_sempre"),
        (Motivo::EsisteGia, "esiste_gia"),
        (Motivo::AltroDisco, "altro_disco"),
        (Motivo::StessoFile, "stesso_file"),
        (Motivo::FlussiNascosti, "flussi_nascosti"),
        (Motivo::SenzaRisposta, "senza_risposta"),
        (Motivo::Sostituito, "sostituito"),
        (Motivo::NonRiuscito, "non_riuscito"),
    ];

    fn eventi() -> Vec<EventoAzione> {
        let mut tutti = vec![
            EventoAzione::Pronto { versione: crate::VERSIONE },
            EventoAzione::Comincio { indice: 0, impronta: None },
            EventoAzione::Comincio { indice: 0, impronta: Some("segreto".into()) },
            EventoAzione::Mosso { indice: 1, ora_in: "C:\\segreto\n".into() },
            EventoAzione::Fatto { indice: 1, ora_in: "C:\\segreto\n".into(), impronta: "segreto".into() },
            EventoAzione::Finito,
        ];
        for ora_in in [None, Some("C:\\segreto\n".to_owned())] {
            tutti.extend(MOTIVI.map(|(motivo, _)| EventoAzione::Rifiutato { indice: 2, motivo, ora_in: ora_in.clone(), impronta: ora_in.clone(), byte: ora_in.as_ref().map(|_| 7351), perso: ora_in.is_none() }));
        }
        tutti
    }

    #[test]
    fn andata_e_ritorno() {
        for i in incarichi() {
            let riga = riga_da_incarico(&i);
            assert!(!riga.contains('\n'));
            assert_eq!(incarico_da_riga(&format!("\u{feff}{riga}\r\n")), Ok(i));
        }
        for e in eventi() {
            let riga = riga_da_evento_azione(&e);
            assert!(!riga.contains('\n'));
            assert_eq!(evento_azione_da_riga(&riga), Ok(e.clone()));
            let r = Ricevuta { ordine: u64::MAX, evento: e };
            let riga = riga_da_ricevuta(&r);
            assert!(!riga.contains('\n'));
            assert_eq!(ricevuta_da_riga(&riga), Ok(r));
            assert!(ricevuta_da_riga(&riga[..riga.len() - 1]).is_err(), "a metà non vale");
        }
    }

    #[test]
    fn forma_delle_righe() {
        for (motivo, nome) in MOTIVI {
            let evento = EventoAzione::Rifiutato { indice: 7, motivo, ora_in: None, impronta: None, byte: None, perso: false };
            assert_eq!(riga_da_evento_azione(&evento), format!(r#"{{"tipo":"rifiutato","indice":7,"motivo":"{nome}","ora_in":null,"impronta":null,"byte":null,"perso":false}}"#));
            assert_eq!(evento_azione_da_riga(&format!(r#"{{"tipo":"rifiutato","indice":7,"motivo":"{nome}"}}"#)), Ok(evento));
        }
        assert_eq!(evento_azione_da_riga(r#"{"tipo":"comincio","indice":3}"#), Ok(EventoAzione::Comincio { indice: 3, impronta: None }));
        assert_eq!(riga_da_risposta(&Risposta::Conferma { indice: 3 }), r#"{"tipo":"conferma","indice":3}"#);
        assert_eq!(risposta_da_riga("{\"tipo\":\"conferma\",\"indice\":3}\r\n"), Ok(Risposta::Conferma { indice: 3 }));
        for riga in ["", "{}", r#"{"indice":3}"#, r#"{"tipo":"comincio","indice":3}"#, r#"{"tipo":"conferma"}"#, &riga_da_incarico(&incarichi()[0])] {
            assert_eq!(risposta_da_riga(riga), Err(Codice::RigaNonValida), "{riga}");
        }
        assert_eq!(riga_da_evento_azione(&EventoAzione::Mosso { indice: 7, ora_in: "là".into() }), r#"{"tipo":"mosso","indice":7,"ora_in":"là"}"#);
        assert_eq!(riga_da_evento_azione(&EventoAzione::Finito), r#"{"tipo":"finito"}"#);
        assert!(riga_da_incarico(&incarichi()[0]).starts_with(r#"{"id":18446744073709551615,"ordine":{"tipo":"cestina","genere":"doppioni","lotto":{"file":[{"percorso":"#));
    }

    /// Un ordine a metà, o senza ciò che serve a controllare, non si legge.
    #[test]
    fn ordini_non_validi() {
        let senza = |campo: &str| {
            let mut v: serde_json::Value = serde_json::from_str(&riga_da_incarico(&incarichi()[0])).unwrap();
            let tolto = ["", "/ordine", "/ordine/lotto"].iter().find_map(|dove| v.pointer_mut(dove)?.as_object_mut()?.remove(campo));
            assert!(tolto.is_some(), "{campo}");
            incarico_da_riga(&v.to_string())
        };
        for campo in ["id", "ordine", "genere", "lotto", "perimetro", "file"] {
            assert_eq!(senza(campo), Err(Codice::RigaNonValida), "{campo}");
        }
        assert!(senza("resta").is_ok());
        for riga in ["", "{}", r#"{"tipo":"elimina"}"#, &" ".repeat(RIGA_MASSIMA + 1)] {
            assert_eq!(incarico_da_riga(riga), Err(Codice::RigaNonValida));
        }
    }

    #[test]
    fn debug_senza_percorsi() {
        for testo in incarichi().iter().map(|i| format!("{i:?}")).chain(eventi().into_iter().map(|evento| format!("{:?}", Ricevuta { ordine: 1, evento }))) {
            assert!(!testo.contains("segreto"), "{testo}");
        }
        let voce = DaRimettere { ora_in: "segreto".into(), era_in: "segreto".into(), byte: 5, impronta: "segreto".into(), nel_cestino: false };
        assert!(!format!("{:?} {voce:?}", prova()).contains("segreto"));
    }
}
