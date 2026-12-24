//! Il collegamento a Claude Code dalle Impostazioni (M3, Task 7 e 7B, spec §6.1 e §10).
//!
//! **Mai una scrittura senza il «sì» dell'utente.** `prepara_collegamento` legge e basta: mostra
//! che cosa resterebbe in `settings.json` e che cosa di isola già presente verrebbe sostituito; solo
//! `conferma_collegamento` (il pulsante «Scrivi in settings.json») scrive, e **solo se la modifica è
//! identica a quella letta**: prima di scrivere rilegge il file e rifà l'unione, e se nel frattempo
//! è cambiato qualcosa (comprese le voci vecchie da togliere o la barra di stato) non scrive e
//! mostra la nuova anteprima. All'avvio `controlla_all_avvio` non scrive mai: al più mette una
//! voce informativa.
//!
//! Il canale è il tubo protetto con l'aiutante `isola-hook.exe` (spec §10): nessun codice, nessuna
//! variabile d'ambiente, nessuna porta, nessun segreto nel portachiavi. Le voci di `settings.json`
//! lanciano l'aiutante accanto a questo programma.

use super::NOME_AIUTANTE;
use crate::attenzione::{Fonte, Livello, Pulsante, Voce, PULSANTE_IMPOSTAZIONI};
use crate::claude::ID_AGGIORNA;
use crate::ponte::Ponte;
use crate::FinestraImpostazioni;
use claude_hook::installa::{self, Anteprima, Piano, Scrittura, Stato};
use claude_hook::tubo::ConfigTubo;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Dove e come si installa: il file di Claude Code, il programma accanto a cui sta l'aiutante, e
/// il tubo da aprire dopo la scrittura. I test lo costruiscono sopra una cartella temporanea; il
/// programma vero con `Contesto::reale`.
pub struct Contesto {
    pub file: PathBuf,
    pub exe: PathBuf,
    /// Il percorso corto 8.3 di un file (sui percorsi con spazi); `None` se non c'è.
    pub corto: fn(&Path) -> Option<PathBuf>,
    /// Il tubo da aprire dopo la scrittura (`None`: non si apre, per i test e per chi non ha il nome).
    pub tubo: Option<ConfigTubo>,
}

impl Contesto {
    /// In prova (`ITSYHOME_ASSISTENTE_DIR`) il file è `<cartella di prova>\claude-finto\settings.json`:
    /// il vero `settings.json` non si tocca.
    pub fn reale() -> Contesto {
        let cartella_prova = std::env::var_os(crate::avvio::VAR_CARTELLA).filter(|v| !v.is_empty());
        let file = match &cartella_prova {
            Some(d) => Path::new(d).join("claude-finto").join("settings.json"),
            None => {
                let config = std::env::var_os("CLAUDE_CONFIG_DIR");
                let home = std::env::var_os("USERPROFILE")
                    .or_else(|| std::env::var_os("HOME"))
                    .map(PathBuf::from);
                match (home, config.as_deref().filter(|c| !c.is_empty())) {
                    (Some(h), c) => installa::file_impostazioni(c, &h),
                    (None, Some(c)) => installa::file_impostazioni(Some(c), Path::new("")),
                    // Né casa né cartella di Claude Code: nessun file (le operazioni lo dicono).
                    (None, None) => PathBuf::new(),
                }
            }
        };
        Contesto {
            file,
            exe: std::env::current_exe().unwrap_or_default(),
            corto: crate::sistema::percorso::percorso_corto,
            tubo: super::config_tubo(),
        }
    }

    /// `isola-hook.exe` accanto a questo programma: ciò che le voci lanciano.
    fn aiutante(&self) -> PathBuf {
        self.exe.with_file_name(NOME_AIUTANTE)
    }

    fn piano(&self) -> Piano {
        let aiutante = self.aiutante();
        let comando_barra = installa::comando_barra(&aiutante, self.corto);
        let comando_stop_shell = installa::comando_stop_shell(&aiutante, self.corto);
        Piano {
            aiutante,
            comando_barra,
            forma_stop: installa::FORMA_STOP,
            comando_stop_shell,
            stop_async: installa::STOP_CON_ASYNC,
        }
    }

    fn controlla(&self) -> Result<(), String> {
        if self.file.as_os_str().is_empty() {
            return Err(
                "Non trovo la cartella di Claude Code (manca la cartella dell'utente).".into(),
            );
        }
        Ok(())
    }

    /// Come `controlla`, e l'aiutante c'è (scrivere voci che lanciano un file che non esiste
    /// farebbe fallire ogni hook).
    fn controlla_per_scrivere(&self) -> Result<(), String> {
        self.controlla()?;
        let a = self.aiutante();
        if !self.piano().percorso_valido() {
            return Err(format!(
                "Il percorso di {NOME_AIUTANTE} non è un testo UTF-8 valido e non si può scrivere in settings.json: {}",
                a.display()
            ));
        }
        if !a.is_file() {
            return Err(format!(
                "Non trovo {NOME_AIUTANTE} accanto al programma ({}): reinstalla isola.",
                a.display()
            ));
        }
        Ok(())
    }
}

/// Il messaggio quando, fra l'anteprima e «Scrivi», il file è cambiato in modo che conta.
pub const FILE_CAMBIATO_DOPO_L_ANTEPRIMA: &str =
    "settings.json è cambiato dopo l'anteprima: controlla di nuovo ciò che verrà scritto prima di confermare.";

/// Che cosa l'utente vede prima di confermare.
pub struct Preparazione {
    pub anteprima: Anteprima,
    /// Il file che si scriverebbe.
    pub file: PathBuf,
    /// Il programma sta in un percorso che la shell di Claude Code non può leggere e senza nome
    /// corto: la barra di stato non si configura.
    pub barra_non_scrivibile: bool,
    /// Questa è la seconda anteprima: il file è cambiato dopo la prima (`FILE_CAMBIATO_DOPO_L_ANTEPRIMA`).
    pub cambiato: bool,
}

impl Preparazione {
    /// Le frasi di avviso, una per riga, nell'ordine in cui vanno lette.
    pub fn avvisi(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.cambiato {
            v.push(FILE_CAMBIATO_DOPO_L_ANTEPRIMA.to_owned());
        }
        for s in &self.anteprima.sostituite {
            v.push(format!("Già in settings.json · {s}"));
        }
        if self.anteprima.hook_disabilitati {
            v.push(
                "«disableAllHooks» è attivo in settings.json: finché resta così, Claude Code non esegue né gli hook né la barra di stato."
                    .to_owned(),
            );
        }
        if self.anteprima.barra_occupata {
            v.push(
                "La barra di stato è già usata: i limiti dell'abbonamento non saranno disponibili."
                    .to_owned(),
            );
        } else if self.barra_non_scrivibile {
            v.push(
                "Il programma sta in un percorso con spazi e senza nome corto: la barra di stato non si configura e i limiti dell'abbonamento non saranno disponibili."
                    .to_owned(),
            );
        }
        v
    }
}

/// L'esito di «Scrivi in settings.json».
pub enum Esito {
    /// Scritto: il collegamento c'è e il tubo si è aperto (o ha la sua voce d'errore).
    Scritto,
    /// Il file è cambiato dopo l'anteprima: **nulla è stato scritto**; ecco la nuova anteprima.
    Cambiato(Preparazione),
}

impl Ponte {
    fn preparazione(&self, cx: &Contesto, anteprima: Anteprima, cambiato: bool) -> Preparazione {
        Preparazione {
            anteprima,
            file: cx.file.clone(),
            barra_non_scrivibile: cx.piano().comando_barra.is_none(),
            cambiato,
        }
    }

    /// Legge `settings.json` e prepara il collegamento: l'anteprima delle voci di isola come
    /// resteranno e di ciò che si sostituisce. **Non scrive nulla.**
    pub fn prepara_collegamento(&self, cx: &Contesto) -> Result<Preparazione, String> {
        cx.controlla_per_scrivere()?;
        let v = installa::leggi(&cx.file).map_err(|e| e.to_string())?;
        let anteprima = installa::anteprima(&v, &cx.piano());
        *self.claude_preparato.borrow_mut() = Some(anteprima.clone());
        Ok(self.preparazione(cx, anteprima, false))
    }

    /// «Scrivi in settings.json»: rilegge il file, rifà l'unione e la confronta con l'anteprima che
    /// l'utente ha letto. Uguale → scrive (con la riserva alla prima volta), segna il collegamento
    /// e apre il tubo. Diversa → **non scrive** e restituisce la nuova anteprima. L'anteprima si
    /// consuma a ogni conferma: senza una letta non si scrive.
    pub fn conferma_collegamento(&self, cx: &Contesto) -> Result<Esito, String> {
        cx.controlla_per_scrivere()?;
        let Some(letta) = self.claude_preparato.borrow_mut().take() else {
            return Err("Prima leggi l'anteprima di ciò che verrà scritto.".into());
        };
        let v = installa::leggi(&cx.file).map_err(|e| e.to_string())?;
        let piano = cx.piano();
        let ora = installa::anteprima(&v, &piano);
        if ora != letta {
            *self.claude_preparato.borrow_mut() = Some(ora.clone());
            return Ok(Esito::Cambiato(self.preparazione(cx, ora, true)));
        }
        // Ultimo controllo dentro la scrittura: se il file cambia fra la lettura e il `rename` non si
        // scrive e si mostra la nuova anteprima (resta solo la finestra di microsecondi del rename).
        let unito = installa::unisci(v.clone(), &piano);
        match installa::scrivi_se_invariato(&cx.file, &v, &unito).map_err(|e| e.to_string())? {
            Scrittura::Scritto => {}
            Scrittura::Cambiato => {
                let v = installa::leggi(&cx.file).map_err(|e| e.to_string())?;
                let nuova = installa::anteprima(&v, &piano);
                *self.claude_preparato.borrow_mut() = Some(nuova.clone());
                return Ok(Esito::Cambiato(self.preparazione(cx, nuova, true)));
            }
        }
        self.casa.aggiorna_config(|c| {
            c.claude.collegato = true;
            c.claude.aggiornamento_ignorato = false;
        });
        self.moduli_aggiorna("agenti");
        self.togli_voce(ID_AGGIORNA);
        if let Some(tubo) = cx.tubo.clone() {
            super::avvia_con(self, tubo);
        }
        // Le voci appena scritte sono quelle giuste: da qui si può rispondere (se acceso).
        self.aggiorna_rispondi(cx);
        Ok(Esito::Scritto)
    }

    /// Toglie il collegamento: via le nostre voci da `settings.json` (solo se ce ne sono; il resto
    /// resta) e il tubo. Un file illeggibile non si riscrive, ma il lato di isola si spegne lo
    /// stesso (tubo fermo, «collegato» tolto) e l'errore dice come rimediare.
    pub fn scollega(&self, cx: &Contesto) -> Result<(), String> {
        cx.controlla()?;
        let v = match installa::leggi(&cx.file) {
            Ok(v) => v,
            Err(e) => {
                self.spegni_collegamento();
                return Err(format!(
                    "{e}. Ho fermato l'ascolto di isola ma non ho toccato settings.json: correggilo (o togli a mano le voci di isola) e, se serve, ricollega."
                ));
            }
        };
        let senza = installa::togli(v.clone());
        if senza != v {
            let esito =
                installa::scrivi_se_invariato(&cx.file, &v, &senza).map_err(|e| e.to_string())?;
            if esito == Scrittura::Cambiato {
                return Err(
                    "settings.json è cambiato mentre lo leggevo: non ho scritto nulla, riprova."
                        .into(),
                );
            }
        }
        self.spegni_collegamento();
        Ok(())
    }

    /// Il lato di isola dello scollegamento: tubo fermo, «collegato» e avviso ignorato tolti, via
    /// le voci del collegamento.
    fn spegni_collegamento(&self) {
        *self.claude_preparato.borrow_mut() = None;
        self.claude_rispondi.store(false, std::sync::atomic::Ordering::SeqCst);
        self.claude_ferma_tubo();
        self.casa.aggiorna_config(|c| {
            c.claude.collegato = false;
            c.claude.aggiornamento_ignorato = false;
        });
        self.moduli_aggiorna("agenti");
        self.togli_voce(ID_AGGIORNA);
        self.togli_voce(crate::claude::ID_COLLEGAMENTO);
    }

    /// Collegato, ma `settings.json` non dice più ciò che questo programma si aspetta: voci
    /// mancanti (anche una sola), di un altro percorso o forma, vecchie HTTP, barra cambiata, o
    /// nessuna voce nostra.
    pub fn collegamento_da_aggiornare(&self, cx: &Contesto) -> bool {
        if !self.casa.con_config(|c| c.claude.collegato) {
            return false;
        }
        // Un file che non si legge non si commenta qui: lo dice la sezione Claude alla prima azione.
        let Ok(v) = installa::leggi(&cx.file) else {
            return false;
        };
        installa::stato(&v, &cx.piano()) != Stato::Aggiornato
    }

    /// Il collegamento è come lo scriverebbe questo programma (D9, P11): collegato, `settings.json`
    /// leggibile e le voci giuste (compresa la voce `Stop` che sveglia Claude). Positivo: un file
    /// illeggibile dà `false` (mentre `collegamento_da_aggiornare` non lo commenta e dà `false`
    /// anche lui).
    pub fn collegamento_aggiornato(&self, cx: &Contesto) -> bool {
        if !self.casa.con_config(|c| c.claude.collegato) {
            return false;
        }
        installa::leggi(&cx.file).is_ok_and(|v| installa::stato(&v, &cx.piano()) == Stato::Aggiornato)
    }

    /// Si può rispondere dall'isola (D9): «Rispondi dall'isola» acceso e collegamento aggiornato.
    pub fn rispondi_possibile(&self, cx: &Contesto) -> bool {
        self.casa.con_config(|c| c.claude.rispondi) && self.collegamento_aggiornato(cx)
    }

    /// Il segnale che il gestore del tubo legge per aprire le attese (D8): ricalcolato all'avvio
    /// (e a «Riprova»), dopo il collegamento o l'aggiornamento e allo scollegamento.
    fn aggiorna_rispondi(&self, cx: &Contesto) {
        self.claude_rispondi.store(self.rispondi_possibile(cx), std::sync::atomic::Ordering::SeqCst);
    }

    /// All'avvio: se il collegamento va aggiornato lo si dice con una voce informativa. Non scrive
    /// mai nulla.
    pub fn controlla_all_avvio(&self, cx: &Contesto) {
        // H1 (D9): si può rispondere dall'isola solo con le voci giuste.
        self.aggiorna_rispondi(cx);
        // «Archivia» detto una volta: non si ripete a ogni avvio (chi vuole solo una parte
        // dell'integrazione ha tolto le voci di proposito); tornerà dopo un nuovo collega/scollega.
        if self.casa.con_config(|c| c.claude.aggiornamento_ignorato) {
            self.togli_voce(ID_AGGIORNA);
        } else if self.collegamento_da_aggiornare(cx) {
            self.metti_voce(
                Voce {
                    id: ID_AGGIORNA.into(),
                    livello: Livello::Informazione,
                    fonte: Fonte::Claude,
                    // Il titolo sta nella misura della riga della Coda senza ellissi; il motivo, la
                    // prima frase del dettaglio, va nella sua seconda riga (giro grafico, A13).
                    titolo: crate::claude::TITOLO_AGGIORNA.into(),
                    dettaglio: format!(
                        "{}. Quelle in settings.json non sono più di questo programma: aggiornale da Impostazioni › Claude, non cambio nulla senza il tuo ok.",
                        crate::claude::MOTIVO_AGGIORNA
                    ),
                    pulsanti: vec![
                        Pulsante::new(PULSANTE_IMPOSTAZIONI, "Impostazioni"),
                        Pulsante::new(crate::attenzione::PULSANTE_HO_CAPITO, crate::coda::VERBO_TOGLI),
                    ],
                    creata: Instant::now(),
                    permesso: None,
                    destinazione: "agenti",
                    raggruppa_come: None,
                },
                true,
            );
        } else {
            self.togli_voce(ID_AGGIORNA);
        }
    }

    /// «Riprova» della pagina Agenti «Claude Code da aggiornare»: ricontrolla il collegamento (la
    /// lettura è immediata, non c'è un «Provo…» da aspettare). Se non va più aggiornato la voce
    /// sparisce e la pagina torna quella di sempre; se sì dice «Ancora da aggiornare · 09:23».
    pub fn riprova_aggiornamento(&self) {
        use crate::moduli::pagina_casa::Riprova;
        self.controlla_all_avvio(&Contesto::reale());
        let ancora = self.attese.borrow().contiene(ID_AGGIORNA);
        self.riprova_claude.set(if ancora { Riprova::Fallita } else { Riprova::Nessuna });
        if ancora {
            *self.riprova_claude_alle.borrow_mut() = crate::orologio::adesso().0;
        }
        self.aggiorna_vista_claude();
    }

    /// Dà alla finestra delle Impostazioni lo stato di Claude Code e le sue azioni.
    pub(crate) fn collega_claude(&self, f: &FinestraImpostazioni) {
        let cx = Contesto::reale();
        f.set_claude_disponibile(cfg!(windows));
        self.mostra_stato_claude(f, &cx);
        f.on_claude_prepara(|| {
            if let Some(p) = crate::ponte::ponte() {
                p.claude_prepara_ui();
            }
        });
        f.on_claude_conferma(|| {
            if let Some(p) = crate::ponte::ponte() {
                p.claude_conferma_ui();
            }
        });
        f.on_claude_annulla(|| {
            if let Some(p) = crate::ponte::ponte() {
                *p.claude_preparato.borrow_mut() = None;
            }
        });
        f.on_claude_scollega(|| {
            if let Some(p) = crate::ponte::ponte() {
                p.claude_scollega_ui();
            }
        });
        self.collega_rispondi(f, Contesto::reale);
        #[cfg(any(windows, test))]
        self.collega_storico(f);
    }

    /// «Storico delle attività» e «Cancella lo storico» (H1, Task 8): lo stato salvato, il cambio
    /// e la cancellazione confermata.
    #[cfg(any(windows, test))]
    pub(crate) fn collega_storico(&self, f: &FinestraImpostazioni) {
        f.set_claude_storico(self.casa.con_config(|c| c.claude.storico));
        f.on_cambia_storico(|si| {
            if let Some(p) = crate::ponte::ponte() {
                p.storico_acceso(si);
            }
        });
        f.set_claude_storico_errore("".into());
        let debole = slint::ComponentHandle::as_weak(f);
        f.on_cancella_storico(move || {
            if let Some(p) = crate::ponte::ponte() {
                let riuscita = p.storico_cancella();
                if let Some(f) = debole.upgrade() {
                    let errore = if riuscita { "" } else { crate::ponte::con_storico::CANCELLAZIONE_NON_RIUSCITA };
                    f.set_claude_storico_errore(errore.into());
                }
            }
        });
    }

    /// «Rispondi a Claude dall'isola» (H1, Task 6): lo stato salvato e il cambio; `contesto` dice
    /// dove sta `settings.json` (quello vero, o uno di prova nei test).
    pub(crate) fn collega_rispondi(&self, f: &FinestraImpostazioni, contesto: impl Fn() -> Contesto + 'static) {
        f.set_claude_rispondi(self.casa.con_config(|c| c.claude.rispondi));
        f.on_cambia_rispondi(move |si| {
            if let Some(p) = crate::ponte::ponte() {
                p.cambia_rispondi_in(&contesto(), si);
            }
        });
    }

    /// L'interruttore cambiato, su un contesto dato: salvato in `claude.rispondi`, ricalcolato il
    /// segnale del gestore (D8, D9) e, spento, ogni attesa aperta riceve `Annulla` e sparisce (come
    /// alla chiusura del tubo). `settings.json` non si tocca (spec §2.5: le voci restano).
    pub(crate) fn cambia_rispondi_in(&self, cx: &Contesto, si: bool) {
        self.casa.aggiorna_config(|c| c.claude.rispondi = si);
        self.aggiorna_rispondi(cx);
        if !si {
            self.claude_chiudi_attese();
        }
    }

    pub(crate) fn con_finestra_claude(&self, f: impl FnOnce(&FinestraImpostazioni)) {
        if let Some(finestra) = self.finestra.borrow().upgrade() {
            f(&finestra);
        }
    }

    /// Stato di adesso: «Collegato», «Non collegato», «Da aggiornare» o «Disponibile solo su Windows».
    fn mostra_stato_claude(&self, f: &FinestraImpostazioni, cx: &Contesto) {
        let collegato = self.casa.con_config(|c| c.claude.collegato);
        let da_aggiornare = self.collegamento_da_aggiornare(cx);
        let stato = match (cfg!(windows), collegato) {
            (false, _) => "Disponibile solo su Windows",
            (true, true) if da_aggiornare => "Da aggiornare",
            (true, true) => "Collegato",
            (true, false) => "Non collegato",
        };
        f.set_claude_stato(stato.into());
        f.set_claude_collegato(collegato);
        f.set_claude_da_aggiornare(da_aggiornare);
        // Sotto «Da aggiornare» il perché (lo stesso della riga della Coda); altrimenti niente.
        f.set_claude_motivo(if stato == "Da aggiornare" { crate::claude::MOTIVO_AGGIORNA } else { "" }.into());
        f.set_claude_file(cx.file.display().to_string().into());
    }

    fn esito_claude(&self, f: &FinestraImpostazioni, cx: &Contesto, esito: Result<&str, String>) {
        f.set_claude_passo(0);
        f.set_claude_anteprima("".into());
        f.set_claude_avvisi("".into());
        // RC-34: collegato o scollegato, l'esito della chiave (es. «Incolla prima la chiave…»)
        // non parla più di ciò che si vede.
        super::api::togli_esito_api(f);
        match esito {
            Ok(testo) => {
                f.set_claude_esito(testo.into());
                f.set_claude_esito_errore(false);
            }
            Err(e) => {
                f.set_claude_esito(e.into());
                f.set_claude_esito_errore(true);
            }
        }
        self.mostra_stato_claude(f, cx);
    }

    fn mostra_anteprima_claude(&self, f: &FinestraImpostazioni, prep: &Preparazione) {
        f.set_claude_esito("".into());
        f.set_claude_esito_errore(false);
        f.set_claude_anteprima(prep.anteprima.testo.clone().into());
        f.set_claude_avvisi(prep.avvisi().join("\n").into());
        f.set_claude_file(prep.file.display().to_string().into());
        f.set_claude_passo(1);
    }

    fn claude_prepara_ui(&self) {
        let cx = Contesto::reale();
        self.con_finestra_claude(|f| match self.prepara_collegamento(&cx) {
            Ok(prep) => self.mostra_anteprima_claude(f, &prep),
            Err(e) => self.esito_claude(f, &cx, Err(e)),
        });
    }

    fn claude_conferma_ui(&self) {
        self.claude_conferma_in(&Contesto::reale());
    }

    /// «Scrivi in settings.json» su un contesto dato (quello vero, o uno di prova nei test).
    fn claude_conferma_in(&self, cx: &Contesto) {
        let esito = self.conferma_collegamento(cx);
        self.con_finestra_claude(|f| match esito {
            // Nessun «Collegato.»: lo dice già lo stato della card (RC-34).
            Ok(Esito::Scritto) => self.esito_claude(f, cx, Ok("")),
            // Nulla scritto: si resta all'anteprima, aggiornata, con l'avviso in cima.
            Ok(Esito::Cambiato(prep)) => self.mostra_anteprima_claude(f, &prep),
            Err(e) => self.esito_claude(f, cx, Err(e)),
        });
    }

    fn claude_scollega_ui(&self) {
        self.claude_scollega_in(&Contesto::reale());
    }

    /// «Scollega» su un contesto dato (quello vero, o uno di prova nei test).
    fn claude_scollega_in(&self, cx: &Contesto) {
        let esito = self.scollega(cx);
        self.con_finestra_claude(|f| match esito {
            Ok(()) => self.esito_claude(
                f,
                cx,
                Ok("Scollegato: le voci di isola non sono più in settings.json."),
            ),
            Err(e) => self.esito_claude(f, cx, Err(e)),
        });
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::attenzione::Livello;
    use crate::claude::ID_AGGIORNA;
    use crate::ponte::test::ponte_di_prova;
    use serde_json::{json, Value};
    use tempfile::TempDir;

    /// Un contesto sopra una cartella temporanea: `app\assistente.exe` e `app\isola-hook.exe` (vuoti,
    /// bastano a esistere), il file finto in `claude\settings.json`, nessun tubo da aprire.
    fn contesto(d: &TempDir) -> Contesto {
        let app = d.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("assistente.exe"), b"").unwrap();
        std::fs::write(app.join(NOME_AIUTANTE), b"").unwrap();
        Contesto {
            file: d.path().join("claude").join("settings.json"),
            exe: app.join("assistente.exe"),
            corto: |_| None,
            tubo: None,
        }
    }

    #[cfg(windows)]
    fn tubo_di_prova() -> ConfigTubo {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        ConfigTubo {
            nome: format!(
                r"\\.\pipe\isola-prova-collegamento-{}-{}-{t}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ),
            cliente_atteso: std::env::current_exe().unwrap(),
            attesa_massima: claude_hook::ATTESA_MASSIMA,
        }
    }

    /// Il tubo da aprire nel test di conferma: uno vero (con nome unico) su Windows, nessuno altrove.
    #[cfg(windows)]
    fn tubo_per_prova() -> Option<ConfigTubo> {
        Some(tubo_di_prova())
    }

    #[cfg(not(windows))]
    fn tubo_per_prova() -> Option<ConfigTubo> {
        None
    }

    fn scrivi_file(cx: &Contesto, testo: &str) {
        std::fs::create_dir_all(cx.file.parent().unwrap()).unwrap();
        std::fs::write(&cx.file, testo).unwrap();
    }

    fn letto(cx: &Contesto) -> Value {
        installa::leggi(&cx.file).unwrap()
    }

    fn bak(cx: &Contesto) -> PathBuf {
        cx.file.with_file_name("settings.json.isola-bak")
    }

    /// Il piano vero prende la forma e l'`async` dello `Stop` dalle costanti, e il comando shell
    /// dal `corto` del contesto: il percorso con spazi obbliga a passare da lì.
    #[test]
    fn piano_con_la_forma_scelta() {
        let cx = Contesto {
            // Percorso con lo spazio, valido su ogni sistema (la CI gira anche su Linux e macOS).
            file: Path::new("Prova Lunga").join("settings.json"),
            exe: Path::new("Prova Lunga").join("assistente.exe"),
            corto: |_| Some(PathBuf::from("C:/PROVA~1")),
            tubo: None,
        };
        let p = cx.piano();
        assert_eq!(
            p.comando_stop_shell.as_deref(),
            Some("C:/PROVA~1/isola-hook.exe evento")
        );
        assert_eq!(p.comando_barra.as_deref(), Some("C:/PROVA~1/isola-hook.exe barra"));
        assert_eq!(p.forma_stop, installa::FORMA_STOP);
        assert_eq!(p.stop_async, installa::STOP_CON_ASYNC);
    }

    const ALTRO: &str =
        "{\n  \"model\": \"opus\",\n  \"permissions\": { \"allow\": [\"Bash(ls)\"] }\n}\n";

    /// Il file con le voci HTTP del Task 7 (come le scriveva) e la vecchia barra.
    fn file_del_task_7() -> String {
        let voce = r#"{ "hooks": [ { "type": "http", "url": "http://127.0.0.1:4321/isola/v1/evento", "headers": { "Authorization": "Bearer $ISOLA_HOOK_TOKEN" }, "allowedEnvVars": ["ISOLA_HOOK_TOKEN"], "timeout": 5 } ] }"#;
        let eventi = installa::EVENTI
            .iter()
            .map(|e| format!("\"{e}\": [{voce}]"))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            r#"{{ "model": "opus", "hooks": {{ {eventi} }}, "statusLine": {{ "type": "command", "command": "C:/x/assistente.exe --barra-stato 4321" }} }}"#
        )
    }

    /// Collega davvero, passando da anteprima e conferma.
    fn collega(p: &Ponte, cx: &Contesto) {
        p.prepara_collegamento(cx).unwrap();
        assert!(matches!(p.conferma_collegamento(cx), Ok(Esito::Scritto)));
    }

    #[test]
    fn conferma_scrive_solo_dopo_l_anteprima_e_conserva_il_resto() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = Contesto {
            tubo: tubo_per_prova(),
            ..contesto(&d)
        };
        scrivi_file(&cx, ALTRO);
        // L'anteprima non scrive nulla.
        let prep = p.prepara_collegamento(&cx).unwrap();
        assert!(
            prep.anteprima.testo.contains("PermissionRequest")
                && prep.anteprima.testo.contains("isola-hook.exe")
        );
        assert_eq!(
            std::fs::read_to_string(&cx.file).unwrap(),
            ALTRO,
            "file intatto"
        );
        assert!(!bak(&cx).exists() && !p.casa.con_config(|c| c.claude.collegato));
        assert!(p.claude_ascolto.borrow().is_none());
        // La conferma scrive: voci in forma exec, il resto com'era, riserva col file di prima.
        assert!(matches!(p.conferma_collegamento(&cx), Ok(Esito::Scritto)));
        let v = letto(&cx);
        assert_eq!(v["model"], "opus");
        assert_eq!(v["permissions"], json!({ "allow": ["Bash(ls)"] }));
        let aiutante = cx.aiutante();
        assert_eq!(
            v["hooks"]["PermissionRequest"][0]["hooks"][0]["command"],
            json!(aiutante.to_string_lossy())
        );
        assert_eq!(installa::stato(&v, &cx.piano()), Stato::Aggiornato);
        assert_eq!(std::fs::read_to_string(bak(&cx)).unwrap(), ALTRO);
        assert!(p.casa.con_config(|c| c.claude.collegato));
        assert!(
            p.claude_preparato.borrow().is_none(),
            "l'anteprima è consumata"
        );
        #[cfg(windows)]
        {
            assert!(p.claude_ascolto.borrow().is_some(), "il tubo si è aperto");
            super::super::spegni();
        }
        assert!(!p.collegamento_da_aggiornare(&cx));
    }

    #[test]
    fn conferma_senza_anteprima_non_scrive() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, ALTRO);
        assert!(p.conferma_collegamento(&cx).is_err());
        assert_eq!(std::fs::read_to_string(&cx.file).unwrap(), ALTRO);
        // Anche una conferma ripetuta dopo una riuscita: l'anteprima è consumata.
        collega(&p, &cx);
        let prima = std::fs::read(&cx.file).unwrap();
        assert!(p.conferma_collegamento(&cx).is_err());
        assert_eq!(std::fs::read(&cx.file).unwrap(), prima);
        // Senza file: nemmeno lo si crea.
        let (_s2, p2, _pillola2, d2) = ponte_di_prova();
        let cx2 = contesto(&d2);
        assert!(p2.conferma_collegamento(&cx2).is_err());
        assert!(!cx2.file.exists());
    }

    #[test]
    fn file_cambiato_dopo_l_anteprima() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, ALTRO);
        let prima = p.prepara_collegamento(&cx).unwrap();
        assert!(!prima.anteprima.barra_occupata && prima.anteprima.sostituite.is_empty());
        // Nel frattempo arrivano le vecchie voci HTTP di isola e la sua vecchia barra.
        let cambiato = file_del_task_7();
        scrivi_file(&cx, &cambiato);
        let esito = p.conferma_collegamento(&cx).unwrap();
        let Esito::Cambiato(nuova) = esito else {
            panic!("doveva non scrivere")
        };
        assert_eq!(
            std::fs::read_to_string(&cx.file).unwrap(),
            cambiato,
            "nulla scritto"
        );
        assert!(!bak(&cx).exists() && !p.casa.con_config(|c| c.claude.collegato));
        assert!(nuova.cambiato && nuova.avvisi()[0] == FILE_CAMBIATO_DOPO_L_ANTEPRIMA);
        assert!(
            nuova.anteprima.sostituite.len() >= 8,
            "le voci vecchie e la barra si vedono: {:?}",
            nuova.anteprima.sostituite
        );
        // Con la nuova anteprima in mano, la seconda conferma scrive.
        assert!(matches!(p.conferma_collegamento(&cx), Ok(Esito::Scritto)));
        let t = std::fs::read_to_string(&cx.file).unwrap();
        assert!(
            !t.contains("127.0.0.1")
                && !t.contains("--barra-stato")
                && t.contains("isola-hook.exe"),
            "{t}"
        );
    }

    #[test]
    fn una_modifica_altrui_che_non_cambia_la_nostra_scrive_e_la_conserva() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, ALTRO);
        p.prepara_collegamento(&cx).unwrap();
        // L'utente ha cambiato il modello: la nostra modifica è la stessa, si scrive e il cambio resta.
        scrivi_file(&cx, &ALTRO.replace("opus", "sonnet"));
        assert!(matches!(p.conferma_collegamento(&cx), Ok(Esito::Scritto)));
        assert_eq!(letto(&cx)["model"], "sonnet");
    }

    #[test]
    fn migrazione_dalle_voci_http() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, &file_del_task_7());
        let prep = p.prepara_collegamento(&cx).unwrap();
        assert_eq!(
            prep.anteprima
                .sostituite
                .iter()
                .filter(|s| s.contains("HTTP"))
                .count(),
            7
        );
        let avvisi = prep.avvisi().join("\n");
        assert!(
            avvisi.contains("Già in settings.json") && avvisi.contains("verrà tolta"),
            "{avvisi}"
        );
        assert!(matches!(p.conferma_collegamento(&cx), Ok(Esito::Scritto)));
        let t = std::fs::read_to_string(&cx.file).unwrap();
        assert!(
            !t.contains("http") && !t.contains("Bearer") && !t.contains("--barra-stato"),
            "{t}"
        );
        assert_eq!(installa::stato(&letto(&cx), &cx.piano()), Stato::Aggiornato);
        // Il file aveva già voci nostre: nessuna riserva (non è il file di prima di isola).
        assert!(!bak(&cx).exists());
    }

    #[test]
    fn nessun_segreto_scritto() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, ALTRO);
        collega(&p, &cx);
        // Cosa controlla e cosa no: solo ciò che il codice di isola può scrivere (nessuna voce nel
        // portachiavi di prova; nel file nessun codice, variabile, URL o intestazione). Non può
        // provare l'assenza di scritture nel registro (`HKCU\Environment`): il modulo che le faceva
        // non esiste più, e questo lo garantisce la revisione del codice, non il test.
        // Né nel portachiavi (nessuna voce), né nel file (nessun codice né riferimento a una variabile).
        assert_eq!(p.segreti.leggi("isola:claude-hook").unwrap(), None);
        let t = std::fs::read_to_string(&cx.file).unwrap();
        for vietato in [
            "ISOLA_HOOK_TOKEN",
            "Bearer",
            "headers",
            "allowedEnvVars",
            "127.0.0.1",
            "localhost",
        ] {
            assert!(!t.contains(vietato), "{vietato} in {t}");
        }
        // Scollegare non tocca nemmeno il portachiavi: nessuna scrittura né cancellazione.
        p.scollega(&cx).unwrap();
        assert_eq!(p.segreti.leggi("isola:claude-hook").unwrap(), None);
    }

    /// RC-34: collegare e scollegare cancellano l'esito della chiave (non è più vero: «Incolla prima
    /// la chiave…» dopo aver collegato Claude Code); collegato, nessun «Collegato.» sotto la card
    /// (lo dice già lo stato).
    #[test]
    fn collega_e_scollega_cancellano_gli_esiti_vecchi() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, ALTRO);
        let f = crate::FinestraImpostazioni::new().unwrap();
        *p.finestra.borrow_mut() = slint::ComponentHandle::as_weak(&f);
        f.set_api_esito("Incolla prima la chiave da amministratore.".into());
        f.set_api_esito_errore(true);
        p.prepara_collegamento(&cx).unwrap();
        p.claude_conferma_in(&cx);
        assert!(p.casa.con_config(|c| c.claude.collegato), "collegato davvero");
        assert_eq!(f.get_claude_esito().as_str(), "", "nessun «Collegato.» ripetuto");
        assert_eq!(f.get_api_esito().as_str(), "", "l'esito della chiave non resta");
        assert!(!f.get_api_esito_errore());

        f.set_api_esito("Chiave valida".into());
        p.claude_scollega_in(&cx);
        assert!(!p.casa.con_config(|c| c.claude.collegato));
        assert_eq!(f.get_api_esito().as_str(), "");
        assert!(f.get_claude_esito().starts_with("Scollegato"), "{}", f.get_claude_esito());
    }

    /// Giro grafico, Task 9: sotto «Da aggiornare» la finestra mostra il motivo (lo stesso della
    /// riga della Coda); collegato e aggiornato non ce n'è.
    #[cfg(windows)]
    #[test]
    fn da_aggiornare_dice_anche_il_motivo() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, "{}");
        collega(&p, &cx);
        let f = crate::FinestraImpostazioni::new().unwrap();
        p.mostra_stato_claude(&f, &cx);
        assert_eq!((f.get_claude_stato().as_str(), f.get_claude_motivo().as_str()), ("Collegato", ""));
        let altro = Piano {
            aiutante: PathBuf::from(r"D:\vecchio\isola-hook.exe"),
            comando_barra: None,
            forma_stop: installa::FormaStop::Exec,
            comando_stop_shell: None,
            stop_async: true,
        };
        installa::scrivi_sicuro(&cx.file, &installa::unisci(installa::togli(letto(&cx)), &altro)).unwrap();
        p.mostra_stato_claude(&f, &cx);
        assert_eq!(
            (f.get_claude_stato().as_str(), f.get_claude_motivo().as_str()),
            ("Da aggiornare", crate::claude::MOTIVO_AGGIORNA)
        );
    }

    #[test]
    fn scollega_toglie_le_voci_e_lascia_il_resto() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, ALTRO);
        collega(&p, &cx);
        assert!(!p.collegamento_da_aggiornare(&cx));
        p.scollega(&cx).unwrap();
        let dopo = std::fs::read_to_string(&cx.file).unwrap();
        assert!(!installa::ha_nostre(&letto(&cx)));
        assert!(
            dopo.contains("\"model\": \"opus\"") && dopo.contains("Bash(ls)"),
            "il resto resta: {dopo}"
        );
        assert!(
            !dopo.contains("isola-hook") && !dopo.contains("hooks"),
            "le voci di isola sono via: {dopo}"
        );
        assert!(!p.casa.con_config(|c| c.claude.collegato));
        assert!(p.claude_ascolto.borrow().is_none());
        // La riserva resta quella di prima di isola.
        assert_eq!(std::fs::read_to_string(bak(&cx)).unwrap(), ALTRO);
    }

    #[test]
    fn una_barra_altrui_comparsa_dopo_l_anteprima_non_si_scrive() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, ALTRO);
        let prima = p.prepara_collegamento(&cx).unwrap();
        assert!(!prima.anteprima.barra_occupata);
        let con_barra = ALTRO.replace(
            "\"model\"",
            "\"statusLine\": { \"type\": \"command\", \"command\": \"ccstatusline\" },
  \"model\"",
        );
        scrivi_file(&cx, &con_barra);
        let Ok(Esito::Cambiato(nuova)) = p.conferma_collegamento(&cx) else {
            panic!("doveva non scrivere")
        };
        assert_eq!(
            std::fs::read_to_string(&cx.file).unwrap(),
            con_barra,
            "nulla scritto"
        );
        assert!(!bak(&cx).exists());
        assert!(nuova.anteprima.barra_occupata && nuova.cambiato);
        assert!(!nuova.anteprima.testo.contains("statusLine"));
    }

    #[test]
    fn scollega_non_sovrascrive_un_file_cambiato_nel_frattempo() {
        // Scrittura condizionata: se fra la lettura e la scrittura il file cambia, nulla è scritto.
        let d = TempDir::new().unwrap();
        let f = d.path().join("settings.json");
        std::fs::write(
            &f,
            "{\"model\":\"opus\"}
",
        )
        .unwrap();
        let letto = installa::leggi(&f).unwrap();
        std::fs::write(
            &f,
            "{\"model\":\"sonnet\"}
",
        )
        .unwrap();
        let r = installa::scrivi_se_invariato(&f, &letto, &installa::togli(letto.clone())).unwrap();
        assert_eq!(r, Scrittura::Cambiato);
        assert_eq!(
            std::fs::read_to_string(&f).unwrap(),
            "{\"model\":\"sonnet\"}
"
        );
    }

    #[test]
    fn scollega_ferma_il_tubo_e_gli_avvisi_vecchi_non_riaprono_nulla() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, ALTRO);
        collega(&p, &cx);
        let prima = p.claude_generazione.get();
        p.scollega(&cx).unwrap();
        assert!(
            p.claude_generazione.get() > prima,
            "il numero del tubo sale"
        );
        p.claude_canale_perso(prima);
        assert!(!p.attese.borrow().contiene(crate::claude::ID_COLLEGAMENTO));
    }

    #[test]
    fn all_avvio_niente_scritture() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, "{}");
        collega(&p, &cx);
        p.controlla_all_avvio(&cx);
        assert!(
            !p.attese.borrow().contiene(ID_AGGIORNA),
            "tutto a posto: nessuna voce"
        );

        let controlla = |contenuto: Value, perche: &str| {
            installa::scrivi_sicuro(&cx.file, &contenuto).unwrap();
            let prima = std::fs::read(&cx.file).unwrap();
            let riserva = bak(&cx).exists();
            p.controlla_all_avvio(&cx);
            assert_eq!(
                std::fs::read(&cx.file).unwrap(),
                prima,
                "{perche}: nessuna scrittura senza conferma"
            );
            assert_eq!(bak(&cx).exists(), riserva);
            let a = p.attese.borrow();
            let voce = a
                .voce(ID_AGGIORNA)
                .unwrap_or_else(|| panic!("{perche}: voce di aggiornamento"));
            assert_eq!(voce.livello, Livello::Informazione, "{perche}");
            assert_eq!((voce.destinazione, voce.raggruppa_come.as_deref()), ("agenti", None), "{perche}");
            assert_eq!(voce.titolo, crate::claude::TITOLO_AGGIORNA);
            assert_eq!(crate::coda::motivo(voce).as_deref(), Some(crate::claude::MOTIVO_AGGIORNA), "il motivo va nella seconda riga");
            assert_eq!(voce.pulsanti[1].testo, crate::coda::VERBO_TOGLI);
            assert_eq!(voce.pulsanti.len(), 2);
            assert_eq!(
                voce.pulsanti[0].id,
                crate::attenzione::PULSANTE_IMPOSTAZIONI
            );
            assert_eq!(voce.pulsanti[1].id, crate::attenzione::PULSANTE_HO_CAPITO);
        };
        let buono = letto(&cx);
        // Un altro percorso.
        let altro = Piano {
            aiutante: PathBuf::from(r"D:\vecchio\isola-hook.exe"),
            comando_barra: None,
            forma_stop: installa::FormaStop::Exec,
            comando_stop_shell: None,
            stop_async: true,
        };
        controlla(
            installa::unisci(installa::togli(buono.clone()), &altro),
            "altro percorso",
        );
        // Un evento mancante.
        let mut manca = buono.clone();
        manca["hooks"]
            .as_object_mut()
            .unwrap()
            .shift_remove("SessionEnd");
        controlla(manca, "evento mancante");
        // Forma diversa (async tolto).
        let mut forma = buono.clone();
        forma["hooks"]["Stop"][0]["hooks"][0]
            .as_object_mut()
            .unwrap()
            .shift_remove("async");
        controlla(forma, "forma diversa");
        // Vecchie voci HTTP.
        controlla(
            serde_json::from_str(&file_del_task_7()).unwrap(),
            "voci HTTP",
        );
        // Tutto sparito.
        controlla(installa::togli(buono), "voci sparite");
        // E rimesso a posto la voce se ne va.
        let cx2 = contesto(&d);
        assert!(p.collegamento_da_aggiornare(&cx2));
        collega(&p, &cx2);
        p.controlla_all_avvio(&cx2);
        assert!(!p.attese.borrow().contiene(ID_AGGIORNA));
    }

    #[test]
    fn scollegato_all_avvio_nessuna_voce() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        p.controlla_all_avvio(&cx);
        assert!(!p.attese.borrow().contiene(ID_AGGIORNA));
        assert!(!cx.file.exists(), "nemmeno il file si crea");
    }

    #[test]
    fn file_non_valido_non_si_tocca() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        let rotto = "{ // commento\n \"model\": \"opus\" }\n";
        scrivi_file(&cx, rotto);
        assert!(p.prepara_collegamento(&cx).is_err());
        assert!(
            p.conferma_collegamento(&cx).is_err(),
            "senza anteprima non si conferma"
        );
        // Anche forzando un'anteprima a monte, il file rotto ferma la conferma prima di ogni scrittura.
        *p.claude_preparato.borrow_mut() = Some(installa::anteprima(&json!({}), &cx.piano()));
        assert!(p.conferma_collegamento(&cx).is_err());
        assert_eq!(std::fs::read_to_string(&cx.file).unwrap(), rotto);
        assert!(!bak(&cx).exists());
        assert!(!p.casa.con_config(|c| c.claude.collegato));
        assert!(
            p.scollega(&cx).is_err(),
            "anche scollegare non riscrive un file rotto"
        );
        assert_eq!(std::fs::read_to_string(&cx.file).unwrap(), rotto);
    }

    #[test]
    fn scollega_con_file_illeggibile_spegne_il_lato_di_isola() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, "{}");
        collega(&p, &cx);
        let rotto = "{ // commento
 \"model\": \"opus\" }
";
        scrivi_file(&cx, rotto);
        let e = p.scollega(&cx).unwrap_err();
        assert!(e.contains("non ho toccato settings.json"), "{e}");
        assert_eq!(std::fs::read_to_string(&cx.file).unwrap(), rotto, "il file non si tocca");
        assert!(!p.casa.con_config(|c| c.claude.collegato), "il lato di isola si spegne comunque");
    }

    #[test]
    fn ho_capito_all_avviso_di_aggiornamento_non_lo_ripropone() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, "{}");
        collega(&p, &cx);
        // Voci tolte di proposito: l'avviso compare all'avvio.
        scrivi_file(&cx, "{}");
        p.controlla_all_avvio(&cx);
        assert!(p.attese.borrow().contiene(ID_AGGIORNA));
        // «Archivia»: sparisce e non torna al prossimo avvio.
        crate::ponte::con_claude::azione(&p, ID_AGGIORNA, crate::attenzione::PULSANTE_HO_CAPITO);
        assert!(!p.attese.borrow().contiene(ID_AGGIORNA));
        p.controlla_all_avvio(&cx);
        assert!(!p.attese.borrow().contiene(ID_AGGIORNA), "non si ripete");
        // Un nuovo collega (o scollega) riarma l'avviso.
        collega(&p, &cx);
        assert!(!p.casa.con_config(|c| c.claude.aggiornamento_ignorato));
    }

    #[test]
    fn senza_aiutante_non_si_scrive() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(&cx, ALTRO);
        std::fs::remove_file(cx.aiutante()).unwrap();
        let e = p.prepara_collegamento(&cx).err().expect("errore");
        assert!(e.contains("isola-hook.exe"), "{e}");
        assert!(p.conferma_collegamento(&cx).is_err());
        assert_eq!(std::fs::read_to_string(&cx.file).unwrap(), ALTRO);
    }

    #[test]
    fn avvisi_dell_anteprima_in_italiano() {
        let (_s, p, _pillola, d) = ponte_di_prova();
        let cx = contesto(&d);
        scrivi_file(
            &cx,
            r#"{ "statusLine": { "type": "command", "command": "altra" }, "disableAllHooks": true }"#,
        );
        let prep = p.prepara_collegamento(&cx).unwrap();
        let avvisi = prep.avvisi().join("\n");
        assert!(
            avvisi.contains(
                "La barra di stato è già usata: i limiti dell'abbonamento non saranno disponibili"
            ),
            "{avvisi}"
        );
        assert!(avvisi.contains("disableAllHooks"), "{avvisi}");
        assert!(
            !avvisi.contains("allowedHttpHookUrls"),
            "niente più elenchi di URL"
        );
        let pulito = TempDir::new().unwrap();
        let cx2 = contesto(&pulito);
        let prep = p.prepara_collegamento(&cx2).unwrap();
        assert!(prep.avvisi().is_empty(), "{:?}", prep.avvisi());
    }
}
