//! Le revoche degli accessi di Google (H3, Task 4), senza rete né interfaccia: quali sono in corso,
//! quali non sono riuscite e che cosa dirne, e se un accesso si può revocare.
//!
//! **Revocare toglie tutta la concessione di un account**, non un token solo: sullo stesso account
//! cadrebbe anche l'accesso in uso, e una revoca ancora in corso può spegnere un consenso dato
//! intanto. Per questo si decide con [`decidi`] e finché [`Revoche::in_corso`] non si apre il browser.
//!
//! Un account è il `sub` di Google, confrontato esatto: l'email può cambiare. Non esce mai di qui, e
//! nessun tipo di questo file ha `Debug`.

pub(super) const SCOLLEGATO_NO: &str =
    "Scollegato da isola, ma l'accesso su Google può essere rimasto. Toglilo dalla pagina del tuo account Google, fra le app collegate.";
pub(super) const RIMASTO: &str =
    "L'accesso di prima può essere rimasto su Google. Toglilo dalla pagina del tuo account Google, fra le app collegate.";
pub(super) const FORSE: &str =
    "Se hai usato un altro account Google, il suo accesso può essere rimasto. Toglilo dalla pagina del tuo account Google, fra le app collegate.";

/// Che cosa fare di un accesso che isola non tiene.
#[derive(PartialEq)]
pub(super) enum Decisione {
    Revoca,
    /// È dell'account da proteggere: revocarlo lo spegnerebbe.
    Tieni,
    /// Non si sa: non si revoca, si avvisa.
    Dubbio,
}

/// `protetto`: il `sub` dell'account che deve restare collegato, vuoto se non si conosce; `None` se non
/// ce n'è uno. `account`: di chi è l'accesso, se si sa.
pub(super) fn decidi(protetto: Option<&str>, account: Option<&str>) -> Decisione {
    match (protetto, account.filter(|a| !a.is_empty())) {
        (None, _) => Decisione::Revoca,
        (Some(""), _) | (_, None) => Decisione::Dubbio,
        (Some(p), Some(a)) if p == a => Decisione::Tieni,
        _ => Decisione::Revoca,
    }
}

/// Com'è finita una revoca.
#[derive(Clone, Copy, PartialEq)]
pub enum EsitoRevoca {
    /// Google ha tolto tutta la concessione dell'account.
    Revocato,
    /// Google non riconosce quel token: non vale più, ma di altri dello stesso account non dice nulla.
    GiaNonValido,
    NonRiuscita,
}

/// Perché si revoca.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Motivo {
    /// «Scollega» (o un file nuovo), nella generazione data: finché è quella, l'esito è il suo.
    Scollega(u64),
    /// Un accesso scartato o sostituito: se riesce non se ne parla.
    Scarto,
}

struct Revoca {
    numero: u64,
    motivo: Motivo,
    account: Option<String>,
}

#[derive(Default)]
pub(super) struct Revoche {
    ultima: u64,
    in_corso: Vec<Revoca>,
    /// Non riuscite, finché non si leggono o si risolvono.
    rimaste: Vec<(Motivo, Option<String>)>,
    forse: bool,
}

impl Revoche {
    /// Una revoca che parte; il numero torna a [`Revoche::finita`].
    pub(super) fn parte(&mut self, motivo: Motivo, account: Option<String>) -> u64 {
        self.ultima += 1;
        self.in_corso.push(Revoca { numero: self.ultima, motivo, account });
        self.ultima
    }

    /// L'esito di una revoca, una volta sola: il suo motivo, `None` se il numero non è in corso. Se
    /// Google ha revocato, cade anche l'avviso di una precedente sullo stesso account.
    pub(super) fn finita(&mut self, numero: u64, esito: EsitoRevoca) -> Option<Motivo> {
        let i = self.in_corso.iter().position(|r| r.numero == numero)?;
        let Revoca { motivo, account, .. } = self.in_corso.swap_remove(i);
        match esito {
            EsitoRevoca::Revocato => self.risolta(account.as_deref()),
            EsitoRevoca::GiaNonValido => {}
            EsitoRevoca::NonRiuscita => self.rimasta(motivo, account),
        }
        Some(motivo)
    }

    pub(super) fn in_corso(&self) -> bool {
        !self.in_corso.is_empty()
    }

    /// Un accesso che non si può nemmeno provare a revocare, o la cui revoca non è riuscita.
    pub(super) fn rimasta(&mut self, motivo: Motivo, account: Option<String>) {
        self.rimaste.push((motivo, account));
    }

    /// Può essere rimasto un accesso, ma non si sa.
    pub(super) fn forse(&mut self) {
        self.forse = true;
    }

    /// L'accesso di `account` non è più un avanzo: revocato, oppure di nuovo quello in uso.
    pub(super) fn risolta(&mut self, account: Option<&str>) {
        if let Some(account) = account.filter(|a| !a.is_empty()) {
            self.rimaste.retain(|(_, a)| a.as_deref() != Some(account));
        }
    }

    /// Paolo ha visto gli avvisi.
    pub(super) fn lette(&mut self) {
        self.rimaste.clear();
        self.forse = false;
    }

    /// Se può essere rimasto un accesso di un altro account; vuoto se no. Non è un errore: sta per conto suo.
    pub(super) fn dubbio(&self) -> &'static str {
        if self.forse { FORSE } else { "" }
    }

    /// Quali revoche non sono riuscite, vuoto se nessuna: ogni frase una volta. Quella di «Scollega» solo finché la
    /// sua generazione è quella di adesso; dopo, «Scollegato da isola» potrebbe non essere più vero.
    pub(super) fn frasi(&self, generazione: u64) -> String {
        let di_adesso = |m: &Motivo| *m == Motivo::Scollega(generazione);
        let quali = [
            (self.rimaste.iter().any(|(m, _)| di_adesso(m)), SCOLLEGATO_NO),
            (self.rimaste.iter().any(|(m, _)| !di_adesso(m)), RIMASTO),
        ];
        let frasi: Vec<&str> = quali.iter().filter(|(si, _)| *si).map(|(_, f)| *f).collect();
        frasi.join(" ")
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn si_revoca_solo_un_accesso_certamente_altrui() {
        use Decisione::*;
        for (protetto, account, atteso) in [
            (None, None, Revoca),
            (None, Some("1"), Revoca),
            (Some("1"), Some("2"), Revoca),
            (Some("1"), Some("1"), Tieni),
            (Some("aB"), Some("ab"), Revoca),
            (Some("1"), None, Dubbio),
            (Some("1"), Some(""), Dubbio),
            (Some(""), Some("1"), Dubbio),
            (Some(""), Some(""), Dubbio),
        ] {
            assert!(decidi(protetto, account) == atteso, "{protetto:?} {account:?}");
        }
    }

    #[test]
    fn ogni_revoca_finisce_una_volta_sola() {
        let mut r = Revoche::default();
        let a = r.parte(Motivo::Scollega(3), None);
        let b = r.parte(Motivo::Scarto, None);
        assert!(r.finita(a, EsitoRevoca::NonRiuscita) == Some(Motivo::Scollega(3)));
        assert!(r.in_corso());
        assert!(r.finita(a, EsitoRevoca::NonRiuscita).is_none() && r.finita(99, EsitoRevoca::Revocato).is_none());
        assert!(r.finita(b, EsitoRevoca::Revocato) == Some(Motivo::Scarto));
        assert!(!r.in_corso());
        assert_eq!(r.frasi(3), SCOLLEGATO_NO);
        assert_eq!(r.frasi(4), RIMASTO, "dopo, «Scollegato da isola» può non essere vero");
    }

    /// Il dubbio sta per conto suo: non è un errore.
    #[test]
    fn frasi_degli_accessi_rimasti() {
        let dove = "Toglilo dalla pagina del tuo account Google, fra le app collegate.";
        assert_eq!(SCOLLEGATO_NO, format!("Scollegato da isola, ma l'accesso su Google può essere rimasto. {dove}"));
        assert_eq!(RIMASTO, format!("L'accesso di prima può essere rimasto su Google. {dove}"));
        assert_eq!(FORSE, format!("Se hai usato un altro account Google, il suo accesso può essere rimasto. {dove}"));
        let mut r = Revoche::default();
        r.forse();
        assert_eq!((r.frasi(0).as_str(), r.dubbio()), ("", FORSE));
        r.lette();
        assert_eq!(r.dubbio(), "");
    }

    #[test]
    fn avvisi_letti_o_risolti() {
        let conto = |c: &str| Some(c.to_owned());
        let mut r = Revoche::default();
        r.rimasta(Motivo::Scarto, conto("1"));
        r.rimasta(Motivo::Scarto, conto("1"));
        assert_eq!(r.frasi(0), RIMASTO, "una volta sola");
        r.rimasta(Motivo::Scollega(0), conto("2"));
        r.forse();
        assert_eq!((r.frasi(0), r.dubbio()), (format!("{SCOLLEGATO_NO} {RIMASTO}"), FORSE));
        // Una revoca riuscita dello stesso account li risolve; di un altro o ignoto no.
        for (account, resta) in [(None, true), (conto(""), true), (conto("2"), true), (conto("1"), false)] {
            let n = r.parte(Motivo::Scarto, account);
            r.finita(n, EsitoRevoca::Revocato);
            assert_eq!(r.frasi(0).contains(RIMASTO), resta);
        }
        assert_eq!((r.frasi(0).as_str(), r.dubbio()), ("", FORSE));
        r.lette();
        assert_eq!(r.frasi(0), "");
    }
}
