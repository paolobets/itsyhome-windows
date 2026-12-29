//! `isola-firma pubblica X.Y.Z` (spec «punti restanti» §5.6): rende pubblica la bozza preparata da
//! `rilascia`, dopo che il proprietario l'ha guardata.
//!
//! **Prima la conferma, poi la verifica:** fra la verifica e la pubblicazione non si aspetta nessuno. La
//! bozza si scarica, si verifica come fa isola, e il commit scritto nel manifest firmato deve essere quello
//! del tag locale e della bozza. Poi si spinge il tag, e subito prima di pubblicare si rilegge la bozza: gli
//! stessi file di prima, con le impronte di quelli verificati.
//!
//! **Resta scoperto** il tempo fra quest'ultima lettura e la pubblicazione, uno o due secondi: `gh` pubblica
//! per tag e non per contenuto. Chi avesse l'accesso a GitHub potrebbe cambiare un file anche dopo: per
//! questo isola verifica sempre la firma, e la CI ricontrolla il rilascio pubblicato.
//!
//! `gh`, dalle pagine ufficiali lette il 28/12/2026: `release view --json` ha `isDraft`, `isPrerelease`,
//! `targetCommitish`, `tagName`, `assets`, `url` (https://cli.github.com/manual/gh_release_view);
//! `release edit` ha `--draft`, `--latest`, `--tag`, `--verify-tag` (https://cli.github.com/manual/gh_release_edit).
//! Dal suo sorgente (`pkg/cmd/release/edit/edit.go`, letto lo stesso giorno): `--verify-tag` guarda qualcosa
//! solo insieme a `--tag`, e `--latest=false` diventa `make_latest=false`. La versione installata può essere
//! diversa: a pubblicazione fatta si guarda.

use crate::passaggio::AVVISO;
use crate::rilascia::{da_gh, percorso, repo_di_gh, Banco, Repo};
use crate::strumenti::pulito;
use crate::verifica::{self, Temporanea};
use aggiornamento::Versione;
use serde::Deserialize;
use std::path::Path;

/// La bozza com'è su GitHub.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Bozza {
    tag_name: String,
    is_draft: bool,
    is_prerelease: bool,
    target_commitish: String,
    url: String,
    assets: Vec<File>,
}

/// Senza il numero di scaricamenti, che cambia da solo.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct File {
    id: String,
    name: String,
    size: u64,
    state: String,
    updated_at: String,
    /// `sha256:…`; non sempre c'è.
    digest: Option<String>,
}

/// La sola bozza col tag di `v`, coi sei file attesi e fatta per `commit`.
fn bozza(r: &Repo, v: Versione, commit: &str) -> Result<Bozza, String> {
    const CHE_COSA: &str = "Leggere la bozza";
    let tag = v.tag();
    match r.rilasci(v)?.as_slice() {
        [] => return Err(format!("Su GitHub non c'è nessuna bozza {tag}: prima isola-firma rilascia {v}.")),
        [uno] if uno.is_draft => {}
        [_] => return Err(format!("{tag} è già pubblicata.")),
        _ => return Err(format!("Su GitHub ci sono più rilasci col tag {tag}: lasciane uno solo.")),
    }
    let byte = r.gh(&["release", "view", &tag, "--repo", &repo_di_gh(), "--json", "tagName,isDraft,isPrerelease,targetCommitish,url,assets"], CHE_COSA)?;
    let mut b: Bozza = da_gh(&byte, CHE_COSA)?;
    b.assets.sort_by(|a, b| a.name.cmp(&b.name));
    if b.tag_name != tag || !b.is_draft || b.is_prerelease {
        return Err(format!("Quella su GitHub non è la bozza {tag}."));
    }
    if b.target_commitish != commit {
        return Err(format!("La bozza su GitHub non è del commit del tag {tag}."));
    }
    let nomi: Vec<String> = b.assets.iter().map(|f| f.name.clone()).collect();
    verifica::nomi(&nomi, v)?;
    if b.assets.iter().any(|f| f.state != "uploaded") {
        return Err("Un file della bozza non è arrivato per intero.".to_owned());
    }
    Ok(b)
}

/// Le impronte che dà GitHub sono quelle dei file verificati in `dove`. Torna i nomi di quelli di cui GitHub
/// non dice niente.
fn impronte(b: &Bozza, dove: &Path) -> Result<Vec<String>, String> {
    let mut mute = Vec::new();
    for f in &b.assets {
        let byte = std::fs::read(dove.join(&f.name)).map_err(|e| format!("Non riesco a rileggere {}: {e}", f.name))?;
        match &f.digest {
            None => mute.push(f.name.clone()),
            Some(d) if *d == format!("sha256:{}", verifica::esadecimale(&verifica::sha256(&byte))) => {}
            Some(_) => return Err(format!("{} su GitHub non è quello verificato: non pubblico.", f.name)),
        }
    }
    Ok(mute)
}

pub fn pubblica(v: Versione, rendi_latest: bool, b: &Banco) -> Result<(), String> {
    let r = Repo::apri(b)?;
    let tag = v.tag();
    let manca = |e: String| format!("{e}\nServe il tag locale {tag} creato da rilascia: pubblica si lancia dallo stesso repository.");
    let suo = format!("refs/tags/{tag}");
    if r.git(&["cat-file", "-t", &suo], "Leggere il tag").map_err(manca)? != "tag" {
        return Err(format!("Il tag {tag} non è quello di rilascia: non è annotato."));
    }
    let oggetto = r.commit(&suo, "Leggere il tag")?;
    let commit = r.commit(&format!("{suo}^{{commit}}"), "Leggere il commit del tag")?;
    r.stesso_strumento(&commit)?;
    let origin = r.tag_su_origin(v)?;
    if origin.as_ref().is_some_and(|o| *o != oggetto) {
        return Err(format!("Su origin c'è già un altro tag {tag}: non pubblico."));
    }
    let prima = bozza(&r, v, &commit)?;

    b.console.dici(&format!("Sto per pubblicare isola {v}, per tutti: {}", pulito(&prima.url)))?;
    b.console.dici(&format!("  tag {tag}, commit {commit}"))?;
    // Le impronte che dà GitHub: a bozza scaricata si confrontano coi file.
    for f in &prima.assets {
        let impronta = f.digest.as_deref().map_or("GitHub non ne dice l'impronta".to_owned(), |d| pulito(d.strip_prefix("sha256:").unwrap_or(d)));
        b.console.dici(&format!("  {} ({} byte) {impronta}", f.name, f.size))?;
    }
    if b.chiavi.di_passaggio(v) {
        // La firma non basta: con la stessa chiave firma anche chi l'ha rubata.
        if prima.assets.iter().any(|f| f.digest.is_none()) {
            return Err("GitHub non dice l'impronta di tutti i file, e per un rilascio d'emergenza serve: aggiorna gh, o riprova più tardi.".to_owned());
        }
        b.console.dici(&format!("{AVVISO} Anche chi ha rubato la chiave può firmare così: conferma solo se le sei impronte qui sopra sono quelle che ha stampato rilascia."))?;
    }
    b.console.dici(match rendi_latest {
        true => "  Diventa «Latest» al posto di quella di adesso.",
        false => "  «Latest» resta quella di adesso.",
    })?;
    let scritta = b.console.conferma(&format!("Per confermare scrivi la versione ({v}):"))?;
    if scritta.trim() != v.to_string() {
        return Err("Non è la versione: non ho pubblicato niente.".to_owned());
    }

    b.console.dici("Scarico la bozza e la verifico.")?;
    let dove = Temporanea::nuova(b.temporanei)?;
    r.gh(&["release", "download", &tag, "--repo", &repo_di_gh(), "--dir", percorso(&dove.0)?], "Scaricare la bozza")?;
    let esito = verifica::cartella(&dove.0, b.chiavi, b.strumenti)?;
    if esito.firmato.manifest().versione != v || !esito.altri.is_empty() {
        return Err(format!("I file della bozza non sono quelli di isola {v}."));
    }
    if esito.commit.as_deref() != Some(&commit) {
        return Err(format!("Il manifest firmato viene da un altro commit, non da quello del tag {tag}."));
    }
    if origin.is_none() {
        // L'oggetto, e non il nome: si spinge il tag controllato qui sopra. Solo lui, e mai con la forza.
        r.git(&["push", "--no-follow-tags", "origin", &format!("{oggetto}:{suo}")], "Spingere il tag")?;
    }
    let dopo_il_tag = |e: String| format!("{e}\nIl tag {tag} è già su GitHub, la bozza non è pubblicata: capito il perché, ripeti isola-firma pubblica {v}.");
    let resto = || {
        if r.tag_su_origin(v)?.as_ref() != Some(&oggetto) {
            return Err(format!("Il tag {tag} su origin non è quello di qui."));
        }
        let mut adesso = bozza(&r, v, &commit)?;
        // L'indirizzo di una bozza è provvisorio: non dice che cosa contiene.
        adesso.url.clone_from(&prima.url);
        if adesso != prima {
            return Err("La bozza è cambiata mentre la verificavo: non pubblico.".to_owned());
        }
        impronte(&prima, &dove.0)
    };
    let mute = resto().map_err(dopo_il_tag)?;
    let latest = if rendi_latest { "--latest" } else { "--latest=false" };
    r.gh(&["release", "edit", &tag, "--repo", &repo_di_gh(), "--draft=false", "--tag", &tag, "--verify-tag", latest], "Pubblicare")
        // Un errore può arrivare anche dopo che GitHub l'ha pubblicata.
        .map_err(|e| format!("{e}\nisola {v} può essere già pubblicata: guarda la pagina dei rilasci. Se è ancora una bozza, ripeti isola-firma pubblica {v}."))?;

    // È pubblicata: da qui si guarda e si dice soltanto.
    let adesso = r.rilasci(v).map_err(|e| format!("{e}\nisola {v} è pubblicata, ma non riesco a ricontrollarla: guarda la pagina dei rilasci, anche quale è «Latest»."))?;
    match adesso.as_slice() {
        [uno] if !uno.is_draft && uno.is_latest == rendi_latest => {}
        [uno] if !uno.is_draft => return Err(format!("isola {v} è pubblicata, ma «Latest» non è come chiesto: sistemalo dalla pagina dei rilasci.")),
        _ => return Err(format!("GitHub non mostra isola {v} come pubblicata: guarda la pagina dei rilasci.")),
    }
    if !mute.is_empty() {
        b.console.dici(&format!("GitHub non ha detto l'impronta di {}: prima di pubblicare ne ho confrontati solo identificativo, dimensione e data.", mute.join(", ")))?;
    }
    b.console.dici(&format!("isola {v} è pubblicata. Fra qualche minuto guarda che la verifica su GitHub sia verde, oppure: isola-firma verifica {tag}"))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::console::test::ConsoleFinta;
    use crate::rilascia::test::{versione, Prova};
    use crate::strumenti::test::{Mondo, ALTRO_COMMIT, COMMIT, OGGETTO};

    /// Una bozza appena fatta da `rilascia`, e una console che scrive questo alla conferma.
    fn con_bozza(conferma: &str) -> Prova {
        bozza_di(Prova::nuova(), conferma)
    }

    fn bozza_di(mut p: Prova, conferma: &str) -> Prova {
        p.rilascia().unwrap();
        p.finto.comandi.borrow_mut().clear();
        p.console = ConsoleFinta { conferma: conferma.into(), ..ConsoleFinta::default() };
        p
    }

    fn fai(p: &Prova, rendi_latest: bool) -> Result<(), String> {
        p.al_banco(|b| pubblica(versione(), rendi_latest, b))
    }

    fn intatta(p: &Prova) -> bool {
        p.finto.visti("gh release edit") == 0 && p.finto.mondo.borrow().github.iter().all(|r| r.bozza)
    }

    #[test]
    fn pubblica_prima_il_tag() {
        let p = con_bozza("3.1.0");
        assert_eq!(fai(&p, false), Ok(()));
        let f = &p.finto;
        let ordine = ["gh release view", "gh release download", "tar -tf", "git push", "gh release edit"].map(|c| f.posto(c));
        assert!(ordine.is_sorted(), "{ordine:?} {:#?}", f.comandi.borrow());
        let comandi = f.comandi.borrow();
        assert_eq!(comandi[f.posto("git push")], format!("git push --no-follow-tags origin {OGGETTO}:refs/tags/v3.1.0"));
        assert_eq!(f.visti("git push"), 1);
        assert_eq!(comandi[f.posto("gh release edit")], "gh release edit v3.1.0 --repo github.com/paolobets/itsyhome-windows --draft=false --tag v3.1.0 --verify-tag --latest=false");
        // L'ultima cosa prima di pubblicare è rileggere la bozza.
        assert!(comandi[f.posto("gh release edit") - 1].starts_with("gh release view"));
        assert!(comandi.iter().all(|c| !c.contains("--force") && !c.contains("+refs") && !c.contains("--tags")));
        let m = f.mondo.borrow();
        assert!(!m.github[0].bozza && m.tag_su_origin.as_deref() == Some(OGGETTO));
        assert_eq!(std::fs::read_dir(p.temporanei()).unwrap().count(), 0);
        let detto = p.console.detto();
        assert!(detto.contains(COMMIT) && detto.contains("isola-hook.exe") && detto.contains("resta quella di adesso") && detto.contains("è pubblicata"), "{detto}");
        assert!(p.console.domande.borrow().is_empty(), "la chiave qui non serve");
    }

    #[test]
    fn rendi_latest_solo_se_chiesto() {
        for (chiesto, opzione) in [(false, "--latest=false"), (true, "--latest")] {
            let p = con_bozza("3.1.0");
            assert_eq!(fai(&p, chiesto), Ok(()));
            assert!(p.finto.comandi.borrow()[p.finto.posto("gh release edit")].ends_with(&format!(" {opzione}")));
            assert_eq!(p.finto.mondo.borrow().github[0].latest, chiesto);
            // GitHub ha fatto il contrario: è pubblicata, e si dice.
            let p = con_bozza("3.1.0");
            p.mondo(|m| m.latest_sbagliato = true);
            let errore = fai(&p, chiesto).unwrap_err();
            assert!(errore.contains("è pubblicata") && errore.contains("Latest"), "{errore}");
        }
    }

    #[test]
    fn senza_conferma_niente() {
        for no in ["", "si", "v3.1.0", "3.1", "3.1.1"] {
            let p = con_bozza(no);
            assert!(fai(&p, false).unwrap_err().contains("non ho pubblicato niente"), "{no}");
            assert_eq!(p.console.conferme.borrow().len(), 1);
            assert!(intatta(&p) && p.finto.visti("git push") + p.finto.visti("gh release download") == 0, "{no}");
        }
    }

    /// Prima della conferma: tag, commit e bozza devono essere quelli.
    #[test]
    fn bozza_di_un_altro_tag_o_commit() {
        type Cambia = fn(&mut Mondo);
        let casi: Vec<(&str, &str, Cambia)> = vec![
            ("senza tag locale", "Serve il tag locale", |m| m.tag = None),
            ("tag non annotato", "non è annotato", |m| m.tag.as_mut().unwrap().2 = "commit".into()),
            ("un altro tag su origin", "un altro tag", |m| m.tag_su_origin = Some(ALTRO_COMMIT.into())),
            ("bozza di un altro commit", "non è del commit", |m| m.github[0].commit = ALTRO_COMMIT.into()),
            ("bozza di un ramo", "non è del commit", |m| m.github[0].commit = "main".into()),
            ("nessuna bozza", "non c'è nessuna bozza", |m| m.github.clear()),
            ("già pubblicata", "è già pubblicata", |m| m.github[0].bozza = false),
            ("due bozze", "più rilasci", |m| m.github.push(m.github[0].clone())),
            ("anteprima", "non è la bozza", |m| m.github[0].anteprima = true),
            ("un file in più", "non dovrebbe esserci", |m| m.github[0].file.push(("setup.exe".into(), vec![1]))),
            ("un file in meno", "manca", |m| drop(m.github[0].file.pop())),
            ("un altro repository", "origin non è", |m| m.spinta = "https://example.com/x.git".into()),
        ];
        for (caso, frase, cambia) in casi {
            let p = con_bozza("3.1.0");
            p.mondo(cambia);
            let errore = fai(&p, false).unwrap_err();
            assert!(errore.contains(frase), "{caso}: {errore}");
            assert!(p.console.conferme.borrow().is_empty(), "{caso}: ha chiesto conferma");
            assert_eq!(p.finto.visti("git push") + p.finto.visti("gh release edit"), 0, "{caso}");
        }
    }

    /// Quello che si scarica si verifica: niente tag e niente pubblicazione se non torna.
    #[test]
    fn bozza_manomessa_mai_pubblicata() {
        for nome in crate::strumenti::test::sei_nomi() {
            let p = con_bozza("3.1.0");
            p.mondo(|m| m.github[0].file.iter_mut().find(|(n, _)| *n == nome).unwrap().1[0] ^= 1);
            assert!(fai(&p, false).is_err(), "{nome}");
            assert!(intatta(&p) && p.finto.visti("git push") == 0, "{nome}");
        }
        // Tutta autentica, ma compilata da un altro commit: il tag e la bozza dicono il falso insieme.
        let p = con_bozza("3.1.0");
        p.mondo(|m| {
            m.tag.as_mut().unwrap().1 = ALTRO_COMMIT.into();
            m.github[0].commit = ALTRO_COMMIT.into();
            let file: Vec<_> = m.commit.clone().into_iter().collect();
            m.altro_commit.extend(file);
        });
        let errore = fai(&p, false).unwrap_err();
        assert!(errore.contains("viene da un altro commit"), "{errore}");
        assert!(intatta(&p) && p.finto.visti("git push") == 0);
    }

    /// Il rilascio d'emergenza si pubblica, e si dice; con un'altra versione nel passaggio, o firmato con la
    /// chiave nuova, no.
    #[test]
    fn rilascio_di_passaggio() {
        // Avviso e impronte prima della conferma: chi non conferma li ha già visti.
        for conferma in ["no", "3.1.0"] {
            let p = bozza_di(Prova::di_passaggio("3.1.0"), conferma);
            assert_eq!(fai(&p, false).is_ok(), conferma == "3.1.0");
            let detto = p.console.detto();
            assert!(detto.contains(AVVISO), "{detto}");
            for (nome, byte) in &p.finto.mondo.borrow().github[0].file {
                assert!(detto.contains(&format!("{nome} ({} byte) {}", byte.len(), verifica::esadecimale(&verifica::sha256(byte)))), "{nome}: {detto}");
            }
        }
        // Senza un'impronta non c'è niente da confrontare.
        let p = bozza_di(Prova::di_passaggio("3.1.0"), "3.1.0");
        p.mondo(|m| m.github[0].impronte = false);
        assert!(fai(&p, false).unwrap_err().contains("non dice l'impronta"));
        assert!(p.console.conferme.borrow().is_empty() && intatta(&p) && p.finto.visti("git push") == 0);

        for altra in ["3.0.9", "3.1.1"] {
            let mut p = con_bozza("3.1.0");
            p.passaggio = Some((Versione::leggi(altra).unwrap(), p.chiavi[0]));
            p.chiavi = vec![[1; 32]];
            assert!(fai(&p, false).unwrap_err().contains("non vale per isola 3.1.0"), "{altra}");
            assert!(intatta(&p) && p.finto.visti("git push") == 0 && !p.console.detto().contains(AVVISO));
        }
        let mut p = con_bozza("3.1.0");
        p.passaggio = Some((versione(), [1; 32]));
        assert!(fai(&p, false).unwrap_err().contains("non vale per isola 3.1.0"));
        assert!(intatta(&p) && p.finto.visti("git push") == 0);
    }

    /// Uno strumento di un altro commit ha altre regole: si ferma prima della conferma.
    #[test]
    fn strumento_di_un_altro_commit() {
        for nome in ["Cargo.lock", "crates/aggiornamento/src/chiavi.rs", "crates/firma-rilascio/src/passaggio.rs", "crates/firma-rilascio/src/verifica.rs"] {
            let p = con_bozza("3.1.0");
            p.mondo(|m| m.commit.get_mut(nome).unwrap().push(b' '));
            let errore = fai(&p, false).unwrap_err();
            assert!(errore.contains("ricompilalo") && errore.contains(nome), "{errore}");
            assert!(p.console.conferme.borrow().is_empty() && intatta(&p));
        }
    }

    /// Un file sostituito dopo la verifica.
    #[test]
    fn bozza_cambiata_dopo_la_verifica() {
        fn sostituisci(m: &mut Mondo) {
            m.github[0].file[0].1 = vec![66; 10];
            m.github[0].giro += 1;
        }
        fn di_nascosto(m: &mut Mondo) {
            m.github[0].file[0].1 = vec![66; 10]; // stesso id, stessa data, stessa misura: resta l'impronta
        }
        fn in_piu(m: &mut Mondo) {
            m.github[0].file.push(("setup.exe".into(), vec![1]));
        }
        for cambia in [sostituisci, di_nascosto, in_piu] {
            let p = con_bozza("3.1.0");
            p.finto.prima_di("git push", cambia);
            let errore = fai(&p, false).unwrap_err();
            assert!(errore.contains("Il tag v3.1.0 è già su GitHub"), "{errore}");
            assert!(intatta(&p), "{errore}");
        }
        // Senza le impronte di GitHub la sostituzione si vede lo stesso, e ciò che non si sa si dice.
        let p = con_bozza("3.1.0");
        p.mondo(|m| m.github[0].impronte = false);
        p.finto.prima_di("git push", sostituisci);
        assert!(fai(&p, false).is_err() && intatta(&p));
        let p = con_bozza("3.1.0");
        p.mondo(|m| m.github[0].impronte = false);
        assert_eq!(fai(&p, false), Ok(()));
        assert!(p.console.detto().contains("non ha detto l'impronta"), "{}", p.console.detto());
        // Cattivo sulla pagina, buono solo mentre si scarica: prima e dopo la bozza è uguale, e lo dice
        // soltanto l'impronta confrontata coi file verificati.
        let p = con_bozza("3.1.0");
        let buono = p.finto.mondo.borrow().github[0].file[0].1.clone();
        sostituisci(&mut p.finto.mondo.borrow_mut());
        p.finto.prima_di("gh release download", move |m| m.github[0].file[0].1 = buono.clone());
        p.finto.prima_di("git push", di_nascosto);
        let errore = fai(&p, false).unwrap_err();
        assert!(errore.contains("non è quello verificato") && intatta(&p), "{errore}");
        // Sostituita fra il riepilogo e lo scaricamento, con un file che cambia solo di data.
        let p = con_bozza("3.1.0");
        p.finto.prima_di("gh release download", |m| m.github[0].giro += 1);
        assert!(fai(&p, false).is_err() && intatta(&p));
    }

    /// Il tag sparisce da GitHub all'ultimo momento: non se ne crea un altro.
    #[test]
    fn tag_sparito_prima_di_pubblicare() {
        let p = con_bozza("3.1.0");
        p.finto.prima_di("gh release edit", |m| m.tag_su_origin = None);
        assert!(fai(&p, false).is_err());
        assert!(p.finto.mondo.borrow().github[0].bozza);
    }

    /// Dopo l'ordine di pubblicare non si dice mai che non è pubblicata.
    #[test]
    fn risposta_persa_dopo_la_pubblicazione() {
        // GitHub l'ha pubblicata, ma la risposta non è arrivata.
        let p = con_bozza("3.1.0");
        p.finto.prima_di("gh release edit", |m| m.github[0].bozza = false);
        *p.finto.guasto.borrow_mut() = Some("gh release edit".into());
        let errore = fai(&p, false).unwrap_err();
        assert!(errore.contains("può essere già pubblicata") && errore.contains("guasto di prova") && !errore.contains("non è pubblicata"), "{errore}");
        // Pubblicata, e poi non si riesce a rileggere l'elenco.
        let buona = con_bozza("3.1.0");
        fai(&buona, false).unwrap();
        let ultimo = buona.finto.comandi.borrow().len() - 1;
        assert!(buona.finto.comandi.borrow()[ultimo].starts_with("gh release list"));
        let p = con_bozza("3.1.0");
        p.finto.guasto_al.set(Some(ultimo));
        let errore = fai(&p, false).unwrap_err();
        assert!(errore.contains("isola 3.1.0 è pubblicata") && errore.contains("guasto di prova"), "{errore}");
    }

    /// L'indirizzo di una bozza è provvisorio: se cambia non è un'altra bozza.
    #[test]
    fn indirizzo_della_bozza_cambiato() {
        let p = con_bozza("3.1.0");
        p.finto.prima_di("git push", |m| m.github[0].indirizzo = "https://github.com/x/releases/tag/untagged-2".into());
        assert_eq!(fai(&p, false), Ok(()));
    }

    /// Il tag è andato, la pubblicazione no: si ripete, e il tag non si spinge due volte.
    #[test]
    fn si_puo_ripetere() {
        let p = con_bozza("3.1.0");
        *p.finto.guasto.borrow_mut() = Some("gh release edit".into());
        let errore = fai(&p, false).unwrap_err();
        assert!(errore.contains("ripeti isola-firma pubblica 3.1.0"), "{errore}");
        assert!(p.finto.mondo.borrow().github[0].bozza);
        assert_eq!(fai(&p, false), Ok(()));
        assert_eq!(p.finto.visti("git push"), 1);
        assert!(!p.finto.mondo.borrow().github[0].bozza);
        // La spinta che non riesce: niente è pubblico, e non lo dice.
        let p = con_bozza("3.1.0");
        *p.finto.guasto.borrow_mut() = Some("git push".into());
        assert!(!fai(&p, false).unwrap_err().contains("è già su GitHub"));
        assert!(intatta(&p));
    }
}
