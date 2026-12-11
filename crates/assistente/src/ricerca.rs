//! La ricerca dell'isola come funzione pura (ridisegno F5, Task 1): un indice di voci e risposte,
//! costruito all'apertura del velo e buttato alla chiusura, e `cerca` che dal testo scritto dà i
//! risultati nell'ordine della spec §5.7: moduli, oggetti, risposte, poi sempre «Chiedi a HIRIS».
//! Nessun timer, nessuna lettura: i dati arrivano già pronti dal ponte (`ponte::con_ricerca`).

/// Al più tanti risultati (moduli, oggetti e risposte insieme); la riga HIRIS non conta (D2).
pub const MASSIMO_RISULTATI: usize = 8;

/// Il valore della riga «Chiedi a HIRIS» finché HIRIS non è disponibile.
pub const VALORE_HIRIS: &str = "presto";

/// Dove porta una riga. Dalla ricerca nessun comando diretto (D1): solo il collegamento si lancia.
#[derive(Debug, Clone, PartialEq)]
pub enum Destinazione {
    /// Apre la pagina del modulo.
    Modulo(&'static str),
    /// Casa: apre la pagina col dispositivo scelto (`filtro` è l'`area_id` o `FILTRO_ALTRO`).
    Dispositivo { filtro: String, entity_id: String },
    /// Si lancia, come la sua card.
    Collegamento(String),
    /// L'id della sessione di Claude, scelta nella pagina Agenti.
    Sessione(String),
    /// L'impianto Conversazione, inerte («HIRIS non è ancora disponibile»).
    Hiris,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Genere {
    Modulo,
    Oggetto,
    Risposta,
    Hiris,
}

/// Una riga dei risultati.
#[derive(Debug, Clone, PartialEq)]
pub struct Voce {
    /// Stabile per tutta la vita dell'indice: la scelta la segue per id, non per posto.
    pub id: String,
    pub genere: Genere,
    pub modulo: &'static str,
    pub titolo: String,
    /// La stanza o il nome del modulo: parte del testo che si cerca.
    pub sotto: String,
    /// Il valore a destra della riga («Accesa», «21,5°», «al lavoro», «presto»): solo lettura, non
    /// si cerca.
    pub valore: String,
    /// Il valore dice «al lavoro»: nel suo colore di stato; sennò è neutro.
    pub lavora: bool,
    /// Parole in più con cui si trova la voce (sinonimi), oltre a titolo e `sotto`.
    pub parole: Vec<String>,
    pub destinazione: Destinazione,
}

/// Una risposta pronta di un modulo: compare solo se la ricerca contiene una delle sue `parole`.
#[derive(Debug, Clone, PartialEq)]
pub struct Risposta {
    pub modulo: &'static str,
    pub parole: &'static [&'static str],
    pub testo: String,
}

/// L'indice: moduli e oggetti nell'ordine dato, poi le risposte. I testi si normalizzano una volta
/// sola, alla costruzione.
#[derive(Debug, Default)]
pub struct Indice {
    voci: Vec<Voce>,
    /// Le parole normalizzate di ogni voce (stessa posizione di `voci`).
    parole: Vec<Vec<String>>,
}

/// Minuscole e senza accenti («Città» → «citta»); senza dipendenze, con la tabella delle lettere
/// accentate italiane e comuni.
pub fn normalizza(s: &str) -> String {
    let mut fuori = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' | 'ā' => fuori.push('a'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' => fuori.push('e'),
            'ì' | 'í' | 'î' | 'ï' | 'ī' => fuori.push('i'),
            'ò' | 'ó' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' => fuori.push('o'),
            'ù' | 'ú' | 'û' | 'ü' | 'ū' => fuori.push('u'),
            'ç' => fuori.push('c'),
            'ñ' => fuori.push('n'),
            'ý' | 'ÿ' => fuori.push('y'),
            'ß' => fuori.push_str("ss"),
            _ => fuori.push(c),
        }
    }
    fuori
}

/// Le parole di un testo già normalizzato: sequenze di lettere e cifre.
fn parole_di(normalizzato: &str) -> impl Iterator<Item = &str> {
    normalizzato.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty())
}

impl Indice {
    /// `voci`: moduli e oggetti nell'ordine dei moduli. Le `risposte` diventano voci di genere
    /// `Risposta` (titolo = testo, sotto = nome del modulo), trovate solo dalle loro parole.
    pub fn new(voci: Vec<Voce>, risposte: Vec<Risposta>) -> Self {
        let mut parole: Vec<Vec<String>> = voci
            .iter()
            .map(|v| {
                let tutto = [v.titolo.as_str(), v.sotto.as_str()].into_iter().chain(v.parole.iter().map(String::as_str));
                parole_di(&normalizza(&tutto.collect::<Vec<_>>().join(" "))).map(str::to_owned).collect()
            })
            .collect();
        let mut voci = voci;
        for (i, r) in risposte.into_iter().enumerate() {
            parole.push(r.parole.iter().map(|p| normalizza(p)).collect());
            voci.push(Voce {
                id: format!("risposta:{}:{i}", r.modulo),
                genere: Genere::Risposta,
                modulo: r.modulo,
                titolo: r.testo,
                sotto: crate::moduli::disponibili().iter().find(|m| m.id == r.modulo).map_or_else(String::new, |m| m.nome.to_owned()),
                valore: String::new(),
                lavora: false,
                parole: r.parole.iter().map(|p| (*p).to_owned()).collect(),
                destinazione: Destinazione::Modulo(r.modulo),
            });
        }
        Self { voci, parole }
    }

    /// I risultati per il testo scritto: moduli, oggetti, risposte (al più `MASSIMO_RISULTATI`,
    /// a parità di genere nell'ordine d'inserimento), poi sempre «Chiedi a HIRIS». Testo vuoto: i
    /// soli moduli, nessuna riga HIRIS.
    pub fn cerca(&self, testo: &str) -> Vec<Voce> {
        let visibile = testo.trim();
        if visibile.is_empty() {
            return self.voci.iter().filter(|v| v.genere == Genere::Modulo).cloned().collect();
        }
        let chiave = normalizza(visibile);
        let cercate: Vec<&str> = parole_di(&chiave).collect();
        // Sola punteggiatura: nessuna parola da cercare (`all` su vuoto è vero e darebbe i primi otto).
        if cercate.is_empty() {
            return Vec::new();
        }
        let corrisponde = |i: usize, c: &&str| self.parole[i].iter().any(|p| p.starts_with(c));
        // Moduli e oggetti: tutte le parole scritte; le risposte: ne basta una («se la ricerca ne
        // contiene una», Paolo).
        let trovata = |i: usize| match self.voci[i].genere {
            Genere::Risposta => cercate.iter().any(|c| corrisponde(i, c)),
            _ => cercate.iter().all(|c| corrisponde(i, c)),
        };
        let mut risultati: Vec<Voce> = [Genere::Modulo, Genere::Oggetto, Genere::Risposta]
            .into_iter()
            .flat_map(|g| (0..self.voci.len()).filter(move |&i| self.voci[i].genere == g))
            .filter(|&i| trovata(i))
            .take(MASSIMO_RISULTATI)
            .map(|i| self.voci[i].clone())
            .collect();
        risultati.push(Voce {
            id: "hiris".into(),
            genere: Genere::Hiris,
            modulo: "hiris",
            titolo: format!("Chiedi a HIRIS: «{visibile}»"),
            sotto: String::new(),
            // Finché HIRIS non c'è: la riga lo dice (tavola 7B, «Chiedi a HIRIS · presto»).
            valore: VALORE_HIRIS.into(),
            lavora: false,
            parole: vec![],
            destinazione: Destinazione::Hiris,
        });
        risultati
    }
}

/// Dove sta la scelta dopo che i risultati sono cambiati: sulla stessa voce (per id), altrimenti
/// sul risultato più vicino al posto di prima (`posto`), mai sulla riga HIRIS se c'è altro.
pub fn scelta_dopo(prima: Option<&str>, posto: usize, risultati: &[Voce]) -> usize {
    let Some(id) = prima else { return 0 };
    if let Some(i) = risultati.iter().position(|v| v.id == id) {
        return i;
    }
    let vere = risultati.iter().filter(|v| v.genere != Genere::Hiris).count();
    posto.min(vere.saturating_sub(1))
}

#[cfg(test)]
mod test {
    use super::*;

    fn voce(id: &str, genere: Genere, modulo: &'static str, titolo: &str, sotto: &str) -> Voce {
        Voce {
            id: id.into(),
            genere,
            modulo,
            titolo: titolo.into(),
            sotto: sotto.into(),
            valore: String::new(),
            lavora: false,
            parole: vec![],
            destinazione: Destinazione::Modulo(modulo),
        }
    }

    fn modulo(id: &'static str, titolo: &str) -> Voce {
        voce(id, Genere::Modulo, id, titolo, "")
    }

    fn oggetto(id: &str, titolo: &str, sotto: &str) -> Voce {
        voce(id, Genere::Oggetto, "casa", titolo, sotto)
    }

    fn moduli() -> Vec<Voce> {
        vec![modulo("agenti", "Agenti"), modulo("casa", "Casa"), modulo("pc", "PC"), modulo("collegamenti", "Collegamenti")]
    }

    fn generi(r: &[Voce]) -> Vec<Genere> {
        r.iter().map(|v| v.genere).collect()
    }

    fn titoli(r: &[Voce]) -> Vec<&str> {
        r.iter().map(|v| v.titolo.as_str()).collect()
    }

    fn risposta(modulo: &'static str, parole: &'static [&'static str], testo: &str) -> Risposta {
        Risposta { modulo, parole, testo: testo.into() }
    }

    #[test]
    fn testo_vuoto_solo_moduli() {
        let mut voci = moduli();
        voci.extend((0..10).map(|i| oggetto(&format!("o{i}"), &format!("Oggetto {i}"), "Sala")));
        let indice = Indice::new(voci, vec![risposta("pc", &["batteria"], "Batteria 80 %")]);
        let r = indice.cerca("");
        assert_eq!(titoli(&r), ["Agenti", "Casa", "PC", "Collegamenti"], "i moduli nell'ordine dei moduli");
        assert!(r.iter().all(|v| v.genere == Genere::Modulo), "nessuna riga HIRIS: {r:?}");
        assert_eq!(indice.cerca("   ").len(), 4, "gli spazi non sono un testo");
    }

    /// m3 della revisione finale di F5: un testo di sola punteggiatura non è vuoto ma non ha parole da
    /// cercare: nessun risultato (non i primi otto a caso).
    #[test]
    fn solo_punteggiatura_nessun_risultato() {
        let mut voci = moduli();
        voci.extend((0..10).map(|i| oggetto(&format!("o{i}"), &format!("Oggetto {i}"), "Sala")));
        let indice = Indice::new(voci, vec![risposta("pc", &["batteria"], "Batteria 80 %")]);
        for testo in ["-", "...", " - ' ", "«»"] {
            assert!(indice.cerca(testo).is_empty(), "{testo:?}: nessun risultato, non otto a caso");
        }
        assert!(!indice.cerca("oggetto").is_empty(), "una parola vera cerca come prima");
    }

    #[test]
    fn ordine_moduli_oggetti_risposte() {
        let mut voci = moduli();
        voci.push(oggetto("l1", "Casa sull'albero", "Giardino"));
        let indice = Indice::new(voci, vec![risposta("casa", &["casa", "luci"], "3 luci accese")]);
        let r = indice.cerca("casa");
        assert_eq!(generi(&r), [Genere::Modulo, Genere::Oggetto, Genere::Risposta, Genere::Hiris]);
        assert_eq!(r[0].id, "casa");
        assert_eq!(r[2].titolo, "3 luci accese");
        assert_eq!(r[2].destinazione, Destinazione::Modulo("casa"), "Invio sulla risposta apre il modulo");
    }

    #[test]
    fn senza_accenti_ne_maiuscole() {
        let voci = vec![
            oggetto("a", "Città", "Studio"),
            oggetto("b", "Luce cucina", "Cucina"),
            oggetto("c", "Lampada", "Soggiorno"),
        ];
        let indice = Indice::new(voci, vec![]);
        assert_eq!(titoli(&indice.cerca("citta"))[0], "Città");
        assert_eq!(titoli(&indice.cerca("CITTÀ"))[0], "Città");
        assert_eq!(titoli(&indice.cerca("CUCINA"))[0], "Luce cucina");
        // Ogni parola del testo è l'inizio di una parola del titolo o della stanza.
        assert_eq!(titoli(&indice.cerca("luce cu"))[0], "Luce cucina");
        assert_eq!(indice.cerca("uce").len(), 1, "«uce» non è l'inizio di nessuna parola: solo HIRIS");
        assert_eq!(indice.cerca("luce zz").len(), 1, "una parola che non c'è esclude la voce");
        // La stanza conta.
        assert_eq!(titoli(&indice.cerca("soggiorno"))[0], "Lampada");
        assert_eq!(normalizza("Àèéìòùç ÀÈÉÌÒÙÇ Ünï"), "aeeiouc aeeiouc uni");
    }

    #[test]
    fn al_piu_otto_piu_hiris() {
        let mut voci = moduli();
        voci.extend((1..=40).map(|i| oggetto(&format!("l{i}"), &format!("Luce {i}"), "Sala")));
        let indice = Indice::new(voci, vec![]);
        let r = indice.cerca("luce");
        assert_eq!(r.len(), MASSIMO_RISULTATI + 1);
        assert_eq!(generi(&r[..8]), [Genere::Oggetto; 8]);
        let hiris = r.last().unwrap();
        assert_eq!(hiris.genere, Genere::Hiris);
        assert_eq!(hiris.titolo, "Chiedi a HIRIS: «luce»");
        assert_eq!(hiris.destinazione, Destinazione::Hiris);
        assert_eq!(hiris.valore, "presto", "finché HIRIS non c'è la riga lo dice");
        assert_eq!(r[0].titolo, "Luce 1", "l'ordine è quello d'inserimento");
        // Senza risultati la riga HIRIS c'è lo stesso, da sola.
        assert_eq!(generi(&indice.cerca("qqq")), [Genere::Hiris]);
    }

    #[test]
    fn risposta_solo_con_la_parola() {
        let indice = Indice::new(moduli(), vec![risposta("pc", &["batteria"], "Batteria 80 %")]);
        assert!(indice.cerca("batt").iter().any(|v| v.genere == Genere::Risposta && v.titolo == "Batteria 80 %"));
        assert!(!indice.cerca("disco").iter().any(|v| v.genere == Genere::Risposta));
        assert!(!indice.cerca("").iter().any(|v| v.genere == Genere::Risposta));
    }

    /// Per le risposte basta UNA parola scritta che sia una parola chiave («se la ricerca ne
    /// contiene una»); moduli e oggetti vogliono tutte le parole.
    #[test]
    fn risposta_con_una_sola_parola_chiave_fra_molte() {
        let indice = Indice::new(
            moduli(),
            vec![risposta("casa", &["luci", "luce"], "3 luci accese"), risposta("pc", &["batteria"], "Batteria 80 %")],
        );
        let r = |t: &str| indice.cerca(t).into_iter().filter(|v| v.genere == Genere::Risposta).map(|v| v.titolo).collect::<Vec<_>>();
        assert_eq!(r("luci accese"), ["3 luci accese"]);
        assert_eq!(r("batteria pc"), ["Batteria 80 %"]);
        assert_eq!(r("accese"), Vec::<String>::new(), "nessuna parola chiave");
        assert_eq!(r("luci batteria").len(), 2, "una parola per risposta");
        // Un modulo con due parole che non corrispondono tutte resta escluso.
        assert!(!indice.cerca("pc zzz").iter().any(|v| v.genere == Genere::Modulo));
    }

    #[test]
    fn due_risposte_dello_stesso_modulo_entrano_tutte_e_due() {
        let r = Indice::new(
            moduli(),
            vec![risposta("pc", &["cpu", "pc"], "CPU 12 %"), risposta("pc", &["memoria", "pc"], "Memoria 62 %")],
        )
        .cerca("pc");
        assert_eq!(generi(&r), [Genere::Modulo, Genere::Risposta, Genere::Risposta, Genere::Hiris]);
        assert_eq!(titoli(&r)[1..3], ["CPU 12 %", "Memoria 62 %"]);
    }

    #[test]
    fn scelta_segue_l_id_non_l_indice() {
        let (a, b, c) = (modulo("a", "A"), modulo("b", "B"), modulo("c", "C"));
        let hiris = voce("hiris", Genere::Hiris, "hiris", "Chiedi a HIRIS: «x»", "");
        assert_eq!(scelta_dopo(Some("b"), 1, &[a.clone(), b.clone(), c.clone()]), 1);
        // B sparisce: la scelta passa al più vicino, cioè C (che prende il suo posto).
        assert_eq!(scelta_dopo(Some("b"), 1, &[a.clone(), c.clone()]), 1);
        // B si sposta: la scelta lo segue.
        assert_eq!(scelta_dopo(Some("b"), 1, &[c.clone(), b.clone()]), 1);
        assert_eq!(scelta_dopo(Some("b"), 0, &[c.clone(), b.clone()]), 1, "per id, non per posto");
        // B era l'ultimo e sparisce: l'ultimo che resta, non la riga HIRIS.
        assert_eq!(scelta_dopo(Some("c"), 2, &[a.clone(), b.clone(), hiris.clone()]), 1);
        // Nessun risultato tranne HIRIS: la riga HIRIS.
        assert_eq!(scelta_dopo(Some("b"), 1, std::slice::from_ref(&hiris)), 0);
        assert_eq!(scelta_dopo(Some("b"), 1, &[]), 0);
        // Nessuna scelta di prima: la prima riga.
        assert_eq!(scelta_dopo(None, 0, &[a, b, c]), 0);
    }
}
