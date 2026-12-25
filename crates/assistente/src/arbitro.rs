//! L'arbitro della pillola (ridisegno F4): decide cosa mostra la pillola fra permessi bloccanti,
//! avvisi, fatti e attività. Logica pura: il tempo arriva sempre dal chiamante, nessun timer.
//!
//! Precedenza, senza rotazione: bloccante di qualunque modulo (il più vecchio) → voce nuova che
//! allarga → fatto non visto → attività del primo modulo nell'ordine dell'utente (a parità la più
//! recente) → riposo. Con «Non
//! disturbare» passa solo il bloccante; il resto lascia la pillola a riposo, con il puntino.
//! Eccezioni (G2, D25; H2, D9): ciò che `ammessi` di `scegli_con` lascia passare (l'attività del
//! Focus, le voci e i fatti dei tipi ammessi).
//!
//! Una voce allarga la pillola per la durata del suo accanto (H2, D10; di serie `ALLARGATA_PER`
//! per l'attenzione e mai per gli altri livelli); lo stesso **modulo** non la riallarga prima di
//! `RIALLARGA_DOPO` (il limite è per modulo, non globale).

use crate::attenzione::{Attese, Livello, Voce, PREFISSO_PROVA};
use crate::avvisi::TipoAvviso;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Quanto resta larga la pillola per un'attenzione nuova (spostata da `attenzione` nel Task 6).
pub const ALLARGATA_PER: Duration = Duration::from_secs(20);
/// Dopo quanto lo stesso modulo può riallargare la pillola con un'altra attenzione.
pub const RIALLARGA_DOPO: Duration = Duration::from_secs(10 * 60);
/// Quanto dura la sfumatura verde acqua di un fatto già visto.
pub const SFUMA_FATTO: Duration = Duration::from_millis(2800);

/// I tipi di avviso (e le attività) che passano col Non disturbare (H2, D9): al posto di `passa:
/// Option<&str>` di `scegli_con` (lo calcola `avvisi::ammessi`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ammessi {
    /// Il modulo le cui attività passano (il Focus).
    pub attivita: Option<&'static str>,
    /// I tipi di voce e di fatto che passano.
    pub tipi: Vec<TipoAvviso>,
}

impl Ammessi {
    /// Ciò che passava in D25: il Focus, con la sua attività e il suo «Focus finito». Riferimento
    /// del comportamento di prima (H2): lo confrontano `ammessi_come_d25` e i test di D9.
    #[cfg(test)]
    pub fn del_focus() -> Ammessi {
        Ammessi { attivita: Some("focus"), tipi: vec![TipoAvviso::FocusFinito] }
    }

    /// La voce di questo tipo passa? Senza tipo no.
    pub fn passa(&self, t: Option<TipoAvviso>) -> bool {
        t.is_some_and(|t| self.tipi.contains(&t))
    }

    /// Il fatto di questo modulo passa?
    pub fn passa_fatto(&self, modulo: &str) -> bool {
        crate::avvisi::tipo_di_fatto(modulo).is_some_and(|t| self.tipi.contains(&t))
    }
}

/// La voce è la «Prova» di un tipo (`prova.<id di un TipoAvviso>`, H2 D19); non `prova.avviso` di
/// `--prova-avviso` né le altre voci di fonte Prova.
fn prova_di_un_tipo(id: &str) -> bool {
    id.strip_prefix(PREFISSO_PROVA).and_then(TipoAvviso::da_id).is_some()
}

/// Un lavoro in corso di un modulo (per ora le sessioni di Claude Code).
#[derive(Debug, Clone, PartialEq)]
pub struct Attivita {
    pub modulo: &'static str,
    pub id: String,
    pub nome: String,
    pub resto: String,
    pub dal: Option<Instant>,
    pub iniziata: Instant,
    /// La pillola mostra la copertina al posto dell'icona del modulo (G1.5: la Musica con un brano
    /// che ce l'ha); falso per tutti gli altri.
    pub copertina: bool,
    /// Il conto alla rovescia del Focus (G2, D4): quando c'è, il cronometro della pillola mostra il
    /// tempo che resta invece di quello trascorso. `None` per tutti gli altri moduli.
    pub rovescia: Option<Rovescia>,
}

/// Il tempo che resta di un'attività che conta alla rovescia (il Focus, G2 D4): `Fino` = l'istante
/// della fine (la corsa scorre), `Fermo` = quanto resta, fermo (la corsa è in pausa).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rovescia {
    Fino(Instant),
    Fermo(Duration),
}

/// Un lavoro finito. `visto_alle` è l'istante in cui l'utente ha finito di guardarlo (pannello
/// chiuso, anche se aperto dal clic sulla pillola: la pillola ricompare): da lì parte la
/// sfumatura di `SFUMA_FATTO`; `None` = non ancora visto.
#[derive(Debug, Clone, PartialEq)]
pub struct Fatto {
    pub modulo: &'static str,
    pub id: String,
    pub nome: String,
    pub resto: String,
    pub durata: Option<Duration>,
    pub finito: Instant,
    pub visto_alle: Option<Instant>,
}

/// Cosa mostra la pillola.
#[derive(Debug, Clone, PartialEq)]
pub enum Mostra {
    /// A riposo; il puntino è il livello più urgente fra le voci in attesa (nessuna: `None`).
    Riposo { puntino: Option<Livello> },
    /// Permesso che aspetta: `altri` sono gli altri bloccanti oltre a questo.
    Bloccante { voce_id: String, altri: usize },
    Attenzione { voce_id: String },
    /// `visto_alle`: da quando il fatto è visto (inizia la sfumatura verde acqua).
    Fatto { id: String, visto_alle: Option<Instant> },
    /// `altre`: i nomi delle altre attività, dalla più recente (per «+N» e Narrator).
    Attivita { id: String, altre: Vec<String> },
}

/// Tiene la sola memoria che serve: l'ultimo allargamento per modulo.
#[derive(Debug, Default)]
pub struct Arbitro {
    allargate: HashMap<&'static str, Instant>,
}

impl Arbitro {
    /// Per quanto la voce allarga la pillola, se ancora allarga a `ora`: la durata del suo accanto
    /// (H2, D10: `None` = mai), mai per un bloccante (che sta fermo al passo 1) né per una voce vista.
    fn durata_larga(attese: &Attese, v: &Voce, ora: Instant) -> Option<Duration> {
        if v.livello == Livello::Bloccante || attese.vista(&v.id) {
            return None;
        }
        attese.larga(&v.id).filter(|d| ora.saturating_duration_since(v.creata) < *d)
    }

    /// Una voce è «nuova» se allarga ancora (non vista, più giovane della durata del suo accanto)
    /// e il suo modulo non ha allargato nei `RIALLARGA_DOPO` prima della sua creazione (o è proprio
    /// quella mostrata). Il limite non vale per la «Prova» di un tipo (H2, D19): le prove hanno
    /// tutte il modulo «prova», e una seconda prova di un altro tipo non allargherebbe.
    fn e_nuova(&self, attese: &Attese, v: &Voce, ora: Instant) -> bool {
        if Self::durata_larga(attese, v, ora).is_none() {
            return false;
        }
        match self.allargate.get(v.fonte.modulo()) {
            None => true,
            Some(&quando) => quando == v.creata || prova_di_un_tipo(&v.id) || v.creata.saturating_duration_since(quando) >= RIALLARGA_DOPO,
        }
    }

    /// La voce che la pillola sta mostrando larga adesso (già scelta da `scegli`): fra quanto
    /// smette.
    fn larga_ora(&self, attese: &Attese, v: &Voce, ora: Instant) -> Option<Duration> {
        if self.allargate.get(v.fonte.modulo()) != Some(&v.creata) {
            return None;
        }
        Self::durata_larga(attese, v, ora).map(|d| (v.creata + d).saturating_duration_since(ora))
    }

    /// La scelta di sempre, senza nessun modulo che passa il Non disturbare (C10: gli helper dei
    /// test dei permessi la chiamano così com'è; il ponte usa `scegli_con`).
    #[cfg(test)]
    pub fn scegli(
        &mut self,
        attese: &Attese,
        attivita: &[Attivita],
        fatti: &[Fatto],
        ordine: &[&'static str],
        non_disturbare: bool,
        ora: Instant,
    ) -> Mostra {
        self.scegli_con(attese, attivita, fatti, ordine, non_disturbare, &Ammessi::default(), ora)
    }

    /// Come `scegli`, con `ammessi`: ciò che passa il Non disturbare (H2, D9, che riproduce D25:
    /// le attività del modulo `ammessi.attivita`, le voci e i fatti dei tipi `ammessi.tipi`). Gli
    /// argomenti sono quelli di `scegli` più `ammessi`, nello stesso ordine. Senza Non disturbare
    /// `ammessi` non conta.
    #[allow(clippy::too_many_arguments)]
    pub fn scegli_con(
        &mut self,
        attese: &Attese,
        attivita: &[Attivita],
        fatti: &[Fatto],
        ordine: &[&'static str],
        non_disturbare: bool,
        ammessi: &Ammessi,
        ora: Instant,
    ) -> Mostra {
        let ordinate = attese.ordinate();

        // 1. Il bloccante più vecchio, anche in Non disturbare.
        let bloccanti = ordinate.iter().filter(|v| v.livello == Livello::Bloccante);
        if let Some(b) = bloccanti.clone().min_by_key(|v| v.creata) {
            return Mostra::Bloccante { voce_id: b.id.clone(), altri: bloccanti.count() - 1 };
        }

        // 2. Una voce nuova che allarga (la durata è nel suo accanto, D10): si ricorda
        //    l'allargamento del suo modulo. Col Non disturbare solo i tipi ammessi, controllati
        //    prima di `e_nuova`: una voce che non passa non consuma l'allargamento del modulo.
        let voce_passa = |v: &Voce| !non_disturbare || ammessi.passa(attese.tipo(&v.id));
        if let Some(a) = ordinate.iter().find(|v| voce_passa(v) && self.e_nuova(attese, v, ora)) {
            self.allargate.insert(a.fonte.modulo(), a.creata);
            return Mostra::Attenzione { voce_id: a.id.clone() };
        }

        // 3. Un fatto: prima i non visti, poi quelli che sfumano; i più recenti prima. Una
        //    attività nuova dello stesso modulo lo sostituisce. Col Non disturbare solo i fatti
        //    dei tipi ammessi (C9).
        let fatto = fatti
            .iter()
            .filter(|f| !non_disturbare || ammessi.passa_fatto(f.modulo))
            .filter(|f| f.visto_alle.is_none_or(|v| ora.saturating_duration_since(v) < SFUMA_FATTO))
            .filter(|f| !attivita.iter().any(|a| a.modulo == f.modulo && a.iniziata > f.finito))
            .min_by_key(|f| (f.visto_alle.is_some(), Reverse(f.finito)));
        if let Some(f) = fatto {
            return Mostra::Fatto { id: f.id.clone(), visto_alle: f.visto_alle };
        }

        // 4. Un'attività: il primo modulo nell'ordine dell'utente (uno fuori dall'ordine perde
        //    contro tutti), a parità la più recente. Col Non disturbare solo quella del modulo
        //    ammesso, ma «+N» conta tutte le altre.
        let posto = |a: &Attivita| ordine.iter().position(|&m| m == a.modulo).unwrap_or(ordine.len());
        let attivita_passa = |a: &Attivita| !non_disturbare || ammessi.attivita == Some(a.modulo);
        if let Some(scelta) = attivita.iter().filter(|a| attivita_passa(a)).min_by_key(|a| (posto(a), Reverse(a.iniziata))) {
            let mut altre: Vec<&Attivita> = attivita.iter().filter(|a| a.id != scelta.id).collect();
            altre.sort_by_key(|a| Reverse(a.iniziata));
            return Mostra::Attivita {
                id: scelta.id.clone(),
                altre: altre.into_iter().map(|a| a.nome.clone()).collect(),
            };
        }

        // 5. Riposo: il puntino è il livello più urgente fra le voci rimaste (`ordinate` parte
        //    dalla più urgente).
        Mostra::Riposo { puntino: ordinate.first().map(|v| v.livello) }
    }

    /// Fra quanto la scelta cambierà da sola (fine dei 20 s dell'attenzione larga, fine della
    /// sfumatura di un fatto); `None` se nulla scade: solo allora serve una sveglia. Va chiamata
    /// **dopo** `scegli`: «larga» è solo l'attenzione che `scegli` ha già scelto.
    pub fn prossimo_cambio(&self, attese: &Attese, fatti: &[Fatto], ora: Instant) -> Option<Duration> {
        let attenzioni = attese.ordinate().into_iter().filter_map(|v| self.larga_ora(attese, v, ora));
        let fatti = fatti
            .iter()
            .filter_map(|f| f.visto_alle)
            .map(|v| (v + SFUMA_FATTO).saturating_duration_since(ora))
            .filter(|d| !d.is_zero());
        attenzioni.chain(fatti).min()
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::attenzione::test::voce;
    use crate::attenzione::Fonte;

    const S: fn(u64) -> Duration = Duration::from_secs;

    fn di(fonte: Fonte, id: &str, livello: Livello, creata: Instant) -> Voce {
        let destinazione = match fonte {
            Fonte::Casa => "casa",
            Fonte::Pc => "pc",
            Fonte::Claude => "agenti",
            Fonte::Prova => "coda",
        };
        Voce { fonte, destinazione, ..voce(id, livello, creata) }
    }

    fn attese(voci: Vec<Voce>) -> Attese {
        let mut a = Attese::default();
        for v in voci {
            a.metti(v);
        }
        a
    }

    /// H2, D19: due «Prove» di tipi diversi allargano entrambe (il modulo «prova» non ha il limite
    /// `RIALLARGA_DOPO` per loro); `prova.avviso` di `--prova-avviso` tiene il limite di sempre.
    #[test]
    fn la_prova_di_un_tipo_non_ha_il_limite_per_modulo() {
        let t = Instant::now();
        let prova = |id: &str, creata| di(Fonte::Prova, id, Livello::Attenzione, creata);
        let mut arb = Arbitro::default();
        let a = attese(vec![prova("prova.claude-aspetta", t)]);
        assert_eq!(arb.scegli(&a, &[], &[], &[], false, t), Mostra::Attenzione { voce_id: "prova.claude-aspetta".into() });
        let a = attese(vec![prova("prova.claude-aspetta", t), prova("prova.casa-irraggiungibile", t + S(2))]);
        assert_eq!(arb.scegli(&a, &[], &[], &[], false, t + S(2)), Mostra::Attenzione { voce_id: "prova.casa-irraggiungibile".into() });
        let a = attese(vec![prova("prova.casa-irraggiungibile", t + S(2)), prova(crate::attenzione::ID_PROVA, t + S(4))]);
        assert_eq!(
            arb.scegli(&a, &[], &[], &[], false, t + S(4)),
            Mostra::Attenzione { voce_id: "prova.casa-irraggiungibile".into() },
            "`prova.avviso` aspetta i 10 minuti"
        );
    }

    fn attivita(modulo: &'static str, id: &str, iniziata: Instant) -> Attivita {
        Attivita { modulo, id: id.into(), nome: format!("Nome {id}"), resto: String::new(), dal: None, iniziata, copertina: false, rovescia: None }
    }

    fn fatto(modulo: &'static str, id: &str, finito: Instant, visto_alle: Option<Instant>) -> Fatto {
        Fatto {
            modulo,
            id: id.into(),
            nome: format!("Nome {id}"),
            resto: String::new(),
            durata: None,
            finito,
            visto_alle,
        }
    }

    #[test]
    fn bloccante_prima_di_tutto() {
        let t = Instant::now();
        let a = attese(vec![
            di(Fonte::Casa, "att", Livello::Attenzione, t),
            di(Fonte::Claude, "b2", Livello::Bloccante, t + S(5)),
            di(Fonte::Claude, "b1", Livello::Bloccante, t),
        ]);
        let m = Arbitro::default().scegli(
            &a,
            &[attivita("agenti", "x", t)],
            &[fatto("agenti", "f", t, None)],
            &["agenti"],
            false,
            t + S(6),
        );
        assert_eq!(m, Mostra::Bloccante { voce_id: "b1".into(), altri: 1 });
    }

    #[test]
    fn attenzione_larga_20_s_poi_puntino() {
        let t = Instant::now();
        let a = attese(vec![di(Fonte::Casa, "a", Livello::Attenzione, t)]);
        let mut arb = Arbitro::default();
        assert_eq!(arb.scegli(&a, &[], &[], &["agenti"], false, t + S(19)), Mostra::Attenzione { voce_id: "a".into() });
        assert_eq!(arb.scegli(&a, &[], &[], &["agenti"], false, t + S(20)), Mostra::Riposo { puntino: Some(Livello::Attenzione) });
    }

    #[test]
    fn dieci_minuti_per_modulo_non_globali() {
        let t = Instant::now();
        let mut arb = Arbitro::default();
        let mut a = attese(vec![di(Fonte::Casa, "c1", Livello::Attenzione, t)]);
        assert_eq!(arb.scegli(&a, &[], &[], &["agenti"], false, t), Mostra::Attenzione { voce_id: "c1".into() });

        // Un altro modulo, un minuto dopo: allarga lo stesso.
        a.metti(di(Fonte::Pc, "p1", Livello::Attenzione, t + S(60)));
        assert_eq!(arb.scegli(&a, &[], &[], &["agenti"], false, t + S(60)), Mostra::Attenzione { voce_id: "p1".into() });

        // Casa di nuovo dopo 3 minuti: solo il puntino.
        a.metti(di(Fonte::Casa, "c2", Livello::Attenzione, t + S(180)));
        assert_eq!(arb.scegli(&a, &[], &[], &["agenti"], false, t + S(180)), Mostra::Riposo { puntino: Some(Livello::Attenzione) });

        // Casa dopo oltre 10 minuti dal primo allargamento: allarga.
        let tardi = t + S(10 * 60 + 1);
        a.metti(di(Fonte::Casa, "c3", Livello::Attenzione, tardi));
        assert_eq!(arb.scegli(&a, &[], &[], &["agenti"], false, tardi), Mostra::Attenzione { voce_id: "c3".into() });
    }

    #[test]
    fn attenzione_vista_non_allarga() {
        let t = Instant::now();
        let mut a = attese(vec![di(Fonte::Casa, "a", Livello::Attenzione, t)]);
        a.segna_viste();
        let m = Arbitro::default().scegli(&a, &[], &[], &["agenti"], false, t + S(1));
        assert_eq!(m, Mostra::Riposo { puntino: Some(Livello::Attenzione) });
    }

    #[test]
    fn fatto_prima_dell_attivita() {
        let t = Instant::now();
        let m = Arbitro::default().scegli(
            &Attese::default(),
            &[attivita("agenti", "x", t)],
            &[fatto("agenti", "f", t + S(5), None)],
            &["agenti"],
            false,
            t + S(6),
        );
        assert_eq!(m, Mostra::Fatto { id: "f".into(), visto_alle: None });
    }

    #[test]
    fn attivita_nuova_sostituisce_il_fatto() {
        let t = Instant::now();
        let m = Arbitro::default().scegli(
            &Attese::default(),
            &[attivita("agenti", "nuova", t + S(10))],
            &[fatto("agenti", "f", t, None)],
            &["agenti"],
            false,
            t + S(11),
        );
        assert_eq!(m, Mostra::Attivita { id: "nuova".into(), altre: vec![] });
    }

    #[test]
    fn fatto_visto_sfuma_e_torna_il_riposo() {
        let t = Instant::now();
        let f = [fatto("agenti", "f", t, Some(t))];
        let mut arb = Arbitro::default();
        let prima = t + SFUMA_FATTO - Duration::from_millis(1);
        assert_eq!(arb.scegli(&Attese::default(), &[], &f, &["agenti"], false, prima), Mostra::Fatto { id: "f".into(), visto_alle: Some(t) });
        assert_eq!(arb.scegli(&Attese::default(), &[], &f, &["agenti"], false, t + SFUMA_FATTO), Mostra::Riposo { puntino: None });
    }

    #[test]
    fn attivita_la_piu_recente_e_piu_n() {
        let t = Instant::now();
        let at = [attivita("agenti", "a", t), attivita("agenti", "b", t + S(1)), attivita("agenti", "c", t + S(2))];
        let m = Arbitro::default().scegli(&Attese::default(), &at, &[], &["agenti"], false, t + S(3));
        assert_eq!(m, Mostra::Attivita { id: "c".into(), altre: vec!["Nome b".into(), "Nome a".into()] });
    }

    /// G0.1: fra due attività vince il modulo che sta prima nell'ordine dell'utente, anche se è
    /// meno recente; un modulo fuori dall'ordine perde contro tutti.
    #[test]
    fn attivita_nell_ordine_dell_utente() {
        let t = Instant::now();
        let at = [attivita("agenti", "ag", t + S(5)), attivita("prova1", "pr", t)];
        let scegli = |ordine: &[&'static str]| {
            Arbitro::default().scegli(&Attese::default(), &at, &[], ordine, false, t + S(6))
        };
        let id = |m: Mostra| match m {
            Mostra::Attivita { id, .. } => id,
            altro => panic!("attesa un'attività: {altro:?}"),
        };
        assert_eq!(id(scegli(&["prova1", "agenti"])), "pr");
        assert_eq!(id(scegli(&["agenti", "prova1"])), "ag");
        assert_eq!(id(scegli(&["prova1"])), "pr", "agenti è fuori dall'ordine: perde");
        assert_eq!(id(scegli(&["agenti"])), "ag", "prova1 è fuori dall'ordine: perde");
    }

    #[test]
    fn non_disturbare_lascia_solo_il_bloccante() {
        let t = Instant::now();
        let mut arb = Arbitro::default();
        let at = [attivita("agenti", "x", t)];
        let mut a = attese(vec![di(Fonte::Casa, "a", Livello::Attenzione, t)]);
        assert_eq!(arb.scegli(&a, &at, &[], &["agenti"], true, t + S(1)), Mostra::Riposo { puntino: Some(Livello::Attenzione) });
        // L'attenzione arrivata in ND non ha consumato i 10 minuti di Casa: una seconda voce di
        // Casa, 3 minuti dopo e fuori da ND, allarga (se l'allargamento fosse registrato in ND,
        // sarebbe bloccata).
        a.metti(di(Fonte::Casa, "a2", Livello::Attenzione, t + S(180)));
        assert_eq!(arb.scegli(&a, &at, &[], &["agenti"], false, t + S(180)), Mostra::Attenzione { voce_id: "a2".into() });

        let b = attese(vec![di(Fonte::Claude, "b", Livello::Bloccante, t), di(Fonte::Casa, "a", Livello::Attenzione, t)]);
        assert_eq!(arb.scegli(&b, &at, &[], &["agenti"], true, t + S(3)), Mostra::Bloccante { voce_id: "b".into(), altri: 0 });
    }

    /// L'ordine predefinito coi moduli nuovi (G2).
    const ORDINE: [&str; 4] = ["agenti", "focus", "musica", "casa"];

    /// D25: col Non disturbare e `passa: Some("focus")` la pillola mostra l'attività del Focus, con
    /// «+N» delle altre (i **nomi**); un'attenzione nuova o un fatto di Agenti non si allargano;
    /// con `passa: None` riposo come oggi; un bloccante vince sempre.
    #[test]
    fn focus_passa_col_non_disturbare() {
        let t = Instant::now();
        let focus = Attivita { nome: "Lavoro".into(), ..attivita("focus", "focus", t) };
        let musica = Attivita { nome: "Musica".into(), ..attivita("musica", "musica", t + S(1)) };
        let at = [musica.clone(), focus.clone()];
        let vuote = Attese::default();
        let m = Arbitro::default().scegli_con(&vuote, &at, &[], &ORDINE, true, &Ammessi::del_focus(), t + S(2));
        assert_eq!(m, Mostra::Attivita { id: "focus".into(), altre: vec!["Musica".into()] });
        // Un'attenzione nuova e un fatto di Agenti non passano: resta il Focus.
        let a = attese(vec![di(Fonte::Casa, "a", Livello::Attenzione, t + S(2))]);
        let f = [fatto("agenti", "f", t + S(2), None)];
        let mut arb = Arbitro::default();
        assert_eq!(
            arb.scegli_con(&a, &at, &f, &ORDINE, true, &Ammessi::del_focus(), t + S(3)),
            Mostra::Attivita { id: "focus".into(), altre: vec!["Musica".into()] }
        );
        // L'attenzione non ha consumato l'allargamento di Casa: fuori dal Non disturbare allarga.
        assert_eq!(arb.scegli_con(&a, &at, &f, &ORDINE, false, &Ammessi::default(), t + S(4)), Mostra::Attenzione { voce_id: "a".into() });
        // Senza `passa`: riposo come oggi, col puntino.
        assert_eq!(
            Arbitro::default().scegli_con(&a, &at, &f, &ORDINE, true, &Ammessi::default(), t + S(3)),
            Mostra::Riposo { puntino: Some(Livello::Attenzione) }
        );
        // Senza l'attività del Focus, `passa` non fa passare quella della Musica.
        assert_eq!(
            Arbitro::default().scegli_con(&vuote, std::slice::from_ref(&musica), &[], &ORDINE, true, &Ammessi::del_focus(), t + S(3)),
            Mostra::Riposo { puntino: None }
        );
        // Il bloccante vince sempre.
        let b = attese(vec![di(Fonte::Claude, "b", Livello::Bloccante, t)]);
        assert_eq!(
            Arbitro::default().scegli_con(&b, &at, &[], &ORDINE, true, &Ammessi::del_focus(), t + S(3)),
            Mostra::Bloccante { voce_id: "b".into(), altri: 0 }
        );
    }

    /// C9: col Non disturbare e `passa: Some("focus")`, senza attività del Focus, il fatto «Focus
    /// finito» non visto passa; un fatto di Agenti nella stessa lista no.
    #[test]
    fn focus_finito_passa_col_non_disturbare() {
        let t = Instant::now();
        let finito = Fatto { nome: "Focus finito".into(), ..fatto("focus", "focus", t, None) };
        let f = [fatto("agenti", "ag", t + S(1), None), finito];
        let m = Arbitro::default().scegli_con(&Attese::default(), &[], &f, &ORDINE, true, &Ammessi::del_focus(), t + S(2));
        assert_eq!(m, Mostra::Fatto { id: "focus".into(), visto_alle: None });
        // Solo il fatto di Agenti: non passa.
        let m = Arbitro::default().scegli_con(&Attese::default(), &[], &f[..1], &ORDINE, true, &Ammessi::del_focus(), t + S(2));
        assert_eq!(m, Mostra::Riposo { puntino: None });
    }

    /// C10 (revisione finale G2, M8): con `passa: None`, `scegli_con` fa la scelta di sempre, anche
    /// col Focus fra le attività e i fatti. I valori attesi sono scritti qui, non confrontati con
    /// `scegli` (che è la stessa chiamata, e il confronto non potrebbe mai fallire).
    #[test]
    fn senza_passa_la_scelta_di_sempre() {
        let t = Instant::now();
        let a = attese(vec![di(Fonte::Casa, "a", Livello::Attenzione, t), di(Fonte::Pc, "i", Livello::Informazione, t)]);
        let at = [attivita("focus", "focus", t), attivita("agenti", "x", t + S(1))];
        let f = [fatto("focus", "focus", t, None), fatto("agenti", "g", t, Some(t))];
        let scegli = |nd: bool, at: &[Attivita], f: &[Fatto], ora: Instant| {
            Arbitro::default().scegli_con(&a, at, f, &ORDINE, nd, &Ammessi::default(), ora)
        };
        let puntino = Mostra::Riposo { puntino: Some(Livello::Attenzione) };
        // Col Non disturbare nessuna eccezione: riposo col puntino, qualunque cosa ci sia.
        for ora in [t, t + S(1), t + S(25)] {
            for (at, f) in [(&at[..], &f[..]), (&at[..0], &f[..]), (&at[..], &f[..0]), (&at[..0], &f[..0])] {
                assert_eq!(scegli(true, at, f, ora), puntino, "{ora:?}");
            }
        }
        // Senza: l'attenzione nuova, poi (passati i 20 s) il fatto non visto del Focus, poi
        // l'attività di Agenti (prima nell'ordine, col Focus nel «+1»), infine il riposo.
        assert_eq!(scegli(false, &at, &f, t), Mostra::Attenzione { voce_id: "a".into() });
        assert_eq!(scegli(false, &at, &f, t + S(25)), Mostra::Fatto { id: "focus".into(), visto_alle: None });
        assert_eq!(
            scegli(false, &at, &[], t + S(25)),
            Mostra::Attivita { id: "x".into(), altre: vec!["Nome focus".into()] }
        );
        assert_eq!(scegli(false, &[], &[], t + S(25)), puntino);
    }

    #[test]
    fn prossimo_cambio_solo_se_qualcosa_scade() {
        let t = Instant::now();
        let mut arb = Arbitro::default();
        assert_eq!(arb.prossimo_cambio(&Attese::default(), &[], t), None);

        let a = attese(vec![di(Fonte::Casa, "a", Livello::Attenzione, t)]);
        arb.scegli(&a, &[], &[], &["agenti"], false, t);
        assert_eq!(arb.prossimo_cambio(&a, &[], t + S(5)), Some(S(15)));
        // Dopo i 20 s non scade più nulla.
        assert_eq!(arb.prossimo_cambio(&a, &[], t + S(20)), None);

        let f = [fatto("agenti", "f", t, Some(t + S(1)))];
        let vuote = Attese::default();
        assert_eq!(arb.prossimo_cambio(&vuote, &f, t + S(2)), Some(SFUMA_FATTO - S(1)));
        // Un fatto non visto non scade da solo.
        assert_eq!(arb.prossimo_cambio(&vuote, &[fatto("agenti", "g", t, None)], t + S(2)), None);
    }

    // ─── H2, Task 3: la durata e i tipi ammessi vengono dall'accanto ────────

    use crate::attenzione::Accanto;

    fn con_accanto(voci: Vec<(Voce, Accanto)>) -> Attese {
        let mut a = Attese::default();
        for (v, x) in voci {
            a.metti_con(v, x);
        }
        a
    }

    /// D10: la pillola si allarga per la durata scritta nell'accanto, a qualunque livello non
    /// bloccante; senza durata mai.
    #[test]
    fn larga_per_la_durata_dell_accanto() {
        let t = Instant::now();
        let cinque = Accanto { tipo: None, larga: Some(S(5)), nascosta: false };
        let a = con_accanto(vec![(di(Fonte::Casa, "i", Livello::Informazione, t), cinque)]);
        let mut arb = Arbitro::default();
        assert_eq!(arb.scegli(&a, &[], &[], &["agenti"], false, t + S(1)), Mostra::Attenzione { voce_id: "i".into() });
        assert_eq!(arb.prossimo_cambio(&a, &[], t + S(1)), Some(S(4)));
        assert_eq!(arb.scegli(&a, &[], &[], &["agenti"], false, t + Duration::from_millis(4900)), Mostra::Attenzione { voce_id: "i".into() });
        assert_eq!(arb.scegli(&a, &[], &[], &["agenti"], false, t + S(5)), Mostra::Riposo { puntino: Some(Livello::Informazione) });
        assert_eq!(arb.prossimo_cambio(&a, &[], t + S(5)), None);
        // Un'attenzione senza durata: mai larga, solo il puntino, nessuna sveglia.
        let mai = Accanto { tipo: None, larga: None, nascosta: false };
        let b = con_accanto(vec![(di(Fonte::Pc, "a", Livello::Attenzione, t), mai)]);
        let mut arb = Arbitro::default();
        assert_eq!(arb.scegli(&b, &[], &[], &["agenti"], false, t), Mostra::Riposo { puntino: Some(Livello::Attenzione) });
        assert_eq!(arb.prossimo_cambio(&b, &[], t), None);
        // Un bloccante con una durata resta il bloccante (passo 1), fermo.
        let c = con_accanto(vec![(di(Fonte::Claude, "b", Livello::Bloccante, t), cinque)]);
        assert_eq!(Arbitro::default().scegli(&c, &[], &[], &["agenti"], false, t + S(60)), Mostra::Bloccante { voce_id: "b".into(), altri: 0 });
    }

    /// P17: `metti` senza accanto mette quello di prima: il tipo di `tipo_di`, 20 s per l'attenzione,
    /// niente per informazione e bloccante.
    #[test]
    fn senza_accanto_come_oggi() {
        let t = Instant::now();
        let voci = vec![
            di(Fonte::Casa, crate::attenzione::ID_CASA_OFFLINE, Livello::Attenzione, t),
            di(Fonte::Casa, "a", Livello::Attenzione, t),
            di(Fonte::Pc, "i", Livello::Informazione, t),
            di(Fonte::Claude, "b", Livello::Bloccante, t),
        ];
        let a = attese(voci.clone());
        for v in &voci {
            assert_eq!(a.tipo(&v.id), crate::avvisi::tipo_di(v), "{}", v.id);
        }
        assert_eq!(a.tipo(crate::attenzione::ID_CASA_OFFLINE), Some(TipoAvviso::CasaIrraggiungibile));
        assert_eq!(a.larga(crate::attenzione::ID_CASA_OFFLINE), Some(S(20)));
        assert_eq!(a.larga("a"), Some(S(20)));
        assert_eq!(a.larga("i"), None);
        assert_eq!(a.larga("b"), None);
    }

    /// D9: col Non disturbare passano le voci e i fatti dei tipi ammessi (il tipo viene
    /// dall'accanto); un tipo ammesso senza durata resta innocuo.
    #[test]
    fn ammessi_fanno_passare_il_tipo() {
        let t = Instant::now();
        let id = crate::claude::id_voci("s1")[0].clone();
        let a = attese(vec![di(Fonte::Claude, &id, Livello::Attenzione, t)]);
        assert_eq!(a.tipo(&id), Some(TipoAvviso::ClaudeAspetta));
        let aspetta = Ammessi { attivita: None, tipi: vec![TipoAvviso::ClaudeAspetta] };
        assert_eq!(Arbitro::default().scegli_con(&a, &[], &[], &ORDINE, true, &aspetta, t + S(1)), Mostra::Attenzione { voce_id: id.clone() });
        let puntino = Mostra::Riposo { puntino: Some(Livello::Attenzione) };
        assert_eq!(Arbitro::default().scegli_con(&a, &[], &[], &ORDINE, true, &Ammessi::default(), t + S(1)), puntino);
        assert_eq!(Arbitro::default().scegli_con(&a, &[], &[], &ORDINE, true, &Ammessi::del_focus(), t + S(1)), puntino);
        // Il tipo ammesso ma senza durata (per esempio su «Solo Coda»): nessuna pillola larga.
        let senza = con_accanto(vec![(di(Fonte::Claude, &id, Livello::Attenzione, t), Accanto { tipo: Some(TipoAvviso::ClaudeAspetta), larga: None, nascosta: false })]);
        assert_eq!(Arbitro::default().scegli_con(&senza, &[], &[], &ORDINE, true, &aspetta, t + S(1)), puntino);
        // Un fatto di Agenti passa solo con «Claude ha finito» fra i tipi.
        let f = [fatto("agenti", "g", t, None)];
        let vuote = Attese::default();
        let finito = Ammessi { attivita: None, tipi: vec![TipoAvviso::ClaudeFinito] };
        assert_eq!(Arbitro::default().scegli_con(&vuote, &[], &f, &ORDINE, true, &finito, t + S(1)), Mostra::Fatto { id: "g".into(), visto_alle: None });
        assert_eq!(Arbitro::default().scegli_con(&vuote, &[], &f, &ORDINE, true, &aspetta, t + S(1)), Mostra::Riposo { puntino: None });
        // Un'attività passa solo col suo modulo in `attivita`, mai per un tipo.
        let at = [attivita("agenti", "x", t)];
        assert_eq!(Arbitro::default().scegli_con(&vuote, &at, &[], &ORDINE, true, &finito, t + S(1)), Mostra::Riposo { puntino: None });
    }
}
