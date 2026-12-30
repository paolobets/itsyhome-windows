//! Protocollo tra l'assistente e il motore dell'agente disco (`assistente.exe --motore-disco`).
//!
//! Una riga JSON per messaggio: i [`Comando`] su stdin (verso il motore), gli [`Evento`] su stdout
//! (verso l'assistente). Se lo stdin del motore si chiude, il motore esce.
//!
//! I messaggi portano nomi e percorsi: `Debug` è scritto a mano e mostra solo contatori, tipi ed
//! esiti, e l'errore di lettura è un [`Codice`] senza testo.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Versione del protocollo, detta dal motore in `pronto`.
pub const VERSIONE: u32 = 1;
/// Lunghezza massima, in byte, di una riga di comando (fine riga escluso).
pub const RIGA_MASSIMA: usize = 1 << 20;
/// Al più tanti gruppi in un elenco di un esito.
pub const GRUPPI_MASSIMI: usize = 500;
/// Al più tanti file in un gruppo.
pub const FILE_PER_GRUPPO: usize = 100;
/// Sotto questa dimensione un file non si confronta.
pub const MINIMO_BYTE: u64 = 100 * 1024;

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
    pub dati: String,
    /// Sotto questa dimensione un file non si confronta (di norma [`MINIMO_BYTE`]).
    pub minimo_byte: u64,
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
    Errore { codice: Codice },
}

/// Perché un comando non è stato eseguito. Non dice mai quale percorso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Codice {
    /// Riga troppo lunga, non JSON o di tipo sconosciuto.
    RigaNonValida,
    /// Una radice o un'esclusa non è ammessa o non si può verificare, oppure non resta niente da leggere.
    RadiceRifiutata,
    /// Nella cartella `dati` non si può scrivere l'indice.
    DatiNonScrivibili,
    /// Un giro è già cominciato.
    GiaInCorso,
}

/// Il risultato di un giro.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Esito {
    /// Il giro è arrivato in fondo. Non vuol dire che ha visto tutto: «nessun doppione» vale solo se nei contatori
    /// `negati` e `cambiati` sono a zero, e mai per i file saltati apposta (recenti, solo nel cloud, sotto il minimo…).
    pub completo: bool,
    /// File dal contenuto identico, secondo lo SHA-256 calcolato in questo giro o in uno passato: prima di
    /// eliminarne uno si ricalcola sempre.
    pub doppioni: Vec<Gruppo>,
    /// File che sembrano versioni diverse dello stesso.
    pub versioni: Vec<Gruppo>,
    /// Quanti file restano fuori per [`GRUPPI_MASSIMI`] (gruppi interi) e [`FILE_PER_GRUPPO`].
    pub esclusi_dai_tetti: u64,
    pub contatori: Contatori,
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
    /// Sta in una cartella di OneDrive: si propone soltanto, non si tocca. `false` vuol dire anche «non si sa»: si
    /// guardano solo le cartelle che Windows indica nelle variabili `OneDrive*`, e le librerie di SharePoint non ci sono.
    pub onedrive: bool,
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
    /// File saltati perché modificati nelle ultime 24 ore.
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
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Evento {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Evento::Pronto { versione } => f.debug_struct("Pronto").field("versione", versione).finish(),
            Evento::Avanzamento { file, byte } => f.debug_struct("Avanzamento").field("file", file).field("byte", byte).finish(),
            Evento::Esito(e) => e.fmt(f),
            Evento::Errore { codice } => f.debug_struct("Errore").field("codice", codice).finish(),
        }
    }
}

impl fmt::Debug for Esito {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Esito")
            .field("completo", &self.completo)
            .field("doppioni", &self.doppioni.len())
            .field("versioni", &self.versioni.len())
            .field("esclusi_dai_tetti", &self.esclusi_dai_tetti)
            .field("contatori", &self.contatori)
            .finish()
    }
}

impl fmt::Debug for Gruppo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gruppo").field("file", &self.file.len()).field("byte_recuperabili", &self.byte_recuperabili).finish()
    }
}

impl fmt::Debug for VoceFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoceFile").field("byte", &self.byte).finish_non_exhaustive()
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
    // L'errore di serde si butta: può citare il testo della riga.
    serde_json::from_str(riga.trim_start_matches('\u{feff}')).map_err(|_| Codice::RigaNonValida)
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
        VoceFile { percorso: "C:\\x\\segreto-voce\na capo.pdf".into(), byte: 7351, modificato: -1, onedrive: true }
    }

    fn richiesta() -> Richiesta {
        Richiesta {
            radici: vec![r"C:\segreto-radice".into()],
            escluse: vec![r"C:\segreto-radice\segreto-esclusa".into()],
            dati: r"C:\segreto-dati".into(),
            minimo_byte: 9173,
        }
    }

    fn gruppo() -> Gruppo {
        Gruppo { file: vec![voce()], byte_recuperabili: 8269 }
    }

    fn contatori() -> Contatori {
        Contatori { file: 1, cartelle: 2, solo_cloud: 3, negati: 4, recenti: 5, cambiati: 6, nomi_illeggibili: 7 }
    }

    fn esito() -> Esito {
        Esito { completo: true, doppioni: vec![gruppo()], versioni: vec![gruppo()], esclusi_dai_tetti: 6421, contatori: contatori() }
    }

    fn comandi() -> Vec<Comando> {
        vec![Comando::Avvia(richiesta()), Comando::Pausa, Comando::Riprendi, Comando::Ferma]
    }

    fn eventi() -> Vec<Evento> {
        let mut tutti = vec![Evento::Pronto { versione: VERSIONE }, Evento::Avanzamento { file: 4547, byte: u64::MAX }, Evento::Esito(esito())];
        for codice in [Codice::RigaNonValida, Codice::RadiceRifiutata, Codice::DatiNonScrivibili, Codice::GiaInCorso] {
            tutti.push(Evento::Errore { codice });
        }
        tutti
    }

    #[test]
    fn andata_e_ritorno() {
        for c in comandi() {
            let riga = serde_json::to_string(&c).unwrap();
            assert!(!riga.contains('\n'));
            assert_eq!(comando_da_riga(&riga), Ok(c));
        }
        for e in eventi() {
            let riga = riga_da_evento(&e);
            assert!(!riga.contains('\n'));
            assert_eq!(serde_json::from_str::<Evento>(&riga).unwrap(), e);
        }
    }

    #[test]
    fn forma_sul_filo() {
        let riga = r#"{"tipo":"avvia","radici":["C:\\a"],"escluse":[],"dati":"C:\\d","minimo_byte":102400}"#;
        let attesa = Richiesta { radici: vec![r"C:\a".into()], escluse: vec![], dati: r"C:\d".into(), minimo_byte: MINIMO_BYTE };
        assert_eq!(comando_da_riga(riga), Ok(Comando::Avvia(attesa)));
        assert_eq!(comando_da_riga(r#"{"tipo":"pausa"}"#), Ok(Comando::Pausa));
        assert_eq!(comando_da_riga(r#"{"tipo":"riprendi"}"#), Ok(Comando::Riprendi));
        assert_eq!(comando_da_riga(r#"{"tipo":"ferma"}"#), Ok(Comando::Ferma));

        assert_eq!(riga_da_evento(&Evento::Pronto { versione: VERSIONE }), r#"{"tipo":"pronto","versione":1}"#);
        assert_eq!(riga_da_evento(&Evento::Avanzamento { file: 2, byte: 3 }), r#"{"tipo":"avanzamento","file":2,"byte":3}"#);
        for (codice, nome) in [
            (Codice::RigaNonValida, "riga_non_valida"),
            (Codice::RadiceRifiutata, "radice_rifiutata"),
            (Codice::DatiNonScrivibili, "dati_non_scrivibili"),
            (Codice::GiaInCorso, "gia_in_corso"),
        ] {
            assert_eq!(riga_da_evento(&Evento::Errore { codice }), format!(r#"{{"tipo":"errore","codice":"{nome}"}}"#));
        }
        let esito = riga_da_evento(&Evento::Esito(esito()));
        assert!(esito.starts_with(r#"{"tipo":"esito","completo":true,"doppioni":[{"file":[{"percorso":"#), "{esito}");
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
        let attesa = Richiesta { radici: vec![], escluse: vec![], dati: "d".into(), minimo_byte: 1 };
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
        solo_contatori(&Comando::Avvia(richiesta()), "9173");
        solo_contatori(&Comando::Pausa, "Pausa");
        solo_contatori(&Comando::Riprendi, "Riprendi");
        solo_contatori(&Comando::Ferma, "Ferma");
        solo_contatori(&Evento::Esito(esito()), "6421");
        solo_contatori(&Evento::Avanzamento { file: 4547, byte: 1 }, "4547");
        solo_contatori(&Evento::Pronto { versione: VERSIONE }, "1");
        solo_contatori(&Evento::Errore { codice: Codice::GiaInCorso }, "GiaInCorso");
    }
}
