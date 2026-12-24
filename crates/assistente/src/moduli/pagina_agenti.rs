//! La pagina Agenti sull'impianto Elenco + dettaglio (ridisegno F2): righe, sintesi e stato della
//! pagina come funzioni pure. Il ponte (`con_claude`) le chiama coi dati che ha già (sessioni,
//! permessi in attesa, limiti, spesa) e scrive i modelli solo a pagina aperta, solo se cambiano.
//!
//! Il tono di una riga è quello vero della sessione: chi si è fermato per un errore è **Errore**
//! (rosa), non più blu come la parola «Errore» della vista di F1 sul livello «attenzione».

use super::agenti::{COLLEGA, RIPROVA, TERMINALE};
use super::registro::tono_ui;
use super::{fuori_servizio, Tono, R1};
use crate::attenzione::DatiPermesso;
use crate::claude::{nome_visto, RigaSessione, TestoLimite};
use crate::ponte::con_claude::{EsitoRisposta, StatoCasella};
use crate::{CampoDettaglioUi, LimiteUi, RigaModuloUi, RispostaUi, SintesiUi, StatoPaginaUi, TipoStatoPaginaUi};
use claude_hook::sessioni::Stato;
use gestione_protocollo::testo_pulito;

/// L'azione «Dettagli» della sintesi: la spesa API nel dettaglio (solo con la chiave).
pub const DETTAGLI: &str = "agenti.dettagli";
/// «Spesa: aggiungi la chiave ›»: il collegamento breve della sintesi, solo con Claude collegato e
/// senza chiave da amministratore; apre le Impostazioni sulla sezione di Claude (Giro grafico, Task
/// 7, A14: l'avviso non occupa più il posto dei limiti, e prima di collegare Claude non c'è).
pub const CHIAVE: &str = "agenti.chiave";
/// «Storico» nella testata di Agenti (H1, Task 8; D23): la vista Storico, solo su Windows.
pub const STORICO: &str = "agenti.storico";
/// «Sessioni» nella testata della vista Storico: si torna alle sessioni.
pub const SESSIONI: &str = "agenti.sessioni";
/// «Accendilo» dello storico spento: le Impostazioni sullo storico.
#[cfg(any(windows, test))]
pub const ACCENDI: &str = "agenti.storico-accendi";
/// Il testo di quel collegamento breve.
const TESTO_CHIAVE: &str = "Spesa: aggiungi la chiave ›";
/// Il suo nome per Narrator: la freccia resta solo nel testo visibile.
const NOME_CHIAVE: &str = "Spesa: aggiungi la chiave";

/// Il fornitore, come parola (mai come colore).
const FORNITORE: &str = "Claude";

fn campo(etichetta: &str, valore: &str) -> CampoDettaglioUi {
    CampoDettaglioUi { etichetta: etichetta.into(), valore: valore.into(), caldo: false }
}

/// «2 sessioni», «1 sessione».
fn sessioni(n: usize) -> String {
    if n == 1 { "1 sessione".into() } else { format!("{n} sessioni") }
}

/// Una riga della pagina: una sessione, col permesso in attesa se ne ha uno (`(id della voce,
/// indice nel modello delle attese, dati)`). Il pulsante dice «Apri l'ultimo terminale» e basta:
/// la nota che spiegava il ripiego sull'ultimo terminale usato non c'è più (Giro grafico, Task 7,
/// A18; il pulsante non promette più la finestra di quella sessione).
pub fn riga(r: &RigaSessione, permesso: Option<(&str, i32, &DatiPermesso)>) -> RigaModuloUi {
    let nome = nome_visto(&r.titolo, &r.cartella);
    let con_titolo = !testo_pulito(&r.titolo).is_empty();
    let sotto = if con_titolo && r.cartella != nome { r.cartella.as_str() } else { "" };
    let contesto = match r.contesto {
        Some(c) => CampoDettaglioUi { caldo: r.contesto_caldo, ..campo("Contesto", &format!("{c} %")) },
        None => CampoDettaglioUi::default(),
    };
    let vuoto = CampoDettaglioUi::default;
    let terminale = (TERMINALE, "Apri l'ultimo terminale");
    let (tono, cosa, valore, [d1, d2, d3], (azione_id, azione_testo)) = match permesso {
        // Il dettaglio della riga col permesso è il `Permesso` stesso (ridisegno F2, Task 7): nessun
        // campo e nessuna azione; → o Invio sulla riga portano il fuoco su «Nega».
        Some((_, _, d)) => (Tono::Aspetta, format!("Chiede: {}", d.strumento), "", [vuoto(), vuoto(), vuoto()], ("", "")),
        None => match r.stato {
            Stato::Lavora => (
                Tono::Attivo,
                r.strumento.clone(),
                r.durata.as_str(),
                [campo("Strumento", &r.strumento), campo("In corso da", &r.durata), contesto],
                terminale,
            ),
            Stato::TiAspetta => {
                (Tono::Guarda, "Tocca a te".into(), "", [campo("Stato", "Rispondi nel terminale"), vuoto(), contesto], terminale)
            }
            Stato::Errore => {
                let frase = r.errore.unwrap_or("");
                (Tono::Errore, frase.into(), "", [campo("Errore", frase), vuoto(), contesto], terminale)
            }
            Stato::Fatto if !r.vista => {
                (Tono::Fatto, "Ha finito".into(), "", [campo("Stato", "Ha finito"), vuoto(), contesto], terminale)
            }
            Stato::Fatto => (Tono::Calmo, "Fatto".into(), "", [campo("Stato", "Fatto"), vuoto(), contesto], terminale),
        },
    };
    // Per Narrator il nome intero e mai la durata (cambierebbe a ogni secondo); calmo non ha parola.
    let narratore = [nome.as_str(), FORNITORE, tono.per_narrator(), cosa.as_str()]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    RigaModuloUi {
        id: r.id.as_str().into(),
        tono: tono_ui(tono),
        parola: tono.parola().into(),
        nome: nome.as_str().into(),
        chi: FORNITORE.into(),
        cosa: cosa.into(),
        valore: valore.into(),
        narratore: narratore.into(),
        sotto: sotto.into(),
        d1,
        d2,
        d3,
        azione_id: azione_id.into(),
        azione_testo: azione_testo.into(),
        voce: permesso.map_or("", |(v, _, _)| v).into(),
        attesa: permesso.map_or(-1, |(_, i, _)| i),
    }
}

/// Un limite a barra: `None` = nessun elemento (mai «0 %»). Caldo se la percentuale, come si
/// legge, arriva alla soglia dell'utente.
fn limite(nome: &str, l: Option<(TestoLimite, bool)>, con_fornitore: bool, soglia: u8) -> LimiteUi {
    let Some((t, ricordato)) = l else { return LimiteUi::default() };
    // Il numero di `testo_limite`, lo stesso della carta e della vista di oggi.
    let p = t.percento;
    let testo = format!("{p} %");
    let quale = format!("limite {nome}");
    let narratore = [FORNITORE, quale.as_str(), testo.as_str(), t.azzera.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    LimiteUi {
        presente: true,
        fornitore: if con_fornitore { FORNITORE } else { "" }.into(),
        nome: nome.into(),
        frazione: t.frazione,
        testo: testo.into(),
        caldo: p >= u32::from(soglia),
        vecchio: ricordato,
        narratore: narratore.into(),
    }
}

/// La riga di sintesi: il titolo è `r1.fatto` (lo stesso della carta: `agenti::riassunto`), il tono
/// e il sotto-testo vengono dalle righe (i permessi vincono, poi chi lavora), i limiti delle 5 ore
/// e dei 7 giorni (`ricordato`: da prima del riavvio), la spesa già scritta da
/// `claude::testo_spesa` e «Dettagli» solo con la chiave da amministratore. Senza chiave la spesa e la
/// sua nota non ci sono: con Claude collegato la sintesi ha il collegamento «Spesa: aggiungi la
/// chiave ›»; con Claude non collegato non c'è nulla.
pub fn sintesi(
    collegato: bool,
    r1: &R1,
    righe: &[RigaModuloUi],
    limiti: [Option<(TestoLimite, bool)>; 2],
    soglia: u8,
    spesa: (&str, &str),
    con_chiave: bool,
) -> SintesiUi {
    let n = righe.len();
    let permessi = righe.iter().filter(|r| !r.voce.is_empty()).count();
    // Una riga col permesso ha sempre il tono Aspetta: basta il tono.
    let lavorano = righe.iter().filter(|r| r.tono == tono_ui(Tono::Attivo)).count();
    // Quando il titolo è già il conteggio delle sessioni, niente sotto-testo doppio.
    let (tono, sotto) = if !collegato {
        (Tono::Vuoto, String::new())
    } else if permessi > 0 {
        (Tono::Aspetta, sessioni(n))
    } else if lavorano > 0 {
        (Tono::Attivo, sessioni(n))
    } else {
        (Tono::Calmo, String::new())
    };
    let [cinque, sette] = limiti;
    let primo_c_e = cinque.is_some();
    let (azione_id, azione_testo) = match (collegato, con_chiave) {
        (_, true) => (DETTAGLI, "Dettagli"),
        (true, false) => (CHIAVE, TESTO_CHIAVE),
        (false, false) => ("", ""),
    };
    // La nota «aggiungi una chiave» non è più un testo grigio nella testata: è il collegamento.
    let (spesa, nota) = if con_chiave { spesa } else { ("", "") };
    SintesiUi {
        tono: tono_ui(tono),
        titolo: r1.fatto.as_str().into(),
        sotto: sotto.into(),
        l1: limite("5 ore", cinque, true, soglia),
        // Il fornitore sul primo limite che c'è.
        l2: limite("7 giorni", sette, !primo_c_e, soglia),
        spesa: spesa.into(),
        spesa_nota: nota.into(),
        azione_id: azione_id.into(),
        azione_testo: azione_testo.into(),
        azione_nome: if azione_id == CHIAVE { NOME_CHIAVE } else { "" }.into(),
        azione_primaria: false,
        azione_icona: crate::pannello::icona("nessuna"),
        azione2_id: "".into(),
        azione2_testo: "".into(),
    }
}

/// La seconda azione della testata (H1, Task 8; D23): «Storico» nelle sessioni, «Sessioni» nello
/// storico; fuori da Windows (`windows` falso) lo storico non c'è e l'azione nemmeno.
pub fn con_storico(sintesi: SintesiUi, windows: bool, nello_storico: bool) -> SintesiUi {
    let (id, testo) = match (windows, nello_storico) {
        (false, _) => ("", ""),
        (true, false) => (STORICO, "Storico"),
        (true, true) => (SESSIONI, "Sessioni"),
    };
    SintesiUi { azione2_id: id.into(), azione2_testo: testo.into(), ..sintesi }
}

/// La sintesi della vista Storico: «128 lavori finiti · 7 oggi · 5 giorni di fila» (vuoto senza
/// lavori: lo dice lo stato della pagina). Niente limiti, spesa né prima azione.
#[cfg(any(windows, test))]
pub fn sintesi_storico(titolo: &str) -> SintesiUi {
    SintesiUi {
        tono: tono_ui(Tono::Calmo),
        titolo: titolo.into(),
        azione_icona: crate::pannello::icona("nessuna"),
        ..Default::default()
    }
}

/// Lo stato vuoto della vista Storico, con la sua frase e l'azione (o nessuna).
#[cfg(any(windows, test))]
fn stato_storico(frase: &str, (azione_id, azione_testo): (&str, &str)) -> StatoPaginaUi {
    StatoPaginaUi {
        tipo: TipoStatoPaginaUi::Vuoto,
        frase: frase.into(),
        azione_id: azione_id.into(),
        azione_testo: azione_testo.into(),
        ..Default::default()
    }
}

/// Nessun lavoro finito (o storico appena cancellato).
#[cfg(any(windows, test))]
pub fn storico_vuoto() -> StatoPaginaUi {
    stato_storico("Nessun lavoro finito, per ora.", ("", ""))
}

/// «Storico delle attività» spento: «Accendilo» apre le Impostazioni sullo storico.
#[cfg(any(windows, test))]
pub fn storico_spento() -> StatoPaginaUi {
    stato_storico("Lo storico è spento.", (ACCENDI, "Accendilo"))
}

/// Il file è di una versione più nuova di isola (D22): non si legge e non si tocca.
#[cfg(any(windows, test))]
pub fn storico_futuro() -> StatoPaginaUi {
    stato_storico("Lo storico è di una versione più nuova di isola.", ("", ""))
}

/// Il file c'è ma non si è potuto leggere (permessi, disco): non si tocca.
#[cfg(any(windows, test))]
pub fn storico_illeggibile() -> StatoPaginaUi {
    stato_storico("Lo storico non si può leggere, per ora.", ("", ""))
}

/// Il collegamento di Claude Code da aggiornare, visto dalla pagina: da quanto la voce c'è, com'è
/// andato l'ultimo «Riprova» e a che ora.
#[derive(Debug, Clone, Default)]
pub struct DaAggiornare {
    pub da: Option<std::time::Duration>,
    pub riprova: super::pagina_casa::Riprova,
    pub esito_alle: String,
}

/// Lo stato della pagina: scollegato (frase e «Collega»), nessuna sessione (frase senza azione:
/// non ce n'è una vera, pre-flight C19), altrimenti l'elenco; col collegamento di Claude Code da
/// aggiornare, senza sessioni da mostrare la pagina è fuori servizio come ogni altra
/// (`fuori_servizio`: la frase con l'età, il motivo o l'esito, «Riprova» che ricontrolla il
/// collegamento, «Impostazioni di Claude» grigio); con delle sessioni resta l'elenco, perché le si
/// vede lo stesso.
pub fn stato_con_aggiornamento(collegato: bool, righe: usize, da_aggiornare: Option<&DaAggiornare>) -> StatoPaginaUi {
    if let Some(a) = da_aggiornare.filter(|_| collegato && righe == 0) {
        use super::pagina_casa::Riprova;
        let sotto = if a.riprova == Riprova::Fallita {
            format!("Ancora da aggiornare · {}", a.esito_alle).trim_end_matches(" · ").to_owned()
        } else {
            crate::claude::MOTIVO_AGGIORNA.to_owned()
        };
        return fuori_servizio::pagina(fuori_servizio::Quadro {
            cosa: "Claude Code da aggiornare",
            eta: a.da.and_then(fuori_servizio::da_quanto),
            sotto,
            azione: (RIPROVA, if a.riprova == Riprova::InCorso { "Provo…" } else { "Riprova" }),
            occupata: a.riprova == Riprova::InCorso,
            riprova: true,
            impostazioni: Some((COLLEGA, "Impostazioni di Claude")),
        });
    }
    let vuoto = |frase: &str, sotto: &str, (azione_id, azione_testo): (&str, &str)| StatoPaginaUi {
        tipo: TipoStatoPaginaUi::Vuoto,
        frase: frase.into(),
        sotto: sotto.into(),
        azione_id: azione_id.into(),
        azione_testo: azione_testo.into(),
        ..Default::default()
    };
    if !collegato {
        vuoto("Collega Claude Code", "Qui vedrai sessioni, limiti e spesa.", (COLLEGA, "Collega"))
    } else if righe == 0 {
        vuoto("Nessuna sessione aperta", "Le sessioni di Claude Code compaiono qui mentre lavorano.", ("", ""))
    } else {
        StatoPaginaUi { tipo: TipoStatoPaginaUi::Pieno, ..Default::default() }
    }
}

/// La casella per rispondere a Claude della sessione con questa impronta (`nome`: quello della sua
/// riga), tutta da ciò che il ponte sa (`StatoCasella`, P14). I testi sono quelli della spec §2.4.
pub fn risposta(c: &StatoCasella, impronta: &str, nome: &str) -> RispostaUi {
    let segnaposto = if c.domanda { "Claude ti ha chiesto qualcosa: rispondi qui…" } else { "Rispondi a Claude…" };
    // Dopo l'Invio: la ripresa mancata vince sull'«Inviata» che l'ha preceduta.
    let nota = match c.esito {
        _ if c.non_ripreso => "Claude non ha ripreso: guarda nel terminale.",
        Some(EsitoRisposta::Inviata) => "Inviata. Claude riparte.",
        Some(EsitoRisposta::NonServePiu) => "Questa risposta non serve più: Claude è già ripartito.",
        Some(EsitoRisposta::TroppoLunga) => "Troppo lungo: al massimo 5.000 caratteri.",
        Some(EsitoRisposta::Vuota) | None => "",
    };
    RispostaUi {
        presente: true,
        impronta: impronta.into(),
        id: c.id.map(|id| id.to_string()).unwrap_or_default().into(),
        segnaposto: segnaposto.into(),
        nome: format!("Rispondi a Claude, {nome}").into(),
        descrizione: format!("Invio invia, Maiusc+Invio va a capo, fino alle {}", c.fino).into(),
        fino: format!("Puoi rispondere fino alle {}", c.fino).into(),
        nota: nota.into(),
        inviata: c.esito == Some(EsitoRisposta::Inviata),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::claude::SPESA_SENZA_CHIAVE;
    use crate::TonoModuloUi;
    use claude_hook::sessioni::Stato;

    fn sessione(stato: Stato, vista: bool) -> RigaSessione {
        let lavora = stato == Stato::Lavora;
        RigaSessione {
            id: "0123456789abcdef".into(),
            cartella: "my-shop".into(),
            titolo: String::new(),
            stato,
            vista,
            errore: (stato == Stato::Errore).then_some("Limite raggiunto"),
            strumento: if lavora { "Modifica".into() } else { String::new() },
            durata: if lavora { "3:12".into() } else { String::new() },
            contesto: Some(42),
            contesto_caldo: false,
        }
    }

    fn dati() -> DatiPermesso {
        DatiPermesso {
            sessione: "my-shop".into(),
            strumento: "Comando".into(),
            campo: "TERMINALE".into(),
            comando: "npm test".into(),
            cartella: "my-shop".into(),
            alle: 0,
        }
    }

    fn campo(c: &CampoDettaglioUi) -> (&str, &str, bool) {
        (c.etichetta.as_str(), c.valore.as_str(), c.caldo)
    }

    /// Tono, parola, cosa, valore e azione per ognuna delle sei righe della scala.
    #[test]
    fn tono_per_stato() {
        let d = dati();
        let casi = [
            (riga(&sessione(Stato::TiAspetta, false), Some(("claude.permesso.7", 0, &d))),
                (TonoModuloUi::Aspetta, "Aspetta", "Chiede: Comando", "", "", "")),
            (riga(&sessione(Stato::Lavora, false), None),
                (TonoModuloUi::Attivo, "Al lavoro", "Modifica", "3:12", TERMINALE, "Apri l'ultimo terminale")),
            (riga(&sessione(Stato::TiAspetta, false), None),
                (TonoModuloUi::Guarda, "Guarda", "Tocca a te", "", TERMINALE, "Apri l'ultimo terminale")),
            (riga(&sessione(Stato::Errore, false), None),
                (TonoModuloUi::Errore, "Errore", "Limite raggiunto", "", TERMINALE, "Apri l'ultimo terminale")),
            (riga(&sessione(Stato::Fatto, false), None),
                (TonoModuloUi::Fatto, "Fatto", "Ha finito", "", TERMINALE, "Apri l'ultimo terminale")),
            (riga(&sessione(Stato::Fatto, true), None),
                (TonoModuloUi::Calmo, "", "Fatto", "", TERMINALE, "Apri l'ultimo terminale")),
        ];
        for (r, atteso) in &casi {
            let visto = (r.tono, r.parola.as_str(), r.cosa.as_str(), r.valore.as_str(), r.azione_id.as_str(), r.azione_testo.as_str());
            assert_eq!(visto, *atteso);
            assert_eq!(r.chi.as_str(), "Claude", "il fornitore come parola, sempre");
            assert_eq!(r.id.as_str(), "0123456789abcdef");
        }
        // Il dettaglio di ogni riga: tre posti fissi; il contesto sempre nel terzo, «42 %».
        let dettagli: Vec<_> = casi.iter().map(|(r, _)| [campo(&r.d1), campo(&r.d2), campo(&r.d3)]).collect();
        let contesto = ("Contesto", "42 %", false);
        assert_eq!(dettagli[0], [("", "", false); 3], "il dettaglio della riga col permesso è il permesso");
        assert_eq!(dettagli[1], [("Strumento", "Modifica", false), ("In corso da", "3:12", false), contesto]);
        assert_eq!(dettagli[2], [("Stato", "Rispondi nel terminale", false), ("", "", false), contesto]);
        assert_eq!(dettagli[3], [("Errore", "Limite raggiunto", false), ("", "", false), contesto]);
        assert_eq!(dettagli[4], [("Stato", "Ha finito", false), ("", "", false), contesto]);
        assert_eq!(dettagli[5], [("Stato", "Fatto", false), ("", "", false), contesto]);
    }

    /// Il contesto è caldo come la riga di `claude` lo dice (oltre `CONTESTO_CALDO`); senza il dato
    /// il posto resta vuoto, mai «0 %».
    #[test]
    fn contesto_caldo_o_assente() {
        let caldo = RigaSessione { contesto: Some(91), contesto_caldo: true, ..sessione(Stato::Fatto, true) };
        assert_eq!(campo(&riga(&caldo, None).d3), ("Contesto", "91 %", true));
        let senza = RigaSessione { contesto: None, ..sessione(Stato::Fatto, true) };
        assert_eq!(campo(&riga(&senza, None).d3), ("", "", false));
    }

    /// F1 Task 10: la riga in errore diceva «Errore» col colore del livello attenzione (blu). Ora
    /// il tono è quello dell'errore (rosa), come la carta.
    #[test]
    fn errore_e_rosa_non_blu() {
        let r = riga(&sessione(Stato::Errore, false), None);
        assert_eq!((r.tono, r.parola.as_str()), (TonoModuloUi::Errore, "Errore"));
        // Confronto con le righe vere dei due toni blu, non con costanti: cade se la scala dà
        // all'errore lo stesso tono di «Tocca a te» o di «Ha finito».
        let tocca = riga(&sessione(Stato::TiAspetta, false), None);
        let finito = riga(&sessione(Stato::Fatto, false), None);
        assert_ne!(r.tono, tocca.tono, "non il tono blu di «guarda presto»");
        assert_ne!(r.tono, finito.tono, "non il blu del fatto");
    }

    #[test]
    fn riga_col_permesso() {
        let d = dati();
        let r = riga(&sessione(Stato::TiAspetta, false), Some(("claude.permesso.7", 3, &d)));
        assert_eq!((r.voce.as_str(), r.attesa), ("claude.permesso.7", 3));
        assert_eq!((r.tono, r.cosa.as_str()), (TonoModuloUi::Aspetta, "Chiede: Comando"));
        // Anche una sessione che lavora (il permesso arriva prima del suo stato) è un permesso.
        let r = riga(&sessione(Stato::Lavora, false), Some(("claude.permesso.8", 0, &d)));
        // Nessuna azione (Task 7): il dettaglio della riga è il permesso stesso.
        assert_eq!((r.tono, r.valore.as_str(), r.azione_id.as_str(), r.azione_testo.as_str()), (TonoModuloUi::Aspetta, "", "", ""));
        // Senza permesso: nessuna voce, indice -1.
        let r = riga(&sessione(Stato::TiAspetta, false), None);
        assert_eq!((r.voce.as_str(), r.attesa), ("", -1));
    }

    #[test]
    fn nome_e_il_titolo_della_scheda() {
        let con = RigaSessione { titolo: "Sistemare il restyle".into(), ..sessione(Stato::Fatto, true) };
        let r = riga(&con, None);
        assert_eq!((r.nome.as_str(), r.sotto.as_str()), ("Sistemare il restyle", "my-shop"));
        let r = riga(&sessione(Stato::Fatto, true), None);
        assert_eq!((r.nome.as_str(), r.sotto.as_str()), ("my-shop", ""));
        // Un titolo di soli invisibili vale come assente.
        let invisibile = RigaSessione { titolo: "\u{200b}\u{202e}".into(), ..sessione(Stato::Fatto, true) };
        let r = riga(&invisibile, None);
        assert_eq!((r.nome.as_str(), r.sotto.as_str()), ("my-shop", ""));
        // Un titolo uguale alla cartella: la cartella non si ripete sotto.
        let uguale = RigaSessione { titolo: "my-shop".into(), ..sessione(Stato::Fatto, true) };
        let r = riga(&uguale, None);
        assert_eq!((r.nome.as_str(), r.sotto.as_str()), ("my-shop", ""));
    }

    /// «{nome intero}, Claude, {tono per Narrator}, {cosa}»: la durata no (cambia ogni secondo).
    #[test]
    fn narratore_della_riga() {
        let d = dati();
        let lavora = RigaSessione { titolo: "Sistemare il restyle".into(), ..sessione(Stato::Lavora, false) };
        let casi = [
            (riga(&lavora, None), "Sistemare il restyle, Claude, al lavoro, Modifica"),
            (riga(&sessione(Stato::TiAspetta, false), Some(("v", 0, &d))), "my-shop, Claude, ti aspetta, Chiede: Comando"),
            (riga(&sessione(Stato::TiAspetta, false), None), "my-shop, Claude, guarda presto, Tocca a te"),
            (riga(&sessione(Stato::Errore, false), None), "my-shop, Claude, errore, Limite raggiunto"),
            (riga(&sessione(Stato::Fatto, false), None), "my-shop, Claude, fatto, Ha finito"),
            // Calmo non ha parola: nessun pezzo vuoto.
            (riga(&sessione(Stato::Fatto, true), None), "my-shop, Claude, Fatto"),
        ];
        for (r, atteso) in casi {
            assert_eq!(r.narratore.as_str(), atteso);
        }
    }

    /// Review Focus 2: il nome si accorcia nella riga (Slint), mai per Narrator.
    #[test]
    fn nomi_lunghi_interi_per_narrator() {
        let lungo: String = "Riscrivere il modulo dei pagamenti con la nuova API e i test di ".chars().cycle().take(80).collect();
        assert_eq!(lungo.chars().count(), 80);
        let r = riga(&RigaSessione { titolo: lungo.clone(), ..sessione(Stato::Lavora, false) }, None);
        assert_eq!(r.nome.as_str(), lungo);
        assert!(r.narratore.starts_with(&format!("{lungo}, Claude, ")), "{}", r.narratore);
    }

    /// «Apri l'ultimo terminale» è il nome onesto del pulsante e sotto non c'è nessuna nota, qualunque
    /// sia il terminale della sessione (A18); la durata dice da quando, «In corso da 0:20».
    #[test]
    fn apri_l_ultimo_terminale() {
        for stato in [Stato::Lavora, Stato::TiAspetta, Stato::Errore, Stato::Fatto] {
            let r = riga(&sessione(stato, false), None);
            assert_eq!((r.azione_id.as_str(), r.azione_testo.as_str()), (TERMINALE, "Apri l'ultimo terminale"), "{stato:?}");
        }
        assert_eq!(riga(&sessione(Stato::Fatto, true), None).azione_testo.as_str(), "Apri l'ultimo terminale");
    }

    #[test]
    fn dettaglio_durata_chiara() {
        let r = riga(&RigaSessione { durata: "0:20".into(), ..sessione(Stato::Lavora, false) }, None);
        assert_eq!((r.d2.etichetta.as_str(), r.d2.valore.as_str()), ("In corso da", "0:20"));
        assert!(!r.narratore.contains("0:20"), "la durata non va a Narrator: cambierebbe a ogni secondo");
    }

    /// Il titolo è `r1.fatto` passato (lo dà `agenti::riassunto`); tono e sotto vengono dalle righe.
    fn sintesi_di(collegato: bool, fatto: &str, righe: &[RigaModuloUi]) -> (TonoModuloUi, String, String) {
        let r1 = R1 { fatto: fatto.into(), valore: String::new() };
        let s = sintesi(collegato, &r1, righe, [None, None], 80, ("", SPESA_SENZA_CHIAVE), false);
        (s.tono, s.titolo.to_string(), s.sotto.to_string())
    }

    fn atteso(tono: TonoModuloUi, titolo: &str, sotto: &str) -> (TonoModuloUi, String, String) {
        (tono, titolo.into(), sotto.into())
    }

    /// D23: su Windows la seconda azione è «Storico» nelle sessioni e «Sessioni» nello storico;
    /// fuori da Windows non c'è. La prima azione resta com'era.
    #[test]
    fn sintesi_con_storico() {
        let r1 = R1 { fatto: "2 sessioni".into(), valore: String::new() };
        let base = sintesi(true, &r1, &[], [None, None], 80, ("", ""), false);
        let s = con_storico(base.clone(), true, false);
        assert_eq!((s.azione2_id.as_str(), s.azione2_testo.as_str()), (STORICO, "Storico"));
        assert_eq!((s.azione_id.as_str(), s.titolo.as_str()), (CHIAVE, "2 sessioni"));
        let s = con_storico(base.clone(), true, true);
        assert_eq!((s.azione2_id.as_str(), s.azione2_testo.as_str()), (SESSIONI, "Sessioni"));
        for nello in [false, true] {
            let s = con_storico(base.clone(), false, nello);
            assert_eq!((s.azione2_id.as_str(), s.azione2_testo.as_str()), ("", ""));
        }
        let st = con_storico(sintesi_storico("3 lavori finiti · 1 oggi"), true, true);
        assert_eq!((st.titolo.as_str(), st.azione_id.as_str(), st.azione2_testo.as_str()), ("3 lavori finiti · 1 oggi", "", "Sessioni"));
        assert_eq!(storico_spento().azione_testo, "Accendilo");
        assert_eq!(storico_vuoto().frase, "Nessun lavoro finito, per ora.");
    }

    #[test]
    fn sintesi_per_stato() {
        let d = dati();
        let lavora = riga(&sessione(Stato::Lavora, false), None);
        let fatto = riga(&sessione(Stato::Fatto, true), None);
        let permesso = riga(&sessione(Stato::TiAspetta, false), Some(("v", 0, &d)));
        assert_eq!(sintesi_di(false, "Da collegare", &[]), atteso(TonoModuloUi::Vuoto, "Da collegare", ""));
        assert_eq!(sintesi_di(false, "Da collegare", std::slice::from_ref(&lavora)), atteso(TonoModuloUi::Vuoto, "Da collegare", ""));
        assert_eq!(sintesi_di(true, "A riposo", &[]), atteso(TonoModuloUi::Calmo, "A riposo", ""));
        // Al lavoro: il conteggio delle sessioni sotto, al singolare con una.
        assert_eq!(sintesi_di(true, "2 al lavoro", &[lavora.clone(), lavora.clone(), fatto.clone()]), atteso(TonoModuloUi::Attivo, "2 al lavoro", "3 sessioni"));
        assert_eq!(sintesi_di(true, "1 al lavoro", std::slice::from_ref(&lavora)), atteso(TonoModuloUi::Attivo, "1 al lavoro", "1 sessione"));
        // I permessi vincono, al singolare e al plurale.
        assert_eq!(sintesi_di(true, "1 ti aspetta", &[permesso.clone(), lavora.clone()]), atteso(TonoModuloUi::Aspetta, "1 ti aspetta", "2 sessioni"));
        assert_eq!(sintesi_di(true, "2 ti aspettano", &[permesso.clone(), permesso.clone()]), atteso(TonoModuloUi::Aspetta, "2 ti aspettano", "2 sessioni"));
        // Calme: il titolo è già il conteggio, sotto niente (C17: né «1 sessioni» né doppioni).
        assert_eq!(sintesi_di(true, "1 sessione", std::slice::from_ref(&fatto)), atteso(TonoModuloUi::Calmo, "1 sessione", ""));
        assert_eq!(sintesi_di(true, "3 sessioni", &[fatto.clone(), fatto.clone(), fatto]), atteso(TonoModuloUi::Calmo, "3 sessioni", ""));
    }

    /// Il titolo della sintesi è `r1.fatto` così com'è, non rifatto dalle righe (che qui direbbero
    /// «1 ti aspetta»). Che `r1` sia quello della carta lo prova il ponte (`con_moduli`,
    /// `titolo_della_sintesi_e_r1`).
    #[test]
    fn il_titolo_viene_da_r1() {
        let d = dati();
        let permesso = riga(&sessione(Stato::TiAspetta, false), Some(("v", 0, &d)));
        let (_, titolo, _) = sintesi_di(true, "Titolo del registro", &[permesso]);
        assert_eq!(titolo, "Titolo del registro");
    }

    fn limite(frazione: f32, azzera: &str) -> TestoLimite {
        // Come `testo_limite` (percentuale arrotondata dalla stessa fonte): i casi a metà sono in
        // `limiti_col_numero_della_carta`, che passa dalla funzione vera.
        let percento = (frazione * 100.0).round() as u32;
        TestoLimite { frazione, percento, testo: format!("{percento}%"), azzera: azzera.into() }
    }

    fn limiti(l: [Option<(TestoLimite, bool)>; 2], soglia: u8) -> [LimiteUi; 2] {
        let s = sintesi(true, &R1::default(), &[], l, soglia, ("", ""), false);
        [s.l1, s.l2]
    }

    /// Revisione I1: una sola fonte del numero. Sui valori a metà (26,5, 29,5, 52,5, 58,5) la
    /// frazione in f32 rifatta per 100 arrotondava a un altro intero di quello della carta e della
    /// vista di oggi (`testo_limite`): «52 %» contro «53%», e `caldo` sbagliato con soglia 53.
    #[test]
    fn limiti_col_numero_della_carta() {
        let ora = chrono::Local::now();
        for (p, atteso) in [(26.5, 27), (29.5, 30), (52.5, 53), (58.5, 59)] {
            let t = crate::claude::testo_limite(&claude_hook::Limite { percentuale: p, azzera_alle: 0 }, ora);
            assert_eq!(t.testo, format!("{atteso}%"), "la carta e la vista di oggi");
            let soglia = atteso as u8;
            let [l, _] = limiti([Some((t, false)), None], soglia);
            assert_eq!((l.testo.to_string(), l.caldo), (format!("{atteso} %"), true), "{p} con soglia {soglia}");
        }
    }

    #[test]
    fn limiti_per_fornitore() {
        let [l1, l2] =
            limiti([Some((limite(0.61, "si azzera alle 14:30"), false)), Some((limite(0.34, "dalle 20:29"), true))], 60);
        assert!(l1.presente && l2.presente);
        assert_eq!((l1.fornitore.as_str(), l1.nome.as_str(), l1.testo.as_str()), ("Claude", "5 ore", "61 %"));
        assert_eq!((l2.fornitore.as_str(), l2.nome.as_str(), l2.testo.as_str()), ("", "7 giorni", "34 %"));
        assert!((l1.frazione - 0.61).abs() < 1e-6);
        assert_eq!((l1.caldo, l1.vecchio), (true, false), "61 oltre la soglia di 60");
        assert_eq!((l2.caldo, l2.vecchio), (false, true), "il ricordato è vecchio");
        assert_eq!(l1.narratore.as_str(), "Claude, limite 5 ore, 61 %, si azzera alle 14:30");
        assert_eq!(l2.narratore.as_str(), "Claude, limite 7 giorni, 34 %, dalle 20:29");
        // La soglia vale com'è scritta: 60 è caldo con soglia 60, 59 no.
        let [a, _] = limiti([Some((limite(0.60, ""), false)), None], 60);
        let [b, _] = limiti([Some((limite(0.594, ""), false)), None], 60);
        assert_eq!((a.testo.as_str(), a.caldo, b.testo.as_str(), b.caldo), ("60 %", true, "59 %", false));
        assert_eq!(a.narratore.as_str(), "Claude, limite 5 ore, 60 %", "senza l'ora, nessun pezzo vuoto");
        // Un limite assente non c'è: niente «0 %», niente barra vuota; il fornitore passa al primo
        // limite che c'è.
        let [l1, l2] = limiti([None, Some((limite(0.34, "si azzera domani alle 09:05"), false))], 80);
        assert_eq!(l1, LimiteUi::default());
        assert_eq!((l2.presente, l2.fornitore.as_str()), (true, "Claude"));
        assert_eq!(limiti([None, None], 80), [LimiteUi::default(), LimiteUi::default()]);
    }

    fn con_chiave_nome() -> String {
        sintesi(true, &R1::default(), &[], [None, None], 80, ("1 $", ""), true).azione_nome.to_string()
    }

    /// A14: l'avviso della chiave da amministratore non sta nella testata al posto dei limiti.
    /// Senza Claude collegato non c'è; con Claude collegato diventa il collegamento breve
    /// «Spesa: aggiungi la chiave ›» (che apre Impostazioni › Agenti); con la chiave torna «Dettagli».
    #[test]
    fn chiave_admin_fuori_dalla_testata() {
        let r1 = R1::default();
        let da_collegare = sintesi(false, &r1, &[], [None, None], 80, ("", SPESA_SENZA_CHIAVE), false);
        assert_eq!((da_collegare.spesa.as_str(), da_collegare.spesa_nota.as_str(), da_collegare.azione_id.as_str(), da_collegare.azione_testo.as_str()), ("", "", "", ""));
        let collegato = sintesi(true, &r1, &[], [None, None], 80, ("", SPESA_SENZA_CHIAVE), false);
        assert_eq!((collegato.spesa_nota.as_str(), collegato.azione_id.as_str(), collegato.azione_testo.as_str()), ("", CHIAVE, "Spesa: aggiungi la chiave ›"));
        assert_eq!(collegato.azione_nome.as_str(), "Spesa: aggiungi la chiave", "Narrator senza la freccia");
        assert_eq!(con_chiave_nome(), "");
        assert!(!collegato.azione_primaria, "un collegamento breve, non il bianco della vista");
        let con_chiave = sintesi(true, &r1, &[], [None, None], 80, ("412,80 $", "aggiornato alle 14:02"), true);
        assert_eq!(con_chiave.azione_id.as_str(), DETTAGLI);
    }

    #[test]
    fn spesa_e_dettagli() {
        let senza = sintesi(true, &R1::default(), &[], [None, None], 80, ("", SPESA_SENZA_CHIAVE), false);
        assert_eq!((senza.spesa.as_str(), senza.spesa_nota.as_str()), ("", ""), "la nota grigia non c'è più nella testata");
        assert_eq!((senza.azione_id.as_str(), senza.azione_testo.as_str()), (CHIAVE, "Spesa: aggiungi la chiave ›"), "senza chiave nessun «Dettagli»");
        let con = sintesi(true, &R1::default(), &[], [None, None], 80, ("412,80 $", "aggiornato alle 14:02"), true);
        assert_eq!((con.spesa.as_str(), con.spesa_nota.as_str()), ("412,80 $", "aggiornato alle 14:02"));
        assert_eq!((con.azione_id.as_str(), con.azione_testo.as_str()), (DETTAGLI, "Dettagli"));
    }

    #[test]
    fn stato_della_pagina() {
        let s = stato_con_aggiornamento(false, 3, None);
        assert_eq!(
            (s.tipo, s.frase.as_str(), s.sotto.as_str(), s.azione_id.as_str(), s.azione_testo.as_str()),
            (TipoStatoPaginaUi::Vuoto, "Collega Claude Code", "Qui vedrai sessioni, limiti e spesa.", COLLEGA, "Collega")
        );
        let s = stato_con_aggiornamento(true, 0, None);
        assert_eq!(
            (s.tipo, s.frase.as_str(), s.sotto.as_str(), s.azione_id.as_str(), s.azione_testo.as_str()),
            (
                TipoStatoPaginaUi::Vuoto,
                "Nessuna sessione aperta",
                "Le sessioni di Claude Code compaiono qui mentre lavorano.",
                "",
                ""
            )
        );
        assert_eq!(stato_con_aggiornamento(true, 2, None), StatoPaginaUi { tipo: TipoStatoPaginaUi::Pieno, ..Default::default() });
    }

    /// H1, Task 6 (spec §2.4): i testi della casella, tutti da `StatoCasella`: il segnaposto con e
    /// senza la domanda, «fino alle 15:42» fisso (nessun conto alla rovescia), il nome e la
    /// descrizione per Narrator, e dopo l'Invio la nota di ogni esito e della ripresa mancata.
    #[test]
    fn testi_della_casella() {
        let aperta = |domanda| StatoCasella { id: Some(7), domanda, fino: "15:42".into(), esito: None, non_ripreso: false };
        assert_eq!(
            risposta(&aperta(false), "0123abcd", "my-shop"),
            RispostaUi {
                presente: true,
                impronta: "0123abcd".into(),
                id: "7".into(),
                segnaposto: "Rispondi a Claude…".into(),
                nome: "Rispondi a Claude, my-shop".into(),
                descrizione: "Invio invia, Maiusc+Invio va a capo, fino alle 15:42".into(),
                fino: "Puoi rispondere fino alle 15:42".into(),
                nota: Default::default(),
                inviata: false,
            }
        );
        let r = risposta(&aperta(true), "0123abcd", "my-shop");
        assert_eq!(r.segnaposto, "Claude ti ha chiesto qualcosa: rispondi qui…");
        assert_eq!((r.id.as_str(), r.nota.as_str(), r.inviata), ("7", "", false));
        // Dopo l'Invio l'attesa è chiusa (nessun id): resta la nota.
        let dopo = |esito, non_ripreso| StatoCasella { id: None, domanda: true, fino: "15:42".into(), esito: Some(esito), non_ripreso };
        let casi = [
            (EsitoRisposta::Inviata, false, "Inviata. Claude riparte.", true),
            (EsitoRisposta::NonServePiu, false, "Questa risposta non serve più: Claude è già ripartito.", false),
            (EsitoRisposta::Inviata, true, "Claude non ha ripreso: guarda nel terminale.", true),
            (EsitoRisposta::TroppoLunga, false, "Troppo lungo: al massimo 5.000 caratteri.", false),
            (EsitoRisposta::Vuota, false, "", false),
        ];
        for (esito, non_ripreso, nota, inviata) in casi {
            let r = risposta(&dopo(esito, non_ripreso), "0123abcd", "my-shop");
            assert_eq!((r.presente, r.id.as_str(), r.nota.as_str(), r.inviata), (true, "", nota, inviata), "{esito:?}, {non_ripreso}");
            assert_eq!((r.fino.as_str(), r.nome.as_str()), ("Puoi rispondere fino alle 15:42", "Rispondi a Claude, my-shop"));
        }
    }
}
