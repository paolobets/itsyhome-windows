//! La Mail nel ponte (H3, Task 7; spec §4.8): il modulo con una vita sua ([`ModuloMail`]), la voce «N nuove
//! mail» e «Apri Gmail». Quando e come si legge lo decide `con_google`; che cosa si mostra lo dicono le
//! funzioni pure di `moduli::mail`.
//!
//! Qui ci sono solo numeri, in memoria: spento il modulo, scollegato o cambiato l'account spariscono con la
//! loro voce. Voce e carta non portano l'indirizzo di Gmail, che contiene l'email: si compone al clic (D19).

use super::con_agenda::{IN_PROVA, NON_SI_APRE};
use super::Ponte;
use crate::attenzione::{voce_mail, ID_MAIL, PULSANTE_APRI_GMAIL};
use crate::avvisi::TipoAvviso;
use crate::finestra_impostazioni::{apri_al_punto, PUNTO_GOOGLE};
use crate::moduli::mail::{self, CambioMail, Numeri, Sorveglia};
use crate::moduli::modulo::{attivo, Modulo};
use crate::moduli::{Identita, Riassunto, MAIL};
use crate::ponte::con_google::StatoGoogle;
use std::any::Any;
use std::cell::RefMut;
use std::time::Instant;

pub struct ModuloMail {
    acceso: bool,
    stato: StatoGoogle,
    numeri: Numeri,
    sorveglia: Sorveglia,
    /// Quante mail nuove dice la voce in attesa; `None` se non c'è.
    dette: Option<u32>,
    /// Perché l'ultimo clic non ha aperto Gmail; la carta lo dice fino al clic o alla lettura dopo.
    nota: Option<&'static str>,
}

impl ModuloMail {
    fn nuovo() -> ModuloMail {
        ModuloMail {
            acceso: false,
            stato: StatoGoogle::DaCollegare,
            numeri: Numeri::default(),
            sorveglia: Sorveglia::default(),
            dette: None,
            nota: None,
        }
    }

    /// Via numeri e base; la voce la toglie il prossimo `mail_segui`.
    fn dimentica(&mut self) {
        (self.numeri, self.sorveglia, self.dette, self.nota) = (Numeri::default(), Sorveglia::default(), None, None);
    }
}

impl Modulo for ModuloMail {
    fn identita(&self) -> &'static Identita {
        &MAIL
    }

    fn avvia(&mut self) {
        self.acceso = true;
    }

    fn ferma(&mut self) {
        self.acceso = false;
        self.dimentica();
    }

    fn riassunto(&self, _ora: Instant) -> Riassunto {
        let r = mail::riassunto(&self.stato, &self.numeri);
        match self.nota {
            Some(nota) => mail::con_nota(r, nota),
            None => r,
        }
    }

    /// Le azioni della carta le esegue il ponte (`mail_azione`): servono browser, rete e Impostazioni.
    fn azione(&mut self, _id: &str) -> bool {
        false
    }
}

impl Ponte {
    /// All'avvio (solo Windows, da `main`): la Mail fra i moduli vivi, avviata se è accesa.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn avvia_mail(&self) {
        let mut m = ModuloMail::nuovo();
        if self.casa.con_config(|c| attivo(&c.moduli, MAIL.id)) {
            m.avvia();
        }
        self.moduli_vivi.borrow_mut().push(Box::new(m));
        self.mail_segui();
    }

    fn mail(&self) -> Option<RefMut<'_, ModuloMail>> {
        RefMut::filter_map(self.moduli_vivi.borrow_mut(), |vivi| {
            vivi.iter_mut().find_map(|m| (m.as_mut() as &mut dyn Any).downcast_mut::<ModuloMail>())
        })
        .ok()
    }

    /// Una lettura riuscita di questa generazione (D17); chi chiama poi fa `mail_segui`. Se il numero sale
    /// ancora la voce si toglie e si rimette, così si fa notare; se scende cambia solo ciò che dice.
    pub(super) fn mail_letta(&self, numeri: &Numeri, ora: Instant) {
        let (prima, dette, dove) = {
            let Some(mut m) = self.mail().filter(|m| m.acceso) else { return };
            m.numeri = *numeri;
            let prima = m.dette;
            match m.sorveglia.letti(numeri, prima.is_some()) {
                CambioMail::Niente => {}
                CambioMail::Avvisa(n) => m.dette = Some(n),
                CambioMail::Togli => m.dette = None,
            }
            (prima, m.dette, m.sorveglia.dove())
        };
        let Some(n) = dette.filter(|_| dette != prima) else { return };
        if Some(n) > prima {
            self.togli_voce(ID_MAIL);
        }
        self.metti_voce_tipo_alle(voce_mail(mail::titolo_avviso(n), dove, ora), Some(TipoAvviso::MailNuove), true, ora);
    }

    /// L'account non è più quello: via numeri, base e voce. Chi chiama poi fa `mail_segui`.
    pub(super) fn mail_dimentica(&self) {
        if let Some(mut m) = self.mail() {
            m.dimentica();
        }
    }

    /// Perché Gmail non si è aperto, o nulla; chi chiama poi fa `mail_segui`.
    pub(super) fn mail_nota(&self, nota: Option<&'static str>) {
        if let Some(mut m) = self.mail() {
            m.nota = nota;
        }
    }

    /// Qualcosa è cambiato (lettura, account, interruttore): la carta, e la voce se non vale più.
    pub(super) fn mail_segui(&self) {
        let stato = self.google_stato(MAIL.id);
        let senza_voce = match self.mail() {
            Some(mut m) => {
                m.stato = stato;
                m.dette.is_none()
            }
            None => return,
        };
        if senza_voce {
            self.togli_voce(ID_MAIL);
        }
        self.moduli_aggiorna(MAIL.id);
    }

    /// Un'azione della carta.
    pub(super) fn mail_azione(&self, azione: &str) {
        match azione {
            mail::COLLEGA => apri_al_punto(PUNTO_GOOGLE, || self.chiedi_impostazioni()),
            mail::RIPROVA => self.google_leggi_adesso(MAIL.id),
            mail::APRI => self.mail_apri_e_chiudi(),
            _ => eprintln!("azione della Mail sconosciuta"),
        }
    }

    /// Il clic sulla carta, fuori dal pulsante: Gmail, o Account Google se è da collegare o se Google rifiuta.
    pub(super) fn mail_corpo(&self) {
        let azione = self.mail().map(|m| mail::del_corpo(&m.stato));
        if let Some(azione) = azione {
            self.mail_azione(azione);
        }
    }

    /// Un pulsante della voce: aperta o archiviata, se ne va e la base sale. Se il browser non parte resta.
    /// Il secondo di due clic trova la voce già via, e non riapre Gmail.
    pub(super) fn mail_azione_voce(&self, pulsante: &str) {
        if self.mail().is_none_or(|m| m.dette.is_none()) {
            return;
        }
        if pulsante != PULSANTE_APRI_GMAIL || self.mail_apri() {
            self.mail_vista();
        }
    }

    /// Come un collegamento: se il browser parte il pannello si chiude, e un secondo clic intanto non apre
    /// di nuovo.
    fn mail_apri_e_chiudi(&self) {
        if self.collegamento_aperto.get() || !self.mail_apri() {
            return;
        }
        self.mail_vista();
        self.collegamento_aperto.set(true);
        if let Some(chiudi) = self.chiudi_pannello.borrow().as_ref() {
            chiudi();
        }
    }

    /// Paolo sa quante sono: la base è il numero di adesso, e la voce non serve più.
    fn mail_vista(&self) {
        let aggiornato = matches!(self.google_stato(MAIL.id), StatoGoogle::Buono { .. });
        if let Some(mut m) = self.mail() {
            m.sorveglia.vista(aggiornato);
            m.dette = None;
        }
        self.mail_segui();
    }

    /// Il solo punto della Mail che apre il browser; in prova non apre nulla. Se non si apre lo dice la carta.
    /// L'errore non si ripete: può nominare l'account.
    fn mail_apri(&self) -> bool {
        let nota = if self.google_in_prova() { Some(IN_PROVA) } else { (!self.mail_al_browser()).then_some(NON_SI_APRE) };
        self.mail_nota(nota);
        self.mail_segui();
        nota.is_none()
    }

    fn mail_al_browser(&self) -> bool {
        let gmail = self.casa.con_config(|c| mail::indirizzo_gmail(&c.google.email));
        let apri = self.apri_url.borrow().clone();
        let aperto = apri(&gmail).is_ok();
        if !aperto {
            eprintln!("mail: il browser non parte");
        }
        aperto
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::arbitro::Mostra;
    use crate::attenzione::{Livello, PULSANTE_HO_CAPITO};
    use crate::finestra_impostazioni::punto_in_attesa;
    use crate::moduli::mail::test::numeri;
    use crate::moduli::registro::{Registro, MOTIVO_AVVIO};
    use crate::moduli::{AGENDA, AGENTI, CASA, COLLEGAMENTI, FOCUS, PC};
    use crate::ponte::con_agenda::test::{prova, Prova, COLLEGATO};
    use crate::ponte::con_google::test::{ricollega, server_a_turno};
    use crate::ponte::con_google::{esegui, Credenziali, EsitoGoogle, EsitoLettura, Impegni, LavoroGoogle, Lettura, LetturaMail};
    use crate::sistema::cassaforte::{Cassaforte, CassaforteMemoria, NomeSegreto};
    use api_google::{Accesso, ErroreGoogle, Segreto};
    use chrono::DateTime;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    const GMAIL: &str = "https://mail.google.com/mail/?authuser=paolo%40example.com";

    type Gesto<'a> = &'a dyn Fn(&Prova);

    /// Lo stesso account, col solo permesso della Mail.
    fn solo_mail() -> String {
        COLLEGATO.replace(r#""agenda":true"#, r#""agenda":false"#)
    }

    /// Il ponte di `con_agenda::test`, con la Mail.
    fn con_mail(config: &str) -> Prova {
        let s = prova(config);
        s.p.usa_registro(Registro::con_moduli(&[], &[&AGENTI, &FOCUS, &CASA, &PC, &COLLEGAMENTI, &AGENDA, &MAIL]));
        s.p.avvia_mail();
        s
    }

    fn arriva(s: &Prova, generazione: u64, mail: LetturaMail) {
        let esito = EsitoLettura { agenda: None, rotta: false, mail: Some(mail) };
        s.p.google_arrivato(generazione, EsitoGoogle::Letto(esito), Instant::now());
    }

    /// Un giro che legge `principale` mail da leggere in Principale, e 10 in tutto di più.
    fn legge(s: &Prova, unix: i64, principale: u32) {
        s.giro(unix);
        let g = s.partita().expect("una lettura");
        arriva(s, g, LetturaMail::Letta(Ok(numeri(Some(principale + 10), Some(principale), None, None))));
    }

    /// (titolo, riga, azione) della carta.
    fn carta(s: &Prova) -> (String, String, Option<&'static str>) {
        let r = s.p.mail().expect("il modulo").riassunto(Instant::now());
        (r.titolo, r.sec, r.azione.map(|a| a.id))
    }

    fn voce(s: &Prova) -> Option<String> {
        s.p.attese.borrow().voce(ID_MAIL).map(|v| v.titolo.clone())
    }

    fn toast() -> usize {
        crate::sistema::notifiche::CHIAMATE_PROVA.with(Cell::get)
    }

    fn segreto(v: &str) -> Segreto {
        Segreto::nuovo(v.as_bytes().to_vec())
    }

    /// Una lettura vera, col refresh token in cassaforte, contro un server che risponde a turno; dà anche
    /// la prima riga di ogni richiesta. Il server deve ricevere tutte e sole le richieste previste.
    fn dal_server(agenda: bool, mail: bool, bloccato: impl Fn() -> bool, risposte: Vec<(u16, &'static str)>) -> (EsitoLettura, Vec<String>) {
        let da = DateTime::from_timestamp(1_600_000_000, 0).unwrap();
        let (base, google) = server_a_turno(risposte);
        let cassaforte = Arc::new(CassaforteMemoria::nuova());
        cassaforte.salva(NomeSegreto::GoogleRefresh, &segreto("1//finto")).unwrap();
        let lavoro = LavoroGoogle::Leggi {
            lettura: Lettura { agenda: agenda.then(|| (da, da + Duration::from_secs(3600))), mail },
            accesso: Arc::new(Accesso::vuoto()),
            credenziali: Credenziali::Vere { client_id: "123-finto.apps.googleusercontent.com".into(), cassaforte },
        };
        let EsitoGoogle::Letto(e) = esegui(lavoro, || api_google::finto(&base).unwrap(), bloccato) else { panic!("letto") };
        let fine = Instant::now() + Duration::from_secs(5);
        while !google.is_finished() && Instant::now() < fine {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(google.is_finished(), "richieste in meno del previsto");
        let righe = google.join().unwrap().iter().map(|r| r.lines().next().unwrap().to_owned()).collect();
        (e, righe)
    }

    const TOKEN: (u16, &str) = (200, r#"{"access_token":"ya29.nuovo","expires_in":3600,"token_type":"Bearer"}"#);
    const NIENTE: (u16, &str) = (200, r#"{"items":[]}"#);

    /// D11 e D21: 2 minuti se Paolo c'è, 10 se è via. A schermo bloccato nessuna richiesta a Gmail; l'Agenda
    /// si legge lo stesso.
    #[test]
    fn passo_per_presenza() {
        let via = |s| Some(Duration::from_secs(s));
        for (inattivo, minuti) in [(None, 2), (via(0), 2), (via(599), 2), (via(600), 10), (via(7200), 10)] {
            let s = con_mail(&solo_mail());
            let t = s.adesso.get();
            let giro = |unix| {
                s.p.google_controlla_alle(unix, Instant::now(), inattivo);
                s.partita()
            };
            let g = giro(t).expect("mai letta: subito");
            arriva(&s, g, LetturaMail::Letta(Ok(numeri(Some(4), None, None, None))));
            for unix in (t + 5..t + minuti * 60).step_by(5) {
                assert_eq!(giro(unix), None, "{inattivo:?}: presto a {}", unix - t);
            }
            let g = giro(t + minuti * 60).expect("alla scadenza");
            // Saltata: non è un errore, i numeri restano e si riprova alla scadenza dopo.
            arriva(&s, g, LetturaMail::Saltata);
            assert_eq!((carta(&s).0.as_str(), s.p.google_stato("mail")), ("4", StatoGoogle::Buono { alle: t, saltati: 0 }));
            for unix in (t + minuti * 60 + 5..t + 2 * minuti * 60).step_by(5) {
                assert_eq!(giro(unix), None, "{inattivo:?}: dopo una saltata");
            }
            assert!(giro(t + 2 * minuti * 60).is_some());
        }

        // Bloccato: il server riceve solo le richieste dell'Agenda, e nemmeno il token se c'è solo la Mail.
        let chieste = Cell::new(0);
        let bloccato = || {
            chieste.set(chieste.get() + 1);
            true
        };
        let (e, righe) = dal_server(true, true, bloccato, vec![TOKEN, NIENTE]);
        assert!(matches!(e.agenda, Some(Ok(_))) && matches!(e.mail, Some(LetturaMail::Saltata)));
        assert!(righe[0].starts_with("POST /token") && righe[1].contains("calendarList"), "{righe:?}");
        let (e, righe) = dal_server(false, true, bloccato, vec![]);
        assert!(e.agenda.is_none() && matches!(e.mail, Some(LetturaMail::Saltata)) && righe.is_empty());
        assert_eq!(chieste.get(), 2);
        // Se la Mail non è scaduta non si chiede nemmeno.
        let (e, _) = dal_server(true, false, || panic!("chiesto lo schermo"), vec![TOKEN, NIENTE]);
        assert!(e.mail.is_none());
        // La finta che vale «presente» legge anche a schermo bloccato (la misura del Task 8).
        for presente in [false, true] {
            let (base, google) = server_a_turno(if presente { vec![(200, r#"{"threadsUnread":1}"#); 4] } else { vec![] });
            let lavoro = LavoroGoogle::Leggi {
                lettura: Lettura { agenda: None, mail: true },
                accesso: Arc::new(Accesso::vuoto()),
                credenziali: Credenziali::Finte { base, token: Arc::new(segreto("finta-1")), presente },
            };
            let EsitoGoogle::Letto(e) = esegui(lavoro, || panic!("andato da Google"), || true) else { panic!("letto") };
            assert_eq!(matches!(e.mail, Some(LetturaMail::Letta(Ok(_)))), presente);
            assert!(matches!(e.mail, Some(LetturaMail::Saltata)) != presente);
            assert_eq!(google.join().unwrap().len(), if presente { 4 } else { 0 });
        }
    }

    /// Quattro letture piccole, un accesso solo per tutto il giro; ciò che manca resta «non si sa».
    #[test]
    fn i_numeri_dal_server() {
        const QUATTRO: (u16, &str) = (200, r#"{"threadsUnread":4}"#);
        const DUE: (u16, &str) = (200, r#"{"threadsUnread":2}"#);
        const VUOTA: (u16, &str) = (200, "{}");
        const NON_C_E: (u16, &str) = (404, "{}");
        let (e, righe) = dal_server(true, true, || false, vec![TOKEN, NIENTE, QUATTRO, DUE, NON_C_E, VUOTA]);
        assert!(matches!(e.agenda, Some(Ok(_))));
        let Some(LetturaMail::Letta(Ok(n))) = e.mail else { panic!("letta") };
        assert!(n == numeri(Some(4), Some(2), None, None), "un'etichetta che non c'è non ferma le altre");
        let etichette = ["INBOX", "CATEGORY_PERSONAL", "CATEGORY_UPDATES", "CATEGORY_PROMOTIONS"];
        for (riga, etichetta) in righe[2..].iter().zip(etichette) {
            assert!(riga.starts_with(&format!("GET /gmail/v1/users/me/labels/{etichetta}?")), "{riga}");
        }
        // Un errore vero, o la Posta in arrivo che non c'è, è una lettura non riuscita.
        for (risposte, errore) in [
            (vec![TOKEN, NON_C_E], ErroreGoogle::Servizio(404)),
            (vec![TOKEN, QUATTRO, (500, "{}")], ErroreGoogle::Servizio(500)),
            (vec![TOKEN, QUATTRO, DUE, (429, "{}")], ErroreGoogle::TroppeRichieste),
        ] {
            let (e, _) = dal_server(false, true, || false, risposte);
            assert!(matches!(e.mail, Some(LetturaMail::Letta(Err(x))) if x == errore), "{errore:?}");
        }
        // Un 401 su un accesso appena rinnovato: non si insiste.
        let (e, _) = dal_server(false, true, || false, vec![TOKEN, QUATTRO, (401, "{}")]);
        assert!(matches!(e.mail, Some(LetturaMail::Letta(Err(ErroreGoogle::AccessoScaduto)))));
        // L'accesso di un giro prima che scade a metà delle quattro: si rinnova e si rileggono tutte.
        let (base, google) = server_a_turno(vec![TOKEN, QUATTRO, DUE, DUE, DUE, QUATTRO, (401, "{}"), TOKEN, DUE, QUATTRO, DUE, DUE]);
        let cassaforte = Arc::new(CassaforteMemoria::nuova());
        cassaforte.salva(NomeSegreto::GoogleRefresh, &segreto("1//finto")).unwrap();
        let accesso = Arc::new(Accesso::vuoto());
        for (inbox, personal) in [(4, 2), (2, 4)] {
            let lavoro = LavoroGoogle::Leggi {
                lettura: Lettura { agenda: None, mail: true },
                accesso: accesso.clone(),
                credenziali: Credenziali::Vere { client_id: "123-finto.apps.googleusercontent.com".into(), cassaforte: cassaforte.clone() },
            };
            let EsitoGoogle::Letto(e) = esegui(lavoro, || api_google::finto(&base).unwrap(), || false) else { panic!("letto") };
            let Some(LetturaMail::Letta(Ok(n))) = e.mail else { panic!("letta") };
            assert!(n == numeri(Some(inbox), Some(personal), Some(2), Some(2)), "mai numeri di due giri mescolati");
        }
        let righe = google.join().unwrap();
        assert_eq!(righe.iter().filter(|r| r.starts_with("POST /token")).count(), 2);
        // L'errore di una non ferma l'altra.
        let (e, _) = dal_server(true, true, || false, vec![TOKEN, (500, "{}"), QUATTRO, DUE, DUE, DUE]);
        assert!(matches!(e.agenda, Some(Err(ErroreGoogle::Servizio(500)))) && matches!(e.mail, Some(LetturaMail::Letta(Ok(_)))));
        let (e, _) = dal_server(true, true, || false, vec![TOKEN, NIENTE, (500, "{}")]);
        assert!(matches!(e.agenda, Some(Ok(_))) && matches!(e.mail, Some(LetturaMail::Letta(Err(_)))));
    }

    /// D12: l'errore di un modulo non tocca l'altro; i numeri di prima restano, con «Riprova».
    #[test]
    fn errori_separati_e_riprova() {
        let s = con_mail(COLLEGATO);
        let t = s.adesso.get();
        let esito = |g, agenda: Result<Impegni, ErroreGoogle>, mail| {
            let esito = EsitoLettura { agenda: Some(agenda), rotta: false, mail: Some(LetturaMail::Letta(mail)) };
            s.p.google_arrivato(g, EsitoGoogle::Letto(esito), Instant::now());
        };
        assert_eq!(carta(&s), ("—".into(), MOTIVO_AVVIO.into(), None));
        s.giro(t);
        let g = s.partita().unwrap();
        esito(g, Ok(Impegni::default()), Err(ErroreGoogle::Rete));
        assert_eq!(s.p.google_stato("agenda"), StatoGoogle::Buono { alle: t, saltati: 0 });
        assert_eq!(carta(&s), ("Non raggiungibile".into(), "Non raggiungo Google".into(), Some(mail::RIPROVA)));
        s.p.azione_modulo("mail", mail::RIPROVA);
        let g = s.partita().expect("subito");
        arriva(&s, g, LetturaMail::Letta(Ok(numeri(Some(4), Some(2), None, None))));
        assert_eq!(carta(&s), ("4".into(), "Principale 2 · altre 2".into(), Some(mail::APRI)));
        // Il pannello aperto rilegge tutt'e due: solo l'Agenda non va.
        s.p.google_ricomincia();
        s.giro(t + 60);
        let g = s.partita().unwrap();
        esito(g, Err(ErroreGoogle::Rete), Ok(numeri(Some(5), Some(2), None, None)));
        assert!(matches!(s.p.google_stato("agenda"), StatoGoogle::Fuori { .. }));
        assert_eq!(carta(&s).0, "5");
        // Fallita con dei numeri: restano, anche per il clic.
        s.p.google_ricomincia();
        s.giro(t + 120);
        let g = s.partita().unwrap();
        esito(g, Ok(Impegni::default()), Err(ErroreGoogle::Servizio(500)));
        assert_eq!(carta(&s), ("5".into(), "Principale 2 · altre 3".into(), Some(mail::RIPROVA)));
        // L'accesso morto trovato dalla sola Mail ferma tutto, con una voce sola.
        s.p.google_ricomincia();
        s.giro(t + 180);
        let g = s.partita().unwrap();
        esito(g, Ok(Impegni::default()), Err(ErroreGoogle::ConcessioneScaduta));
        assert_eq!((s.voci_ricollega(), carta(&s)), (1, ("—".into(), "Ricollega Google ›".into(), Some(mail::COLLEGA))));
        s.giro(t + 7200);
        assert_eq!(s.partita(), None);
        s.p.su_apri_impostazioni(|| {});
        for gesto in [&|| s.p.azione_modulo("mail", mail::COLLEGA) as (), &|| s.p.corpo_carta("mail")] as [&dyn Fn(); 2] {
            punto_in_attesa();
            gesto();
            assert_eq!(punto_in_attesa(), Some(PUNTO_GOOGLE));
        }
        assert!(s.aperti.borrow().is_empty());
    }

    /// Google rifiuta (403): la carta della Mail porta alla sezione, e la sezione dice che cosa controllare,
    /// a finestra aperta, finché è vero e solo per un modulo acceso.
    #[test]
    fn google_rifiuta_si_dice_nella_sezione() {
        use slint::ComponentHandle;
        const RIFIUTO_AGENDA: &str = "Google rifiuta la lettura dell'Agenda. Controlla che nel progetto su Google Cloud sia attiva Google Calendar API: isola riprova da sola.";
        const RIFIUTO_MAIL: &str = "Google rifiuta la lettura della Mail. Controlla che nel progetto su Google Cloud sia attiva Gmail API: isola riprova da sola.";
        let s = con_mail(COLLEGATO);
        let f = crate::FinestraImpostazioni::new().unwrap();
        *s.p.finestra.borrow_mut() = f.as_weak();
        s.p.collega_google(&f);
        let t = s.adesso.get();
        let legge = |unix, agenda: Result<(), ErroreGoogle>, mail: Result<Numeri, ErroreGoogle>| {
            s.p.google_ricomincia();
            s.giro(unix);
            let g = s.partita().expect("una lettura");
            let esito = EsitoLettura { agenda: Some(agenda.map(|()| Impegni::default())), rotta: false, mail: Some(LetturaMail::Letta(mail)) };
            s.p.google_arrivato(g, EsitoGoogle::Letto(esito), Instant::now());
        };
        let sezione = || {
            assert!(!f.get_google_esito_errore() && !f.get_google_ricollega(), "non è un errore, e ricollegare non serve");
            f.get_google_esito().to_string()
        };
        let quattro = || Ok(numeri(Some(4), None, None, None));
        assert_eq!(sezione(), "");

        legge(t, Ok(()), Err(ErroreGoogle::Negato));
        assert_eq!(sezione(), RIFIUTO_MAIL);
        s.p.su_apri_impostazioni(|| {});
        punto_in_attesa();
        s.p.corpo_carta("mail");
        assert_eq!((punto_in_attesa(), s.aperti.borrow().len()), (Some(PUNTO_GOOGLE), 0), "la carta porta alla spiegazione");

        legge(t + 60, Err(ErroreGoogle::Negato), Err(ErroreGoogle::Negato));
        assert_eq!(sezione(), format!("{RIFIUTO_AGENDA} {RIFIUTO_MAIL}"));
        s.p.cambia_modulo_attivo("mail", false);
        assert_eq!(sezione(), RIFIUTO_AGENDA, "modulo spento");
        s.p.cambia_modulo_attivo("mail", true);
        legge(t + 120, Ok(()), quattro());
        assert_eq!(sezione(), "", "letti: la frase se ne va");
        legge(t + 180, Ok(()), Err(ErroreGoogle::Rete));
        assert_eq!(sezione(), "", "non è un rifiuto");

        // Coi numeri di prima il clic apre ancora Gmail, ma la sezione lo dice lo stesso.
        legge(t + 240, Ok(()), quattro());
        legge(t + 300, Ok(()), Err(ErroreGoogle::Negato));
        assert_eq!(sezione(), RIFIUTO_MAIL);
        s.p.corpo_carta("mail");
        assert_eq!(*s.aperti.borrow(), [GMAIL]);

        // Dopo il permesso che manca; e mentre ci si ricollega non si dice.
        s.p.casa.aggiorna_config(|c| c.google.agenda = false);
        s.p.google_riempi_aperta();
        let esito = f.get_google_esito().to_string();
        assert!(esito.starts_with("Manca il permesso per l'Agenda.") && esito.ends_with(&format!(" {RIFIUTO_MAIL}")), "{esito}");
        f.invoke_google_collega();
        assert!(f.get_google_attesa());
        assert_eq!(f.get_google_esito(), "");
    }

    /// Con la pagina dell'Agenda aperta, una lettura della sola Mail non lascia «Provo…» appeso.
    #[test]
    fn la_sola_mail_non_lascia_provo_sulla_pagina() {
        use crate::ponte::con_agenda::test::sulla_pagina;
        let s = con_mail(COLLEGATO);
        let p = sulla_pagina(&s);
        for (minuti, errore) in [(0, ErroreGoogle::Rete), (60, ErroreGoogle::Negato)] {
            s.giro(s.adesso.get() + minuti * 60);
            let g = s.partita().unwrap();
            s.arriva(g, Err(errore));
            let azione = || (p.get_agenda_stato().azione_testo.to_string(), p.get_agenda_stato().azione_occupata);
            assert_eq!(azione(), ("Riprova".into(), false));
            for esito in [LetturaMail::Letta(Ok(numeri(Some(4), None, None, None))), LetturaMail::Letta(Err(ErroreGoogle::Rete)), LetturaMail::Saltata] {
                s.p.google_leggi_adesso("mail");
                assert_eq!(azione(), ("Provo…".into(), true));
                let g = s.partita().unwrap();
                arriva(&s, g, esito);
                assert_eq!(azione(), ("Riprova".into(), false), "{errore:?}");
            }
        }
    }

    /// D17, D18: la voce segue il numero, e porta solo quello.
    #[test]
    fn la_voce_segue_il_numero() {
        let s = con_mail(&solo_mail());
        let t = s.adesso.get();
        let creata = || s.p.attese.borrow().voce(ID_MAIL).map(|v| v.creata);
        legge(&s, t, 4);
        assert_eq!(voce(&s), None, "la prima è la base");
        legge(&s, t + 120, 7);
        assert_eq!(voce(&s).as_deref(), Some("3 nuove mail"));
        let prima = creata();
        legge(&s, t + 240, 7);
        assert_eq!((voce(&s).as_deref(), creata()), (Some("3 nuove mail"), prima), "la stessa");
        legge(&s, t + 360, 8);
        assert_eq!(voce(&s).as_deref(), Some("4 nuove mail"));
        assert!(creata() > prima, "tolta e rimessa");
        // Lette in parte: la voce dice il numero giusto, senza farsi notare di nuovo.
        let prima = creata();
        legge(&s, t + 480, 5);
        assert_eq!((voce(&s).as_deref(), creata()), (Some("1 nuova mail"), prima));
        legge(&s, t + 600, 4);
        assert_eq!(voce(&s), None);
        // Archiviata: la base è il numero di adesso.
        legge(&s, t + 720, 6);
        s.p.azione(ID_MAIL, PULSANTE_HO_CAPITO);
        assert_eq!(voce(&s), None);
        legge(&s, t + 840, 6);
        assert_eq!(voce(&s), None, "archiviata non torna");
        legge(&s, t + 960, 7);
        assert_eq!(voce(&s).as_deref(), Some("1 nuova mail"));
        assert!(s.aperti.borrow().is_empty());
        let attese = s.p.attese.borrow();
        let v = attese.voce(ID_MAIL).unwrap();
        assert_eq!((v.livello, v.destinazione, v.fonte.modulo()), (Livello::Informazione, "panoramica", "mail"));
        assert_eq!(v.dettaglio, "In Principale.");
        let pulsanti: Vec<(&str, &str)> = v.pulsanti.iter().map(|b| (b.id.as_str(), b.testo.as_str())).collect();
        assert_eq!(pulsanti, [(PULSANTE_APRI_GMAIL, "Apri Gmail"), (PULSANTE_HO_CAPITO, "Archivia")]);
        assert!(!format!("{v:?}").contains("example.com"), "l'indirizzo non viaggia nella voce");
    }

    /// Con le categorie spente la voce dice da dove conta.
    #[test]
    fn la_voce_senza_categorie() {
        let s = con_mail(&solo_mail());
        for (i, n) in [4, 5].into_iter().enumerate() {
            s.giro(s.adesso.get() + 120 * i as i64);
            let g = s.partita().unwrap();
            arriva(&s, g, LetturaMail::Letta(Ok(numeri(Some(n), None, None, None))));
        }
        let attese = s.p.attese.borrow();
        let v = attese.voce(ID_MAIL).unwrap();
        assert_eq!((v.titolo.as_str(), v.dettaglio.as_str()), ("1 nuova mail", "Nella Posta in arrivo."));
    }

    /// Con Google che non risponde il numero di isola è vecchio: aperto Gmail, si conta dal prossimo.
    #[test]
    fn vista_con_un_numero_vecchio() {
        for gesto in [&(|s: &Prova| s.p.corpo_carta("mail")) as Gesto, &|s: &Prova| s.p.azione(ID_MAIL, PULSANTE_HO_CAPITO)] {
            let s = con_mail(&solo_mail());
            let t = s.adesso.get();
            legge(&s, t, 4);
            legge(&s, t + 120, 6);
            s.giro(t + 240);
            let g = s.partita().unwrap();
            arriva(&s, g, LetturaMail::Letta(Err(ErroreGoogle::Rete)));
            assert_eq!(voce(&s).as_deref(), Some("2 nuove mail"));
            gesto(&s);
            assert_eq!(voce(&s), None);
            legge(&s, t + 1000, 11);
            assert_eq!(voce(&s), None, "le ha già viste in Gmail");
            legge(&s, t + 1120, 12);
            assert_eq!(voce(&s).as_deref(), Some("1 nuova mail"));
        }
    }

    #[test]
    fn apri_gmail_da_carta_corpo_e_voce() {
        let gesti: [(&str, Gesto, usize); 3] = [
            ("pulsante", &|s| s.p.azione_modulo("mail", mail::APRI), 1),
            ("corpo", &|s| s.p.corpo_carta("mail"), 1),
            ("voce", &|s| s.p.azione(ID_MAIL, PULSANTE_APRI_GMAIL), 0),
        ];
        for (nome, gesto, chiude) in gesti {
            let s = con_mail(&solo_mail());
            let t = s.adesso.get();
            let chiusure = Rc::new(Cell::new(0));
            let c = chiusure.clone();
            s.p.su_chiudi_pannello(move || c.set(c.get() + 1));
            legge(&s, t, 4);
            legge(&s, t + 120, 7);
            assert_eq!(voce(&s).as_deref(), Some("3 nuove mail"));
            gesto(&s);
            gesto(&s);
            assert_eq!((s.aperti.borrow().as_slice(), chiusure.get()), ([GMAIL.to_owned()].as_slice(), chiude), "{nome}");
            assert_eq!(voce(&s), None, "{nome}");
            legge(&s, t + 240, 7);
            assert_eq!(voce(&s), None, "{nome}: la base è salita");
            legge(&s, t + 360, 8);
            assert_eq!(voce(&s).as_deref(), Some("1 nuova mail"), "{nome}");
        }
        // Il browser non parte: la voce resta, e il pannello anche.
        let s = con_mail(&solo_mail());
        let t = s.adesso.get();
        s.p.su_chiudi_pannello(|| panic!("il pannello resta"));
        s.p.su_apri_url(|_| Err("no".into()));
        legge(&s, t, 4);
        legge(&s, t + 120, 7);
        for (_, gesto, _) in gesti {
            gesto(&s);
            assert_eq!(voce(&s).as_deref(), Some("3 nuove mail"));
            assert_eq!((carta(&s).0.as_str(), carta(&s).1.as_str()), ("17", "Il browser non si apre"));
            // Fino alla lettura dopo, anche se non riesce; una saltata non è una lettura.
            s.giro(s.adesso.get() + 1000);
            let g = s.partita().unwrap();
            arriva(&s, g, LetturaMail::Saltata);
            assert_eq!(carta(&s).1, "Il browser non si apre");
            s.giro(s.adesso.get() + 1000);
            let g = s.partita().unwrap();
            arriva(&s, g, LetturaMail::Letta(Err(ErroreGoogle::Rete)));
            assert_eq!(carta(&s).1, "Principale 7 · altre 10");
        }
        // O fino al clic che riesce.
        s.p.corpo_carta("mail");
        s.p.su_apri_url(|_| Ok(()));
        s.p.su_chiudi_pannello(|| {});
        s.p.corpo_carta("mail");
        assert_eq!(carta(&s).1, "Principale 7 · altre 10");
        // Con la finta attiva non si apre nulla: porterebbe al Gmail vero.
        let s = con_mail(&solo_mail());
        s.p.google_usa_ambiente(|n| match n {
            "ITSYHOME_GOOGLE_BASE" => Some("http://127.0.0.1:9".into()),
            "ITSYHOME_GOOGLE_TOKEN" => Some("finta-1".into()),
            crate::avvio::VAR_CARTELLA => Some("C:/prova".into()),
            _ => None,
        });
        legge(&s, t, 4);
        legge(&s, t + 120, 7);
        for (_, gesto, _) in gesti {
            gesto(&s);
            assert_eq!(carta(&s).1, "In prova non si apre");
        }
        assert!(s.aperti.borrow().is_empty() && voce(&s).is_some());
    }

    /// Il clic sulla carta, dal pannello vero: la Mail non ha una pagina.
    #[test]
    fn corpo_della_carta_dal_pannello() {
        use i_slint_backend_testing::ElementHandle;
        use slint::{ComponentHandle, Model};
        let s = con_mail(&solo_mail());
        legge(&s, s.adesso.get(), 4);
        let pn = crate::Pannello::new().unwrap();
        s.p.riempi(&pn);
        s.p.pannello_aperto(&pn);
        pn.set_aperto(true);
        pn.show().unwrap();
        let m = pn.get_moduli().iter().find(|m| m.id == "mail").expect("la carta");
        assert_eq!(m.narratore, "Mail, 14 da leggere, Principale 4, modulo 7 di 7, azione: Apri Gmail");
        ElementHandle::find_by_accessible_label(&pn, &m.narratore).next().expect("la carta").invoke_accessible_default_action();
        assert_eq!(*s.aperti.borrow(), [GMAIL]);
    }

    /// §3.4: solo pillola, 5 s, niente notifica di Windows né suono; durante il Focus non passa.
    #[test]
    fn avviso_secondo_le_regole() {
        let suoni = || crate::sistema::suoni::SUONI_PROVA.with(Cell::get);
        for focus in [false, true] {
            let s = con_mail(&solo_mail());
            s.p.non_disturbare_solo_focus(focus);
            s.p.non_disturbare(focus);
            let t = s.adesso.get();
            let prima = (toast(), suoni());
            legge(&s, t, 4);
            legge(&s, t + 120, 7);
            assert_eq!((toast(), suoni()), prima);
            let attese = s.p.attese.borrow();
            assert_eq!(attese.tipo(ID_MAIL), Some(TipoAvviso::MailNuove));
            let creata = attese.voce(ID_MAIL).unwrap().creata;
            assert!(attese.ordinate().iter().any(|v| v.id == ID_MAIL), "in Coda sempre");
            drop(attese);
            let mostra = |dopo: u64| {
                s.p.aggiorna_umore_a(creata + Duration::from_millis(dopo));
                s.p.mostrato.borrow().as_ref().map(|v| v.mostra.clone()).unwrap()
            };
            let riposo = Mostra::Riposo { puntino: Some(Livello::Informazione) };
            let larga = if focus { riposo.clone() } else { Mostra::Attenzione { voce_id: ID_MAIL.into() } };
            assert_eq!([mostra(1000), mostra(4900), mostra(5000)], [larga.clone(), larga, riposo], "Focus {focus}");
        }
    }

    /// Test di sicurezza: di un account che non c'è più, o di un modulo spento, non resta nulla.
    #[test]
    fn scollegato_o_spento_si_svuota() {
        let altro = |s: &Prova| ricollega(s, "altro@example.com", true, true);
        let senza_mail = |s: &Prova| ricollega(s, "paolo@example.com", true, false);
        let gesti: [(&str, Gesto, &str); 4] = [
            ("scollegato", &|s| s.p.google_scollega(), "Collega Google ›"),
            ("spento", &|s| s.p.cambia_modulo_attivo("mail", false), MOTIVO_AVVIO),
            ("altro account", &altro, MOTIVO_AVVIO),
            ("permesso tolto", &senza_mail, "Autorizza la Mail ›"),
        ];
        for (nome, gesto, riga) in gesti {
            let s = con_mail(&solo_mail());
            let t = s.adesso.get();
            legge(&s, t, 4);
            legge(&s, t + 120, 7);
            s.giro(t + 240);
            let in_volo = s.partita().expect("una lettura in corso");
            assert!(voce(&s).is_some());
            gesto(&s);
            s.lavori.borrow_mut().clear(); // le revoche
            let vuoto = |quando: &str| {
                assert_eq!(voce(&s), None, "{nome}, {quando}");
                assert!(s.p.mail().unwrap().numeri == Numeri::default(), "{nome}, {quando}");
                assert_eq!(carta(&s).1, riga, "{nome}, {quando}");
            };
            vuoto("subito");
            // La lettura partita prima non rimette nulla.
            arriva(&s, in_volo, LetturaMail::Letta(Ok(numeri(Some(30), Some(20), None, None))));
            vuoto("arrivata la lettura in corso");
            s.lavori.borrow_mut().clear();
        }
        // Riacceso, o con l'altro account, il primo numero è di nuovo la base.
        for spento in [true, false] {
            let s = con_mail(&solo_mail());
            let t = s.adesso.get();
            legge(&s, t, 4);
            if spento {
                s.p.cambia_modulo_attivo("mail", false);
                s.p.cambia_modulo_attivo("mail", true);
            } else {
                ricollega(&s, "altro@example.com", false, true);
                s.lavori.borrow_mut().clear();
            }
            legge(&s, t + 5, 9);
            assert_eq!((voce(&s), carta(&s).0.as_str()), (None, "19"));
        }
    }

    /// Ricollegando lo stesso account numeri, base e voce restano: nessun avviso falso, nessuno perso.
    #[test]
    fn stesso_account_tiene_i_numeri() {
        let s = con_mail(&solo_mail());
        let t = s.adesso.get();
        legge(&s, t, 4);
        legge(&s, t + 120, 6);
        s.giro(t + 240);
        let g = s.partita().unwrap();
        arriva(&s, g, LetturaMail::Letta(Err(ErroreGoogle::ConcessioneScaduta)));
        assert_eq!(carta(&s).1, "Ricollega Google ›");
        ricollega(&s, "paolo@example.com", false, true);
        assert_eq!((voce(&s).as_deref(), carta(&s).0.as_str()), (Some("2 nuove mail"), "16"));
        assert_eq!(s.p.google_stato("mail"), StatoGoogle::Buono { alle: t + 120, saltati: 0 });
        legge(&s, t + 245, 6);
        assert_eq!(voce(&s).as_deref(), Some("2 nuove mail"));
        legge(&s, t + 365, 7);
        assert_eq!(voce(&s).as_deref(), Some("3 nuove mail"));
    }

    // ─── I sorgenti di H3 (H3-7, D20) ────────────────────────────────────────

    /// Il codice prima del modulo dei test.
    pub(crate) fn senza_test(sorgente: &str) -> &str {
        let fine = ["\nmod test {", "\npub(crate) mod test {"].iter().filter_map(|m| sorgente.find(m)).min();
        &sorgente[..fine.unwrap_or(sorgente.len())]
    }

    /// Gli argomenti di ogni chiamata, fino alla parentesi che la chiude.
    fn chiamate<'a>(codice: &'a str, nome: &str) -> Vec<&'a str> {
        codice
            .match_indices(nome)
            .map(|(i, _)| {
                let resto = &codice[i + nome.len()..];
                let mut aperte = 0;
                let fine = resto.find(|c| {
                    aperte += i32::from(c == '(') - i32::from(c == ')');
                    c == ')' && aperte == 0
                });
                &resto[..fine.unwrap_or(resto.len())]
            })
            .collect()
    }

    /// Ciò che di quegli argomenti è codice: fuori dalle virgolette, o fra le graffe di una frase. Un
    /// `panic!` con una frase fissa non svela nulla.
    fn valori(argomenti: &str) -> String {
        let (mut fuori, mut graffe) = (true, false);
        argomenti
            .chars()
            .filter(|c| {
                match c {
                    '"' => fuori = !fuori,
                    '{' => graffe = true,
                    '}' => graffe = false,
                    _ => {}
                }
                fuori || graffe
            })
            .collect()
    }

    /// Le parole che stampe e panici di quel codice dicono, con la chiamata.
    pub(crate) fn dicono(codice: &str, parole: &[&str]) -> Vec<String> {
        let mut trovate = Vec::new();
        let mut cerca = |testo: String| trovate.extend(parole.iter().filter(|p| testo.to_lowercase().contains(**p)).map(|p| format!("«{p}» in {testo}")));
        // `eprintln!` contiene `println!`, e `eprint!` contiene `print!`.
        ["println!", "print!"].iter().flat_map(|m| chiamate(codice, m)).for_each(|a| cerca(a.to_owned()));
        // Un panico scrive la sua frase su stderr.
        ["panic!", "unreachable!", ".expect"].iter().flat_map(|m| chiamate(codice, m)).for_each(|a| cerca(valori(a)));
        trovate
    }

    /// Ciò che in quel codice potrebbe finire in un log.
    pub(crate) fn colpe(codice: &str) -> Vec<String> {
        const PAROLE: [&str; 11] = ["gmail", "titolo", "url", "link", "indirizzo", "email", "voce", "evento", "token", "codice", "corpo"];
        let codice = codice.replace("\r\n", "\n");
        let mut colpe = Vec::new();
        // `?}` prende ogni `Debug` in una frase: `{:?}`, `{x:#?}`, `{:02?}`.
        for vietato in ["?}", "dbg!"] {
            colpe.extend(codice.contains(vietato).then(|| vietato.to_owned()));
        }
        colpe.extend(dicono(&codice, &PAROLE));
        colpe
    }

    pub(crate) fn sorgenti(cartella: &std::path::Path, estensione: &str) -> Vec<(String, String)> {
        let mut trovati = Vec::new();
        for f in std::fs::read_dir(cartella).unwrap().map(|f| f.unwrap().path()) {
            if f.is_dir() {
                trovati.extend(sorgenti(&f, estensione));
            } else if f.extension().is_some_and(|e| e == estensione) {
                trovati.push((f.to_string_lossy().replace('\\', "/"), std::fs::read_to_string(&f).unwrap()));
            }
        }
        trovati
    }

    /// Test di sicurezza: nessun titolo, indirizzo o token può finire in un log. Il testo dei commenti conta
    /// come il codice: meglio una parola in meno che una svista.
    #[test]
    fn sorgenti_h3_senza_contenuti_nei_log() {
        // Il controllo trova ciò che cerca.
        for colpevole in [
            r#"eprintln!("agenda: {} non si apre", e.titolo);"#,
            "eprintln!(\n    \"mail: {}\",\n    self.email()\n);",
            r#"println!("{}", (a.Token));"#,
            r#"eprint!("{url}")"#,
            r#"format!("{evento:?}")"#,
            r#"format!("{:#?}", x)"#,
            "dbg!(x)",
            r#"format!("{:02?}", x)"#,
            r#"format!("{x:#04x?}")"#,
            r#"panic!("{email}")"#,
            r#"panic!("non si apre: {}", e.link)"#,
            "x.expect(&titolo)",
        ] {
            assert!(!colpe(colpevole).is_empty(), "{colpevole}");
        }
        assert!(colpe("eprintln!(\"mail: il browser non parte\");\nlet titolo = url(email);\nu.expect(\"indirizzo costante\")?;").is_empty());
        assert_eq!(senza_test("a\n#[cfg(test)]\nmod test {\n dbg!"), "a\n#[cfg(test)]");

        let radice = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let di_h3 = [
            "ponte/con_google.rs",
            "ponte/google_revoche.rs",
            "ponte/con_agenda.rs",
            "ponte/con_mail.rs",
            // Nomina Google Drive, che si segna a mano fra le cartelle nel cloud.
            "ponte/con_disco/impostazioni.rs",
            "moduli/agenda.rs",
            "moduli/pagina_agenda.rs",
            "moduli/mail.rs",
            "sistema/cassaforte.rs",
            "sistema/scegli_file.rs",
            "sistema/schermo_bloccato.rs",
        ];
        let miei = sorgenti(&radice.join("src"), "rs");
        // I file nati prima di H3 che oggi nominano Google. Uno nuovo va messo di là; di qua si controlla
        // solo che non stampi nulla di Google, perché altri dati (un tipo, un errore) li stampa.
        let di_prima = [
            "arbitro.rs",
            "attenzione.rs",
            "avvisi.rs",
            "coda.rs",
            "finestra_impostazioni.rs",
            "main.rs",
            "moduli/guardiano.rs",
            "moduli/mod.rs",
            "moduli/modulo.rs",
            "moduli/registro.rs",
            "pannello.rs",
            "pillola.rs",
            "ponte.rs",
            "ponte/con_avvisi.rs",
            "ponte/con_benvenuto.rs",
            "ponte/con_claude.rs",
            "ponte/con_guardiano.rs",
            "ponte/con_moduli.rs",
            "sistema/browser.rs",
            "sistema/mod.rs",
            "sistema/primo_piano.rs",
            "sistema/servizi.rs",
            "test_ui.rs",
        ];
        for (f, testo) in &miei {
            let di = |elenco: &[&str]| elenco.iter().any(|h| f.ends_with(&format!("/src/{h}")));
            if senza_test(testo).to_lowercase().contains("google") && !di(&di_h3) {
                assert!(di(&di_prima), "{f}: nomina Google e non è in nessun elenco");
                assert_eq!(dicono(senza_test(testo), &["google", "gmail", "mail", "agenda", "evento"]), Vec::<String>::new(), "{f}");
            }
        }
        // Di `api-google` tutto, tranne i due file che esistono solo nei test.
        let api = sorgenti(&radice.join("../api-google/src"), "rs");
        let api = api.iter().filter(|(f, _)| !f.ends_with("/prove.rs") && !f.ends_with("/server_finto.rs"));
        let da_guardare: Vec<_> = miei.iter().filter(|(f, _)| di_h3.iter().any(|h| f.ends_with(&format!("/src/{h}")))).chain(api).collect();
        assert_eq!(da_guardare.len(), di_h3.len() + 7, "un file di H3 ha cambiato nome, o in `api-google` ce n'è uno nuovo");
        for (f, testo) in da_guardare {
            let codice = senza_test(testo);
            assert!(codice.len() > 200, "{f}: vuoto");
            assert_eq!(colpe(codice), Vec::<String>::new(), "{f}");
        }

        // `RigaAgendaUi` ha i titoli e un `Debug` generato da Slint: nessuno la stampa, in nessun file.
        for (f, testo) in &miei {
            let codice = senza_test(testo);
            for m in ["print!", "println!", "dbg!", "panic!", "format!"] {
                for argomenti in chiamate(codice, m) {
                    assert!(!argomenti.contains("agenda_righe") && !argomenti.contains("RigaAgendaUi"), "{f}: {argomenti}");
                }
            }
        }
        for (f, testo) in sorgenti(&radice.join("ui"), "slint") {
            assert!(!testo.contains("debug("), "{f}");
        }
    }
}
