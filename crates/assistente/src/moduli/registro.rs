//! Il registro dei moduli: l'ordine scelto dall'utente, l'ultimo riassunto di ogni modulo e il
//! livello delle sue voci «In attesa». Da qui le schede del dock, le carte e il tono dell'isola.

use super::modulo::attivo;
use super::panoramica::{prestito_al_suo_posto, Prestito};
use super::{controlla, disponibili, FuoriMisura, Identita, Riassunto, Tono};
use crate::attenzione::Livello;
use crate::pannello::icona;
use crate::{ModuloUi, TonoModuloUi};
use casa_core::config::{conserva_sconosciute, ConfigModulo};

/// L'id di Agenti nei file di prima del ridisegno (la vista si chiamava «Claude»).
const ID_DI_PRIMA: &str = "claude";
/// Il motivo del «—» finché un modulo non ha dato il suo primo riassunto (anche un modulo vivo che
/// non ha ancora letto nulla: la Musica prima della prima lettura del servizio media).
pub const MOTIVO_AVVIO: &str = "In attesa di dati";
/// La parola della carta coperta dalla voce che ti aspetta (spec §5.5, G0.2).
const COPERTA: &str = "Aspetta";

/// Un modulo nel registro: chi è, l'ultimo riassunto accettato e la voce «In attesa» più urgente
/// che lo riguarda.
struct Posto {
    identita: &'static Identita,
    riassunto: Riassunto,
    livello: Option<Livello>,
    /// Fissato dall'utente (`ConfigModulo::fissato`, vero se l'ordine salvato non lo nomina):
    /// solo i fissati diventano tessere dell'Orologio (G0.3).
    fissato: bool,
    /// È stato ospite della quarta tessera e l'utente l'ha guardato (F6): non torna ospite finché il suo tono
    /// non scende (`Tono::da_guardare`).
    visto: bool,
}

impl Posto {
    fn da_guardare(&self) -> bool {
        self.tono().da_guardare()
    }

    /// Il tono mostrato: quello del riassunto, alzato dalla voce se la voce è più urgente.
    fn tono(&self) -> Tono {
        let dalla_voce = self.livello.map_or(Tono::Calmo, Tono::da_livello);
        if dalla_voce.priorita() > self.riassunto.tono.priorita() {
            dalla_voce
        } else {
            self.riassunto.tono
        }
    }
}

pub struct Registro {
    /// I moduli che esistono (anche gli spenti), nell'ordine predefinito: `ricostruisci` li rilegge
    /// con la configurazione nuova (G1).
    moduli: Vec<&'static Identita>,
    /// I moduli accesi, nell'ordine dell'utente.
    posti: Vec<Posto>,
    /// La voce che ti aspetta si vede nella Griglia (G0.2): con 5+ moduli copre la prima riga.
    voce: bool,
    /// Il modulo della voce che ti aspetta mostrata, in ogni modalità (G0.3: niente compatto doppione).
    modulo_voce: Option<&'static str>,
    /// Il prestito della quarta tessera in corso (F6): lo decide l'apertura del pannello, e fino alla
    /// prossima i toni non lo toccano.
    prestito: Option<Prestito>,
}

/// L'urgenza di un livello, per scegliere fra più voci dello stesso modulo.
fn urgenza(l: Livello) -> u8 {
    Tono::da_livello(l).priorita()
}

/// L'ordine scelto dall'utente, di tutti i moduli dati (accesi o spenti): gli id sconosciuti (o già
/// visti) si scartano, `claude` vale `agenti` (una volta sola: nessuno riscrive il file qui, il
/// prossimo salvataggio dell'ordine scriverà `agenti`); un modulo che manca entra subito dopo il
/// suo precedente nell'ordine predefinito (se anche quello manca, dopo il precedente ancora; in
/// testa se nessuno c'è).
pub(super) fn ordine_completo(config: &[ConfigModulo], moduli: &[&'static Identita]) -> Vec<&'static Identita> {
    let mut ordine: Vec<&'static Identita> = Vec::with_capacity(moduli.len());
    let scelti = config.iter().map(id_salvato);
    for id in scelti {
        if let Some(&m) = moduli.iter().find(|m| m.id == id) {
            if !ordine.iter().any(|o| o.id == m.id) {
                ordine.push(m);
            }
        }
    }
    for (i, &m) in moduli.iter().enumerate() {
        if ordine.iter().any(|o| o.id == m.id) {
            continue;
        }
        // Il primo precedente (nell'ordine predefinito) già al suo posto; nessuno: in testa.
        let dopo = moduli[..i]
            .iter()
            .rev()
            .find_map(|p| ordine.iter().position(|o| o.id == p.id))
            .map_or(0, |pos| pos + 1);
        ordine.insert(dopo, m);
    }
    ordine
}

/// L'id di una voce salvata, con `claude` letto come `agenti`.
fn id_salvato(c: &ConfigModulo) -> &str {
    if c.id == ID_DI_PRIMA {
        "agenti"
    } else {
        c.id.as_str()
    }
}

/// La prima voce dell'ordine salvato che nomina il modulo `id`.
fn voce_in<'a>(config: &'a [ConfigModulo], id: &str) -> Option<&'a ConfigModulo> {
    config.iter().find(|c| id_salvato(c) == id)
}

/// Fissato come dice la prima voce dell'ordine salvato che lo nomina; senza voce, fissato.
fn fissato_in(config: &[ConfigModulo], id: &str) -> bool {
    voce_in(config, id).is_none_or(|c| c.fissato)
}

/// L'elenco salvato riscritto con tutti i moduli dati nell'ordine `ordine` (gli stessi di `moduli`, anche gli
/// spenti), ognuno col suo `fissato`, il suo `attivo` e le chiavi che questa versione non conosce (`extra`);
/// `claude` diventa `agenti`, come promette `ordine_completo`. Le voci di moduli sconosciuti (di una versione
/// più nuova, o di un altro sistema) restano tali e quali al loro posto (spec §1.7), quelle senza id vanno in
/// coda (D15).
fn riscrivi(config: &[ConfigModulo], moduli: &[&'static Identita], ordine: &[&'static Identita]) -> Vec<ConfigModulo> {
    let voce = |m: &&'static Identita| ConfigModulo {
        id: m.id.into(),
        fissato: fissato_in(config, m.id),
        attivo: attivo(config, m.id),
        extra: voce_in(config, m.id).map(|c| c.extra.clone()).unwrap_or_default(),
    };
    let noto = |c: &ConfigModulo| moduli.iter().any(|m| m.id == id_salvato(c));
    // Prima l'ordine di adesso, che dà il posto agli sconosciuti; poi i moduli noti, nei loro posti, in quello nuovo.
    let mut nuove: Vec<ConfigModulo> = ordine_completo(config, moduli).iter().map(voce).collect();
    conserva_sconosciute(&mut nuove, config, id_salvato, |c| !c.id.is_empty() && !noto(c));
    for (posto, m) in nuove.iter_mut().filter(|c| noto(c)).zip(ordine) {
        *posto = voce(m);
    }
    nuove.extend(config.iter().filter(|c| c.id.is_empty()).cloned());
    nuove
}

/// L'elenco salvato con il modulo `id` acceso o spento (G1, Impostazioni › Isola › Moduli), nell'ordine
/// dell'utente: un modulo spento ritrova il suo posto quando si riaccende.
pub fn con_attivo(config: &[ConfigModulo], moduli: &[&'static Identita], id: &str, acceso: bool) -> Vec<ConfigModulo> {
    let mut nuove = riscrivi(config, moduli, &ordine_completo(config, moduli));
    if moduli.iter().any(|m| m.id == id) {
        nuove.iter_mut().filter(|c| c.id == id).for_each(|c| c.attivo = acceso);
    }
    nuove
}

/// L'elenco salvato con il modulo `id` un posto più su o più giù (F6): si scambia col vicino fra i moduli dati,
/// accesi o spenti. Al limite, o se il modulo non c'è, le voci restano tali e quali.
pub fn sposta(config: &[ConfigModulo], moduli: &[&'static Identita], id: &str, su: bool) -> Vec<ConfigModulo> {
    let mut ordine = ordine_completo(config, moduli);
    let da = ordine.iter().position(|m| m.id == id);
    let a = da.and_then(|i| if su { i.checked_sub(1) } else { Some(i + 1) }).filter(|&a| a < ordine.len());
    let (Some(da), Some(a)) = (da, a) else { return config.to_vec() };
    ordine.swap(da, a);
    riscrivi(config, moduli, &ordine)
}

/// L'elenco salvato con l'ospite della quarta tessera al suo posto per sempre (F6, D13): subito prima di chi gliel'ha
/// ceduta, e fissato. Se uno dei due non c'è, le voci restano tali e quali.
pub fn con_ospite(config: &[ConfigModulo], moduli: &[&'static Identita], ospite: &str, cede: &str) -> Vec<ConfigModulo> {
    let mut ordine = ordine_completo(config, moduli);
    let Some(da) = ordine.iter().position(|m| m.id == ospite) else { return config.to_vec() };
    let m = ordine.remove(da);
    let Some(a) = ordine.iter().position(|m| m.id == cede) else { return config.to_vec() };
    ordine.insert(a, m);
    let mut nuove = riscrivi(config, moduli, &ordine);
    nuove.iter_mut().filter(|c| c.id == ospite).for_each(|c| c.fissato = true);
    nuove
}

impl Registro {
    /// I moduli disponibili nell'ordine scelto dall'utente (`ordine_completo`), senza quelli spenti
    /// (G1: un modulo spento non c'è da nessuna parte; si spengono solo i moduli `spegnibile`).
    pub fn nuovo(config: &[ConfigModulo]) -> Registro {
        Registro::con_moduli(config, disponibili())
    }

    /// Come `nuovo`, ma con l'elenco dei moduli dato (i test usano moduli di prova).
    pub fn con_moduli(config: &[ConfigModulo], moduli: &[&'static Identita]) -> Registro {
        let posti = ordine_completo(config, moduli)
            .into_iter()
            .filter(|m| attivo(config, m.id))
            .map(|identita| Posto {
                identita,
                riassunto: Riassunto::primo_avvio(MOTIVO_AVVIO),
                livello: None,
                fissato: fissato_in(config, identita.id),
                visto: false,
            })
            .collect();
        Registro { moduli: moduli.to_vec(), posti, voce: false, modulo_voce: None, prestito: None }
    }

    /// L'ordine o i moduli accesi sono cambiati (G1: un interruttore delle Impostazioni): il
    /// registro si rifà con la configurazione nuova, sugli stessi moduli, e i moduli che restano
    /// tengono l'ultimo riassunto e il livello delle loro voci (nessun «In attesa di dati» finto). Il prestito
    /// finisce se uno dei due moduli non c'è più o se il quarto posto non è più di chi l'ha ceduto.
    pub fn ricostruisci(&mut self, config: &[ConfigModulo]) {
        let mut nuovo = Registro::con_moduli(config, &self.moduli);
        for posto in &mut nuovo.posti {
            if let Some(vecchio) = self.posti.iter_mut().find(|p| p.identita.id == posto.identita.id) {
                posto.riassunto = std::mem::replace(&mut vecchio.riassunto, Riassunto::primo_avvio(MOTIVO_AVVIO));
                posto.livello = vecchio.livello;
                posto.visto = vecchio.visto;
            }
        }
        self.posti = nuovo.posti;
        self.prestito = self.prestito.filter(|&p| prestito_al_suo_posto(self, p));
    }

    /// I moduli che esistono per questo registro (anche gli spenti), nell'ordine predefinito.
    pub fn moduli(&self) -> &[&'static Identita] {
        &self.moduli
    }

    /// Il modulo della voce che ti aspetta mostrata nella Panoramica (al posto dell'orologio o
    /// sulla prima riga), o nessuno; vero se cambia. Quel modulo non dà anche un compatto
    /// (`panoramica::dividi_orologio`: niente doppione).
    pub fn modulo_della_voce(&mut self, modulo: Option<&'static str>) -> bool {
        let prima = std::mem::replace(&mut self.modulo_voce, modulo);
        prima != modulo
    }

    pub fn prestito(&self) -> Option<Prestito> {
        self.prestito
    }

    /// Il prestito deciso (`panoramica::decidi_prestito`) o finito; vero se cambia.
    pub fn usa_prestito(&mut self, p: Option<Prestito>) -> bool {
        std::mem::replace(&mut self.prestito, p) != p
    }

    /// L'utente ha guardato il modulo `id`: non torna ospite finché ha da guardare questo.
    pub fn visto(&mut self, id: &str) {
        if let Some(posto) = self.posti.iter_mut().find(|p| p.identita.id == id) {
            posto.visto = posto.da_guardare();
        }
    }

    /// I moduli guardati che hanno ancora da guardare lo stesso.
    pub fn visti(&self) -> Vec<&'static str> {
        self.posti.iter().filter(|p| p.visto).map(|p| p.identita.id).collect()
    }

    /// Il tono di `id` è sceso senza passare di qui (a pannello chiuso): può tornare ospite.
    pub fn non_piu_visto(&mut self, id: &str) {
        if let Some(posto) = self.posti.iter_mut().find(|p| p.identita.id == id) {
            posto.visto = false;
        }
    }

    pub(super) fn gia_visto(&self, id: &str) -> bool {
        self.posto(id).is_some_and(|p| p.visto)
    }

    /// Il modulo ha qualcosa da guardare (`Tono::da_guardare`).
    pub(super) fn da_guardare(&self, id: &str) -> bool {
        self.posto(id).is_some_and(Posto::da_guardare)
    }

    /// Il modulo della voce che ti aspetta mostrata, se c'è (`modulo_della_voce`).
    pub fn modulo_voce(&self) -> Option<&'static str> {
        self.modulo_voce
    }

    /// La voce che ti aspetta si vede (nella Griglia) o no; vero se cambia. Con 5+ moduli le
    /// carte della prima riga, coperte, dicono «Aspetta» (`panoramica::coperta`).
    pub fn voce_mostrata(&mut self, voce: bool) -> bool {
        let prima = std::mem::replace(&mut self.voce, voce);
        prima != voce
    }

    fn posto(&self, id: &str) -> Option<&Posto> {
        self.posti.iter().find(|p| p.identita.id == id)
    }

    /// Accetta il riassunto di un modulo se i suoi testi stanno nella carta; altrimenti resta
    /// quello di prima. `Ok(true)` solo se è cambiato (da riscrivere).
    pub fn aggiorna(&mut self, id: &'static str, r: Riassunto) -> Result<bool, FuoriMisura> {
        controlla(id, &r)?;
        let Some(posto) = self.posti.iter_mut().find(|p| p.identita.id == id) else { return Ok(false) };
        if posto.riassunto == r {
            return Ok(false);
        }
        posto.riassunto = r;
        posto.visto &= posto.da_guardare();
        Ok(true)
    }

    /// Il livello delle voci «In attesa» di ogni modulo (tutte: un modulo assente non ne ha più);
    /// di più voci dello stesso modulo vale la più urgente. Vero se un tono mostrato cambia.
    pub fn livelli_voci(&mut self, per_modulo: &[(&'static str, Livello)]) -> bool {
        let mut cambiato = false;
        for posto in &mut self.posti {
            let prima = posto.tono();
            posto.livello = per_modulo
                .iter()
                .filter(|(id, _)| *id == posto.identita.id)
                .map(|&(_, l)| l)
                .max_by_key(|&l| urgenza(l));
            posto.visto &= posto.da_guardare();
            cambiato |= posto.tono() != prima;
        }
        cambiato
    }

    /// L'ultimo riassunto accettato di un modulo (D5: il ponte tiene ferma la `misura` fra un
    /// ricalcolo e l'altro); `None` per un modulo che non c'è.
    pub fn riassunto(&self, id: &str) -> Option<&Riassunto> {
        self.posto(id).map(|p| &p.riassunto)
    }

    /// Il titolo della testata di pagina che il registro tiene per un modulo, per i test che lo
    /// confrontano con quello scritto in pagina.
    #[cfg(test)]
    pub fn r1(&self, id: &str) -> Option<&super::R1> {
        self.posto(id).map(|p| &p.riassunto.r1)
    }

    /// Il tono mostrato da un modulo (riassunto alzato dalle voci); `Vuoto` per un id sconosciuto.
    /// Le carte lo leggono da `moduli_ui`, le schede della barra da qui (`pannello::schede_ui`).
    pub fn tono_effettivo(&self, id: &str) -> Tono {
        self.posto(id).map_or(Tono::Vuoto, Posto::tono)
    }

    /// Il tono più urgente fra tutti i moduli (a parità vince il primo nell'ordine).
    pub fn tono_isola(&self) -> Tono {
        self.posti
            .iter()
            .map(Posto::tono)
            .reduce(|a, t| if t.priorita() > a.priorita() { t } else { a })
            .unwrap_or(Tono::Vuoto)
    }

    /// Quanti moduli non hanno ancora dato il primo riassunto (la fascia dell'Orologio, al primo
    /// avvio: «Avvio in corso · {n} moduli in attesa di dati»). Un «—» con un altro motivo (la
    /// casa da collegare, il PC che legge) è un dato vero, non un'attesa d'avvio.
    pub fn in_attesa_di_dati(&self) -> usize {
        let avvio = Riassunto::primo_avvio(MOTIVO_AVVIO);
        self.posti.iter().filter(|p| p.riassunto == avvio).count()
    }

    pub fn ordine(&self) -> Vec<&'static Identita> {
        self.posti.iter().map(|p| p.identita).collect()
    }

    /// Gli id dei moduli nell'ordine dell'utente (per l'arbitro della pillola).
    pub fn ordine_id(&self) -> Vec<&'static str> {
        self.posti.iter().map(|p| p.identita.id).collect()
    }

    /// Il modulo è fissato dall'utente (`ConfigModulo::fissato`); falso per un id sconosciuto.
    pub fn fissato(&self, id: &str) -> bool {
        self.posto(id).is_some_and(|p| p.fissato)
    }

    /// L'identità del modulo con quell'id, se esiste nel registro.
    pub fn identita(&self, id: &str) -> Option<&'static Identita> {
        self.posto(id).map(|p| p.identita)
    }

    /// Il modulo è acceso e ha una pagina da aprire. Non dipende dalla scheda, che oltre i primi sei non c'è.
    pub fn ha_pagina(&self, id: &str) -> bool {
        self.identita(id).is_some_and(|m| m.pagina)
    }

    /// La carta in `posizione` è coperta dalla voce che ti aspetta (G0.2, `panoramica::coperta`).
    fn coperta(&self, posizione: usize) -> bool {
        super::panoramica::coperta(posizione, self.posti.len(), self.voce)
    }

    /// Il nome per Narrator della carta in `posizione` (da 0): «{nome}, {titolo intero}, {riga
    /// intera} [, {tono}], modulo {i} di {n}[, azione: {azione}]». Il titolo è quello intero
    /// (`titolo_intero`) se la carta l'ha accorciato: una volta sola, mai con l'ellissi. Il «—»
    /// dell'assenza non si legge (il motivo accanto basta, spec §13.10). Una carta coperta dalla
    /// voce dice solo «{nome}, Aspetta, modulo {i} di {n}»: non si legge e non si raggiunge finché
    /// la voce è lì.
    pub fn nome_narrator(&self, posizione: usize) -> String {
        let Some(posto) = self.posti.get(posizione) else { return String::new() };
        if self.coperta(posizione) {
            return format!("{}, {COPERTA}, modulo {} di {}", posto.identita.nome, posizione + 1, self.posti.len());
        }
        let r = &posto.riassunto;
        let mut parti = vec![posto.identita.nome];
        for testo in [r.titolo_intero.as_ref().unwrap_or(&r.titolo), &r.sec_intera] {
            if !testo.is_empty() && testo != "—" {
                parti.push(testo);
            }
        }
        let tono = posto.tono().per_narrator();
        if !tono.is_empty() {
            parti.push(tono);
        }
        let mut nome = format!("{}, modulo {} di {}", parti.join(", "), posizione + 1, self.posti.len());
        if let Some(a) = &r.azione {
            // Un'azione delicata non si invoca: si tiene premuto (come dice il bottone).
            nome.push_str(if a.delicata { ", tieni premuto 4 secondi: " } else { ", azione: " });
            nome.push_str(&a.testo);
        }
        nome
    }

    /// I moduli per l'interfaccia, nell'ordine.
    pub fn moduli_ui(&self) -> Vec<ModuloUi> {
        self.posti
            .iter()
            .enumerate()
            .map(|(i, posto)| {
                let (m, r, tono) = (posto.identita, &posto.riassunto, posto.tono());
                ModuloUi {
                    id: m.id.into(),
                    nome: m.nome.into(),
                    nome_breve: m.nome_breve.into(),
                    icona: icona(m.icona),
                    tono: tono_ui(tono),
                    parola: if self.coperta(i) { COPERTA } else { tono.parola() }.into(),
                    titolo: r.titolo.as_str().into(),
                    numerico: r.titolo_numerico,
                    sec: r.sec.as_str().into(),
                    con_azione: r.azione.is_some(),
                    azione_id: r.azione.as_ref().map(|a| a.id).unwrap_or_default().into(),
                    azione_delicata: r.azione.as_ref().is_some_and(|a| a.delicata),
                    azione_testo: r.azione.as_ref().map(|a| a.testo.as_str()).unwrap_or_default().into(),
                    // Senza azione l'icona «nessuna», mai l'`Image` vuota: in Slint un'immagine vuota
                    // non è uguale a se stessa e la carta sembrerebbe cambiata a ogni scrittura.
                    azione_icona: icona(r.azione.as_ref().map_or("nessuna", |a| a.icona)),
                    narratore: self.nome_narrator(i).into(),
                    narratore_azione: r
                        .azione
                        .as_ref()
                        .map(|a| format!("{}, {}", a.testo, m.nome))
                        .unwrap_or_default()
                        .into(),
                    // −1 = nessuna linea (assenza ≠ zero); `controlla` tiene la misura in 0..=1.
                    misura: r.misura.unwrap_or(-1.0),
                    con_pagina: m.pagina,
                }
            })
            .collect()
    }

    /// Il nome del modulo per le voci «In attesa» («Aspetta te · Agenti»): un id che non è un
    /// modulo (le voci di prova) dice «Prova»; l'account Google (H3) e isola stessa (H4) non sono moduli ma hanno un nome.
    pub fn nome(&self, id: &str) -> &'static str {
        if id == "google" {
            return "Google";
        }
        if id == "isola" {
            return "isola";
        }
        // La voce di un file ritrovato c'è anche a modulo spento.
        if id == "disco" {
            return "Disco";
        }
        self.identita(id).map_or("Prova", |m| m.nome)
    }
}

/// Il tono come lo vede l'interfaccia.
pub fn tono_ui(t: Tono) -> TonoModuloUi {
    match t {
        Tono::Vuoto => TonoModuloUi::Vuoto,
        Tono::Calmo => TonoModuloUi::Calmo,
        Tono::Attivo => TonoModuloUi::Attivo,
        Tono::Guarda => TonoModuloUi::Guarda,
        Tono::Aspetta => TonoModuloUi::Aspetta,
        Tono::Fatto => TonoModuloUi::Fatto,
        Tono::Errore => TonoModuloUi::Errore,
        Tono::Fermo => TonoModuloUi::Fermo,
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use casa_core::config::Extra;
    use crate::moduli::misura::{larghezza, Stile, MARGINE, SPAZIO_CON_AZIONE, SPAZIO_PIENO};
    use crate::moduli::{Azione, R1};

    fn config(ids: &[&str]) -> Vec<ConfigModulo> {
        ids.iter().map(|id| ConfigModulo { id: (*id).into(), fissato: true, attivo: true, extra: Extra::new() }).collect()
    }

    /// Agenti, Musica, Casa, PC, Collegamenti: i moduli di Windows, uguali su ogni sistema.
    fn con_musica() -> [&'static Identita; 5] {
        use crate::moduli::{AGENTI, CASA, COLLEGAMENTI, MUSICA, PC};
        [&AGENTI, &MUSICA, &CASA, &PC, &COLLEGAMENTI]
    }

    /// G1, Task 1: la Musica spenta non c'è da nessuna parte: né nell'ordine (pillola, schede) né
    /// nelle carte, e Narrator conta 4 moduli. Accesa (di serie) sta dopo Agenti. Agenti non si
    /// spegne neanche se la configurazione lo dice (D4).
    #[test]
    fn modulo_spento_assente_ovunque() {
        let spenta = [ConfigModulo { id: "musica".into(), fissato: true, attivo: false, extra: Extra::new() }];
        let r = Registro::con_moduli(&spenta, &con_musica());
        assert_eq!(r.ordine_id(), ["agenti", "casa", "pc", "collegamenti"]);
        let ui = r.moduli_ui();
        assert!(ui.iter().all(|m| m.id != "musica"), "nessuna carta della Musica");
        assert_eq!(ui.len(), 4);
        assert!(r.identita("musica").is_none());
        assert_eq!(r.nome_narrator(0), "Agenti, In attesa di dati, modulo 1 di 4");
        assert_eq!(r.moduli().len(), 5, "il registro sa che la Musica esiste");

        let accesa = Registro::con_moduli(&[], &con_musica());
        assert_eq!(accesa.ordine_id(), ["agenti", "musica", "casa", "pc", "collegamenti"]);
        assert_eq!(accesa.moduli_ui()[1].nome, "Musica");

        let agenti_spento = [ConfigModulo { id: "agenti".into(), fissato: true, attivo: false, extra: Extra::new() }];
        assert_eq!(Registro::con_moduli(&agenti_spento, &con_musica()).ordine_id()[0], "agenti", "Agenti resta acceso");
    }

    /// G1, Task 1: l'interruttore riscrive l'ordine salvato con tutti i moduli al loro posto (anche
    /// lo spento: riacceso, ritrova il posto), coi `fissato` di prima; il registro rifatto tiene i
    /// riassunti dei moduli che restano.
    #[test]
    fn interruttore_tiene_ordine_e_riassunti() {
        let utente = config(&["casa", "claude", "pc"]);
        let spenta = con_attivo(&utente, &con_musica(), "musica", false);
        let ids: Vec<(&str, bool)> = spenta.iter().map(|c| (c.id.as_str(), c.attivo)).collect();
        assert_eq!(ids, [("casa", true), ("agenti", true), ("musica", false), ("pc", true), ("collegamenti", true)]);
        let riaccesa = con_attivo(&spenta, &con_musica(), "musica", true);
        assert!(riaccesa.iter().all(|c| c.attivo));
        assert_eq!(riaccesa.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["casa", "agenti", "musica", "pc", "collegamenti"]);
        let mut non_fissato = config(&["agenti"]);
        non_fissato[0].fissato = false;
        assert!(!con_attivo(&non_fissato, &con_musica(), "musica", false)[0].fissato, "il fissato resta");

        let mut r = Registro::con_moduli(&utente, &con_musica());
        r.aggiorna("casa", calmo("4 luci", "21,5° dentro")).unwrap();
        r.livelli_voci(&[("casa", Livello::Attenzione)]);
        r.ricostruisci(&spenta);
        assert_eq!(r.ordine_id(), ["casa", "agenti", "pc", "collegamenti"]);
        assert_eq!(r.nome_narrator(0), "Casa, 4 luci, 21,5° dentro, guarda presto, modulo 1 di 4");
        r.ricostruisci(&riaccesa);
        assert_eq!(r.ordine_id(), ["casa", "agenti", "musica", "pc", "collegamenti"]);
        assert_eq!(r.tono_effettivo("casa"), Tono::Guarda, "il livello resta");
        assert_eq!(r.in_attesa_di_dati(), 4, "solo la Casa ha un riassunto");
    }

    /// H1, Task 1, giro 1 (spec §1.7): su un file scritto da una versione più nuova, accendere o
    /// spegnere un modulo tiene le chiavi sconosciute di ogni voce (anche di `claude` → `agenti`) e
    /// le voci intere di moduli che questa versione non conosce, al loro posto, tali e quali.
    #[test]
    fn interruttore_conserva_le_chiavi_e_i_moduli_nuovi() {
        let json = serde_json::json!({ "moduli": [
            { "id": "casa", "futuro": 1 },
            { "id": "agenda", "fissato": false, "attivo": false, "futuro": [2] },
            { "id": "claude", "fissato": false, "futuro": "tre" },
            { "id": "pc" }
        ] });
        let c: casa_core::config::Config = serde_json::from_value(json).unwrap();
        let spenta = con_attivo(&c.moduli, &con_musica(), "musica", false);
        let salvato = serde_json::to_value(&spenta).unwrap();
        assert_eq!(
            salvato,
            serde_json::json!([
                { "id": "casa", "fissato": true, "futuro": 1 },
                { "id": "agenda", "fissato": false, "attivo": false, "futuro": [2] },
                { "id": "agenti", "fissato": false, "futuro": "tre" },
                { "id": "musica", "fissato": true, "attivo": false },
                { "id": "pc", "fissato": true },
                { "id": "collegamenti", "fissato": true }
            ])
        );
        // Una voce nuova in testa resta in testa; una senza id va in coda (F6, D15).
        let c = [
            ConfigModulo { id: "mail".into(), fissato: true, attivo: true, extra: Extra::new() },
            ConfigModulo { id: String::new(), fissato: true, attivo: true, extra: Extra::new() },
        ];
        let ids: Vec<String> = con_attivo(&c, &con_musica(), "musica", true).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["mail", "agenti", "musica", "casa", "pc", "collegamenti", ""]);
    }

    /// Voci salvate come le scrive il file, con le chiavi di una versione più nuova.
    fn salvate(json: serde_json::Value) -> Vec<ConfigModulo> {
        let c: casa_core::config::Config = serde_json::from_value(serde_json::json!({ "moduli": json })).unwrap();
        c.moduli
    }

    fn id_salvati(c: &[ConfigModulo]) -> Vec<&str> {
        c.iter().map(|c| c.id.as_str()).collect()
    }

    /// F6, D9: un posto alla volta, su e giù; tornando indietro l'ordine è quello di prima.
    #[test]
    fn sposta_su_e_giu() {
        let utente = config(&["agenti", "musica", "casa", "pc", "collegamenti"]);
        let su = sposta(&utente, &con_musica(), "casa", true);
        assert_eq!(id_salvati(&su), ["agenti", "casa", "musica", "pc", "collegamenti"]);
        assert_eq!(id_salvati(&sposta(&su, &con_musica(), "casa", true)), ["casa", "agenti", "musica", "pc", "collegamenti"]);
        assert_eq!(sposta(&su, &con_musica(), "casa", false), utente);
        assert_eq!(id_salvati(&sposta(&utente, &con_musica(), "pc", false)), ["agenti", "musica", "casa", "collegamenti", "pc"]);
    }

    /// Ai limiti, o con un id che qui non c'è, le voci restano tali e quali (non si salva niente): nemmeno
    /// `claude` diventa `agenti`.
    #[test]
    fn sposta_ai_limiti_non_cambia() {
        let utente = config(&["claude", "futuro", "", "casa"]);
        for (id, su) in [("agenti", true), ("collegamenti", false), ("futuro", true), ("", false), ("musica", true)] {
            assert_eq!(sposta(&utente, &crate::moduli::di_f1(), id, su), utente, "{id}");
        }
    }

    /// Un modulo di una versione più nuova tiene il suo posto e i suoi campi: lo scambio è fra i moduli
    /// che esistono qui.
    #[test]
    fn sposta_conserva_gli_sconosciuti() {
        let utente = salvate(serde_json::json!([
            { "id": "agenti", "nuovo": 1 },
            { "id": "futuro", "fissato": false, "attivo": false, "colore": "blu", "posti": [1, 2] },
            { "id": "casa", "fissato": false, "stanze": ["cucina"] },
            { "id": "pc" }
        ]));
        let nuove = sposta(&utente, &crate::moduli::di_f1(), "casa", true);
        assert_eq!(
            serde_json::to_value(&nuove).unwrap(),
            serde_json::json!([
                { "id": "casa", "fissato": false, "stanze": ["cucina"] },
                { "id": "futuro", "fissato": false, "attivo": false, "colore": "blu", "posti": [1, 2] },
                { "id": "agenti", "fissato": true, "nuovo": 1 },
                { "id": "pc", "fissato": true },
                { "id": "collegamenti", "fissato": true }
            ])
        );
        assert_eq!(nuove[1], utente[1], "tale e quale");
        assert_eq!(sposta(&nuove, &crate::moduli::di_f1(), "casa", false)[..4], utente[..], "e ritorno");
    }

    #[test]
    fn sposta_claude_diventa_agenti() {
        let utente = salvate(serde_json::json!([{ "id": "casa" }, { "id": "claude", "fissato": false, "nuovo": 1 }, { "id": "pc" }]));
        let nuove = sposta(&utente, &crate::moduli::di_f1(), "agenti", true);
        assert_eq!(id_salvati(&nuove), ["agenti", "casa", "pc", "collegamenti"]);
        assert!(!nuove[0].fissato);
        assert_eq!(nuove[0].extra, utente[1].extra);
        // Anche se si sposta un altro.
        let nuove = sposta(&utente, &crate::moduli::di_f1(), "pc", false);
        assert_eq!(nuove.iter().map(|c| (c.id.as_str(), c.fissato)).collect::<Vec<_>>()[1], ("agenti", false));
    }

    /// Spento si sposta come gli altri e resta spento; chi lo scavalca passa davanti anche a lui.
    #[test]
    fn sposta_un_modulo_spento() {
        let mut utente = config(&["agenti", "musica", "casa", "pc", "collegamenti"]);
        utente[1].attivo = false;
        let giu = sposta(&utente, &con_musica(), "musica", false);
        assert_eq!(id_salvati(&giu), ["agenti", "casa", "musica", "pc", "collegamenti"]);
        assert_eq!(giu.iter().map(|c| c.attivo).collect::<Vec<_>>(), [true, true, false, true, true]);
        assert_eq!(sposta(&utente, &con_musica(), "casa", true), giu, "uno alla volta, anche oltre uno spento");
    }

    /// D15: le voci senza id non si perdono, né spostando né con un interruttore: vanno in coda, nel loro ordine.
    #[test]
    fn voci_senza_id_conservate() {
        let utente = salvate(serde_json::json!([{ "id": "", "a": 1 }, { "id": "casa" }, { "b": 2 }, { "id": "agenti" }]));
        assert_eq!(id_salvati(&utente), ["", "casa", "", "agenti"]);
        for nuove in [sposta(&utente, &con_musica(), "pc", false), con_attivo(&utente, &con_musica(), "musica", false)] {
            assert_eq!(nuove.len(), 7);
            assert_eq!(nuove[5..], [utente[0].clone(), utente[2].clone()]);
            assert!(nuove[..5].iter().all(|c| !c.id.is_empty()));
        }
    }

    /// Mai spostato niente: si parte dall'ordine predefinito, e si salva intero.
    #[test]
    fn sposta_con_config_vuota() {
        let nuove = sposta(&[], &con_musica(), "casa", true);
        assert_eq!(nuove, config(&["agenti", "casa", "musica", "pc", "collegamenti"]));
        assert_eq!(sposta(&[], &con_musica(), "agenti", true), []);
    }

    /// D13: «Tieni qui» mette l'ospite subito prima di chi ha ceduto, fissato; gli altri restano com'erano.
    #[test]
    fn con_ospite_mette_prima_di_chi_cede() {
        let mut utente = config(&["agenti", "musica", "casa", "pc", "collegamenti"]);
        utente[4].fissato = false;
        utente[1].attivo = false;
        let nuove = con_ospite(&utente, &con_musica(), "collegamenti", "pc");
        assert_eq!(id_salvati(&nuove), ["agenti", "musica", "casa", "collegamenti", "pc"]);
        assert_eq!(nuove.iter().map(|c| (c.fissato, c.attivo)).collect::<Vec<_>>(), [(true, true), (true, false), (true, true), (true, true), (true, true)]);
        // Senza un ordine salvato si parte da quello predefinito.
        assert_eq!(con_ospite(&[], &con_musica(), "collegamenti", "agenti"), config(&["collegamenti", "agenti", "musica", "casa", "pc"]));
    }

    /// Un ospite non fissato che stava più in alto scende accanto a chi ha ceduto: la sua tessera è la quarta.
    #[test]
    fn con_ospite_non_fissato_piu_in_alto() {
        let moduli = crate::moduli::prove(6);
        let mut utente = config(&["prova1", "prova2", "prova3", "prova4", "prova5", "prova6"]);
        utente[1].fissato = false;
        let nuove = con_ospite(&utente, &moduli, "prova2", "prova5");
        let d = crate::moduli::panoramica::dividi_orologio(&Registro::con_moduli(&nuove, &moduli));
        assert_eq!(d.tessere, ["prova1", "prova3", "prova4", "prova2"]);
    }

    /// I moduli di una versione più nuova, le loro chiavi e le voci senza id restano.
    #[test]
    fn con_ospite_conserva_gli_sconosciuti() {
        let utente = salvate(serde_json::json!([
            { "id": "agenti", "nuovo": 1 },
            { "id": "futuro", "fissato": false, "attivo": false, "colore": "blu" },
            { "b": 2 },
            { "id": "casa" },
            { "id": "pc" },
            { "id": "collegamenti", "fissato": false, "link": [1] }
        ]));
        let nuove = con_ospite(&utente, &crate::moduli::di_f1(), "collegamenti", "pc");
        assert_eq!(
            serde_json::to_value(&nuove).unwrap(),
            serde_json::json!([
                { "id": "agenti", "fissato": true, "nuovo": 1 },
                { "id": "futuro", "fissato": false, "attivo": false, "colore": "blu" },
                { "id": "casa", "fissato": true },
                { "id": "collegamenti", "fissato": true, "link": [1] },
                { "id": "pc", "fissato": true },
                { "id": "", "fissato": true, "b": 2 }
            ])
        );
        // Chi non c'è non cambia niente.
        assert_eq!(con_ospite(&utente, &crate::moduli::di_f1(), "mail", "pc"), utente);
        assert_eq!(con_ospite(&utente, &crate::moduli::di_f1(), "casa", "mail"), utente);
    }

    /// G1, Task 1: la `misura` del riassunto arriva alla carta; senza, −1 (nessuna linea).
    #[test]
    fn misura_arriva_alla_carta() {
        let mut r = Registro::con_moduli(&[], &crate::moduli::di_f1());
        r.aggiorna("pc", Riassunto { misura: Some(0.25), ..calmo("CPU 12%", "") }).unwrap();
        let ui = r.moduli_ui();
        assert_eq!(ui[2].misura, 0.25);
        assert!(ui.iter().enumerate().all(|(i, m)| i == 2 || m.misura == -1.0));
    }

    fn ids(r: &Registro) -> Vec<&'static str> {
        r.ordine().iter().map(|m| m.id).collect()
    }

    fn calmo(titolo: &str, sec: &str) -> Riassunto {
        Riassunto {
            tono: Tono::Calmo,
            titolo: titolo.into(),
            titolo_intero: None,
            titolo_numerico: false,
            sec: sec.into(),
            sec_intera: sec.into(),
            azione: None,
            r1: R1::default(),
            misura: None,
        }
    }

    /// I quattro moduli di F1, uguali su ogni sistema (senza la Musica di Windows).
    fn f1(c: &[ConfigModulo]) -> Registro {
        Registro::con_moduli(c, &crate::moduli::di_f1())
    }

    /// L'ordine predefinito: Agenti, poi il Focus (G2, ovunque) e su Windows la Musica (G1,
    /// decisione di Paolo dell'11/12), poi Casa, PC e Collegamenti. Una configurazione salvata con i
    /// quattro di prima riceve Focus e Musica dopo Agenti.
    #[test]
    fn ordine_predefinito() {
        let r = Registro::nuovo(&[]);
        let nomi: Vec<_> = r.ordine().iter().map(|m| m.nome).collect();
        let di_prima = Registro::nuovo(&config(&["casa", "agenti", "pc", "collegamenti"]));
        if cfg!(windows) {
            assert_eq!(ids(&r), ["agenti", "focus", "musica", "casa", "pc", "collegamenti", "agenda", "mail"]);
            assert_eq!(nomi, ["Agenti", "Focus", "Musica", "Casa", "PC", "Collegamenti", "Agenda", "Mail"]);
            assert_eq!(ids(&di_prima), ["casa", "agenti", "focus", "musica", "pc", "collegamenti", "agenda", "mail"]);
        } else {
            assert_eq!(ids(&r), ["agenti", "focus", "casa", "pc", "collegamenti"]);
            assert_eq!(nomi, ["Agenti", "Focus", "Casa", "PC", "Collegamenti"]);
            assert_eq!(ids(&di_prima), ["casa", "agenti", "focus", "pc", "collegamenti"]);
        }
        // Le Impostazioni e la Panoramica non sono moduli.
        assert!(r.ordine().iter().all(|m| m.id != "impostazioni" && m.id != "panoramica"));
    }

    /// Spec Review Focus 4: un ordine salvato con l'id `claude` di prima si legge con `agenti` al
    /// suo posto; gli id sconosciuti o doppi si scartano, i mancanti entrano dopo il loro precedente.
    #[test]
    fn ordine_con_l_id_claude_diventa_agenti() {
        let r = f1(&config(&["collegamenti", "claude", "casa"]));
        assert_eq!(ids(&r), ["collegamenti", "agenti", "casa", "pc"]);
        let r = f1(&config(&["pc", "", "meteo", "pc", "agenti", "claude"]));
        // G0.1: i mancanti entrano dopo il loro precedente nell'ordine predefinito.
        assert_eq!(ids(&r), ["pc", "collegamenti", "agenti", "casa"]);
    }

    /// G0.1: un modulo nuovo che nell'ordine salvato non c'è entra subito dopo il suo precedente.
    #[test]
    fn modulo_nuovo_entra_dopo_il_precedente() {
        use crate::moduli::{prove, AGENTI, CASA, COLLEGAMENTI, PC};
        let prova1 = prove(1)[0];
        let moduli = [&AGENTI, prova1, &CASA, &PC, &COLLEGAMENTI];
        let r = Registro::con_moduli(&config(&["collegamenti", "claude", "casa", "pc"]), &moduli);
        assert_eq!(ids(&r), ["collegamenti", "agenti", "prova1", "casa", "pc"]);
        // Il precedente manca anch'esso: dopo il precedente ancora (agenti non ha precedenti: in testa).
        let moduli = [&AGENTI, prova1, &CASA, &PC];
        let r = Registro::con_moduli(&config(&["casa", "pc"]), &moduli);
        assert_eq!(ids(&r), ["agenti", "prova1", "casa", "pc"]);
        let moduli = [&CASA, &AGENTI, prova1, &PC];
        let r = Registro::con_moduli(&config(&["pc", "casa"]), &moduli);
        assert_eq!(ids(&r), ["pc", "casa", "agenti", "prova1"]);
        // Nessun precedente presente: in testa.
        let r = Registro::con_moduli(&config(&["pc"]), &[prova1, &PC]);
        assert_eq!(ids(&r), ["prova1", "pc"]);
        assert_eq!(r.identita("pc").map(|m| m.nome), Some("PC"));
        assert_eq!(r.ordine_id(), ["prova1", "pc"]);
    }

    /// I moduli di Windows col Focus (G2.3, C4), uguali su ogni sistema.
    fn con_focus() -> [&'static Identita; 8] {
        use crate::moduli::{AGENDA, AGENTI, CASA, COLLEGAMENTI, FOCUS, MAIL, MUSICA, PC};
        [&AGENTI, &FOCUS, &MUSICA, &CASA, &PC, &COLLEGAMENTI, &AGENDA, &MAIL]
    }

    /// G2.3 (D1, spec §6): una configurazione salvata senza il Focus lo riceve subito dopo Agenti,
    /// anche con l'id `claude` di prima e con Agenti non in testa.
    #[test]
    fn focus_entra_dopo_agenti() {
        let r = Registro::con_moduli(&config(&["agenti", "musica", "casa", "pc", "collegamenti"]), &con_focus());
        assert_eq!(ids(&r), ["agenti", "focus", "musica", "casa", "pc", "collegamenti", "agenda", "mail"]);
        let r = Registro::con_moduli(&config(&["collegamenti", "claude", "casa", "pc"]), &con_focus());
        assert_eq!(ids(&r), ["collegamenti", "agenda", "mail", "agenti", "focus", "musica", "casa", "pc"]);
        // L'ordine predefinito di questo sistema: il Focus dopo Agenti, ovunque.
        assert_eq!(Registro::nuovo(&[]).ordine_id()[..2], ["agenti", "focus"]);
    }

    /// C8, G2.5: la pagina del Focus esiste e il Focus ha la sua scheda dopo Agenti; coi moduli di
    /// Windows le schede dei moduli sono Agenti, Focus, Casa, PC, Collegamenti e Agenda (Musica e Mail
    /// non hanno pagina), dopo la Panoramica.
    #[test]
    fn dock_con_focus() {
        use crate::moduli::panoramica::ModoPanoramica;
        let r = Registro::con_moduli(&[], &con_focus());
        let schede: Vec<String> = crate::pannello::schede_ui(&r, "panoramica", ModoPanoramica::Griglia, false).voci.iter().map(|s| s.id.to_string()).collect();
        assert_eq!(schede, ["panoramica", "agenti", "focus", "casa", "pc", "collegamenti", "agenda"]);
    }

    #[test]
    fn otto_moduli_di_prova() {
        use crate::moduli::prove;
        let r = Registro::con_moduli(&[], &prove(8));
        assert_eq!(r.moduli_ui().len(), 8);
        assert!(r.nome_narrator(7).ends_with("modulo 8 di 8"), "{}", r.nome_narrator(7));
    }

    /// G0.2: con 6 moduli e la voce mostrata le carte 0–3 (coperte) dicono «Aspetta», nella
    /// capsula e a Narrator, col totale vero; le altre no. Tolta la voce tornano come prima; il
    /// cambio si segnala una volta sola. Con 4 moduli la voce non copre nessuna carta.
    #[test]
    fn carte_coperte_dicono_aspetta() {
        use crate::moduli::prove;
        let mut r = Registro::con_moduli(&[], &prove(6));
        let prima = r.moduli_ui();
        assert!(r.voce_mostrata(true), "cambiato");
        assert!(!r.voce_mostrata(true), "già così");
        let ui = r.moduli_ui();
        for (k, m) in ui.iter().enumerate().take(4) {
            assert_eq!(m.parola, "Aspetta", "carta {k}");
            assert_eq!(m.narratore, format!("Prova {}, Aspetta, modulo {} di 6", k + 1, k + 1));
        }
        assert_eq!(ui[4..], prima[4..], "la seconda riga non cambia");
        assert!(r.voce_mostrata(false));
        assert_eq!(r.moduli_ui(), prima);

        let mut quattro = Registro::con_moduli(&[], &prove(4));
        let prima = quattro.moduli_ui();
        quattro.voce_mostrata(true);
        assert_eq!(quattro.moduli_ui(), prima, "con 4 moduli nessuna carta è coperta");
    }

    /// F6: le coperte sono la prima riga di ogni pagina: la carta 8 (pagina 2) dice «Aspetta».
    #[test]
    fn aspetta_a_pagina_due() {
        use crate::moduli::prove;
        let mut r = Registro::con_moduli(&[], &prove(9));
        r.voce_mostrata(true);
        assert_eq!(r.nome_narrator(8), "Prova 9, Aspetta, modulo 9 di 9");
        assert!(!r.nome_narrator(4).contains("Aspetta"), "{}", r.nome_narrator(4));
        assert_eq!(r.moduli_ui()[8].parola, "Aspetta");
    }

    #[test]
    fn rifiuta_oltre_i_limiti() {
        let mut r = f1(&[]);
        let prima = calmo("4 luci", "21,5° dentro");
        assert_eq!(r.aggiorna("casa", prima.clone()), Ok(true));
        let largo = calmo("WWWWWWWWWWWWWWW", "21,5° dentro");
        match r.aggiorna("casa", largo) {
            Err(FuoriMisura { modulo: "casa", campo: "titolo", .. }) => {}
            altro => panic!("atteso il titolo fuori misura: {altro:?}"),
        }
        assert_eq!(r.nome_narrator(1), "Casa, 4 luci, 21,5° dentro, modulo 2 di 4", "resta il riassunto di prima");

        // Un titolo da circa 120 px: oltre lo spazio con l'azione, dentro quello pieno.
        let mut titolo = String::new();
        while larghezza(&titolo, Stile::Titolo) < 120.0 {
            titolo.push('a');
        }
        let l = larghezza(&titolo, Stile::Titolo);
        assert!(l > SPAZIO_CON_AZIONE - MARGINE && l <= SPAZIO_PIENO - MARGINE, "{titolo} = {l}");
        let mut con_azione = calmo(&titolo, "");
        con_azione.azione = Some(Azione { id: "spegni", testo: "Spegni tutte".into(), icona: "luce", delicata: false });
        assert!(matches!(r.aggiorna("pc", con_azione), Err(FuoriMisura { campo: "titolo", .. })));
        assert_eq!(r.aggiorna("pc", calmo(&titolo, "")), Ok(true));

        // Anche la riga ha il suo limite.
        let riga_larga = calmo("PC", &"W".repeat(20));
        assert!(matches!(r.aggiorna("pc", riga_larga), Err(FuoriMisura { campo: "sec", .. })));
    }

    /// La fascia dell'Orologio al primo avvio: contano solo i moduli senza il primo riassunto, non
    /// un «—» con un motivo vero (il PC che legge).
    #[test]
    fn moduli_in_attesa_di_dati() {
        let mut r = f1(&[]);
        assert_eq!(r.in_attesa_di_dati(), 4);
        r.aggiorna("pc", Riassunto::primo_avvio("Lettura in corso")).unwrap();
        r.aggiorna("casa", calmo("4 luci", "21,5° dentro")).unwrap();
        assert_eq!(r.in_attesa_di_dati(), 2);
    }

    #[test]
    fn scrive_solo_se_cambia() {
        let mut r = Registro::nuovo(&[]);
        assert_eq!(r.aggiorna("pc", calmo("CPU 12%", "RAM 40%")), Ok(true));
        assert_eq!(r.aggiorna("pc", calmo("CPU 12%", "RAM 40%")), Ok(false));
        assert_eq!(r.aggiorna("pc", calmo("CPU 13%", "RAM 40%")), Ok(true));
    }

    #[test]
    fn voci_alzano_il_tono() {
        let mut r = Registro::nuovo(&[]);
        for m in disponibili() {
            r.aggiorna(m.id, calmo("Tutto ok", "")).unwrap();
        }
        assert_eq!(r.tono_isola(), Tono::Calmo);
        assert!(r.livelli_voci(&[("agenti", Livello::Bloccante)]));
        assert_eq!(r.tono_effettivo("agenti"), Tono::Aspetta);
        assert_eq!(r.tono_effettivo("casa"), Tono::Calmo);
        assert_eq!(r.tono_isola(), Tono::Aspetta);
        assert!(!r.livelli_voci(&[("agenti", Livello::Bloccante)]), "stesso tono: niente da riscrivere");
        // Un'informazione non alza il tono (la bloccante è sparita: torna calmo).
        assert!(r.livelli_voci(&[("agenti", Livello::Informazione)]));
        assert_eq!(r.tono_effettivo("agenti"), Tono::Calmo);
        // Più voci dello stesso modulo: vince la più urgente.
        assert!(r.livelli_voci(&[("casa", Livello::Attenzione), ("casa", Livello::Bloccante)]));
        assert_eq!(r.tono_effettivo("casa"), Tono::Aspetta);
        assert!(r.livelli_voci(&[]));
        assert_eq!(r.tono_effettivo("casa"), Tono::Calmo);
        assert_eq!(r.tono_isola(), Tono::Calmo);
        // Un riassunto più urgente della voce resta il suo.
        let mut errore = calmo("Scollegata", "");
        errore.tono = Tono::Errore;
        r.aggiorna("casa", errore).unwrap();
        r.livelli_voci(&[("casa", Livello::Attenzione)]);
        assert_eq!(r.tono_effettivo("casa"), Tono::Errore);
    }

    #[test]
    fn nome_per_narrator_composto() {
        let mut r = f1(&[]);
        let mut casa = calmo("4 luci accese", "21,5° dentro");
        casa.azione = Some(Azione { id: "spegni", testo: "Spegni tutte".into(), icona: "luce", delicata: false });
        // «4 luci accese» con l'azione sta nei 113 px.
        r.aggiorna("casa", casa).unwrap();
        assert_eq!(r.nome_narrator(1), "Casa, 4 luci accese, 21,5° dentro, modulo 2 di 4, azione: Spegni tutte");
        let mut agenti = calmo("2 sessioni", "7 giorni 61 %");
        agenti.tono = Tono::Aspetta;
        r.aggiorna("agenti", agenti).unwrap();
        assert_eq!(r.nome_narrator(0), "Agenti, 2 sessioni, 7 giorni 61 %, ti aspetta, modulo 1 di 4");
        // Il testo intero per Narrator anche quando la riga è accorciata.
        let mut lungo = calmo("3", "Il più usato: Posta…");
        lungo.sec_intera = "Il più usato: Posta dell'ufficio".into();
        r.aggiorna("collegamenti", lungo).unwrap();
        assert_eq!(r.nome_narrator(3), "Collegamenti, 3, Il più usato: Posta dell'ufficio, modulo 4 di 4");
        // Il «—» dell'assenza non si legge: solo il motivo.
        assert_eq!(r.nome_narrator(2), "PC, In attesa di dati, modulo 3 di 4");
        let mut collego = calmo("Mi collego", "—");
        collego.sec_intera = "—".into();
        r.aggiorna("casa", collego).unwrap();
        assert_eq!(r.nome_narrator(1), "Casa, Mi collego, modulo 2 di 4");
    }

    #[test]
    fn nome_del_modulo_per_le_voci() {
        let r = Registro::nuovo(&[]);
        assert_eq!(r.nome("agenti"), "Agenti");
        assert_eq!(r.nome("pc"), "PC");
        assert_eq!(r.nome("google"), "Google");
        assert_eq!(r.nome("prova"), "Prova");
    }

    /// Ridisegno F5, Task 6: l'azione delicata di un riassunto arriva alla carta come `azione-delicata`.
    #[test]
    fn azione_delicata_arriva_alla_carta() {
        let mut r = f1(&config(&["casa", "agenti", "pc", "collegamenti"]));
        let mut casa = calmo("Garage", "");
        casa.azione = Some(Azione { id: "garage.chiudi", testo: "Chiudi".into(), icona: "luce", delicata: true });
        r.aggiorna("casa", casa).unwrap();
        let ui = r.moduli_ui();
        assert!(ui[0].con_azione && ui[0].azione_delicata);
        assert_eq!(ui[0].azione_id, "garage.chiudi");
        assert_eq!(ui[0].narratore, "Casa, Garage, modulo 1 di 4, tieni premuto 4 secondi: Chiudi");
        assert!(ui.iter().skip(1).all(|m| !m.azione_delicata));
    }

    #[test]
    fn moduli_per_l_interfaccia() {
        let mut r = f1(&config(&["casa", "agenti", "pc", "collegamenti"]));
        let mut casa = calmo("4 luci accese", "21,5° dentro");
        casa.azione = Some(Azione { id: "spegni", testo: "Spegni tutte".into(), icona: "luce", delicata: false });
        r.aggiorna("casa", casa).unwrap();
        r.livelli_voci(&[("casa", Livello::Attenzione)]);
        let ui = r.moduli_ui();
        assert_eq!(ui.iter().map(|m| m.id.to_string()).collect::<Vec<_>>(), ["casa", "agenti", "pc", "collegamenti"]);
        let c = &ui[0];
        assert_eq!((c.nome.as_str(), c.nome_breve.as_str()), ("Casa", "Casa"));
        assert_eq!((c.tono, c.parola.as_str()), (TonoModuloUi::Guarda, "Guarda"));
        assert_eq!((c.titolo.as_str(), c.sec.as_str(), c.numerico), ("4 luci accese", "21,5° dentro", false));
        assert!(c.con_azione && !c.azione_delicata, "oggi nessuna azione dei moduli è delicata");
        assert_eq!(c.azione_testo, "Spegni tutte");
        assert_eq!(c.narratore, "Casa, 4 luci accese, 21,5° dentro, guarda presto, modulo 1 di 4, azione: Spegni tutte");
        assert_eq!(c.narratore_azione, "Spegni tutte, Casa");
        assert!(c.icona.size().width > 0, "icona del modulo");
        assert_eq!(ui[3].nome_breve, "Colleg.");
        // Senza dati: «—» col motivo, nessuna azione né parola.
        let a = &ui[1];
        assert_eq!((a.tono, a.titolo.as_str(), a.con_azione, a.parola.as_str()), (TonoModuloUi::Vuoto, "—", false, ""));
        assert!(!a.sec.is_empty(), "il motivo, mai un vuoto");
        assert_eq!(a.narratore_azione, "");
    }
}
