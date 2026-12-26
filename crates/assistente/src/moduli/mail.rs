//! La Mail (H3, Task 7; spec §4.8): quante conversazioni sono da leggere in Gmail, e nient'altro. Mittenti,
//! oggetti e testi isola non li chiede, e il client di `api-google` non saprebbe chiederli. Tutto puro: le
//! letture stanno in `ponte::con_google`, la vita del modulo in `ponte::con_mail`.
//!
//! Un numero che Gmail non dà resta «non si sa»: non diventa mai zero.

use super::agenda::{fuori_senza_dati, perche_fuori};
use super::registro::MOTIVO_AVVIO;
use super::{riga, Azione, Riassunto, Tono, R1};
use crate::ponte::con_google::StatoGoogle;
use api_google::ErroreGoogle;

/// «Apri Gmail».
pub const APRI: &str = "mail.apri";
/// «Collega» (o «Ricollega»): Impostazioni › Account Google.
pub const COLLEGA: &str = "mail.collega";
/// «Riprova»: una lettura subito.
pub const RIPROVA: &str = "mail.riprova";

/// Il numero più alto che la carta scrive.
const MASSIMO: u32 = 99_999;

/// Le conversazioni da leggere di ogni etichetta; `None` = Gmail non lo dice.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Numeri {
    pub inbox: Option<u32>,
    pub personal: Option<u32>,
    pub updates: Option<u32>,
    pub promotions: Option<u32>,
}

impl Numeri {
    /// Il numero della carta: la Posta in arrivo.
    pub fn da_leggere(&self) -> Option<u32> {
        self.inbox
    }

    /// Il numero che fa partire l'avviso: Principale, o la Posta in arrivo se le categorie sono spente.
    pub fn sorvegliato(&self) -> Option<u32> {
        self.personal.or(self.inbox)
    }

    /// «Principale 2», «Aggiorn. 2»…: solo le categorie con qualcosa da leggere.
    fn categorie(&self) -> Vec<String> {
        [("Principale", self.personal), ("Aggiorn.", self.updates), ("Promo", self.promotions)]
            .into_iter()
            .filter_map(|(nome, n)| n.filter(|n| *n > 0).map(|n| format!("{nome} {n}")))
            .collect()
    }
}

/// Il numero da cui si contano le mail nuove (D17); `None` finché non se ne sa uno.
#[derive(Default)]
pub struct Base(Option<u32>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CambioMail {
    Niente,
    /// Tante in più della base.
    Avvisa(u32),
    /// La voce in attesa non vale più.
    Togli,
}

impl Base {
    /// Un numero letto; `in_attesa`: la voce c'è già. `Avvisa` dice il totale anche se la voce lo dice già:
    /// se c'è da rimetterla lo decide chi la tiene.
    pub fn letto(&mut self, n: Option<u32>, in_attesa: bool) -> CambioMail {
        let Some(n) = n else { return CambioMail::Niente };
        match self.0 {
            Some(base) if n > base => return CambioMail::Avvisa(n - base),
            _ => self.0 = Some(n),
        }
        if in_attesa { CambioMail::Togli } else { CambioMail::Niente }
    }

    /// Paolo ha visto quante sono: si conta da lì.
    pub fn vista(&mut self, n: Option<u32>) {
        self.0 = n;
    }
}

/// La base insieme a ciò che serve per non sbagliarla: l'etichetta da cui viene e l'ultimo numero saputo.
#[derive(Default)]
pub struct Sorveglia {
    base: Base,
    /// L'ultimo numero era di Principale; falso se della Posta in arrivo.
    da_personal: Option<bool>,
    ultimo: Option<u32>,
}

impl Sorveglia {
    /// Se le categorie si sono accese o spente il numero conta un'altra cosa: diventa la base, senza avviso.
    pub fn letti(&mut self, n: &Numeri, in_attesa: bool) -> CambioMail {
        let letto = n.sorvegliato();
        if letto.is_some() {
            self.ultimo = letto;
            let da_personal = Some(n.personal.is_some());
            if std::mem::replace(&mut self.da_personal, da_personal) != da_personal {
                self.base = Base::default();
            }
        }
        self.base.letto(letto, in_attesa)
    }

    /// Paolo ha visto quante sono. Se l'ultima lettura non è riuscita (`aggiornato` falso) il numero può
    /// essere vecchio di ore: la base diventa il prossimo, o isola annuncerebbe mail già viste.
    pub fn vista(&mut self, aggiornato: bool) {
        self.base.vista(self.ultimo.filter(|_| aggiornato));
    }

    /// Dove sono le mail che si contano, per la voce.
    pub fn dove(&self) -> &'static str {
        if self.da_personal == Some(false) { "Nella Posta in arrivo." } else { "In Principale." }
    }
}

/// «3 nuove mail».
pub fn titolo_avviso(nuove: u32) -> String {
    if nuove == 1 { "1 nuova mail".into() } else { format!("{nuove} nuove mail") }
}

fn azione(id: &'static str, testo: &str, icona: &'static str) -> Option<Azione> {
    Some(Azione { id, testo: testo.into(), icona, delicata: false })
}

/// La riga sotto il numero grande. Le categorie scritte ne fanno sempre la somma: se non ci stanno, o isola
/// non le conosce tutte (Social, Forum), la prima e quante sono le altre. `None` se una supera il totale:
/// conta anche conversazioni che non sono nella Posta in arrivo, e i due numeri si smentirebbero.
fn riga_delle_categorie(n: &Numeri) -> Option<String> {
    let categorie = n.categorie();
    let numeri: Vec<u64> = [n.personal, n.updates, n.promotions].into_iter().flatten().filter(|n| *n > 0).map(u64::from).collect();
    let tutte = categorie.join(" · ");
    // Lo spazio è quello della carta a riposo, quando il pulsante non si vede (`controlla`).
    let ci_sta = |t: String| (!t.is_empty() && riga(&t, false) == t).then_some(t);
    let Some(totale) = n.da_leggere().map(u64::from) else { return ci_sta(tutte) };
    if numeri.iter().any(|n| *n > totale) {
        return None;
    }
    if numeri.iter().sum::<u64>() == totale {
        if let Some(t) = ci_sta(tutte) {
            return Some(t);
        }
    }
    let prima = categorie.into_iter().next()?;
    ci_sta(match totale - numeri[0] {
        0 => prima,
        1 => format!("{prima} · altra 1"),
        altre => format!("{prima} · altre {altre}"),
    })
}

/// La carta (spec §4.8). A Google non raggiungibile restano i numeri di prima, con «Riprova»; da ricollegare
/// no: nessuno li aggiorna più, e un numero vecchio di giorni non dice nulla.
pub fn riassunto(stato: &StatoGoogle, n: &Numeri) -> Riassunto {
    let da_collegare = |invito: &str, intero: &str, verbo: &str| Riassunto {
        sec: invito.into(),
        azione: azione(COLLEGA, verbo, "spina"),
        ..Riassunto::primo_avvio(intero)
    };
    let fuori = match stato {
        StatoGoogle::DaCollegare => return da_collegare("Collega Google ›", "Google da collegare", "Collega"),
        StatoGoogle::NonAutorizzato => return da_collegare("Autorizza la Mail ›", "Mail da autorizzare", "Ricollega"),
        StatoGoogle::DaRicollegare => return da_collegare("Ricollega Google ›", "Google da ricollegare", "Ricollega"),
        StatoGoogle::PrimaLettura => return Riassunto::primo_avvio(MOTIVO_AVVIO),
        StatoGoogle::Fuori { alle: None, errore } => return fuori_senza_dati(errore, "Gmail API", RIPROVA),
        StatoGoogle::Fuori { errore, .. } => Some(perche_fuori(errore)),
        StatoGoogle::Buono { .. } => None,
    };
    let mut r = match n.da_leggere() {
        None => Riassunto::primo_avvio("Gmail non dice quante"),
        Some(0) => Riassunto {
            tono: Tono::Calmo,
            titolo: "Nessuna".into(),
            titolo_intero: Some("Nessuna da leggere".into()),
            sec: "da leggere".into(),
            sec_intera: String::new(),
            r1: R1 { fatto: "Nessuna da leggere".into(), valore: String::new() },
            ..Riassunto::primo_avvio("")
        },
        Some(n) => {
            let (titolo, intero) = if n > MASSIMO {
                (format!("{MASSIMO}+"), format!("più di {MASSIMO} da leggere"))
            } else {
                (n.to_string(), format!("{n} da leggere"))
            };
            Riassunto {
                tono: Tono::Calmo,
                titolo,
                titolo_intero: Some(intero.clone()),
                titolo_numerico: true,
                sec: "da leggere".into(),
                sec_intera: String::new(),
                r1: R1 { fatto: intero, valore: String::new() },
                ..Riassunto::primo_avvio("")
            }
        }
    };
    if n.da_leggere() != Some(0) {
        // Narrator le dice tutte, coi numeri che isola conosce.
        r.sec_intera = Some(n.categorie().join(" · ")).filter(|c| !c.is_empty()).unwrap_or(r.sec_intera);
        r.sec = riga_delle_categorie(n).unwrap_or(r.sec);
    }
    r.azione = azione(APRI, "Apri Gmail", "collegamenti");
    if let Some(perche) = fuori {
        r.tono = Tono::Fermo;
        r.r1.fatto = perche.into();
        r.azione = azione(RIPROVA, "Riprova", "collegamenti");
    }
    r
}

/// La carta che dice perché Gmail non si è aperto, al posto della riga.
pub fn con_nota(r: Riassunto, nota: &'static str) -> Riassunto {
    Riassunto { sec: nota.into(), sec_intera: nota.into(), ..r }
}

/// Che cosa fa un clic sulla carta fuori dal pulsante.
pub fn del_corpo(stato: &StatoGoogle) -> &'static str {
    match stato {
        StatoGoogle::DaCollegare | StatoGoogle::NonAutorizzato | StatoGoogle::DaRicollegare => COLLEGA,
        // Google rifiuta e non ci sono numeri: che cosa controllare lo dice Account Google.
        StatoGoogle::Fuori { alle: None, errore: ErroreGoogle::Negato } => COLLEGA,
        _ => APRI,
    }
}

/// Gmail sull'account collegato. L'email la dice Google: è un parametro solo, qualunque cosa contenga.
pub fn indirizzo_gmail(email: &str) -> String {
    let mut parametri = url::form_urlencoded::Serializer::new(String::new());
    format!("https://mail.google.com/mail/?{}", parametri.append_pair("authuser", email).finish())
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::moduli::misura::{larghezza, Stile};
    use crate::moduli::{controlla, massimo, per_tessera};

    pub(crate) fn numeri(inbox: Option<u32>, personal: Option<u32>, updates: Option<u32>, promotions: Option<u32>) -> Numeri {
        Numeri { inbox, personal, updates, promotions }
    }

    /// La carta sta nei limiti; in tessera il pulsante si vede sempre, e la riga ci sta anche con quello.
    fn nei_limiti(r: &Riassunto) {
        controlla("mail", r).unwrap_or_else(|x| panic!("{x}"));
        let t = per_tessera(r.clone());
        controlla("mail", &t).unwrap_or_else(|x| panic!("in tessera: {x}"));
        let l = larghezza(&t.sec, Stile::Riga);
        assert!(l <= massimo(t.azione.is_some()), "in tessera «{}»: {l}", t.sec);
    }

    const BUONO: StatoGoogle = StatoGoogle::Buono { alle: 0, saltati: 0 };

    /// Gli esiti di una serie di letture. Una voce resta in attesa finché non la si toglie.
    fn serie(numeri: &[Numeri]) -> Vec<CambioMail> {
        let (mut s, mut in_attesa) = (Sorveglia::default(), false);
        let letto = |n: &Numeri| {
            let c = s.letti(n, in_attesa);
            in_attesa = match c {
                CambioMail::Niente => in_attesa,
                CambioMail::Avvisa(_) => true,
                CambioMail::Togli => false,
            };
            c
        };
        numeri.iter().map(letto).collect()
    }

    /// D17.
    #[test]
    fn avviso_solo_quando_sale() {
        use CambioMail::{Avvisa, Niente, Togli};
        let principale = |v: &[Option<u32>]| serie(&v.iter().map(|p| numeri(p.map(|p| p + 50), *p, Some(1), None)).collect::<Vec<_>>());
        let casi: [(&[Option<u32>], &[CambioMail]); 9] = [
            (&[Some(4)], &[Niente]),
            (&[Some(4), Some(4)], &[Niente, Niente]),
            (&[Some(4), Some(7)], &[Niente, Avvisa(3)]),
            (&[Some(4), Some(7), Some(8)], &[Niente, Avvisa(3), Avvisa(4)]),
            (&[Some(4), Some(7), Some(4)], &[Niente, Avvisa(3), Togli]),
            (&[Some(4), Some(7), Some(2), Some(3)], &[Niente, Avvisa(3), Togli, Avvisa(1)]),
            (&[Some(4), Some(2), Some(3)], &[Niente, Niente, Avvisa(1)]),
            (&[Some(0), Some(1)], &[Niente, Avvisa(1)]),
            (&[Some(4), Some(0), Some(2)], &[Niente, Niente, Avvisa(2)]),
        ];
        for (letti, attesi) in casi {
            assert_eq!(principale(letti), attesi, "{letti:?}");
        }
        // Un numero che manca non è zero: la base resta, e la voce anche.
        assert_eq!(serie(&[numeri(Some(4), None, None, None), Numeri::default(), numeri(Some(5), None, None, None)]), [Niente, Niente, Avvisa(1)]);
        assert_eq!(
            serie(&[numeri(Some(4), None, None, None), numeri(Some(7), None, None, None), Numeri::default(), numeri(Some(8), None, None, None)]),
            [Niente, Avvisa(3), Niente, Avvisa(4)]
        );
        // Le categorie si spengono, o si accendono: il numero è di un'altra etichetta e si riparte da lì.
        let (con, senza) = (|p| numeri(Some(9), Some(p), None, None), |i| numeri(Some(i), None, None, None));
        assert_eq!(serie(&[con(2), senza(9), senza(10)]), [Niente, Niente, Avvisa(1)]);
        assert_eq!(serie(&[senza(9), con(12), con(13)]), [Niente, Niente, Avvisa(1)]);
        assert_eq!(serie(&[con(2), con(4), senza(9), senza(9)]), [Niente, Avvisa(2), Togli, Niente], "la voce contava altro");
        assert_eq!(serie(&[con(2), Numeri::default(), senza(9)]), [Niente, Niente, Niente]);

        // Vista: la base è il numero di adesso, anche se l'ultima lettura non lo diceva.
        let mut s = Sorveglia::default();
        s.letti(&con(4), false);
        assert_eq!(s.letti(&con(7), false), Avvisa(3));
        s.letti(&Numeri::default(), true);
        s.vista(true);
        assert_eq!((s.letti(&con(7), false), s.letti(&con(8), false)), (Niente, Avvisa(1)));
        // Il numero era vecchio: vale il prossimo, che Paolo ha appena visto in Gmail.
        s.vista(false);
        assert_eq!((s.letti(&con(12), false), s.letti(&con(13), false)), (Niente, Avvisa(1)));
        assert_eq!((s.dove(), serie(&[con(2)]).len()), ("In Principale.", 1));
        s.letti(&senza(9), false);
        assert_eq!(s.dove(), "Nella Posta in arrivo.");
        // Prima di ogni lettura non inventa una base.
        let mut s = Sorveglia::default();
        s.vista(true);
        assert_eq!(s.letti(&con(7), false), Niente);

        assert_eq!([1, 2, 21].map(titolo_avviso), ["1 nuova mail", "2 nuove mail", "21 nuove mail"]);
    }

    /// Review 5: ciò che Gmail non dice non è zero.
    #[test]
    fn mail_non_disponibile() {
        for stato in [BUONO, StatoGoogle::Fuori { alle: Some(0), errore: ErroreGoogle::Rete }] {
            let r = riassunto(&stato, &Numeri::default());
            assert_eq!((r.titolo.as_str(), r.sec.as_str()), ("—", "Gmail non dice quante"));
            for t in [&r.titolo, &r.sec, &r.sec_intera, &r.r1.fatto, r.titolo_intero.as_ref().unwrap_or(&r.titolo)] {
                assert!(!t.contains("Nessuna") && !t.contains('0'), "{t}");
            }
        }
        // Le categorie sì, la Posta in arrivo no.
        let r = riassunto(&BUONO, &numeri(None, Some(2), Some(0), None));
        assert_eq!((r.titolo.as_str(), r.sec.as_str()), ("—", "Principale 2"));
        // Zero vero.
        let r = riassunto(&BUONO, &numeri(Some(0), Some(0), None, None));
        assert_eq!((r.titolo.as_str(), r.sec.as_str(), r.r1.fatto.as_str()), ("Nessuna", "da leggere", "Nessuna da leggere"));
        assert_eq!((r.titolo_intero.as_deref(), r.sec_intera.as_str()), (Some("Nessuna da leggere"), ""));
    }

    #[test]
    fn carta_e_limiti() {
        let carta = |n: Numeri| {
            let r = riassunto(&BUONO, &n);
            nei_limiti(&r);
            assert_eq!(r.azione.as_ref().map(|a| (a.id, a.testo.as_str())), Some((APRI, "Apri Gmail")));
            r
        };
        let r = carta(numeri(Some(4), Some(2), Some(2), Some(0)));
        assert_eq!((r.titolo.as_str(), r.titolo_numerico, r.sec.as_str(), r.tono), ("4", true, "Principale 2 · Aggiorn. 2", Tono::Calmo));
        assert_eq!((r.titolo_intero.as_deref(), r.r1.fatto.as_str()), (Some("4 da leggere"), "4 da leggere"));
        // Ciò che non ci sta lo dice Narrator: un numero non si taglia a metà.
        let r = carta(numeri(Some(5), Some(2), Some(2), Some(1)));
        assert_eq!((r.sec.as_str(), r.sec_intera.as_str()), ("Principale 2 · altre 3", "Principale 2 · Aggiorn. 2 · Promo 1"));
        // Le scritte fanno sempre il numero grande: se no la prima, e quante sono le altre.
        for (n, sec, narratore) in [
            // Social e Forum isola non li legge.
            (numeri(Some(5), Some(2), Some(2), None), "Principale 2 · altre 3", "Principale 2 · Aggiorn. 2"),
            (numeri(Some(5), Some(2), None, None), "Principale 2 · altre 3", "Principale 2"),
            (numeri(Some(357), Some(12), Some(300), None), "Principale 12 · altre 345", "Principale 12 · Aggiorn. 300"),
            (numeri(Some(4), Some(0), Some(2), None), "Aggiorn. 2 · altre 2", "Aggiorn. 2"),
            (numeri(Some(3), Some(2), None, None), "Principale 2 · altra 1", "Principale 2"),
            (numeri(Some(2), Some(2), Some(0), None), "Principale 2", "Principale 2"),
            // Nessuna supera il totale, ma insieme sì.
            (numeri(Some(4), Some(4), Some(2), None), "Principale 4", "Principale 4 · Aggiorn. 2"),
            // Una categoria oltre il totale conta anche altro (forse le archiviate): sulla carta nessuna.
            (numeri(Some(3), Some(512), Some(1), None), "da leggere", "Principale 512 · Aggiorn. 1"),
            (numeri(Some(3), Some(2), Some(0), Some(4)), "da leggere", "Principale 2 · Promo 4"),
            (numeri(Some(0), Some(512), None, None), "da leggere", ""),
            // Non ci sta: mai un numero tagliato.
            (numeri(Some(99_999), Some(40_000), None, None), "da leggere", "Principale 40000"),
        ] {
            let r = carta(n);
            assert_eq!((r.sec.as_str(), r.sec_intera.as_str()), (sec, narratore));
        }
        assert_eq!(carta(numeri(Some(3), Some(0), None, Some(3))).sec, "Promo 3");
        // Solo la Posta in arrivo.
        assert_eq!(carta(numeri(Some(3), None, None, None)).sec, "da leggere");
        for n in [1, 9, 10, 99, 100, 999, 1000, 9999, 10_000, 99_999, u32::MAX] {
            for n in [numeri(Some(n), Some(n), Some(n), Some(n)), numeri(Some(n), None, Some(n), None), numeri(Some(n), None, None, Some(n))] {
                carta(n);
            }
        }
        let r = carta(numeri(Some(99_999), Some(99_999), Some(99_999), Some(99_999)));
        assert_eq!((r.titolo.as_str(), r.sec.as_str()), ("99999", "Principale 99999"));
        let r = carta(numeri(Some(100_000), None, None, None));
        assert_eq!((r.titolo.as_str(), r.titolo_intero.as_deref()), ("99999+", Some("più di 99999 da leggere")));
    }

    /// Il browser che non parte si dice sulla carta, qualunque cosa mostri.
    #[test]
    fn nota_sulla_carta() {
        let pieno = numeri(Some(4), Some(2), Some(2), None);
        for (stato, n) in [(BUONO, pieno), (BUONO, numeri(Some(0), None, None, None)), (BUONO, Numeri::default()), (StatoGoogle::PrimaLettura, pieno)] {
            for nota in ["Il browser non si apre", "In prova non si apre"] {
                let prima = riassunto(&stato, &n);
                let r = con_nota(prima.clone(), nota);
                nei_limiti(&r);
                assert_eq!((r.sec.as_str(), r.sec_intera.as_str()), (nota, nota));
                assert_eq!((r.titolo, r.azione), (prima.titolo, prima.azione));
            }
        }
    }

    /// Gli stati dell'account: la frase, il pulsante e che cosa fa il resto della carta.
    #[test]
    fn carta_per_ogni_stato() {
        let pieno = numeri(Some(4), Some(2), Some(2), None);
        let fuori = |alle| StatoGoogle::Fuori { alle, errore: ErroreGoogle::Rete };
        let rifiuta = |alle| StatoGoogle::Fuori { alle, errore: ErroreGoogle::Negato };
        for (stato, titolo, sec, azione, corpo) in [
            (StatoGoogle::DaCollegare, "—", "Collega Google ›", Some((COLLEGA, "Collega")), COLLEGA),
            (StatoGoogle::NonAutorizzato, "—", "Autorizza la Mail ›", Some((COLLEGA, "Ricollega")), COLLEGA),
            (rifiuta(None), "Google rifiuta", "Vedi cosa fare ›", Some((RIPROVA, "Riprova")), COLLEGA),
            (rifiuta(Some(0)), "4", "Principale 2 · Aggiorn. 2", Some((RIPROVA, "Riprova")), APRI),
            (StatoGoogle::DaRicollegare, "—", "Ricollega Google ›", Some((COLLEGA, "Ricollega")), COLLEGA),
            (StatoGoogle::PrimaLettura, "—", MOTIVO_AVVIO, None, APRI),
            (fuori(None), "Non raggiungibile", "Non raggiungo Google", Some((RIPROVA, "Riprova")), APRI),
            (fuori(Some(0)), "4", "Principale 2 · Aggiorn. 2", Some((RIPROVA, "Riprova")), APRI),
            (BUONO, "4", "Principale 2 · Aggiorn. 2", Some((APRI, "Apri Gmail")), APRI),
        ] {
            let r = riassunto(&stato, &pieno);
            nei_limiti(&r);
            assert_eq!((r.titolo.as_str(), r.sec.as_str(), r.azione.as_ref().map(|a| (a.id, a.testo.as_str()))), (titolo, sec, azione), "{stato:?}");
            assert_eq!(del_corpo(&stato), corpo, "{stato:?}");
            if matches!(stato, StatoGoogle::Fuori { .. }) {
                let negato = matches!(stato, StatoGoogle::Fuori { errore: ErroreGoogle::Negato, .. });
                assert_eq!((r.tono, r.r1.fatto.as_str()), (Tono::Fermo, if negato { "Google rifiuta la lettura" } else { "Non raggiungo Google" }));
            }
            if stato == rifiuta(None) {
                assert_eq!(r.sec_intera, "Controlla che nel progetto su Google Cloud sia attiva Gmail API, poi riprova");
            }
        }
    }

    /// Test di sicurezza: l'email arriva da Google e non deve poter aggiungere parametri.
    #[test]
    fn indirizzo_con_email_ostile() {
        assert_eq!(indirizzo_gmail("paolo@example.com"), "https://mail.google.com/mail/?authuser=paolo%40example.com");
        for email in ["a&b=c#d@x.it", "a?b/../c@x.it", "a b\"<>\n%26@x.it", "è@x.it", ""] {
            let u = url::Url::parse(&indirizzo_gmail(email)).unwrap();
            assert_eq!((u.host_str(), u.path(), u.fragment()), (Some("mail.google.com"), "/mail/", None), "{email}");
            let parametri: Vec<(String, String)> = u.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
            assert_eq!(parametri, [("authuser".to_owned(), email.to_owned())]);
        }
    }
}
