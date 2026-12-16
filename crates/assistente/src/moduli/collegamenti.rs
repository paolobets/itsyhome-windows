//! Il riassunto dei Collegamenti: quanti sono e quello che l'utente apre di più.

use super::misura::{accorcia, Stile, MARGINE, SPAZIO_PIENO};
use super::{Azione, Riassunto, Tono, R1};
use casa_core::config::Collegamento;

/// «Apri {nome}»: il collegamento più usato, come un clic sulla sua card.
pub const APRI: &str = "collegamenti.apri";
/// «Aggiungi»: le Impostazioni sulla scheda Collegamenti.
pub const AGGIUNGI: &str = "collegamenti.aggiungi";

/// Il collegamento più usato: più lanci; a parità il più recente; con tutti a zero il primo
/// nell'ordine scelto dall'utente.
pub fn piu_usato(c: &[Collegamento]) -> Option<&Collegamento> {
    // `max_by_key` tiene l'ultimo dei pari: a parità completa si vuole il primo, quindi si scorre
    // tenendo il candidato solo se il nuovo è strettamente meglio.
    c.iter().reduce(|migliore, x| if (x.lanci, x.ultimo_lancio) > (migliore.lanci, migliore.ultimo_lancio) { x } else { migliore })
}

/// La carta dei Collegamenti (Giro grafico, Task 11a, 1B): il valore è il nome del collegamento più
/// usato, quello che apre il pulsante, e la riga dice «il più usato di N» (con uno solo, «unico
/// collegamento»). Il nome ha tutto lo spazio a riposo (il bottone si vede solo al passaggio) e se
/// non ci sta si taglia con l'ellissi misurata, non il resto; per Narrator resta intero nell'azione («Apri {nome}»). Nessun conteggio è mai «0»:
/// senza collegamenti la carta è da configurare («Nessuno», tenue) e invita ad aggiungerne uno.
pub fn riassunto(c: &[Collegamento]) -> Riassunto {
    let Some(primo) = piu_usato(c) else {
        return Riassunto {
            tono: Tono::Vuoto,
            titolo: "Nessuno".into(),
            titolo_intero: None,
            titolo_numerico: false,
            sec: "Aggiungi un collegamento ›".into(),
            sec_intera: "Aggiungi un collegamento".into(),
            azione: Some(Azione { id: AGGIUNGI, testo: "Aggiungi".into(), icona: "piu", delicata: false }),
            r1: R1 { fatto: "Nessun collegamento".into(), valore: String::new() },
            misura: None,
        };
    };
    let riga = if c.len() == 1 { "unico collegamento".to_owned() } else { format!("il più usato di {}", c.len()) };
    let titolo = accorcia(&primo.nome, Stile::Titolo, SPAZIO_PIENO - MARGINE);
    // Se il nome è stato accorciato Narrator lo legge intero, non l'ellissi.
    let titolo_intero = (titolo != primo.nome).then(|| primo.nome.clone());
    Riassunto {
        tono: Tono::Calmo,
        titolo,
        titolo_intero,
        titolo_numerico: false,
        sec: riga.clone(),
        sec_intera: riga,
        azione: Some(Azione { id: APRI, testo: format!("Apri {}", primo.nome), icona: "collegamenti", delicata: false }),
        r1: R1 { fatto: if c.len() == 1 { "1 collegamento".into() } else { format!("{} collegamenti", c.len()) }, valore: String::new() },
        misura: None,
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use casa_core::config::Extra;
    use crate::moduli::controlla;
    use crate::moduli::misura::{larghezza, Stile, MARGINE, SPAZIO_PIENO, SPAZIO_R1};

    fn col(id: &str, nome: &str, lanci: u32, ultimo: i64) -> Collegamento {
        Collegamento { id: id.into(), nome: nome.into(), url: format!("https://{id}.esempio.lan"), lanci, ultimo_lancio: ultimo, extra: Extra::new() }
    }

    fn id_piu_usato(c: &[Collegamento]) -> Option<&str> {
        piu_usato(c).map(|c| c.id.as_str())
    }

    #[test]
    fn piu_usato_e_parita_al_piu_recente() {
        // Parità di lanci: il più recente.
        assert_eq!(id_piu_usato(&[col("a", "A", 3, 10), col("b", "B", 3, 20)]), Some("b"));
        assert_eq!(id_piu_usato(&[col("a", "A", 3, 20), col("b", "B", 3, 10)]), Some("a"));
        // Più lanci batte l'ora: (5, t=1) contro (3, t=99).
        assert_eq!(id_piu_usato(&[col("a", "A", 3, 99), col("b", "B", 5, 1)]), Some("b"));
        // Tutti a zero (file di prima): il primo dell'ordine dell'utente.
        assert_eq!(id_piu_usato(&[col("a", "A", 0, 0), col("b", "B", 0, 0), col("c", "C", 0, 0)]), Some("a"));
        // Parità completa: il primo.
        assert_eq!(id_piu_usato(&[col("a", "A", 2, 7), col("b", "B", 2, 7)]), Some("a"));
        assert_eq!(id_piu_usato(&[]), None);
    }

    /// Task 11a, 1B: il valore è il nome del più usato, la riga «il più usato di N».
    #[test]
    fn scala_per_nome() {
        let r = riassunto(&[col("nas", "NAS", 0, 0)]);
        assert_eq!((r.tono, r.titolo.as_str(), r.sec.as_str()), (Tono::Calmo, "NAS", "unico collegamento"));
        assert!(!r.titolo_numerico);
        let a = r.azione.expect("azione");
        assert_eq!((a.id, a.testo.as_str()), (APRI, "Apri NAS"));
        let r = riassunto(&[col("a", "A", 1, 5), col("b", "Proxmox", 4, 9), col("c", "C", 2, 1)]);
        assert_eq!((r.titolo.as_str(), r.sec.as_str()), ("Proxmox", "il più usato di 3"));
        assert_eq!(r.sec_intera, "il più usato di 3");
        assert_eq!(r.azione.map(|a| a.testo), Some("Apri Proxmox".to_owned()));
    }

    /// Il titolo della testata (`r1.fatto`): nessuno, uno, tanti; il valore non c'è.
    #[test]
    fn scala_per_stato() {
        let fatto = |c: &[Collegamento]| riassunto(c).r1;
        assert_eq!(fatto(&[]), R1 { fatto: "Nessun collegamento".into(), valore: String::new() });
        assert_eq!(fatto(&[col("a", "NAS", 0, 0)]).fatto, "1 collegamento");
        assert_eq!(fatto(&[col("a", "NAS", 0, 0), col("b", "Proxmox", 4, 9)]).fatto, "2 collegamenti");
        let molti: Vec<Collegamento> = (0..100).map(|i| col(&format!("c{i}"), "NAS", 0, 0)).collect();
        assert_eq!(fatto(&molti).fatto, "100 collegamenti");
    }

    #[test]
    fn ogni_gradino_sta_nei_limiti() {
        let molti: Vec<Collegamento> = (0..100).map(|i| col(&format!("c{i}"), "NAS", 0, 0)).collect();
        for c in [
            vec![col("a", "NAS", 0, 0)],
            vec![col("a", "W", 0, 0); 10],
            vec![col("a", "WWWWWWWWWW", 3, 1); 99],
            molti,
        ] {
            let r = riassunto(&c);
            assert_eq!(controlla("collegamenti", &r), Ok(()), "{r:?}");
            // Il titolo della testata c'è sempre, e `controlla` lo misura (caratteri e pixel).
            assert!(!r.r1.fatto.is_empty(), "{r:?}");
            assert!(larghezza(&r.r1.fatto, Stile::Titolo) <= SPAZIO_R1 - MARGINE, "{r:?}");
        }
        assert_eq!(controlla("collegamenti", &riassunto(&[])), Ok(()));
        // Il nome più lungo non entra nel titolo della testata: nome da 40 «W», titolo uguale.
        let lungo = riassunto(&[col("a", &"W".repeat(40), 4, 1)]);
        assert_eq!(lungo.r1.fatto, "1 collegamento");
        assert_eq!(controlla("collegamenti", &lungo), Ok(()));
    }

    /// Senza collegamenti il titolo della testata dice la cosa a parole: mai «0».
    #[test]
    fn assenza_non_e_zero() {
        let r = riassunto(&[]);
        assert!(!r.r1.fatto.contains('0') && !r.r1.valore.contains('0'), "{r:?}");
        assert!(!r.r1.fatto.is_empty(), "mai un vuoto");
        assert_eq!(r.r1.fatto, "Nessun collegamento");
    }

    /// Un nome di 40 «W»: nel valore della carta ellissi (misurata, il numero non c'è più), intero
    /// nel bottone; il registro non scarta il riassunto.
    #[test]
    fn piu_usato_con_nome_lunghissimo() {
        let nome = "W".repeat(40);
        let r = riassunto(&[col("a", &nome, 4, 1), col("b", "Altro", 1, 1)]);
        assert_eq!(controlla("collegamenti", &r), Ok(()), "{r:?}");
        assert!(r.titolo.ends_with('…') && r.titolo.starts_with('W'), "ellissi nel valore: {}", r.titolo);
        assert!(larghezza(&r.titolo, Stile::Titolo) <= SPAZIO_PIENO - MARGINE, "{}", r.titolo);
        assert_eq!(r.sec, "il più usato di 2");
        assert_eq!(r.sec_intera, "il più usato di 2");
        assert_eq!(r.titolo_intero.as_deref(), Some(nome.as_str()), "Narrator legge il nome intero");
        assert_eq!(r.azione.map(|a| a.testo), Some(format!("Apri {nome}")), "intero nel bottone, per Narrator");
        // Il registro accetta il riassunto.
        let mut reg = crate::moduli::registro::Registro::nuovo(&[]);
        assert_eq!(reg.aggiorna("collegamenti", riassunto(&[col("a", &nome, 4, 1)])), Ok(true));
    }

    /// Prova automatica della musica, punto 3 (contratto comune delle carte): Narrator legge il nome
    /// tagliato una volta sola e intero, mai prima con l'ellissi e poi intero; prima dell'azione il
    /// nome compare una volta.
    #[test]
    fn narrator_legge_il_nome_una_volta() {
        use crate::moduli::registro::Registro;
        let nome = "W".repeat(40);
        let mut reg = Registro::con_moduli(&[], &crate::moduli::di_f1());
        reg.aggiorna("collegamenti", riassunto(&[col("a", &nome, 4, 1), col("b", "Altro", 1, 1)])).unwrap();
        let n = reg.nome_narrator(3);
        let (prima, azione) = n.split_once(", azione: ").expect("l'azione");
        assert_eq!(prima, format!("Collegamenti, {nome}, il più usato di 2, modulo 4 di 4"));
        assert_eq!(azione, format!("Apri {nome}"));
    }

    /// Lo stesso nella tessera dell'Orologio, dove `per_tessera` accorcia il titolo col bottone in
    /// vista: Narrator legge il nome intero, non quello tagliato per la tessera.
    #[test]
    fn narrator_nella_tessera_legge_il_nome_intero() {
        use crate::moduli::{per_tessera, registro::Registro};
        let nome = "Home Assistant";
        let r = riassunto(&[col("a", nome, 4, 1), col("b", "Altro", 1, 1)]);
        assert_eq!(r.titolo, nome, "nella carta della Griglia ci sta");
        let t = per_tessera(r);
        assert!(t.titolo.ends_with('…'), "nella tessera no: {}", t.titolo);
        let mut reg = Registro::con_moduli(&[], &crate::moduli::di_f1());
        reg.aggiorna("collegamenti", t).unwrap();
        let n = reg.nome_narrator(3);
        assert!(n.starts_with(&format!("Collegamenti, {nome}, il più usato di 2, ")), "{n}");
        assert!(!n.contains('…'), "{n}");
    }

    /// Senza collegamenti: carta vuota con il motivo e «Aggiungi», mai «0».
    #[test]
    fn nessun_collegamento() {
        let r = riassunto(&[]);
        assert_eq!(controlla("collegamenti", &r), Ok(()));
        assert_eq!((r.tono, r.titolo.as_str(), r.sec.as_str()), (Tono::Vuoto, "Nessuno", "Aggiungi un collegamento ›"));
        assert_eq!(r.sec_intera, "Aggiungi un collegamento", "Narrator senza la freccia");
        assert!(!r.titolo.contains('0') && !r.sec.contains('0'), "{r:?}");
        let a = r.azione.expect("azione");
        assert_eq!((a.id, a.testo.as_str()), (AGGIUNGI, "Aggiungi"));
    }
 
    /// A11 (scelta di Paolo, 10A): «collegamenti» ovunque; il nome breve della scheda è lo stesso
    /// nome accorciato («COLLEG.»), mai un'altra parola; «link» non compare da nessuna parte.
    #[test]
    fn collegamenti_un_nome_solo() {
        use crate::moduli::{COLLEGAMENTI, registro::Registro};
        let id = &COLLEGAMENTI;
        assert_eq!((id.nome, id.nome_breve), ("Collegamenti", "Colleg."));
        let radice = id.nome_breve.trim_end_matches('.').to_lowercase();
        assert!(id.nome.to_lowercase().starts_with(&radice), "il nome breve è il nome accorciato");
        // La pagina e la testata dicono la stessa parola.
        for c in [vec![], vec![col("a", "NAS", 0, 0)], vec![col("a", "NAS", 0, 0), col("b", "Proxmox", 2, 1)]] {
            let r = riassunto(&c);
            let tutto = format!("{} {} {} {} {}", r.titolo, r.sec, r.sec_intera, r.r1.fatto, r.azione.as_ref().map_or("", |a| a.testo.as_str()));
            assert!(!tutto.to_lowercase().contains("link"), "{tutto}");
            assert!(r.r1.fatto.to_lowercase().contains("collegament"), "{}", r.r1.fatto);
        }
        // E la carta, nel registro, ha il nome intero per Narrator e quello breve per la scheda.
        let mut reg = Registro::con_moduli(&[], &crate::moduli::di_f1());
        reg.aggiorna("collegamenti", riassunto(&[col("a", "NAS", 0, 0)])).unwrap();
        assert!(reg.nome_narrator(3).starts_with("Collegamenti, "));
    }

}
