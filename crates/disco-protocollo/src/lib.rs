//! Protocollo tra l'assistente e il motore dell'agente disco (`assistente.exe --motore-disco`).
//!
//! Una riga JSON per messaggio: i [`Comando`] su stdin (verso il motore), gli [`Evento`] su stdout
//! (verso l'assistente). Se lo stdin del motore si chiude, il motore esce.
//!
//! I messaggi portano nomi e percorsi: `Debug` è scritto a mano e mostra solo contatori, tipi ed
//! esiti, e l'errore di lettura è un [`Codice`] senza testo.

pub mod azioni;

use std::fmt;

use serde::{Deserialize, Serialize};

/// Versione del protocollo, detta dal motore in `pronto`.
pub const VERSIONE: u32 = 2;
/// Lunghezza massima, in byte, di una riga di comando (fine riga escluso).
pub const RIGA_MASSIMA: usize = 1 << 20;
/// Al più tanti gruppi in un elenco di un esito.
pub const GRUPPI_MASSIMI: usize = 500;
/// Al più tanti file in [`Esito::scaricati`].
pub const SCARICATI_MASSIMI: usize = 500;
/// Al più tanti file in un gruppo.
pub const FILE_PER_GRUPPO: usize = 100;
/// Sotto questa dimensione un file non si confronta.
pub const MINIMO_BYTE: u64 = 100 * 1024;
/// Le ore di serie sotto cui un file è «recente» e si salta.
pub const ORE_RECENTE: u32 = 24;

/// Verso il motore, su stdin.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Comando {
    /// Comincia un giro.
    Avvia(Richiesta),
    /// Sospende il giro in corso.
    Pausa,
    /// Continua un giro sospeso.
    Riprendi,
    /// Interrompe il giro: l'esito esce lo stesso, con `completo` falso. Se il giro era già arrivato in fondo resta vero.
    Ferma,
}

/// Cosa leggere: `dati` è la cartella dell'indice.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Richiesta {
    /// Cartelle da leggere: percorsi assoluti su dischi fissi del PC.
    pub radici: Vec<String>,
    /// Cartelle da saltare con tutto ciò che contengono. Devono esistere: se una non si può
    /// verificare, il motore rifiuta la richiesta.
    pub escluse: Vec<String>,
    /// Cartella assoluta su un disco fisso, scritta per dove porta davvero (niente giunzioni né nomi corti 8.3) e
    /// fuori da ciò che si legge.
    pub dati: String,
    /// Sotto questa dimensione un file non si confronta (di norma [`MINIMO_BYTE`]).
    pub minimo_byte: u64,
    /// Cartelle sincronizzate nel cloud segnate a mano, oltre a quelle che Windows riconosce. Devono esistere, come
    /// le escluse.
    #[serde(default)]
    pub cloud: Vec<String>,
    /// Le parole che in fondo a un nome indicano una versione («bozza», «finale»). Vuoto = quelle di serie.
    #[serde(default)]
    pub parole_versione: Vec<String>,
    /// Un file modificato da meno ore di così si salta. Meno di 1 vale 1.
    #[serde(default = "ore")]
    pub ore_recente: u32,
    /// Le cartelle dei file scaricati («Download»): ognuna dev'essere una delle radici o starci dentro, e non essere
    /// esclusa. Contano solo i file direttamente lì, non quelli nelle sottocartelle. Una che è un repository
    /// git (con `.git`), o ci sta dentro, si rifiuta: lì non si legge, e sembrerebbe vuota.
    #[serde(default)]
    pub scaricati: Vec<String>,
}

fn ore() -> u32 {
    ORE_RECENTE
}

/// Verso l'assistente, su stdout.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Evento {
    /// Il motore è partito e parla questa versione del protocollo ([`VERSIONE`]).
    Pronto { versione: u32 },
    /// Quanto lavoro è stato fatto finora: serve a mostrare che il giro va avanti, non quanti file ci sono
    /// (quello lo dicono i contatori dell'esito). Le cartelle si visitano due volte, e ogni volta i loro file
    /// contano in `file` e la loro dimensione in `byte`; poi in `byte` si aggiungono i byte letti dai file da
    /// confrontare. Nessuno dei due torna mai indietro.
    Avanzamento { file: u64, byte: u64 },
    /// La fine di un giro.
    Esito(Esito),
    /// Un comando non eseguito, e perché.
    Errore {
        codice: Codice,
        /// Con `radice_rifiutata`, quale cartella: `None` se non è colpa di una sola.
        #[serde(default)]
        quale: Option<Quale>,
    },
}

/// La cartella che ha fatto rifiutare la richiesta: la posizione nel suo elenco, da 0, mai il percorso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quale {
    /// In [`Richiesta::radici`].
    Radice(u32),
    /// In [`Richiesta::escluse`].
    Esclusa(u32),
    /// In [`Richiesta::cloud`].
    Cloud(u32),
    /// In [`Richiesta::scaricati`].
    Scaricati(u32),
    /// Una cartella di sistema da non leggere: non si può sapere dove porta.
    Sistema,
}

/// Perché un comando non è stato eseguito. Non dice mai quale percorso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Codice {
    /// Riga troppo lunga, non JSON o di tipo sconosciuto.
    RigaNonValida,
    /// Una radice, un'esclusa, una cartella del cloud o degli scaricati non è ammessa o non si può verificare, oppure non resta niente da leggere.
    RadiceRifiutata,
    /// La cartella `dati` non è ammessa, o non ci si può scrivere l'indice.
    DatiNonScrivibili,
    /// Un giro è già cominciato.
    GiaInCorso,
    /// Un altro motore lavora già con la stessa cartella `dati`.
    MotoreGiaAperto,
}

/// Il risultato di un giro.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Esito {
    /// Il giro è arrivato in fondo, e nessuna radice ha smesso di rispondere. Non vuol dire che ha visto tutto: «nessun doppione» vale solo se nei contatori
    /// `negati` e `cambiati` sono a zero, e mai per i file saltati apposta (recenti, solo nel cloud, sotto il minimo…).
    pub completo: bool,
    /// File dal contenuto identico, secondo lo SHA-256 calcolato in questo giro o in uno passato: prima di
    /// eliminarne uno si ricalcola sempre.
    pub doppioni: Vec<Gruppo>,
    /// File che sembrano versioni diverse dello stesso.
    pub versioni: Vec<Gruppo>,
    /// Quanti file di `doppioni` restano fuori per [`GRUPPI_MASSIMI`] (gruppi interi) e [`FILE_PER_GRUPPO`].
    pub doppioni_fuori: u64,
    /// Lo stesso per `versioni`.
    pub versioni_fuori: u64,
    /// I file delle cartelle degli scaricati, i più pesanti per primi: al più [`SCARICATI_MASSIMI`], di ogni dimensione.
    /// Mai quelli modificati nelle ultime 24 ore, anche se [`Richiesta::ore_recente`] è meno. Se il giro si è fermato può
    /// mancarne qualcuno.
    ///
    /// Non ci sono nemmeno i file nascosti o di sistema, né gli scaricamenti a metà (`.crdownload`, `.part`, `.partial`,
    /// `.download`, `.opdownload`). Si tolgono prima del tetto e non hanno un contatore loro: stanno in
    /// [`Contatori::file`] come ogni file letto, e possono essere fra i doppioni.
    pub scaricati: Vec<Scaricato>,
    /// Quanti restano fuori per [`SCARICATI_MASSIMI`], e solo per quello.
    pub scaricati_fuori: u64,
    pub contatori: Contatori,
}

/// Un file scaricato.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scaricato {
    /// Senza impronta: il contenuto non si legge.
    pub file: VoceFile,
    /// Da dove viene, se Windows lo sa: solo il nome del sito («www.example.com»), mai l'indirizzo.
    pub sito: Option<String>,
    /// Se è un `.exe` che dice nome e versione. `None` anche se un altro programma lo tiene aperto, e per ogni `.msi`: non si leggono.
    pub installer: Option<Installer>,
}

/// Come si dichiara un `.exe`: `ProductName` e `ProductVersion` delle sue risorse. Lo scrive chi ha fatto il file: non è
/// una prova di chi sia. Ognuno ha da 1 a 128 caratteri, senza quelli di controllo, di fine riga e di direzione del testo.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installer {
    pub nome: String,
    pub versione: String,
}

/// File da guardare insieme: doppioni fra loro, o versioni dello stesso.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gruppo {
    pub file: Vec<VoceFile>,
    /// Quanto spazio si libererebbe tenendone uno solo, contando anche i file oltre [`FILE_PER_GRUPPO`].
    pub byte_recuperabili: u64,
}

/// Un file di un gruppo.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoceFile {
    /// Percorso assoluto: non va mai nei registri di diagnosi.
    pub percorso: String,
    /// Dimensione.
    pub byte: u64,
    /// Secondi Unix.
    pub modificato: i64,
    pub nuvola: Nuvola,
    /// SHA-256 di tutto il contenuto, 64 cifre esadecimali minuscole. Solo nei doppioni: per le versioni di norma
    /// non si legge niente.
    pub impronta: Option<String>,
}

/// Se un file sta in una cartella sincronizzata nel cloud: lì eliminarlo lo toglie anche dal cloud, a tutti.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nuvola {
    /// Windows non la conosce come sincronizzata. Non vuol dire che non lo sia: un servizio che non usa Cloud Files (alcune
    /// copie locali di Google Drive o Dropbox) dà `No`, se la cartella non è segnata a mano in [`Richiesta::cloud`].
    No,
    Si,
    /// Windows non ha saputo rispondere: va trattato come `Si`.
    NonSiSa,
}

/// Quanto si è visto in un giro e quanto si è saltato, per motivo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contatori {
    /// File da confrontare: quelli che la visita ha saltato per uno dei motivi qui sotto non ci sono. Uno
    /// che poi non si riesce a leggere resta qui, e si conta anche in `negati` o `cambiati`.
    pub file: u64,
    /// Cartelle lette, anche se senza file da confrontare o solo in parte. Non quelle saltate né i
    /// repository git.
    pub cartelle: u64,
    /// File e cartelle saltati perché il contenuto è solo nel cloud: leggerli li scaricherebbe.
    pub solo_cloud: u64,
    /// File e cartelle che non si sono potuti leggere, o di cui non si sa abbastanza: un nome che Windows
    /// aprirebbe come un altro, un tag sconosciuto, una cartella che ora sta altrove. Anche ogni radice saltata.
    pub negati: u64,
    /// File saltati perché modificati nelle ultime [`Richiesta::ore_recente`] ore. Se sono meno di 24, anche quelli che
    /// mancano dagli scaricati perché delle ultime 24: questi stanno pure in `file`. Mai i nascosti, quelli di sistema e gli
    /// scaricamenti a metà che la visita non ha saltato.
    pub recenti: u64,
    /// File cambiati o spariti mentre si leggevano.
    pub cambiati: u64,
    /// Nomi saltati perché non sono Unicode valido.
    pub nomi_illeggibili: u64,
}

impl fmt::Debug for Comando {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Comando::Avvia(r) => f.debug_tuple("Avvia").field(r).finish(),
            Comando::Pausa => f.write_str("Pausa"),
            Comando::Riprendi => f.write_str("Riprendi"),
            Comando::Ferma => f.write_str("Ferma"),
        }
    }
}

impl fmt::Debug for Richiesta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Richiesta")
            .field("radici", &self.radici.len())
            .field("escluse", &self.escluse.len())
            .field("minimo_byte", &self.minimo_byte)
            .field("cloud", &self.cloud.len())
            .field("parole_versione", &self.parole_versione.len())
            .field("ore_recente", &self.ore_recente)
            .field("scaricati", &self.scaricati.len())
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Evento {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Evento::Pronto { versione } => f.debug_struct("Pronto").field("versione", versione).finish(),
            Evento::Avanzamento { file, byte } => f.debug_struct("Avanzamento").field("file", file).field("byte", byte).finish(),
            Evento::Esito(e) => e.fmt(f),
            Evento::Errore { codice, quale } => f.debug_struct("Errore").field("codice", codice).field("quale", quale).finish(),
        }
    }
}

impl fmt::Debug for Esito {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Esito")
            .field("completo", &self.completo)
            .field("doppioni", &self.doppioni.len())
            .field("versioni", &self.versioni.len())
            .field("doppioni_fuori", &self.doppioni_fuori)
            .field("versioni_fuori", &self.versioni_fuori)
            .field("scaricati", &self.scaricati.len())
            .field("scaricati_fuori", &self.scaricati_fuori)
            .field("contatori", &self.contatori)
            .finish()
    }
}

impl fmt::Debug for Gruppo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gruppo").field("file", &self.file.len()).field("byte_recuperabili", &self.byte_recuperabili).finish()
    }
}

impl fmt::Debug for Scaricato {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scaricato").field("file", &self.file).field("sito", &self.sito.is_some()).field("installer", &self.installer).finish()
    }
}

impl fmt::Debug for Installer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Installer").finish_non_exhaustive()
    }
}

impl fmt::Debug for VoceFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoceFile").field("byte", &self.byte).field("nuvola", &self.nuvola).finish_non_exhaustive()
    }
}

/// Legge una riga di comando. Il fine riga finale e un BOM UTF-8 in testa si tollerano, come i
/// campi sconosciuti. Una riga oltre `RIGA_MASSIMA` si rifiuta senza analizzarla: chi legge lo
/// stdin deve comunque limitare quanto accumula.
pub fn comando_da_riga(s: &str) -> Result<Comando, Codice> {
    let riga = s.trim_end_matches(['\r', '\n']);
    if riga.len() > RIGA_MASSIMA {
        return Err(Codice::RigaNonValida);
    }
    da_riga(riga)
}

/// Legge una riga di evento, con le stesse tolleranze. Senza tetto: un esito può superare [`RIGA_MASSIMA`].
pub fn evento_da_riga(s: &str) -> Result<Evento, Codice> {
    da_riga(s.trim_end_matches(['\r', '\n']))
}

fn da_riga<T: serde::de::DeserializeOwned>(riga: &str) -> Result<T, Codice> {
    // L'errore di serde si butta: può citare il testo della riga.
    serde_json::from_str(riga.trim_start_matches('\u{feff}')).map_err(|_| Codice::RigaNonValida)
}

/// Scrive un comando come una sola riga, senza `\n` finale. Chi la manda controlla che stia in [`RIGA_MASSIMA`].
pub fn riga_da_comando(c: &Comando) -> String {
    serde_json::to_string(c).expect("comando serializzabile")
}

/// Scrive un evento come una sola riga (senza `\n` finale): i ritorni a capo dentro le stringhe
/// escono come `\n` di JSON.
pub fn riga_da_evento(e: &Evento) -> String {
    // Solo stringhe, numeri e booleani in strutture: si serializza sempre.
    serde_json::to_string(e).expect("evento serializzabile")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voce() -> VoceFile {
        VoceFile { percorso: "C:\\x\\segreto-voce\na capo.pdf".into(), byte: 7351, modificato: -1, nuvola: Nuvola::NonSiSa, impronta: Some("segreto-impronta".into()) }
    }

    fn richiesta() -> Richiesta {
        Richiesta {
            radici: vec![r"C:\segreto-radice".into()],
            escluse: vec![r"C:\segreto-radice\segreto-esclusa".into()],
            dati: r"C:\segreto-dati".into(),
            minimo_byte: 9173,
            cloud: vec![r"C:\segreto-cloud".into()],
            parole_versione: vec!["segreto-parola".into()],
            ore_recente: 48,
            scaricati: vec![r"C:\segreto-scaricati".into(); 3],
        }
    }

    fn scaricato() -> Scaricato {
        let installer = Installer { nome: "segreto-programma".into(), versione: "segreto-1.0".into() };
        Scaricato { file: VoceFile { impronta: None, ..voce() }, sito: Some("segreto.example".into()), installer: Some(installer) }
    }

    fn gruppo() -> Gruppo {
        Gruppo { file: vec![voce()], byte_recuperabili: 8269 }
    }

    fn contatori() -> Contatori {
        Contatori { file: 1, cartelle: 2, solo_cloud: 3, negati: 4, recenti: 5, cambiati: 6, nomi_illeggibili: 7 }
    }

    fn esito() -> Esito {
        Esito {
            completo: true,
            doppioni: vec![gruppo()],
            versioni: vec![gruppo()],
            doppioni_fuori: 6421,
            versioni_fuori: 5309,
            scaricati: vec![scaricato()],
            scaricati_fuori: 3187,
            contatori: contatori(),
        }
    }

    fn comandi() -> Vec<Comando> {
        vec![Comando::Avvia(richiesta()), Comando::Pausa, Comando::Riprendi, Comando::Ferma]
    }

    fn eventi() -> Vec<Evento> {
        let mut tutti = vec![Evento::Pronto { versione: VERSIONE }, Evento::Avanzamento { file: 4547, byte: u64::MAX }, Evento::Esito(esito())];
        for codice in [Codice::RigaNonValida, Codice::RadiceRifiutata, Codice::DatiNonScrivibili, Codice::GiaInCorso, Codice::MotoreGiaAperto] {
            tutti.push(Evento::Errore { codice, quale: None });
        }
        for quale in [Quale::Radice(0), Quale::Esclusa(1), Quale::Cloud(u32::MAX), Quale::Scaricati(3), Quale::Sistema] {
            tutti.push(Evento::Errore { codice: Codice::RadiceRifiutata, quale: Some(quale) });
        }
        tutti
    }

    #[test]
    fn andata_e_ritorno() {
        for c in comandi() {
            let riga = riga_da_comando(&c);
            assert!(!riga.contains('\n'));
            assert_eq!(comando_da_riga(&riga), Ok(c));
        }
        for e in eventi() {
            let riga = riga_da_evento(&e);
            assert!(!riga.contains('\n'));
            assert_eq!(evento_da_riga(&riga), Ok(e));
        }
    }

    #[test]
    fn forma_sul_filo() {
        let riga = r#"{"tipo":"avvia","radici":["C:\\a"],"escluse":[],"dati":"C:\\d","minimo_byte":102400,"cloud":["C:\\n"],"parole_versione":["entwurf"],"ore_recente":48,"scaricati":["C:\\s"]}"#;
        let attesa = Comando::Avvia(Richiesta {
            radici: vec![r"C:\a".into()],
            escluse: vec![],
            dati: r"C:\d".into(),
            minimo_byte: MINIMO_BYTE,
            cloud: vec![r"C:\n".into()],
            parole_versione: vec!["entwurf".into()],
            ore_recente: 48,
            scaricati: vec![r"C:\s".into()],
        });
        assert_eq!(riga_da_comando(&attesa), riga);
        assert_eq!(comando_da_riga(riga), Ok(attesa));
        assert_eq!(comando_da_riga(r#"{"tipo":"pausa"}"#), Ok(Comando::Pausa));
        assert_eq!(comando_da_riga(r#"{"tipo":"riprendi"}"#), Ok(Comando::Riprendi));
        assert_eq!(comando_da_riga(r#"{"tipo":"ferma"}"#), Ok(Comando::Ferma));

        assert_eq!(riga_da_evento(&Evento::Pronto { versione: VERSIONE }), r#"{"tipo":"pronto","versione":2}"#);
        assert_eq!(riga_da_evento(&Evento::Avanzamento { file: 2, byte: 3 }), r#"{"tipo":"avanzamento","file":2,"byte":3}"#);
        for (codice, nome) in [
            (Codice::RigaNonValida, "riga_non_valida"),
            (Codice::RadiceRifiutata, "radice_rifiutata"),
            (Codice::DatiNonScrivibili, "dati_non_scrivibili"),
            (Codice::GiaInCorso, "gia_in_corso"),
            (Codice::MotoreGiaAperto, "motore_gia_aperto"),
        ] {
            assert_eq!(riga_da_evento(&Evento::Errore { codice, quale: None }), format!(r#"{{"tipo":"errore","codice":"{nome}","quale":null}}"#));
            assert_eq!(evento_da_riga(&format!(r#"{{"tipo":"errore","codice":"{nome}"}}"#)), Ok(Evento::Errore { codice, quale: None }));
        }
        for (quale, come) in [
            (Quale::Radice(0), r#"{"radice":0}"#),
            (Quale::Esclusa(1), r#"{"esclusa":1}"#),
            (Quale::Cloud(2), r#"{"cloud":2}"#),
            (Quale::Scaricati(3), r#"{"scaricati":3}"#),
            (Quale::Sistema, r#""sistema""#),
        ] {
            let riga = riga_da_evento(&Evento::Errore { codice: Codice::RadiceRifiutata, quale: Some(quale) });
            assert_eq!(riga, format!(r#"{{"tipo":"errore","codice":"radice_rifiutata","quale":{come}}}"#));
        }
        for (nuvola, come) in [(Nuvola::No, "no"), (Nuvola::Si, "si"), (Nuvola::NonSiSa, "non_si_sa")] {
            assert_eq!(serde_json::to_string(&nuvola).unwrap(), format!("\"{come}\""));
        }
        let esito = riga_da_evento(&Evento::Esito(esito()));
        assert!(esito.starts_with(r#"{"tipo":"esito","completo":true,"doppioni":[{"file":[{"percorso":"#), "{esito}");
        let coda = r#""sito":"segreto.example","installer":{"nome":"segreto-programma","versione":"segreto-1.0"}}],"scaricati_fuori":3187,"contatori":{"file":1,"#;
        assert!(esito.contains(coda), "{esito}");
    }

    /// I campi nati con la versione 2 mancano: valgono quelli di serie.
    #[test]
    fn richiesta_della_versione_1_si_legge() {
        let riga = r#"{"tipo":"avvia","radici":["C:\\a"],"escluse":["C:\\a\\b"],"dati":"C:\\d","minimo_byte":5}"#;
        let Ok(Comando::Avvia(r)) = comando_da_riga(riga) else { panic!("non si legge") };
        assert_eq!((r.cloud.len(), r.parole_versione.len(), r.ore_recente, r.scaricati.len()), (0, 0, 24, 0));
        assert_eq!((r.radici.len(), r.escluse.len(), r.minimo_byte), (1, 1, 5));
    }

    /// L'errore di serde citerebbe il testo: resta solo il codice.
    #[test]
    fn evento_non_valido_non_cita_il_testo() {
        for riga in [
            r#"{"tipo":"C:\\segreto\\a.pdf"}"#,
            r#"{"tipo":"errore","codice":"C:\\segreto\\a.pdf"}"#,
            r#"{"tipo":"errore","codice":"radice_rifiutata","quale":"C:\\segreto"}"#,
            r#"{"tipo":"pronto","versione":"segreto"}"#,
            r#"{"tipo":"esito","completo":true,"doppioni":"segreto"}"#,
            r"C:\segreto\a.pdf",
            "",
        ] {
            let errore = evento_da_riga(riga).unwrap_err();
            assert_eq!(errore, Codice::RigaNonValida);
            assert!(!format!("{errore:?}").contains("segreto"));
        }
    }

    /// Gli eventi non hanno il tetto dei comandi.
    #[test]
    fn evento_oltre_un_mega() {
        let grande = Evento::Esito(Esito { doppioni: vec![Gruppo { file: vec![voce(); 20_000], byte_recuperabili: 1 }], ..Default::default() });
        let riga = riga_da_evento(&grande);
        assert!(riga.len() > RIGA_MASSIMA);
        assert_eq!(evento_da_riga(&format!("\u{feff}{riga}\r\n")), Ok(grande));
    }

    #[test]
    fn ritorno_a_capo_e_bom_tollerati() {
        assert_eq!(comando_da_riga("\u{feff}{\"tipo\":\"ferma\"}\r\n"), Ok(Comando::Ferma));
    }

    /// Un comando valido lungo esattamente `byte`: il riempitivo è un campo ignorato.
    fn riga_lunga(byte: usize) -> String {
        let (testa, coda) = (r#"{"tipo":"pausa","x":""#, r#""}"#);
        let riga = format!("{testa}{}{coda}", "a".repeat(byte - testa.len() - coda.len()));
        assert_eq!(riga.len(), byte);
        riga
    }

    #[test]
    fn riga_oltre_il_tetto() {
        assert_eq!(comando_da_riga(&riga_lunga(RIGA_MASSIMA)), Ok(Comando::Pausa));
        assert_eq!(comando_da_riga(&riga_lunga(RIGA_MASSIMA + 1)), Err(Codice::RigaNonValida));
        // Il fine riga non fa parte della riga.
        assert_eq!(comando_da_riga(&format!("{}\r\n", riga_lunga(RIGA_MASSIMA))), Ok(Comando::Pausa));
        assert_eq!(comando_da_riga(&format!("{}\n", riga_lunga(RIGA_MASSIMA + 1))), Err(Codice::RigaNonValida));
    }

    #[test]
    fn tipo_sconosciuto() {
        for riga in [r#"{"tipo":"cancella"}"#, r#"{"tipo":"Pausa"}"#, r#"{}"#, "non json", "", r#"{"tipo":"avvia"}"#] {
            assert_eq!(comando_da_riga(riga), Err(Codice::RigaNonValida), "{riga}");
        }
    }

    #[test]
    fn campo_in_piu_tollerato() {
        assert_eq!(comando_da_riga(r#"{"tipo":"pausa","domani":1}"#), Ok(Comando::Pausa));
        let riga = r#"{"tipo":"avvia","radici":[],"escluse":[],"dati":"d","minimo_byte":1,"domani":{"a":[]}}"#;
        let attesa = Richiesta { radici: vec![], escluse: vec![], dati: "d".into(), minimo_byte: 1, cloud: vec![], parole_versione: vec![], ore_recente: ORE_RECENTE, scaricati: vec![] };
        assert_eq!(comando_da_riga(riga), Ok(Comando::Avvia(attesa)));
    }

    /// Le due forme di `Debug`: nessun percorso, ma il contatore atteso c'è.
    fn solo_contatori(valore: &dyn std::fmt::Debug, contatore: &str) {
        for testo in [format!("{valore:?}"), format!("{valore:#?}")] {
            assert!(!testo.contains("segreto"), "{testo}");
            assert!(testo.contains(contatore), "manca {contatore}: {testo}");
        }
    }

    #[test]
    fn debug_senza_percorsi() {
        solo_contatori(&voce(), "7351");
        solo_contatori(&richiesta(), "9173");
        solo_contatori(&gruppo(), "8269");
        solo_contatori(&esito(), "6421");
        solo_contatori(&esito(), "5309");
        solo_contatori(&esito(), "3187");
        solo_contatori(&richiesta(), "scaricati: 3");
        solo_contatori(&scaricato(), "7351");
        solo_contatori(&scaricato(), "true");
        solo_contatori(&voce(), "NonSiSa");
        for (nuvola, come) in [(Nuvola::No, "No"), (Nuvola::Si, "Si"), (Nuvola::NonSiSa, "NonSiSa")] {
            assert_eq!(format!("{nuvola:?}"), come);
        }
        solo_contatori(&Comando::Avvia(richiesta()), "9173");
        solo_contatori(&Comando::Pausa, "Pausa");
        solo_contatori(&Comando::Riprendi, "Riprendi");
        solo_contatori(&Comando::Ferma, "Ferma");
        solo_contatori(&Evento::Esito(esito()), "6421");
        solo_contatori(&Evento::Avanzamento { file: 4547, byte: 1 }, "4547");
        solo_contatori(&Evento::Pronto { versione: VERSIONE }, "2");
        solo_contatori(&Evento::Errore { codice: Codice::GiaInCorso, quale: None }, "GiaInCorso");
        for (quale, come) in [(Quale::Radice(4), "4"), (Quale::Esclusa(5), "5"), (Quale::Cloud(6), "6"), (Quale::Scaricati(7), "7"), (Quale::Sistema, "Sistema")] {
            solo_contatori(&quale, come);
            solo_contatori(&Evento::Errore { codice: Codice::RadiceRifiutata, quale: Some(quale) }, come);
        }
    }
}
