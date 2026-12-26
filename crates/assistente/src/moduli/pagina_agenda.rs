//! La pagina Agenda (H3, Task 6; spec §4.7): righe per giorno, testata, stato e nota come funzioni pure.
//! Il ponte (`ponte::con_agenda`) scrive i modelli solo a pagina aperta e solo se cambiano.
//!
//! Le righe portano il numero dell'impegno, mai il suo link: al clic lo ritrova e lo ricontrolla il ponte
//! (D19).

use super::agenda::{
    che_cosa_controllare, giorno_intero, hh_mm, link_ammesso, perche_fuori, prossimo, riassunto, Evento, Locale, CALENDAR_API, COLLEGA, GIORNI,
    RIPROVA,
};
use super::fuori_servizio::{self, da_quanto, Quadro};
use super::registro::tono_ui;
use crate::pannello::icona;
use crate::ponte::con_google::StatoGoogle;
use crate::ricerca::Risposta;
use crate::{RigaAgendaUi, SintesiUi, StatoPaginaUi, TipoStatoPaginaUi};
use chrono::{Datelike, NaiveDate};
use std::time::Duration;
use url::Url;

/// «Apri Google Calendar».
pub const CALENDARIO: &str = "agenda.calendario";
/// Una riga scelta: si apre quell'impegno.
pub const IMPEGNO: &str = "agenda.impegno";

/// Le altezze di `impianti/agenda.slint`.
const ALTA_INTESTAZIONE: f32 = 24.0;
const ALTA_RIGA: f32 = 32.0;

const MESI: [&str; 12] =
    ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];

/// L'intestazione di un giorno e il suo nome per Narrator: «VEN 18 DIC», «Venerdì 18 dicembre».
fn intestazione(giorno: NaiveDate, oggi: NaiveDate) -> (String, String) {
    let (nome, mese) = (giorno_intero(giorno, oggi), MESI[giorno.month0() as usize]);
    let mut intero = nome[..1].to_uppercase() + &nome[1..];
    if (giorno - oggi).num_days() <= 1 {
        return (nome.to_uppercase(), intero);
    }
    intero = format!("{intero} {} {mese}", giorno.day());
    (format!("{} {} {}", &nome[..3], giorno.day(), &mese[..3]).to_uppercase(), intero)
}

/// Le ore di un impegno in uno dei suoi giorni, da vedere e per Narrator. A cavallo della mezzanotte
/// ogni giorno dice solo la sua parte.
fn ore_nel_giorno(e: &Evento, giorno: NaiveDate, l: Locale) -> (String, String) {
    let tutto = || ("tutto il giorno".to_owned(), "tutto il giorno".to_owned());
    let Some((inizio, fine)) = e.ore() else { return tutto() };
    let (dalle, alle) = (hh_mm(l(inizio)), hh_mm(l(fine)));
    let comincia = l(inizio).date() == giorno;
    let finisce = l((fine - 1).max(inizio)).date() == giorno;
    let doppio = |t: String| (t.clone(), t);
    match (comincia, finisce) {
        (true, true) if inizio == fine => (dalle.clone(), format!("alle {dalle}")),
        (true, true) => (format!("{dalle}–{alle}"), format!("dalle {dalle} alle {alle}")),
        (true, false) => doppio(format!("dalle {dalle}")),
        (false, true) => doppio(format!("fino alle {alle}")),
        (false, false) => tutto(),
    }
}

/// Le righe da oggi al sesto giorno: ogni giorno con impegni ha la sua intestazione, poi quelli con l'ora
/// e in fondo quelli di tutto il giorno. Un impegno di più giorni ha una riga per ogni giorno mostrato; i
/// finiti non ci sono.
pub fn righe(e: &[Evento], adesso: i64, l: Locale) -> Vec<RigaAgendaUi> {
    let oggi = l(adesso).date();
    let mut righe = Vec::new();
    let (mut y, mut posto) = (0.0, 0);
    for giorno in oggi.iter_days().take(GIORNI as usize) {
        let mut del_giorno: Vec<_> =
            e.iter().filter(|e| e.nel_giorno(giorno, adesso, l)).map(|e| (e, ore_nel_giorno(e, giorno, l))).collect();
        if del_giorno.is_empty() {
            continue;
        }
        del_giorno.sort_by_key(|(e, (ora, _))| (ora == "tutto il giorno", e.chiave.inizio));
        let (titolo, narratore) = intestazione(giorno, oggi);
        righe.push(RigaAgendaUi { titolo: titolo.into(), narratore: narratore.into(), y, ..Default::default() });
        y += ALTA_INTESTAZIONE;
        for (e, (ora, a_parole)) in del_giorno {
            let in_corso = giorno == oggi && e.ore().is_some_and(|(inizio, _)| inizio <= adesso);
            let mut narratore = format!("{}, {}, {a_parole}", e.titolo, giorno_intero(giorno, oggi));
            if in_corso {
                narratore += ", in corso";
            }
            if !e.calendario.is_empty() {
                narratore = format!("{narratore}, {}", e.calendario);
            }
            righe.push(RigaAgendaUi {
                genere: 1,
                id: e.n.to_string().into(),
                posto,
                ora: ora.into(),
                titolo: e.titolo.as_str().into(),
                calendario: e.calendario.as_str().into(),
                in_corso,
                apribile: e.link().is_some(),
                narratore: narratore.into(),
                y,
            });
            y += ALTA_RIGA;
            posto += 1;
        }
    }
    righe
}

fn senza_righe(e: &[Evento], adesso: i64, l: Locale) -> bool {
    let oggi = l(adesso).date();
    !oggi.iter_days().take(GIORNI as usize).any(|g| e.iter().any(|e| e.nel_giorno(g, adesso, l)))
}

/// «alle 15:00», «domani alle 09:00», «domani».
fn quando(e: &Evento, adesso: i64, l: Locale) -> String {
    let (inizio, oggi) = (l(e.chiave.inizio), l(adesso).date());
    let giorno = giorno_intero(inizio.date(), oggi);
    match e.ore() {
        Some(_) if inizio.date() <= oggi => format!("alle {}", hh_mm(inizio)),
        Some(_) => format!("{giorno} alle {}", hh_mm(inizio)),
        None => giorno.to_owned(),
    }
}

/// La testata: il titolo è quello della carta (`r1.fatto`). Il pulsante sta qui solo se non c'è già nello
/// stato della pagina.
pub fn sintesi(stato: &StatoGoogle, e: &[Evento], adesso: i64, l: Locale) -> SintesiUi {
    let r = riassunto(stato, e, adesso, l);
    let (sotto, (azione_id, azione_testo)) = match stato {
        StatoGoogle::Buono { .. } => {
            (prossimo(e, adesso, l).map(|e| format!("· prossimo {}", quando(e, adesso, l))), (CALENDARIO, "Apri Google Calendar"))
        }
        StatoGoogle::Fuori { alle: Some(alle), .. } => {
            let eta = da_quanto(Duration::from_secs(u64::try_from(adesso - alle).unwrap_or(0)));
            (eta.map(|d| format!("· {} fa", d.trim_start_matches("da "))), (RIPROVA, "Riprova"))
        }
        _ if senza_righe(e, adesso, l) => (None, ("", "")),
        StatoGoogle::DaCollegare => (None, (COLLEGA, "Collega")),
        StatoGoogle::NonAutorizzato | StatoGoogle::DaRicollegare => (None, (COLLEGA, "Ricollega")),
        StatoGoogle::Fuori { .. } => (None, (RIPROVA, "Riprova")),
        StatoGoogle::PrimaLettura => (None, ("", "")),
    };
    SintesiUi {
        tono: tono_ui(r.tono),
        titolo: r.r1.fatto.into(),
        sotto: sotto.unwrap_or_default().into(),
        azione_id: azione_id.into(),
        azione_testo: azione_testo.into(),
        // Mai l'`Image` vuota: non è uguale a se stessa.
        azione_icona: icona("nessuna"),
        ..Default::default()
    }
}

/// Lo stato al posto delle righe. Finché ci sono righe la pagina è piena, qualunque sia lo stato di Google:
/// lo dice la testata.
pub fn stato(stato: &StatoGoogle, e: &[Evento], adesso: i64, l: Locale) -> StatoPaginaUi {
    let frase = |tipo, frase: &str, sotto: &str, (azione_id, azione_testo): (&str, &str)| StatoPaginaUi {
        tipo,
        frase: frase.into(),
        sotto: sotto.into(),
        azione_id: azione_id.into(),
        azione_testo: azione_testo.into(),
        ..Default::default()
    };
    let da_collegare = |testo: &str, verbo| frase(TipoStatoPaginaUi::Vuoto, testo, "Qui vedrai gli impegni di Google Calendar.", (COLLEGA, verbo));
    match stato {
        _ if !senza_righe(e, adesso, l) => StatoPaginaUi { tipo: TipoStatoPaginaUi::Pieno, ..Default::default() },
        StatoGoogle::DaCollegare => da_collegare("Collega Google nelle Impostazioni", "Collega"),
        StatoGoogle::NonAutorizzato => da_collegare("Autorizza l'Agenda nelle Impostazioni", "Ricollega"),
        StatoGoogle::PrimaLettura => frase(TipoStatoPaginaUi::PrimoAvvio, "Leggo gli impegni", "", ("", "")),
        StatoGoogle::Fuori { alle: None, errore } => fuori_servizio::pagina(Quadro {
            cosa: perche_fuori(errore),
            eta: None,
            sotto: che_cosa_controllare(errore, CALENDAR_API),
            azione: (RIPROVA, "Riprova"),
            occupata: false,
            riprova: true,
            impostazioni: None,
        }),
        StatoGoogle::DaRicollegare => da_collegare("Ricollega Google nelle Impostazioni", "Ricollega"),
        StatoGoogle::Buono { .. } | StatoGoogle::Fuori { .. } => {
            frase(TipoStatoPaginaUi::Vuoto, "Nessun impegno nei prossimi giorni", "", ("", ""))
        }
    }
}

/// Una lettura in corso mentre Google non risponde: «Riprova» dice «Provo…», dove sta.
pub fn provo(sintesi: &mut SintesiUi, stato: &mut StatoPaginaUi) {
    if sintesi.azione_id == RIPROVA {
        sintesi.azione_testo = "Provo…".into();
    }
    if stato.azione_id == RIPROVA {
        stato.azione_testo = "Provo…".into();
        stato.azione_occupata = true;
    }
}

/// La riga in fondo coi calendari saltati, senza nomi; vuota se si leggono tutti o se non si sa.
pub fn nota(stato: &StatoGoogle) -> String {
    match stato {
        StatoGoogle::Buono { saltati: 1, .. } => "Un calendario non si legge".into(),
        StatoGoogle::Buono { saltati: n @ 2.., .. } => format!("{n} calendari non si leggono"),
        _ => String::new(),
    }
}

/// Google Calendar dell'account collegato: host fisso, l'email solo come valore codificato di `authuser`.
pub fn indirizzo_calendario(email: &str) -> Option<Url> {
    let mut u = Url::parse("https://calendar.google.com/calendar/").ok()?;
    if !email.is_empty() {
        u.query_pairs_mut().append_pair("authuser", email);
    }
    link_ammesso(u.as_str())
}

/// L'impegno che il pannello mostra scelto per `fuoco` (`agenda-fuoco-valido`): non oltre la fine, e
/// da un'intestazione quello sotto. `None` senza righe.
fn mostrato(righe: &[RigaAgendaUi], fuoco: usize) -> Option<usize> {
    let i = fuoco.min(righe.len().checked_sub(1)?);
    Some(if righe[i].genere == 0 { i + 1 } else { i })
}

/// Dove va il fuoco quando le righe cambiano: lo stesso impegno, e se ha più righe la stessa fra le sue.
/// Se non c'è più, quello che ne prende il posto. `None` se non restano righe.
pub fn fuoco_dopo(prima: &[RigaAgendaUi], fuoco: usize, dopo: &[RigaAgendaUi]) -> Option<usize> {
    let suo = mostrato(prima, fuoco).and_then(|f| {
        let r = &prima[f];
        let quale = prima[..f].iter().filter(|p| p.id == r.id).count();
        let mut sue = dopo.iter().enumerate().filter(|(_, d)| d.genere == 1 && d.id == r.id).map(|(i, _)| i);
        let prima_sua = sue.next()?;
        Some(if quale == 0 { prima_sua } else { sue.take(quale).last().unwrap_or(prima_sua) })
    });
    suo.or_else(|| mostrato(dopo, fuoco))
}

/// La risposta pronta per la ricerca, solo coi dati buoni. Il titolo non c'è: [`Risposta`] ha un `Debug`
/// (H3-7).
pub fn risposte(stato: &StatoGoogle, e: &[Evento], adesso: i64, l: Locale) -> Vec<Risposta> {
    let prossimo = prossimo(e, adesso, l).filter(|_| matches!(stato, StatoGoogle::Buono { .. }));
    let testo = prossimo.map(|e| format!("Prossimo impegno {}", quando(e, adesso, l)));
    testo.map(|testo| Risposta { modulo: super::AGENDA.id, parole: &["prossimo", "impegno", "impegni", "agenda"], testo }).into_iter().collect()
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::moduli::agenda::test::{giorni, letti, ore, roma, utc};
    use crate::moduli::agenda::{eventi_da, link_ammesso, COLLEGA, RIPROVA};
    use crate::TipoStatoPaginaUi::{self, FuoriServizio, Pieno, PrimoAvvio, Vuoto};
    use api_google::{ErroreGoogle, EventoLetto};

    fn eventi(v: Vec<EventoLetto>) -> Vec<Evento> {
        eventi_da(letti("Lavoro", v), &roma)
    }

    /// Lo schizzo di §4.7: giovedì 17/12/2026 a Roma.
    fn schizzo() -> Vec<Evento> {
        let l = |nome, v| letti(nome, v).remove(0);
        eventi_da(
            vec![
                l("Lavoro", vec![ore("sal", "Riunione SAL", utc(2026, 12, 17, 14, 0), 60), ore("marco", "Chiamata con Marco", utc(2026, 12, 17, 16, 30), 30)]),
                l("Famiglia", vec![giorni("viola", "Compleanno di Viola", (2026, 12, 17), 1)]),
                l("Personale", vec![ore("dente", "Dentista", utc(2026, 12, 18, 8, 0), 30), ore("cena", "Cena", utc(2026, 12, 20, 19, 0), 90)]),
            ],
            &roma,
        )
    }

    /// Una riga come si vede: «● 15:00–16:00 | Riunione SAL | Lavoro ›».
    fn riga(r: &RigaAgendaUi) -> String {
        if r.genere == 0 {
            return r.titolo.to_string();
        }
        format!("{}{} | {} | {}{}", if r.in_corso { "● " } else { "" }, r.ora, r.titolo, r.calendario, if r.apribile { " ›" } else { "" })
    }

    fn viste(e: &[Evento], adesso: i64) -> Vec<String> {
        righe(e, adesso, &roma).iter().map(riga).collect()
    }

    #[test]
    fn righe_per_giorno() {
        // Le 15:05: la riunione è in corso.
        let e = schizzo();
        let adesso = utc(2026, 12, 17, 14, 5);
        assert_eq!(
            viste(&e, adesso),
            [
                "OGGI",
                "● 15:00–16:00 | Riunione SAL | Lavoro ›",
                "17:30–18:00 | Chiamata con Marco | Lavoro ›",
                "tutto il giorno | Compleanno di Viola | Famiglia",
                "DOMANI",
                "09:00–09:30 | Dentista | Personale ›",
                "DOM 20 DIC",
                "20:00–21:30 | Cena | Personale ›",
            ]
        );
        let r = righe(&e, adesso, &roma);
        assert_eq!(r.iter().map(|r| r.y).collect::<Vec<_>>(), [0.0, 24.0, 56.0, 88.0, 120.0, 144.0, 176.0, 200.0]);
        assert_eq!(r.iter().filter(|r| r.genere == 1).map(|r| r.posto).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
        assert_eq!(r[1].id, e.iter().find(|e| e.titolo == "Riunione SAL").unwrap().n.to_string());
        assert_eq!(r[1].narratore, "Riunione SAL, oggi, dalle 15:00 alle 16:00, in corso, Lavoro");
        assert_eq!(r[3].narratore, "Compleanno di Viola, oggi, tutto il giorno, Famiglia");
        assert_eq!((r[0].narratore.as_str(), r[4].narratore.as_str(), r[6].narratore.as_str()), ("Oggi", "Domani", "Domenica 20 dicembre"));

        // Finita: sparisce, e con l'ultima riga anche l'intestazione del giorno.
        assert_eq!(viste(&e, utc(2026, 12, 17, 15, 0))[1], "17:30–18:00 | Chiamata con Marco | Lavoro ›");
        let e = eventi(vec![ore("a", "Unico", utc(2026, 12, 17, 14, 0), 60), ore("b", "Poi", utc(2026, 12, 19, 14, 0), 0)]);
        assert_eq!(viste(&e, utc(2026, 12, 17, 15, 0)), ["SAB 19 DIC", "15:00 | Poi | Lavoro ›"], "senza durata: solo l'ora");
        assert!(righe(&[], adesso, &roma).is_empty());

        // Più giorni: una riga per giorno mostrato, da oggi al sesto.
        let e = eventi(vec![
            giorni("fiera", "Fiera", (2026, 12, 10), 40),
            ore("notte", "Notte", utc(2026, 12, 17, 22, 30), 60),
            ore("viaggio", "Viaggio", utc(2026, 12, 18, 9, 0), 60 * 48),
            ore("sera", "Sera", utc(2026, 12, 20, 21, 0), 120),
        ]);
        assert_eq!(
            viste(&e, adesso),
            [
                "OGGI", "dalle 23:30 | Notte | Lavoro ›", "tutto il giorno | Fiera | Lavoro",
                "DOMANI", "fino alle 00:30 | Notte | Lavoro ›", "dalle 10:00 | Viaggio | Lavoro ›", "tutto il giorno | Fiera | Lavoro",
                "SAB 19 DIC", "tutto il giorno | Fiera | Lavoro", "tutto il giorno | Viaggio | Lavoro ›",
                "DOM 20 DIC", "fino alle 10:00 | Viaggio | Lavoro ›", "22:00–00:00 | Sera | Lavoro ›", "tutto il giorno | Fiera | Lavoro",
                "LUN 21 DIC", "tutto il giorno | Fiera | Lavoro",
                "MAR 22 DIC", "tutto il giorno | Fiera | Lavoro",
            ]
        );
        // Dopo la mezzanotte la notte è in corso, e «domani» è oggi.
        assert_eq!(viste(&e, utc(2026, 12, 17, 23, 5))[..2], ["OGGI", "● fino alle 00:30 | Notte | Lavoro ›"]);

        // Il giorno è quello locale anche col cambio dell'ora: domenica 28/03/2027 dura 23 ore.
        let e = eventi(vec![ore("x", "Tardi", utc(2027, 3, 28, 21, 30), 15), ore("y", "Presto", utc(2027, 3, 28, 22, 0), 15)]);
        assert_eq!(
            viste(&e, utc(2027, 3, 28, 10, 0)),
            ["OGGI", "23:30–23:45 | Tardi | Lavoro ›", "DOMANI", "00:00–00:15 | Presto | Lavoro ›"]
        );

        // 200 impegni: tutti, in ordine, senza buchi né sovrapposizioni.
        let e = eventi((0..200).map(|i| ore(&i.to_string(), "E", adesso + i * 1800, 20)).collect());
        let r = righe(&e, adesso, &roma);
        assert_eq!(r.iter().filter(|r| r.genere == 1).count(), 200);
        for c in r.windows(2) {
            assert_eq!(c[1].y - c[0].y, if c[0].genere == 0 { 24.0 } else { 32.0 });
            assert!(c[0].genere == 1 || c[1].genere == 1, "nessuna intestazione vuota");
        }
    }

    fn testata(s: &StatoGoogle, e: &[Evento], adesso: i64) -> (String, String) {
        let s = sintesi(s, e, adesso, &roma);
        assert!(s.azione_icona.size().width == 0 || s.azione_icona == crate::pannello::icona("nessuna"));
        (format!("{} {}", s.titolo, s.sotto).trim().to_owned(), s.azione_testo.to_string())
    }

    #[test]
    fn sintesi_e_stati() {
        let adesso = utc(2026, 12, 17, 13, 0);
        let buono = StatoGoogle::Buono { alle: adesso, saltati: 0 };
        let e = schizzo();
        let apri = "Apri Google Calendar";
        let vede = |e: &[Evento], adesso| testata(&buono, e, adesso);
        let attesa = |t: &str, a: &str| (t.to_owned(), a.to_owned());
        assert_eq!(vede(&e, adesso), attesa("3 impegni oggi · prossimo alle 15:00", apri));
        // Iniziato da poco resta il prossimo, come sulla carta; poi tocca al seguente. I finiti non contano.
        assert_eq!(vede(&e, utc(2026, 12, 17, 14, 5)).0, "3 impegni oggi · prossimo alle 15:00");
        assert_eq!(vede(&e, utc(2026, 12, 17, 14, 11)).0, "3 impegni oggi · prossimo alle 17:30");
        assert_eq!(vede(&e, utc(2026, 12, 17, 15, 0)).0, "2 impegni oggi · prossimo alle 17:30");
        assert_eq!(vede(&e, utc(2026, 12, 17, 17, 0)).0, "1 impegno oggi · prossimo domani alle 09:00");
        assert_eq!(vede(&e, utc(2026, 12, 18, 8, 30)).0, "Nessun impegno oggi · prossimo domenica alle 20:00");
        assert_eq!(vede(&e[3..4], adesso).0, "Nessun impegno oggi · prossimo domani alle 09:00");
        assert_eq!(vede(&eventi(vec![giorni("f", "Festa", (2026, 12, 18), 1)]), adesso).0, "Nessun impegno oggi · prossimo domani");
        assert_eq!(vede(&eventi(vec![giorni("f", "Festa", (2026, 12, 16), 3)]), adesso).0, "1 impegno oggi");
        assert_eq!(vede(&[], adesso), attesa("Nessun impegno oggi", apri));

        // (testata, il suo pulsante, tipo, frase, il pulsante dello stato).
        let fuori = |alle| StatoGoogle::Fuori { alle, errore: ErroreGoogle::Rete };
        type Caso<'a> = (StatoGoogle, &'a [Evento], &'a str, &'a str, TipoStatoPaginaUi, &'a str, (&'a str, &'a str));
        let vuoto = "Nessun impegno nei prossimi giorni";
        let rifiuta = |alle| StatoGoogle::Fuori { alle, errore: ErroreGoogle::Negato };
        let casi: [Caso; 19] = [
            (buono, &e, "3 impegni oggi · prossimo alle 15:00", apri, Pieno, "", ("", "")),
            (buono, &[], "Nessun impegno oggi", apri, Vuoto, vuoto, ("", "")),
            (StatoGoogle::DaCollegare, &[], "Google da collegare", "", Vuoto, "Collega Google nelle Impostazioni", (COLLEGA, "Collega")),
            (StatoGoogle::NonAutorizzato, &[], "Agenda da autorizzare", "", Vuoto, "Autorizza l'Agenda nelle Impostazioni", (COLLEGA, "Ricollega")),
            (rifiuta(None), &[], "Google rifiuta la lettura", "", FuoriServizio, "Google rifiuta la lettura", (RIPROVA, "Riprova")),
            (rifiuta(Some(adesso - 720)), &e, "Google rifiuta la lettura · 12 min fa", "Riprova", Pieno, "", ("", "")),
            (StatoGoogle::DaRicollegare, &[], "Google da ricollegare", "", Vuoto, "Ricollega Google nelle Impostazioni", (COLLEGA, "Ricollega")),
            (StatoGoogle::DaRicollegare, &e, "Google da ricollegare", "Ricollega", Pieno, "", ("", "")),
            (StatoGoogle::PrimaLettura, &[], "In attesa di dati", "", PrimoAvvio, "Leggo gli impegni", ("", "")),
            (fuori(None), &[], "Non raggiungo Google", "", FuoriServizio, "Non raggiungo Google", (RIPROVA, "Riprova")),
            (fuori(Some(adesso - 12 * 60 - 5)), &e, "Non raggiungo Google · 12 min fa", "Riprova", Pieno, "", ("", "")),
            (fuori(Some(adesso - 59)), &e, "Non raggiungo Google", "Riprova", Pieno, "", ("", "")),
            (fuori(Some(adesso - 3900)), &e, "Non raggiungo Google · 1 h 5 min fa", "Riprova", Pieno, "", ("", "")),
            // L'orologio del PC è tornato indietro.
            (fuori(Some(adesso + 500)), &e, "Non raggiungo Google", "Riprova", Pieno, "", ("", "")),
            (fuori(Some(adesso - 120)), &[], "Non raggiungo Google · 2 min fa", "Riprova", Vuoto, vuoto, ("", "")),
            // Con impegni la pagina è sempre piena, e il pulsante sta nella testata.
            (StatoGoogle::DaCollegare, &e, "Google da collegare", "Collega", Pieno, "", ("", "")),
            (StatoGoogle::NonAutorizzato, &e, "Agenda da autorizzare", "Ricollega", Pieno, "", ("", "")),
            (StatoGoogle::PrimaLettura, &e, "In attesa di dati", "", Pieno, "", ("", "")),
            (fuori(None), &e, "Non raggiungo Google", "Riprova", Pieno, "", ("", "")),
        ];
        for (s, e, t, azione, tipo, frase, (id, testo)) in casi {
            assert_eq!(testata(&s, e, adesso), attesa(t, azione), "{s:?}");
            let p = stato(&s, e, adesso, &roma);
            assert_eq!((p.tipo, p.frase.as_str(), p.azione_id.as_str(), p.azione_testo.as_str()), (tipo, frase, id, testo), "{s:?}");
        }
        // Se il permesso c'è ma l'API no, che cosa controllare.
        let sotto = "Controlla che nel progetto su Google Cloud sia attiva Google Calendar API, poi riprova.";
        assert_eq!((stato(&rifiuta(None), &[], adesso, &roma).sotto.as_str(), stato(&fuori(None), &[], adesso, &roma).sotto.as_str()), (sotto, ""));
        // Gli impegni ci sono ma sono finiti: è vuota.
        assert_eq!(stato(&buono, &e[..1], utc(2026, 12, 19, 13, 0), &roma).tipo, Vuoto);
    }

    /// Solo con letture buone, singolare e plurale, senza nomi.
    #[test]
    fn nota_dei_calendari_saltati() {
        let buono = |saltati| nota(&StatoGoogle::Buono { alle: 0, saltati });
        assert_eq!([buono(0), buono(1), buono(3)], ["", "Un calendario non si legge", "3 calendari non si leggono"]);
        for s in [StatoGoogle::DaCollegare, StatoGoogle::DaRicollegare, StatoGoogle::PrimaLettura, StatoGoogle::Fuori { alle: Some(0), errore: ErroreGoogle::Rete }] {
            assert_eq!(nota(&s), "", "{s:?}");
        }
    }

    /// L'email è testo di Google: non deve poter aggiungere parametri né cambiare host.
    #[test]
    fn indirizzo_del_calendario_con_l_email_codificata() {
        for (email, atteso) in [
            ("paolo@example.com", "https://calendar.google.com/calendar/?authuser=paolo%40example.com"),
            ("a+b&x=1#y/../@z .it", "https://calendar.google.com/calendar/?authuser=a%2Bb%26x%3D1%23y%2F..%2F%40z+.it"),
            ("", "https://calendar.google.com/calendar/"),
        ] {
            let u = indirizzo_calendario(email).unwrap();
            assert_eq!(u.as_str(), atteso);
            assert!(link_ammesso(u.as_str()).is_some());
        }
        assert!(indirizzo_calendario(&"a".repeat(3000)).is_none());
    }

    /// Righe nuove: il fuoco resta sullo stesso impegno, e sullo stesso giorno se ne ha più di uno.
    #[test]
    fn il_fuoco_segue_l_impegno() {
        let adesso = utc(2026, 12, 17, 13, 0);
        let r = righe(&schizzo(), adesso, &roma);
        let dentista = r.iter().position(|r| r.titolo == "Dentista").unwrap();
        let dopo = righe(&schizzo(), utc(2026, 12, 17, 15, 0), &roma);
        assert_eq!(fuoco_dopo(&r, dentista, &dopo).map(|i| dopo[i].titolo.as_str()), Some("Dentista"));
        let va = |f, dopo: &[RigaAgendaUi]| fuoco_dopo(&r, f, dopo).map(|i| dopo[i].titolo.to_string());
        assert_eq!(va(1, &dopo).as_deref(), Some("Chiamata con Marco"), "finito: quello al suo posto");
        assert_eq!(va(0, &r).as_deref(), Some("Riunione SAL"), "un'intestazione: l'impegno sotto");
        assert_eq!(va(99, &dopo), va(r.len() - 1, &dopo), "oltre la fine: l'ultimo");
        // Al posto di quello sparito c'è un'intestazione: l'impegno sotto, mai l'intestazione.
        let corta = [r[0].clone(), r[1].clone(), r[4].clone(), r[5].clone()];
        assert_eq!((corta[2].genere, fuoco_dopo(&r, 2, &corta)), (0, Some(3)));
        assert_eq!(fuoco_dopo(&r, 1, &[]), None);
        let fiera = righe(&eventi(vec![giorni("f", "Fiera", (2026, 12, 17), 3)]), adesso, &roma);
        assert_eq!(fuoco_dopo(&fiera, 3, &fiera), Some(3));
    }

    /// La ricerca: solo con dati buoni, e senza il titolo (`Risposta` ha un `Debug` derivato, H3-7).
    #[test]
    fn risposta_del_prossimo_impegno() {
        let adesso = utc(2026, 12, 17, 13, 0);
        let buono = StatoGoogle::Buono { alle: adesso, saltati: 0 };
        let testi = |s: &StatoGoogle, e: &[Evento], t| risposte(s, e, t, &roma).into_iter().map(|r| r.testo).collect::<Vec<_>>();
        assert_eq!(testi(&buono, &schizzo(), adesso), ["Prossimo impegno alle 15:00"]);
        assert_eq!(testi(&buono, &schizzo(), utc(2026, 12, 17, 17, 0)), ["Prossimo impegno domani alle 09:00"]);
        assert!(testi(&buono, &[], adesso).is_empty());
        for s in [StatoGoogle::DaRicollegare, StatoGoogle::PrimaLettura, StatoGoogle::Fuori { alle: Some(adesso), errore: ErroreGoogle::Rete }] {
            assert!(testi(&s, &schizzo(), adesso).is_empty(), "{s:?}");
        }
        assert!(!format!("{:?}", risposte(&buono, &schizzo(), adesso, &roma)).contains("SAL"));
    }
}
