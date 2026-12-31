//! Moduli del pannello (ridisegno F1): le carte della Panoramica e le loro regole.
//!
//! Il contratto è uguale per ogni modulo: un'identità fissa (`disponibili`) e un `Riassunto` con un
//! `Tono` del vocabolario chiuso (spec §5.3), un titolo, una riga e al più un'azione. I testi
//! stanno nei limiti in pixel della carta (spec §13.6–§13.7): `controlla` li misura coi caratteri
//! incorporati, e il `Registro` scarta un riassunto che non ci sta.
//!
//! I riassunti dei moduli sono funzioni pure (`agenti`, `casa`, `collegamenti`, `pc`): il ponte le chiama quando
//! cambia un loro dato (`ponte::con_moduli`).

// L'Agenda esiste solo su Windows (H3), come l'account Google; nei test si compila ovunque.
#[cfg(any(windows, test))]
pub mod agenda;
pub mod agenti;
pub mod aggiornato;
pub mod casa;
pub mod collegamenti;
#[cfg(windows)]
pub mod disco;
pub mod focus;
pub mod fuori_servizio;
// Il guardiano del Focus esiste solo su Windows (G3, C13); nei test si compila ovunque.
#[cfg(any(windows, test))]
pub mod guardiano;
// La Mail esiste solo su Windows (H3), come l'Agenda.
#[cfg(any(windows, test))]
pub mod mail;
pub mod misura;
pub mod modulo;
// La Musica esiste solo su Windows (G1); nei test si compila ovunque.
#[cfg(any(windows, test))]
pub mod musica;
#[cfg(any(windows, test))]
pub mod pagina_agenda;
pub mod pagina_agenti;
pub mod pagina_casa;
pub mod pagina_collegamenti;
// Disco esiste solo su Windows (I2).
#[cfg(windows)]
pub mod pagina_disco;
pub mod pagina_pc;
pub mod panoramica;
pub mod pc;
pub mod registro;

use crate::attenzione::Livello;
use misura::{accorcia, larghezza, Stile, MARGINE, MASSIMO_FATTO, MASSIMO_VALORE, SPAZIO_CON_AZIONE, SPAZIO_PIENO, SPAZIO_R1};
use std::fmt;

/// Lo stato di un modulo, uguale per tutti (spec §5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tono {
    /// Non configurato o primo avvio («—» col motivo).
    Vuoto,
    Calmo,
    /// Al lavoro, suona, conta.
    Attivo,
    /// Livello attenzione.
    Guarda,
    /// Livello bloccante.
    Aspetta,
    Fatto,
    Errore,
    /// Non raggiungibile, spento, dato vecchio.
    Fermo,
}

impl Tono {
    /// Più alto = vince (pillola e arbitraggio): aspetta > guarda = errore > fatto > attivo > calmo.
    pub fn priorita(self) -> u8 {
        match self {
            Tono::Aspetta => 5,
            Tono::Guarda | Tono::Errore => 4,
            Tono::Fatto => 3,
            Tono::Attivo => 2,
            Tono::Calmo | Tono::Fermo | Tono::Vuoto => 1,
        }
    }

    /// C'è qualcosa da guardare: guarda, errore, aspetta (F6, D10).
    pub fn da_guardare(self) -> bool {
        self.priorita() >= Tono::Guarda.priorita()
    }

    /// La parola breve della capsula della carta (spec §13.5); calmo e vuoto non hanno capsula.
    pub fn parola(self) -> &'static str {
        match self {
            Tono::Aspetta => "Aspetta",
            Tono::Guarda => "Guarda",
            Tono::Attivo => "Al lavoro",
            Tono::Fatto => "Fatto",
            Tono::Errore => "Errore",
            Tono::Fermo => "Fermo",
            Tono::Calmo | Tono::Vuoto => "",
        }
    }

    /// La forma lunga per Narrator (spec §5.3: nella pillola, nella Coda e nei nomi accessibili).
    pub fn per_narrator(self) -> &'static str {
        match self {
            Tono::Aspetta => "ti aspetta",
            Tono::Guarda => "guarda presto",
            Tono::Attivo => "al lavoro",
            Tono::Fatto => "fatto",
            Tono::Errore => "errore",
            Tono::Fermo => "non risponde",
            Tono::Calmo | Tono::Vuoto => "",
        }
    }

    /// La luce che sale dal basso (spec §13.3): solo per al lavoro, guarda e aspetta. La applica
    /// `Tema.luce-tono` in Slint; qui la regola per il test.
    #[cfg(test)]
    pub fn luce(self) -> bool {
        matches!(self, Tono::Attivo | Tono::Guarda | Tono::Aspetta)
    }

    /// Il tono che una voce «In attesa» dà al suo modulo.
    pub fn da_livello(l: Livello) -> Tono {
        match l {
            Livello::Bloccante => Tono::Aspetta,
            Livello::Attenzione => Tono::Guarda,
            Livello::Informazione => Tono::Calmo,
        }
    }
}

/// Chi è un modulo: identificativo fisso, nome (scheda, Narrator), nome breve (etichetta della
/// carta accanto alla capsula), icona (`pannello::icona`) e se ha una pagina sua. Una scheda del
/// dock apre una pagina: un modulo senza (la Musica, spec Focus + Musica §5.2, e la Mail) non ha scheda, ma
/// resta nella Panoramica, nella ricerca e nella pillola.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identita {
    pub id: &'static str,
    pub nome: &'static str,
    pub nome_breve: &'static str,
    pub icona: &'static str,
    pub pagina: bool,
}

pub const AGENTI: Identita = Identita { id: "agenti", nome: "Agenti", nome_breve: "Agenti", icona: "agenti", pagina: true };
pub const CASA: Identita = Identita { id: "casa", nome: "Casa", nome_breve: "Casa", icona: "casa", pagina: true };
pub const PC: Identita = Identita { id: "pc", nome: "PC", nome_breve: "PC", icona: "pc", pagina: true };
pub const COLLEGAMENTI: Identita =
    Identita { id: "collegamenti", nome: "Collegamenti", nome_breve: "Colleg.", icona: "collegamenti", pagina: true };

/// La Musica (G1): solo su Windows (spec Focus + Musica §5.4); altrove il modulo non esiste (la
/// costante c'è solo per i test del registro). Nessuna pagina: niente scheda nel dock.
#[cfg(any(windows, test))]
pub const MUSICA: Identita = Identita { id: "musica", nome: "Musica", nome_breve: "Musica", icona: "musica", pagina: false };

/// Il Focus (G2, D1): su tutti i sistemi, con la sua pagina (la vista «focus», G2.5, C8) e quindi
/// la sua scheda nel dock.
pub const FOCUS: Identita = Identita { id: "focus", nome: "Focus", nome_breve: "Focus", icona: "focus", pagina: true };

/// L'Agenda (H3, D10): solo su Windows, in fondo all'ordine predefinito, così la Panoramica di chi c'è
/// già non si sposta.
#[cfg(any(windows, test))]
pub const AGENDA: Identita = Identita { id: "agenda", nome: "Agenda", nome_breve: "Agenda", icona: "agenda", pagina: true };

/// La Mail (H3, D10): solo su Windows, dopo l'Agenda. Nessuna pagina: niente scheda nel dock.
#[cfg(any(windows, test))]
pub const MAIL: Identita = Identita { id: "mail", nome: "Mail", nome_breve: "Mail", icona: "mail", pagina: false };

/// L'agente disco (I2): solo su Windows, in fondo. Spento finché la persona non lo accende (`modulo::acceso_di_serie`).
#[cfg(any(windows, test))]
pub const DISCO: Identita = Identita { id: "disco", nome: "Disco", nome_breve: "Disco", icona: "disco", pagina: true };

/// I moduli che esistono su questo sistema, nell'ordine predefinito (Agenti → Focus → Musica →
/// Casa…, decisione di Paolo dell'11/12).
pub fn disponibili() -> &'static [&'static Identita] {
    #[cfg(windows)]
    return &[&AGENTI, &FOCUS, &MUSICA, &CASA, &PC, &COLLEGAMENTI, &AGENDA, &MAIL, &DISCO];
    #[cfg(not(windows))]
    return &[&AGENTI, &FOCUS, &CASA, &PC, &COLLEGAMENTI];
}

/// Solo nei test: i quattro moduli di F1, gli stessi su ogni sistema (i test che parlano di
/// Agenti, Casa, PC e Collegamenti e non di Focus e Musica).
#[cfg(test)]
pub fn di_f1() -> [&'static Identita; 4] {
    [&AGENTI, &CASA, &PC, &COLLEGAMENTI]
}

/// Solo nei test: `n` moduli finti «prova1»…«prova12» (nome «Prova 1»…, icona «pc», con pagina).
#[cfg(test)]
pub fn prove(n: usize) -> Vec<&'static Identita> {
    const PROVE: [Identita; 12] = [
        Identita { id: "prova1", nome: "Prova 1", nome_breve: "Prova 1", icona: "pc", pagina: true },
        Identita { id: "prova2", nome: "Prova 2", nome_breve: "Prova 2", icona: "pc", pagina: true },
        Identita { id: "prova3", nome: "Prova 3", nome_breve: "Prova 3", icona: "pc", pagina: true },
        Identita { id: "prova4", nome: "Prova 4", nome_breve: "Prova 4", icona: "pc", pagina: true },
        Identita { id: "prova5", nome: "Prova 5", nome_breve: "Prova 5", icona: "pc", pagina: true },
        Identita { id: "prova6", nome: "Prova 6", nome_breve: "Prova 6", icona: "pc", pagina: true },
        Identita { id: "prova7", nome: "Prova 7", nome_breve: "Prova 7", icona: "pc", pagina: true },
        Identita { id: "prova8", nome: "Prova 8", nome_breve: "Prova 8", icona: "pc", pagina: true },
        Identita { id: "prova9", nome: "Prova 9", nome_breve: "Prova 9", icona: "pc", pagina: true },
        Identita { id: "prova10", nome: "Prova 10", nome_breve: "Prova 10", icona: "pc", pagina: true },
        Identita { id: "prova11", nome: "Prova 11", nome_breve: "Prova 11", icona: "pc", pagina: true },
        Identita { id: "prova12", nome: "Prova 12", nome_breve: "Prova 12", icona: "pc", pagina: true },
    ];
    assert!(n <= PROVE.len(), "i moduli di prova sono al più {}", PROVE.len());
    PROVE.iter().take(n).collect()
}

/// L'azione di una carta (il bottone tondo): `id` lo ritraduce il modulo, `testo` è per Narrator
/// e per il suggerimento. `delicata`: l'azione muove qualcosa che non si deve muovere per sbaglio
/// (garage, cancello, serratura): la carta non ha il bottone tondo ma «tieni premuto 4 s»
/// (`ui/guscio/tieni.slint`), e solo `delicata::Delicata` decide se vale. Oggi nessun modulo vero
/// ne ha una.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Azione {
    pub id: &'static str,
    pub testo: String,
    pub icona: &'static str,
    pub delicata: bool,
}

/// Il titolo della testata di pagina di un modulo (spec §5.10): `fatto` è la frase («2 al lavoro»,
/// «Tutto regolare»), `valore` un valore breve accanto, se serve. Vive nel contratto, accanto al
/// riassunto della carta, così la pagina e la carta parlano dello stesso dato; fuori dal caso
/// del permesso di Agenti i due testi possono dire cose diverse, ed è voluto.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct R1 {
    pub fatto: String,
    pub valore: String,
}

/// Quello che una carta mostra. `sec` è la riga (già accorciata), `sec_intera` la stessa per
/// Narrator; `titolo_intero`: il titolo intero per Narrator se `titolo` è stato accorciato (`None`:
/// Narrator legge `titolo` così com'è), così il nome della carta lo dice una volta sola e mai con
/// l'ellissi (prova automatica della musica, punto 3); `titolo_numerico`: il titolo è un numero (mono 26); `r1`: il titolo della testata
/// della pagina del modulo; `misura`: l'avanzamento da 0 a 1 (la linea in fondo alla carta, G1),
/// `None` se il modulo non ne ha uno (assenza ≠ zero). Niente cronometro: la misura cambia al più
/// ogni pochi secondi e la carta non ha testi che contano il tempo.
#[derive(Debug, Clone, PartialEq)]
pub struct Riassunto {
    pub tono: Tono,
    pub titolo: String,
    pub titolo_intero: Option<String>,
    pub titolo_numerico: bool,
    pub sec: String,
    pub sec_intera: String,
    pub azione: Option<Azione>,
    pub r1: R1,
    pub misura: Option<f32>,
}

impl Riassunto {
    /// Primo avvio o dato assente: «—» col motivo, nessuna azione (assenza ≠ zero). Anche il
    /// titolo della testata è il motivo.
    pub fn primo_avvio(motivo: &str) -> Riassunto {
        Riassunto {
            tono: Tono::Vuoto,
            titolo: "—".into(),
            titolo_intero: None,
            titolo_numerico: false,
            sec: motivo.into(),
            sec_intera: motivo.into(),
            azione: None,
            r1: R1 { fatto: motivo.into(), valore: String::new() },
            misura: None,
        }
    }
}

/// Un testo di un riassunto che non sta nella carta.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FuoriMisura {
    pub modulo: &'static str,
    pub campo: &'static str,
    pub larghezza: f32,
    pub massimo: f32,
}

impl fmt::Display for FuoriMisura {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "modulo {}: {} largo {:.1} px, massimo {:.1} px",
            self.modulo, self.campo, self.larghezza, self.massimo
        )
    }
}

/// Il bottone d'azione toglie spazio al testo della carta solo se si vede: una carta da configurare
/// (tono vuoto, Giro grafico Task 11a, 6A) o ferma (fuori servizio, «Non raggiungibile da 6 min»)
/// lo mostra solo al passaggio o col fuoco, e allora Slint accorcia da sé con l'ellissi; a riposo il
/// testo ha tutto lo spazio.
pub fn azione_sul_testo(tono: Tono, c_e_azione: bool) -> bool {
    c_e_azione && !matches!(tono, Tono::Vuoto | Tono::Fermo)
}

/// Lo spazio di un testo della carta: quello della carta (meno il bottone, se c'è l'azione) meno
/// il margine fra questa misura e la resa di Slint.
fn massimo(con_azione: bool) -> f32 {
    (if con_azione { SPAZIO_CON_AZIONE } else { SPAZIO_PIENO }) - MARGINE
}

/// Il nome dell'utente sotto questa larghezza non si legge più: meglio la riga senza.
const MINIMO_NOME: f32 = 32.0;

/// Una riga della carta accorciata con «…» se non ci sta (rete di sicurezza: i testi fissi delle
/// scale ci stanno già, lo provano i test di ogni modulo).
pub fn riga(testo: &str, con_azione: bool) -> String {
    accorcia(testo, Stile::Riga, massimo(con_azione))
}

/// Una riga col nome dell'utente in mezzo (`{prima}{nome}{dopo}`): il nome si accorcia allo
/// spazio che le altre parti lasciano. `None` se per il nome restano meno di `MINIMO_NOME` px (chi
/// chiama sceglie un'altra riga). La riga intera, per Narrator, la compone chi chiama.
pub fn riga_con_nome(prima: &str, nome: &str, dopo: &str, con_azione: bool) -> Option<String> {
    let massimo = massimo(con_azione);
    let intera = format!("{prima}{nome}{dopo}");
    if larghezza(&intera, Stile::Riga) <= massimo {
        return Some(intera);
    }
    let spazio = massimo - larghezza(prima, Stile::Riga) - larghezza(dopo, Stile::Riga);
    (spazio >= MINIMO_NOME).then(|| format!("{prima}{}{dopo}", accorcia(nome, Stile::Riga, spazio)))
}

/// Il riassunto per la tessera dell'Orologio (giro di correzione 1, I3): lì il bottone d'azione si
/// vede sempre, quindi titolo e riga si misurano **col bottone** (113 px) e, se non ci stanno, si
/// accorciano qui, in Rust, con frasi brevi o con l'ellissi misurata: Slint non taglia nulla in
/// silenzio. Per Narrator resta la riga intera (`sec_intera`) e il nome del bottone.
pub fn per_tessera(mut r: Riassunto) -> Riassunto {
    if r.azione.is_none() {
        return r;
    }
    let spazio = massimo(true);
    match r.sec.as_str() {
        "Collega Claude Code ›" | "Collega la casa ›" => r.sec = "Collega ›".into(),
        "Aggiungi un collegamento ›" => r.sec = "Aggiungi ›".into(),
        _ => {}
    }
    if r.titolo == "Non raggiungibile" {
        r.titolo = Tono::Fermo.parola().into();
    }
    let stile_titolo = if r.titolo_numerico { Stile::TitoloNumerico } else { Stile::Titolo };
    let corto = accorcia(&r.titolo, stile_titolo, spazio);
    if corto != r.titolo {
        // Narrator legge il titolo intero, non quello accorciato per la tessera.
        let intero = std::mem::replace(&mut r.titolo, corto);
        r.titolo_intero.get_or_insert(intero);
    }
    r.sec = accorcia(&r.sec, Stile::Riga, spazio);
    r
}

/// Titolo e riga stanno nello spazio della carta (meno quello del bottone, se c'è l'azione),
/// col margine fra questa misura e la resa di Slint.
pub fn controlla(id: &'static str, r: &Riassunto) -> Result<(), FuoriMisura> {
    let massimo = massimo(azione_sul_testo(r.tono, r.azione.is_some()));
    let stile_titolo = if r.titolo_numerico { Stile::TitoloNumerico } else { Stile::Titolo };
    for (campo, testo, stile) in [("titolo", &r.titolo, stile_titolo), ("sec", &r.sec, Stile::Riga)] {
        let l = larghezza(testo, stile);
        // L'invito di una carta da configurare («Aggiungi un collegamento ›», 158 px) può essere più
        // largo dei 154 della carta: Slint lo accorcia con «…», come nella bozza approvata (6A).
        let tetto = match campo {
            // Solo l'invito (carta da configurare col suo bottone, riga che finisce con « ›»):
            // `primo_avvio` e ogni altra riga restano alla regola normale (giro di correzione 1, I3).
            "sec" if r.tono == Tono::Vuoto && r.azione.is_some() && r.sec.ends_with(" ›") => massimo * 1.25,
            // Il nome del collegamento più usato ha tutto lo spazio a riposo (come nella bozza
            // approvata, «Home Assistant»); col bottone in vista Slint lo accorcia con «…».
            "titolo" if id == "collegamenti" => SPAZIO_PIENO - MARGINE,
            // Lo stesso per le categorie della Mail («Principale 2 · Aggiorn. 2», H3): intere a riposo.
            "sec" if id == "mail" => SPAZIO_PIENO - MARGINE,
            // «Non raggiungibile» (18 px, 151,5) è la frase della carta fuori servizio (Task 11a,
            // voce 4): sta nei 154 della carta, senza il margine di 3 (lo prova un test con Slint).
            "titolo" if r.tono == Tono::Fermo && r.azione.is_some() => SPAZIO_PIENO,
            _ => massimo,
        };
        if l > tetto {
            return Err(FuoriMisura { modulo: id, campo, larghezza: l, massimo: tetto });
        }
    }
    // Il titolo della testata: caratteri e pixel (nello stile del titolo), poi il valore (caratteri).
    let fatto = r.r1.fatto.chars().count();
    let l = larghezza(&r.r1.fatto, Stile::Titolo);
    let spazio = SPAZIO_R1 - MARGINE;
    if fatto > MASSIMO_FATTO || l > spazio {
        let (larghezza, massimo) = if fatto > MASSIMO_FATTO { (fatto as f32, MASSIMO_FATTO as f32) } else { (l, spazio) };
        return Err(FuoriMisura { modulo: id, campo: "r1.fatto", larghezza, massimo });
    }
    let valore = r.r1.valore.chars().count();
    if valore > MASSIMO_VALORE {
        return Err(FuoriMisura { modulo: id, campo: "r1.valore", larghezza: valore as f32, massimo: MASSIMO_VALORE as f32 });
    }
    // L'avanzamento (G1): da 0 a 1, estremi compresi; un NaN non sta in nessun intervallo.
    if let Some(m) = r.misura.filter(|m| !(0.0..=1.0).contains(m)) {
        return Err(FuoriMisura { modulo: id, campo: "misura", larghezza: m, massimo: 1.0 });
    }
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;

    const TONI: [Tono; 8] =
        [Tono::Vuoto, Tono::Calmo, Tono::Attivo, Tono::Guarda, Tono::Aspetta, Tono::Fatto, Tono::Errore, Tono::Fermo];

    #[test]
    fn priorita_della_spec() {
        // Aspetta > Guarda = Errore > Fatto > Attivo > Calmo (spec §5.3).
        assert!(Tono::Aspetta.priorita() > Tono::Guarda.priorita());
        assert_eq!(Tono::Guarda.priorita(), Tono::Errore.priorita());
        assert!(Tono::Errore.priorita() > Tono::Fatto.priorita());
        assert!(Tono::Fatto.priorita() > Tono::Attivo.priorita());
        assert!(Tono::Attivo.priorita() > Tono::Calmo.priorita());
        assert_eq!(Tono::Calmo.priorita(), Tono::Fermo.priorita());
        assert_eq!(Tono::Calmo.priorita(), Tono::Vuoto.priorita());

        let parole: Vec<_> = TONI.iter().map(|t| t.parola()).collect();
        assert_eq!(parole, ["", "", "Al lavoro", "Guarda", "Aspetta", "Fatto", "Errore", "Fermo"]);
        let lunghe: Vec<_> = TONI.iter().map(|t| t.per_narrator()).collect();
        assert_eq!(lunghe, ["", "", "al lavoro", "guarda presto", "ti aspetta", "fatto", "errore", "non risponde"]);
        let con_luce: Vec<_> = TONI.iter().filter(|t| t.luce()).copied().collect();
        assert_eq!(con_luce, [Tono::Attivo, Tono::Guarda, Tono::Aspetta]);

        assert_eq!(Tono::da_livello(Livello::Bloccante), Tono::Aspetta);
        assert_eq!(Tono::da_livello(Livello::Attenzione), Tono::Guarda);
        assert_eq!(Tono::da_livello(Livello::Informazione), Tono::Calmo);
    }

    /// Spec §13.5 (tavola 12A): nome breve maiuscolo + 22 (icona e spazio) + capsula (parola + 16, senza
    /// occhietti) + 6 sta nei
    /// 154 px della carta, per ogni modulo e ogni parola; «Al lavoro» è la più larga.
    #[test]
    fn capsula_e_nome_breve_stanno_nella_carta() {
        let con_parola: Vec<_> = TONI.iter().filter(|t| !t.parola().is_empty()).collect();
        let piu_larga = con_parola
            .iter()
            .max_by(|a, b| larghezza(a.parola(), Stile::Capsula).total_cmp(&larghezza(b.parola(), Stile::Capsula)))
            .expect("toni con parola");
        assert_eq!(piu_larga.parola(), "Al lavoro", "la parola più larga è il tetto della capsula");
        for m in disponibili() {
            for t in &con_parola {
                let totale = larghezza(&m.nome_breve.to_uppercase(), Stile::Etichetta)
                    + 22.0
                    + (larghezza(t.parola(), Stile::Capsula) + misura::MARGINI_CAPSULA)
                    + 6.0;
                assert!(totale <= SPAZIO_PIENO, "{} con «{}»: {totale}", m.id, t.parola());
            }
        }
    }

    #[test]
    fn primo_avvio_e_trattino_col_motivo() {
        let r = Riassunto::primo_avvio("Casa da collegare");
        assert_eq!((r.tono, r.titolo.as_str(), r.sec.as_str()), (Tono::Vuoto, "—", "Casa da collegare"));
        assert_eq!(r.sec_intera, "Casa da collegare");
        assert!(r.azione.is_none() && !r.titolo_numerico);
    }

    /// Un riassunto di prova col solo `r1` voluto.
    fn con_r1(fatto: &str, valore: &str) -> Riassunto {
        Riassunto { r1: R1 { fatto: fatto.into(), valore: valore.into() }, ..Riassunto::primo_avvio("Motivo") }
    }

    /// Ogni `fatto` della scala (coi numeri peggiori) di ogni modulo, dalle funzioni vere.
    fn scala_dei_fatti() -> Vec<String> {
        use crate::attenzione::DatiPermesso;
        use crate::pc_stats::{LetturaBatteria, StatPc, StatoBatteria};
        use crate::ponte::test::{luce, menu};
        use casa_core::config::Collegamento;
        use casa_core::eventi::StatoConnessione as S;
        use claude_hook::evento::{EventoHook, TipoEvento};
        use claude_hook::sessioni::{Sessioni, MASSIMO_SESSIONI};
        use std::time::Instant;

        let mut fatti: Vec<String> = Vec::new();
        // Agenti: scollegata, le sessioni al tetto in ogni stato, i permessi al tetto.
        let sessioni = |tipo| {
            let mut s = Sessioni::new();
            for i in 0..MASSIMO_SESSIONI {
                let e = EventoHook {
                    sessione: format!("s{i}"),
                    tipo,
                    cartella: format!("prog-{i}"),
                    strumento: None,
                    notifica: None,
                    errore: None,
                    riassunto: None,
                };
                s.ricevi(&e, Instant::now());
            }
            s
        };
        let dati = DatiPermesso::default();
        let permessi: Vec<(String, DatiPermesso)> =
            (0..MASSIMO_SESSIONI).map(|i| (crate::claude::id_sessione(&format!("s{i}")), dati.clone())).collect();
        let alla_pari: Vec<(&str, &DatiPermesso)> = permessi.iter().map(|(i, d)| (i.as_str(), d)).collect();
        for tipo in [TipoEvento::UserPromptSubmit, TipoEvento::Stop] {
            for collegato in [true, false] {
                for p in [&alla_pari[..], &alla_pari[..1], &[]] {
                    fatti.push(agenti::riassunto(collegato, &sessioni(tipo), (None, None), p).r1.fatto);
                }
            }
        }
        fatti.push(agenti::riassunto(true, &Sessioni::new(), (None, None), &[]).r1.fatto);
        // Casa: ogni stato, cento luci accese.
        let cento = menu(vec![], vec![(0..100).map(|i| luce(&format!("light.l{i}"), true)).collect()]);
        for s in [S::NonConfigurato, S::InConnessione, S::Connesso, S::Disconnesso, S::TokenNonValido, S::TokenMancante] {
            fatti.push(casa::riassunto(&s, Some(&cento), 100, None).r1.fatto);
            fatti.push(casa::riassunto(&s, None, 0, None).r1.fatto);
        }
        // PC: le misure al massimo e la batteria quasi scarica.
        let stat = |cpu, ram, batteria| StatPc {
            cpu_pct: cpu,
            ram_usata: ram,
            ram_totale: 100,
            disco_usato: 0,
            disco_totale: 0,
            rete_giu_bps: 0,
            rete_su_bps: 0,
            batteria,
            gpu_pct: None,
        };
        let scarica = Some(LetturaBatteria { percentuale: 20.0, stato: StatoBatteria::Scarica });
        for s in [stat(Some(100.0), 100, None), stat(Some(10.0), 100, None), stat(Some(10.0), 10, scarica), stat(None, 0, None)] {
            fatti.push(pc::riassunto(Some(&s)).r1.fatto);
        }
        fatti.push(pc::riassunto(None).r1.fatto);
        // Collegamenti: nessuno, uno, novantanove.
        let col = |i: usize| Collegamento { id: format!("c{i}"), nome: "NAS".into(), ..Default::default() };
        for n in [0, 1, 99] {
            fatti.push(collegamenti::riassunto(&(0..n).map(col).collect::<Vec<_>>()).r1.fatto);
        }
        fatti
    }

    /// Spec §5.10 e §13.7: il `fatto` di `r1` sta in 32 caratteri e nello spazio della testata, il
    /// `valore` in 8; il registro scarta il riassunto che non ci sta; il primo avvio dice il motivo.
    #[test]
    fn r1_nei_limiti_del_registro() {
        use registro::Registro;
        let campo = |r: &Riassunto| controlla("agenti", r).err().map(|e| e.campo);
        // Caratteri: 32 «i» (strette) ci stanno, 33 no.
        assert_eq!(campo(&con_r1(&"i".repeat(32), "")), None);
        assert_eq!(campo(&con_r1(&"i".repeat(33), "")), Some("r1.fatto"));
        // Pixel: 32 «W» sono oltre i 320 px.
        let larghe = "W".repeat(32);
        assert!(larghezza(&larghe, Stile::Titolo) > SPAZIO_R1);
        assert_eq!(campo(&con_r1(&larghe, "")), Some("r1.fatto"));
        // Il valore: 8 caratteri sì, 9 no.
        assert_eq!(campo(&con_r1("Tutto regolare", "12345678")), None);
        assert_eq!(campo(&con_r1("Tutto regolare", "123456789")), Some("r1.valore"));
        // Il registro tiene quello di prima.
        let mut reg = Registro::nuovo(&[]);
        assert_eq!(reg.aggiorna("pc", con_r1("Tutto regolare", "")), Ok(true));
        assert!(matches!(reg.aggiorna("pc", con_r1(&larghe, "")), Err(FuoriMisura { campo: "r1.fatto", .. })));
        assert!(matches!(reg.aggiorna("pc", con_r1("Tutto regolare", "123456789")), Err(FuoriMisura { campo: "r1.valore", .. })));
        // Un `r1` diverso è un riassunto diverso (si riscrive), uguale no.
        assert_eq!(reg.aggiorna("pc", con_r1("Tutto regolare", "")), Ok(false));
        assert_eq!(reg.aggiorna("pc", con_r1("CPU 12 %", "")), Ok(true));
        // Il primo avvio dice il motivo anche nel titolo della testata.
        assert_eq!(Riassunto::primo_avvio("Lettura in corso").r1.fatto, "Lettura in corso");
    }

    /// C20: il `fatto` più largo della scala, nella misura di Slint, sta nello spazio di `r1` (con
    /// il margine fra le due misure), e le due misure vanno d'accordo.
    #[test]
    fn r1_piu_largo_della_scala_in_slint() {
        let fatti = scala_dei_fatti();
        assert!(fatti.iter().all(|f| !f.is_empty()), "ogni gradino ha il suo titolo: {fatti:?}");
        let piu_largo = fatti
            .iter()
            .max_by(|a, b| larghezza(a, Stile::Titolo).total_cmp(&larghezza(b, Stile::Titolo)))
            .expect("la scala non è vuota");
        crate::test_ui::piattaforma_di_prova();
        let misura = crate::MisuraTesto::new().expect("misura creata col backend di prova");
        misura.set_stile(0);
        misura.set_testo(piu_largo.as_str().into());
        let (rust, slint) = (larghezza(piu_largo, Stile::Titolo), misura.get_larghezza());
        assert!(slint <= SPAZIO_R1 + MARGINE, "«{piu_largo}»: Slint {slint}, spazio {SPAZIO_R1}");
        assert!((rust - slint).abs() <= MARGINE, "«{piu_largo}»: Rust {rust}, Slint {slint}");
    }

    /// Tre sessioni di Claude Code che lavorano (la più recente è `c`).
    fn sessioni_di_prova(fra: std::time::Duration) -> claude_hook::sessioni::Sessioni {
        use claude_hook::evento::{EventoHook, TipoEvento};
        use std::time::Instant;
        let mut s = claude_hook::sessioni::Sessioni::new();
        let inizio = Instant::now();
        for (i, (id, tipo)) in [("a", TipoEvento::PreToolUse), ("b", TipoEvento::PreToolUse), ("c", TipoEvento::PreToolUse)].into_iter().enumerate() {
            let e = EventoHook {
                sessione: id.into(),
                tipo,
                cartella: format!("prog-{id}"),
                strumento: (tipo == TipoEvento::PreToolUse).then(|| "Edit".into()),
                notifica: None,
                errore: None,
                riassunto: None,
            };
            s.ricevi(&e, inizio + fra + std::time::Duration::from_millis(i as u64));
        }
        s
    }

    /// Giro grafico, Task 11a (1B): le carte dicono la cosa che conta, a parole. Agenti: «3 al
    /// lavoro» e sotto la sessione più recente col suo strumento; Collegamenti: il nome del più
    /// usato e «il più usato di N», con «Nessuno» + invito se non ce n'è; Casa: la frase intera
    /// «3 luci accese» (o «Luci spente») e la temperatura sotto, se c'è. I testi sono composti in
    /// Rust, con esempi, e stanno nei limiti in pixel della carta.
    #[test]
    fn carte_dicono_la_cosa_che_conta() {
        use crate::ponte::test::{luce, menu, sensore};
        use casa_core::config::Collegamento;
        use casa_core::eventi::StatoConnessione as S;
        // Agenti.
        let s = sessioni_di_prova(std::time::Duration::ZERO);
        let r = agenti::riassunto(true, &s, (None, None), &[]);
        assert_eq!((r.titolo.as_str(), r.sec.as_str()), ("3 al lavoro", "prog-c · Modifica"));
        assert_eq!(controlla("agenti", &r), Ok(()));
        // Anche con i limiti letti: la carta di chi lavora dice la sessione, non il limite.
        let limite = claude_hook::Limite { percentuale: 61.0, azzera_alle: i64::MAX };
        assert_eq!(agenti::riassunto(true, &s, (Some(&limite), None), &[]).sec, "prog-c · Modifica");
        // Collegamenti: il più usato per nome, la riga col numero.
        let col = |id: &str, nome: &str, lanci: u32| Collegamento { id: id.into(), nome: nome.into(), lanci, ..Default::default() };
        let quattro = [col("a", "Proxmox", 2), col("b", "Home Assistant", 9), col("c", "NAS", 1), col("d", "Router", 0)];
        let r = collegamenti::riassunto(&quattro);
        assert_eq!((r.titolo.as_str(), r.sec.as_str(), r.titolo_numerico), ("Home Assistant", "il più usato di 4", false));
        assert_eq!(controlla("collegamenti", &r), Ok(()));
        let r = collegamenti::riassunto(&[]);
        assert_eq!((r.titolo.as_str(), r.sec.as_str()), ("Nessuno", "Aggiungi un collegamento ›"));
        assert_eq!(controlla("collegamenti", &r), Ok(()));
        // Il nome che non sta nella carta si taglia con l'ellissi misurata, non il resto.
        let r = collegamenti::riassunto(&[col("a", "Posta elettronica dell'ufficio amministrativo", 3)]);
        assert!(r.titolo.ends_with('…') && r.titolo.starts_with("Posta"), "{}", r.titolo);
        assert_eq!(controlla("collegamenti", &r), Ok(()));
        // Casa: la frase intera, o «Luci spente»; la temperatura sotto se c'è.
        let con_luci = |n: usize| {
            let mut stanza: Vec<_> = (0..n).map(|i| luce(&format!("light.l{i}"), true)).collect();
            stanza.push(sensore("sensor.t", "21.5", Some("°C")));
            menu(vec![], vec![stanza])
        };
        let m = con_luci(3);
        let r = casa::riassunto(&S::Connesso, Some(&m), 3, None);
        assert_eq!((r.titolo.as_str(), r.sec.as_str()), ("3 luci accese", "21,5° dentro"));
        assert_eq!(controlla("casa", &r), Ok(()));
        let r = casa::riassunto(&S::Connesso, Some(&m), 0, None);
        assert_eq!((r.titolo.as_str(), r.sec.as_str()), ("Luci spente", "21,5° dentro"));
        let senza = menu(vec![], vec![vec![luce("light.l0", true)]]);
        assert_eq!(casa::riassunto(&S::Connesso, Some(&senza), 1, None).sec, "Nessun sensore", "senza temperatura la riga lo dice");
    }

    /// Giro grafico, Task 11a (1B): niente cronometro e nessun ridisegno al secondo. I testi delle
    /// carte non dipendono dall'ora (le stesse sessioni, a un'ora di distanza, dicono lo stesso) e
    /// non contengono conti dei secondi; nessun `Timer` nei file della Panoramica e della carta.
    #[test]
    fn carte_senza_ridisegno_al_secondo() {
        let subito = agenti::riassunto(true, &sessioni_di_prova(std::time::Duration::ZERO), (None, None), &[]);
        let dopo = agenti::riassunto(true, &sessioni_di_prova(std::time::Duration::from_secs(3600)), (None, None), &[]);
        assert_eq!(subito, dopo, "il testo non dipende da quanto dura il lavoro");
        for t in [&subito.titolo, &subito.sec, &subito.sec_intera] {
            let c: Vec<char> = t.chars().collect();
            let cronometro = c.windows(3).any(|w| w[0].is_ascii_digit() && w[1] == ':' && w[2].is_ascii_digit());
            assert!(!cronometro && !t.contains(" s ") && !t.contains("sec") && !t.contains("min"), "«{t}» sembra un cronometro");
        }
        // La Musica (G1, Task 2): l'avanzamento sta nella `misura`, non nel testo. Con lo stesso
        // brano che suona, il riassunto a `t` e a `t + 1 h` ha gli stessi testi (senza `tempo`
        // anche la misura è la stessa) e nessun testo sembra un cronometro.
        {
            use musica::{Brano, Riproduzione, Tempo};
            let t = std::time::Instant::now();
            let ora_e_dopo = std::time::Duration::from_secs(3600);
            let mut brano = Brano {
                titolo: "Bohemian Rhapsody".into(),
                artista: "Queen".into(),
                app_id: "Spotify.exe".into(),
                riproduzione: Riproduzione::Suona,
                dal: t,
                tempo: None,
                copertina: false,
            };
            let a = musica::riassunto(Some(&brano), t);
            assert_eq!(a, musica::riassunto(Some(&brano), t + ora_e_dopo), "il testo non dipende da quanto suona");
            // Con il tempo noto cambia solo la misura, mai un testo.
            brano.tempo = Some(Tempo { posizione: std::time::Duration::ZERO, durata: std::time::Duration::from_secs(7200), letto_alle: t });
            let (b, c) = (musica::riassunto(Some(&brano), t), musica::riassunto(Some(&brano), t + ora_e_dopo));
            assert_ne!(b.misura, c.misura, "l'avanzamento sta nella misura");
            assert_eq!(Riassunto { misura: None, ..b.clone() }, Riassunto { misura: None, ..c.clone() }, "e solo lì");
            // Nessun testo di nessun riassunto della Musica sembra un cronometro; il controllo
            // scatta davvero: un titolo scritto apposta come «3:45» viene riconosciuto.
            let sembra_cronometro = |t: &str| {
                let c: Vec<char> = t.chars().collect();
                c.windows(3).any(|w| w[0].is_ascii_digit() && w[1] == ':' && w[2].is_ascii_digit())
            };
            let mut finto = brano.clone();
            finto.titolo = "3:45".into();
            assert!(sembra_cronometro(&musica::riassunto(Some(&finto), t).titolo), "il controllo deve scattare");
            for r in [&a, &b, &c, &musica::riassunto(None, t)] {
                for testo in [&r.titolo, &r.sec, &r.sec_intera, &r.r1.fatto] {
                    assert!(!sembra_cronometro(testo), "«{testo}» sembra un cronometro");
                }
            }
            let in_pausa = Brano { riproduzione: Riproduzione::Pausa, ..brano.clone() };
            for r in [musica::riassunto(Some(&in_pausa), t), musica::riassunto(Some(&in_pausa), t + ora_e_dopo)] {
                assert!(![&r.titolo, &r.sec, &r.sec_intera].into_iter().any(|x| sembra_cronometro(x)), "{r:?}");
            }
        }
        // Il Focus (G2, Task 1), con una regola propria: la sua carta dice «Lavoro · 50 min» da
        // fermo e «In pausa · 42 min» (minuti che non scorrono), e in corsa l'ora di fine, che è un
        // «n:nn» ma non un cronometro. Il riassunto in corsa è lo stesso a `t` e a `t + 59 s` e,
        // tolta l'ora di fine, nessun testo sembra un cronometro.
        {
            use chrono::NaiveDate;
            use focus::{avvia, ora_di_fine, pausa, predefinite, riassunto, Adesso, Modalita};
            let sembra_cronometro = |t: &str| {
                let c: Vec<char> = t.chars().collect();
                c.windows(3).any(|w| w[0].is_ascii_digit() && w[1] == ':' && w[2].is_ascii_digit())
            };
            fn scarto(_: chrono::NaiveDateTime) -> i32 {
                60
            }
            let locale = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(14, 52, 0).unwrap();
            let t = Adesso { unix_ms: locale.and_utc().timestamp_millis() - 3_600_000, locale, scarto };
            let poi = Adesso { unix_ms: t.unix_ms + 59_000, locale: locale + chrono::TimeDelta::seconds(59), scarto };
            for m in Modalita::TUTTE {
                let regole = predefinite(m);
                let c = avvia(m, regole, t);
                let (a, b) = (riassunto(m, &regole, Some(&c), t), riassunto(m, &regole, Some(&c), poi));
                assert_eq!(a, b, "{m:?}: il testo in corsa non scorre coi secondi");
                let fine = ora_di_fine(&c, t);
                assert!(a.sec.contains(&fine), "{m:?}: «{}» dice l'ora di fine {fine}", a.sec);
                let p = pausa(c, t.unix_ms + 8 * 60_000);
                for r in [&a, &riassunto(m, &regole, None, t), &riassunto(m, &regole, Some(&p), t)] {
                    for testo in [&r.titolo, &r.sec, &r.sec_intera, &r.r1.fatto] {
                        let senza_fine = testo.replace(&fine, "");
                        assert!(!sembra_cronometro(&senza_fine), "{m:?}: «{testo}» sembra un cronometro");
                    }
                }
            }
            // Il controllo scatta davvero: una seconda ora nel testo resta dopo aver tolto la fine.
            assert!(sembra_cronometro(&"fino alle 15:42 · 42:10".replace("15:42", "")), "il controllo deve scattare");
        }
        let radice = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/guscio");
        for file in ["carta.slint", "panoramica.slint"] {
            let testo = std::fs::read_to_string(radice.join(file)).expect("file della Panoramica");
            let codice: String = testo.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
            assert!(!codice.contains("Timer"), "{file}: nessun timer nuovo nelle carte");
        }
    }

    /// Giro grafico, Task 11a (6A): le carte da configurare (tono vuoto) hanno l'invito nella riga
    /// con la freccia (per Narrator senza) e hanno tutto lo spazio a riposo: il bottone si vede
    /// solo al passaggio o col fuoco, quindi il testo non si misura accanto a lui.
    #[test]
    fn carte_da_configurare_invito_in_riga() {
        use casa_core::eventi::StatoConnessione as S;
        let agenti = agenti::riassunto(false, &claude_hook::sessioni::Sessioni::new(), (None, None), &[]);
        let casa = casa::riassunto(&S::NonConfigurato, None, 0, None);
        let col = collegamenti::riassunto(&[]);
        for (r, id, invito) in [
            (&agenti, "agenti", "Collega Claude Code"),
            (&casa, "casa", "Collega la casa"),
            (&col, "collegamenti", "Aggiungi un collegamento"),
        ] {
            assert_eq!(r.tono, Tono::Vuoto, "{id}");
            assert_eq!(r.sec, format!("{invito} ›"), "{id}: l'invito con la freccia");
            assert_eq!(r.sec_intera, invito, "{id}: Narrator senza la freccia");
            assert!(r.azione.is_some(), "{id}: l'azione c'è, si vede al passaggio");
            assert_eq!(controlla(match id { "agenti" => "agenti", "casa" => "casa", _ => "collegamenti" }, r), Ok(()), "{id}");
            // Lo spazio pieno, non quello accanto al bottone: l'invito più lungo sta a riposo.
            assert!(!azione_sul_testo(r.tono, true), "{id}");
        }
        assert_eq!(agenti.titolo, "Non collegato");
        assert_eq!(col.titolo, "Nessuno");
        // Le carte vive no: il bottone, quando si vede, toglie spazio.
        assert!(azione_sul_testo(Tono::Calmo, true) && azione_sul_testo(Tono::Attivo, true) && !azione_sul_testo(Tono::Calmo, false));
    }

    /// Giro grafico, Task 11a (voce 4), rivisto nel giro di correzione 1 (I4): Casa scollegata,
    /// Claude Code da aggiornare e HIRIS non disponibile hanno lo stesso stato «fuori servizio»:
    /// lo stesso `tipo`, costruito da `fuori_servizio::pagina`; Casa e Agenti hanno la frase con
    /// l'età, la riga del motivo o dell'esito, «Riprova» (che dice «Provo…») e le «Impostazioni di …»
    /// grigie; l'età che dice la carta della Panoramica è quella della pagina.
    #[test]
    fn fuori_servizio_uguale_ovunque() {
        use crate::{StatoPaginaUi, TipoStatoPaginaUi as T};
        use casa_core::eventi::StatoConnessione as S;
        use pagina_casa::Riprova;
        use std::time::Duration;
        let min = |n: u64| Some(Duration::from_secs(n * 60 + 12));
        // Casa.
        let errore = S::Errore("timeout".into());
        let casa_p = pagina_casa::stato_completo(&errore, None, min(6), Riprova::Nessuna, Some("127.0.0.1:18181"), "");
        assert_eq!(casa_p.tipo, T::FuoriServizio);
        assert_eq!(casa_p.frase.as_str(), "Casa non raggiungibile da 6 min");
        assert_eq!(casa_p.sotto.as_str(), "nessuna risposta da 127.0.0.1:18181");
        assert_eq!((casa_p.azione_testo.as_str(), casa_p.azione2_testo.as_str()), ("Riprova", "Impostazioni di Casa"));
        let carta = casa::riassunto_con_eta(&errore, None, 0, None, min(6));
        assert_eq!((carta.titolo.as_str(), carta.sec.as_str()), ("Non raggiungibile", "da 6 min"));
        assert_eq!(carta.sec_intera, casa_p.frase.as_str());
        // Claude Code da aggiornare: lo stesso tipo e le stesse parti: età, motivo, «Riprova», «Impostazioni di Claude».
        let aggiorna = |riprova, alle: &str| pagina_agenti::DaAggiornare { da: min(3), riprova, esito_alle: alle.into() };
        let claude = pagina_agenti::stato_con_aggiornamento(true, 0, Some(&aggiorna(Riprova::Nessuna, "")));
        assert_eq!(claude.tipo, T::FuoriServizio);
        assert_eq!(claude.frase.as_str(), "Claude Code da aggiornare da 3 min");
        assert_eq!(claude.sotto.as_str(), crate::claude::MOTIVO_AGGIORNA);
        assert_eq!((claude.azione_id.as_str(), claude.azione_testo.as_str()), (agenti::RIPROVA, "Riprova"));
        assert_eq!((claude.azione2_id.as_str(), claude.azione2_testo.as_str()), (agenti::COLLEGA, "Impostazioni di Claude"));
        let provo = pagina_agenti::stato_con_aggiornamento(true, 0, Some(&aggiorna(Riprova::InCorso, "")));
        assert_eq!((provo.azione_testo.as_str(), provo.azione_occupata), ("Provo…", true));
        let esito = pagina_agenti::stato_con_aggiornamento(true, 0, Some(&aggiorna(Riprova::Fallita, "09:23")));
        assert_eq!(esito.sotto.as_str(), "Ancora da aggiornare · 09:23");
        // Con delle sessioni la pagina resta l'elenco (le si vede lo stesso); scollegato: l'invito di prima.
        assert_eq!(pagina_agenti::stato_con_aggiornamento(true, 2, Some(&aggiorna(Riprova::Nessuna, ""))), StatoPaginaUi { tipo: T::Pieno, ..Default::default() });
        assert_eq!(pagina_agenti::stato_con_aggiornamento(false, 0, Some(&aggiorna(Riprova::Nessuna, ""))).tipo, T::Vuoto);
        // HIRIS non disponibile: lo stato letto dal componente vero, lo stesso tipo.
        crate::test_ui::piattaforma_di_prova();
        let p = crate::Pannello::new().expect("pannello");
        let hiris = slint::ComponentHandle::global::<crate::StatoHiris>(&p).get_stato();
        assert_eq!(hiris.tipo, T::FuoriServizio);
        assert_eq!(hiris.frase.as_str(), "HIRIS non è ancora disponibile");
    }

    /// Giro di correzione 1 (I3): il 125 % vale solo per l'invito col suo bottone (tono vuoto, azione,
    /// riga che finisce con « ›»). Un `primo_avvio` lungo (senza azione) e una riga vuota senza « ›»
    /// restano alla regola normale e vengono scartati.
    #[test]
    fn la_tolleranza_e_solo_dell_invito() {
        // Un motivo più largo dello spazio ma dentro il 125 %: deve essere scartato lo stesso.
        let mut motivo = String::from("Aspetto la prima lettura");
        while larghezza(&motivo, Stile::Riga) <= SPAZIO_PIENO - MARGINE + 4.0 {
            motivo.push_str(" dei");
        }
        let motivo = motivo.as_str();
        assert!(larghezza(motivo, Stile::Riga) < (SPAZIO_PIENO - MARGINE) * 1.25);
        let r = Riassunto::primo_avvio(motivo);
        assert!(matches!(controlla("pc", &r), Err(FuoriMisura { campo: "sec", .. })), "primo_avvio lungo: scartato");
        // Un vuoto con azione ma senza « ›» (non è un invito) segue la regola normale.
        let senza_freccia = Riassunto { sec: motivo.into(), azione: Some(Azione { id: "x", testo: "X".into(), icona: "piu", delicata: false }), ..r.clone() };
        assert!(controlla("pc", &senza_freccia).is_err());
        // L'invito vero passa (158 px su 154).
        let invito = collegamenti::riassunto(&[]);
        assert_eq!(controlla("collegamenti", &invito), Ok(()));
    }

    /// Giro di correzione 1 (I3): nella tessera dell'Orologio il bottone si vede sempre, quindi i
    /// testi si misurano col bottone: dopo `per_tessera` titolo e riga stanno in 113 px, accorciati
    /// in Rust (frasi brevi o ellissi misurata) e la riga intera resta per Narrator. Vale per i
    /// riassunti peggiori delle tre carte con azione.
    #[test]
    fn nella_tessera_i_testi_si_misurano_col_bottone() {
        use casa_core::config::Collegamento;
        use casa_core::eventi::StatoConnessione as S;
        let col = Collegamento { id: "a".into(), nome: "Posta elettronica dell'ufficio".into(), lanci: 3, ..Default::default() };
        let fuori = Some(std::time::Duration::from_secs(6 * 60));
        let casi = [
            agenti::riassunto(false, &claude_hook::sessioni::Sessioni::new(), (None, None), &[]),
            casa::riassunto(&S::NonConfigurato, None, 0, None),
            casa::riassunto_con_eta(&S::Errore("timeout".into()), None, 0, None, fuori),
            collegamenti::riassunto(&[]),
            collegamenti::riassunto(&[col]),
            agenti::riassunto(true, &sessioni_di_prova(std::time::Duration::ZERO), (None, None), &[]),
        ];
        let spazio = massimo(true);
        for r in casi {
            let t = per_tessera(r.clone());
            let stile = if t.titolo_numerico { Stile::TitoloNumerico } else { Stile::Titolo };
            assert!(larghezza(&t.titolo, stile) <= spazio, "titolo «{}» oltre i {spazio} px col bottone", t.titolo);
            assert!(larghezza(&t.sec, Stile::Riga) <= spazio, "riga «{}» oltre i {spazio} px col bottone", t.sec);
            assert_eq!(t.sec_intera, r.sec_intera, "Narrator ha la riga intera");
            assert_eq!(t.azione, r.azione);
        }
        // Le frasi brevi: lo stato resta leggibile, non un «Non raggiu…».
        let t = per_tessera(casa::riassunto_con_eta(&S::Errore("timeout".into()), None, 0, None, fuori));
        assert_eq!((t.titolo.as_str(), t.sec.as_str()), ("Fermo", "da 6 min"));
        assert_eq!(per_tessera(collegamenti::riassunto(&[])).sec, "Aggiungi ›");
        // Senza azione (PC) nulla cambia.
        let pc = Riassunto::primo_avvio("In attesa di dati");
        assert_eq!(per_tessera(pc.clone()), pc);
    }

    /// G1, Task 1: la `misura` sta in 0..=1 (gli estremi compresi) o non c'è; fuori (o non un
    /// numero) il registro scarta il riassunto, come un testo che non sta nella carta.
    #[test]
    fn misura_fuori_intervallo_rifiutata() {
        let con = |m: Option<f32>| Riassunto { misura: m, ..Riassunto::primo_avvio("Motivo") };
        for m in [None, Some(0.0), Some(0.5), Some(1.0)] {
            assert_eq!(controlla("pc", &con(m)), Ok(()), "{m:?}");
        }
        for m in [1.2, -0.1, f32::NAN, f32::INFINITY] {
            assert!(matches!(controlla("pc", &con(Some(m))), Err(FuoriMisura { campo: "misura", .. })), "{m}");
        }
        let mut reg = registro::Registro::con_moduli(&[], &di_f1());
        assert!(reg.aggiorna("pc", con(Some(1.2))).is_err());
        assert_eq!(reg.in_attesa_di_dati(), 4, "resta il riassunto di prima");
    }

    #[test]
    fn fuori_misura_si_legge_coi_campi() {
        let f = FuoriMisura { modulo: "casa", campo: "sec", larghezza: 120.5, massimo: 113.0 };
        assert_eq!(f.to_string(), "modulo casa: sec largo 120.5 px, massimo 113.0 px");
    }
}
