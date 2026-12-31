//! Impostazioni › Disco, dalla finestra vera al disco finto: ogni prova preme ciò che si vede e guarda che cosa resta in
//! `disco.json`.

// Le prove di un file a parte vanno segnate come tali: i recinti sui sorgenti guardano ogni file da solo.
#[cfg(test)]
mod test {
    use super::super::*;
    use crate::agente_disco::config::{salva_con, Elenco};
    use crate::finestra_impostazioni::{punto_in_attesa, PUNTO_DISCO, SEZIONE_DISCO};
    use crate::test_ui::{etichetta_col_fuoco, tasto};
    use crate::{DiscoImp, DiscoImpRiga, FinestraImpostazioni};
    use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery};
    use slint::platform::{Key, PointerEventButton, WindowEvent};
    use slint::{ComponentHandle, Model};

    const DA_IMPOSTARE: &str = r#"{"moduli":[{"id":"disco","attivo":true}]}"#;
    const SPENTO: &str = r#"{"moduli":[{"id":"disco","attivo":false}],"discoConfigurato":true}"#;

    /// La finestra, su Impostazioni › Disco, con ciò che ha letto.
    fn aperte(s: &Scena) -> FinestraImpostazioni {
        let f = finestra(s);
        f.set_sezione(SEZIONE_DISCO);
        tempo(20);
        arriva(s);
        f
    }

    fn finestra(s: &Scena) -> FinestraImpostazioni {
        let f = FinestraImpostazioni::new().unwrap();
        f.set_con_focus(true);
        s.p.collega_finestra(&f);
        f.show().unwrap();
        f.window().set_size(slint::LogicalSize::new(760.0, 1400.0));
        f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        tempo(20);
        f
    }

    /// La risposta del disco a ciò che si è appena chiesto.
    #[track_caller]
    fn arriva(s: &Scena) {
        s.fino(|n| matches!(n, Notizia::Impostazioni(..)));
        tempo(20);
    }

    /// La persona sceglie nella finestra di Windows, o annulla.
    #[track_caller]
    fn sceglie(s: &Scena, cartella: Option<&str>) {
        let rispondi = blocca(&s.domande).pop().expect("nessuna finestra aperta");
        rispondi(cartella.map(PathBuf::from));
        s.fino(|n| matches!(n, Notizia::ImpostazioniScelta(..) | Notizia::CartellaIndicata(..)));
        tempo(20);
    }

    fn trova(f: &FinestraImpostazioni, nome: &str) -> Option<ElementHandle> {
        let nome = nome.to_owned();
        let suo = move |e: &ElementHandle| {
            matches!(e.accessible_role(), Some(AccessibleRole::Button | AccessibleRole::Switch | AccessibleRole::Tab | AccessibleRole::Combobox))
                && e.accessible_label().is_some_and(|l| l == nome.as_str() || l.starts_with(&format!("{nome}, ")))
        };
        ElementQuery::from_root(f).match_descendants().match_predicate(suo).find_all().into_iter().next()
    }

    /// L'azione di Narrator.
    #[track_caller]
    fn premi(f: &FinestraImpostazioni, nome: &str) {
        trova(f, nome).unwrap_or_else(|| panic!("manca «{nome}»")).invoke_accessible_default_action();
        tempo(20);
    }

    /// Chi risponde a una domanda, o salva, con Narrator lo fa alla seconda azione.
    #[track_caller]
    fn conferma_con(f: &FinestraImpostazioni, nome: &str) {
        if etichetta_col_fuoco(f) != nome {
            premi(f, nome);
            assert_eq!(etichetta_col_fuoco(f), nome, "la prima azione porta il fuoco");
        }
        premi(f, nome);
    }

    fn dice(f: &FinestraImpostazioni) -> String {
        f.global::<DiscoImp>().get_esito().into()
    }

    fn titolo(f: &FinestraImpostazioni) -> String {
        f.global::<DiscoImp>().get_titolo().into()
    }

    fn righe(f: &FinestraImpostazioni) -> Vec<DiscoImpRiga> {
        f.global::<DiscoImp>().get_righe().iter().collect()
    }

    fn nomi(f: &FinestraImpostazioni) -> Vec<String> {
        righe(f).iter().map(|r| r.nome.to_string()).collect()
    }

    #[track_caller]
    fn riga(f: &FinestraImpostazioni, nome: &str) -> DiscoImpRiga {
        righe(f).into_iter().find(|r| r.nome == nome).unwrap_or_else(|| panic!("manca la riga «{nome}»: {:?}", nomi(f)))
    }

    /// Scrive in un campo del modulo aperto, come la tastiera.
    #[track_caller]
    fn scrive(f: &FinestraImpostazioni, etichetta: &str, testo: &str) {
        let e = etichetta.to_owned();
        let campo = ElementQuery::from_root(f)
            .match_descendants()
            .match_predicate(move |c| c.accessible_role() == Some(AccessibleRole::TextInput) && c.accessible_label().is_some_and(|l| l == e.as_str()))
            .find_all()
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("manca il campo «{etichetta}»"));
        let (pos, lato) = (campo.absolute_position(), campo.size());
        clic_in(f, (pos.x + lato.width / 2.0, pos.y + lato.height / 2.0));
        for _ in 0..80 {
            tasto(f, Key::Delete);
            tasto(f, Key::Backspace);
        }
        for c in testo.chars() {
            tasto(f, slint::SharedString::from(c));
        }
        tempo(20);
    }

    fn mouse(f: &FinestraImpostazioni, (x, y): (f32, f32)) {
        for x in [x - 2.0, x] {
            f.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
        }
    }

    fn giu(f: &FinestraImpostazioni, (x, y): (f32, f32)) {
        f.window().dispatch_event(WindowEvent::PointerPressed { position: slint::LogicalPosition::new(x, y), button: PointerEventButton::Left });
    }

    fn su(f: &FinestraImpostazioni, (x, y): (f32, f32)) {
        f.window().dispatch_event(WindowEvent::PointerReleased { position: slint::LogicalPosition::new(x, y), button: PointerEventButton::Left });
    }

    fn clic_in(f: &FinestraImpostazioni, dove: (f32, f32)) {
        mouse(f, dove);
        giu(f, dove);
        su(f, dove);
        tempo(20);
    }

    #[track_caller]
    fn centro_di(f: &FinestraImpostazioni, nome: &str) -> (f32, f32) {
        let e = trova(f, nome).unwrap_or_else(|| panic!("manca «{nome}»"));
        let (pos, lato) = (e.absolute_position(), e.size());
        (pos.x + lato.width / 2.0, pos.y + lato.height / 2.0)
    }

    /// Le impostazioni sul disco, già confermate.
    #[track_caller]
    fn salvata(s: &Scena) -> ConfigDisco {
        match leggi_con(&s.b.dati(), true, &s.b) {
            Lettura::Pronta(l) => l.config().clone(),
            l => panic!("{l:?}"),
        }
    }

    fn byte(s: &Scena) -> Option<Vec<u8>> {
        std::fs::read(s.b.dati().join("disco.json")).ok()
    }

    /// Con questa configurazione, acceso e pronto.
    fn con(cambia: impl FnOnce(&Banco, &mut ConfigDisco)) -> Scena {
        let b = Banco::nuovo();
        letta(&b, |c| cambia(&b, c));
        let s = prova_su(b, ACCESO);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        s
    }

    const PAGINE: [(Elenco, &str); 3] = [(Elenco::Guarda, "Cartelle da guardare"), (Elenco::Escluse, "Cartelle escluse"), (Elenco::Cloud, "Cartelle nel cloud")];

    /// Nei tre elenchi di cartelle: si aggiunge, si vede, si toglie dopo la conferma; e nessun file si muove.
    #[test]
    fn aggiungi_e_togli_cartelle() {
        for (elenco, pagina) in PAGINE {
            let s = pronta();
            let nuova = s.b.cartella("nuova");
            std::fs::write(s.b.base.join("nuova/lettera.txt"), "ciao").unwrap();
            let f = aperte(&s);
            premi(&f, pagina);
            assert_eq!(titolo(&f), pagina);
            premi(&f, "Aggiungi una cartella…");
            sceglie(&s, Some(&nuova));
            arriva(&s);
            assert_eq!(dice(&f), "", "{pagina}");
            assert_eq!(salvata(&s).elenco(elenco).last(), Some(&nuova), "{pagina}");
            assert_eq!(nomi(&f).last().unwrap(), "nuova", "{pagina}");

            // La stessa non si aggiunge due volte.
            premi(&f, "Aggiungi una cartella…");
            sceglie(&s, Some(&nuova));
            arriva(&s);
            assert_eq!(dice(&f), "Questa cartella c'è già.");

            let prima = byte(&s);
            premi(&f, "Togli nuova");
            assert_eq!(byte(&s), prima, "{pagina}: prima chiede");
            assert_eq!(etichetta_col_fuoco(&f), "Annulla");
            let si = righe(&f).iter().find(|r| !r.domanda.is_empty()).unwrap().si_testo.to_string();
            conferma_con(&f, &si);
            arriva(&s);
            assert!(!salvata(&s).elenco(elenco).contains(&nuova), "{pagina}");
            assert!(!nomi(&f).contains(&"nuova".to_owned()), "{pagina}");
            assert_eq!(std::fs::read_to_string(s.b.base.join("nuova/lettera.txt")).unwrap(), "ciao");
        }
    }

    /// Annullando la finestra di Windows non cambia niente.
    #[test]
    fn scelta_annullata() {
        let s = pronta();
        let prima = byte(&s);
        let f = aperte(&s);
        premi(&f, "Cartelle escluse");
        premi(&f, "Aggiungi una cartella…");
        // Una finestra di Windows per volta.
        premi(&f, "Aggiungi una cartella…");
        assert_eq!((blocca(&s.domande).len(), dice(&f).as_str()), (1, "C'è già una finestra aperta per scegliere una cartella."));
        sceglie(&s, None);
        assert_eq!((byte(&s), dice(&f)), (prima, String::new()));
        // Premuto due volte, la prima finestra vale ancora.
        let nuova = s.b.cartella("nuova");
        premi(&f, "Aggiungi una cartella…");
        premi(&f, "Aggiungi una cartella…");
        sceglie(&s, Some(&nuova));
        arriva(&s);
        assert_eq!(salvata(&s).escluse, [nuova]);
    }

    #[test]
    fn aggiungi_e_togli_destinazioni() {
        let s = pronta();
        let archivio = s.b.cartella("archivio");
        let f = aperte(&s);
        premi(&f, "Destinazioni");
        premi(&f, "Nuova destinazione…");
        assert_eq!(etichetta_col_fuoco(&f), "Nome", "si comincia a scrivere");
        assert_eq!(trova(&f, "Aggiungi").unwrap().accessible_enabled(), Some(false), "prima ci vuole la cartella");
        premi(&f, "Sfoglia: scegli la cartella");
        let prima = byte(&s);
        sceglie(&s, Some(&archivio));
        arriva(&s);
        let r = riga(&f, "Cartella");
        assert!(r.sotto.ends_with("archivio · si può scrivere · 92 GB liberi") && r.avviso.is_empty(), "{}", r.sotto);
        assert_eq!(byte(&s), prima, "provata, non salvata");
        scrive(&f, "Nome", "Le mie cose");
        conferma_con(&f, "Aggiungi");
        arriva(&s);
        let d = salvata(&s).destinazioni[0].clone();
        assert_eq!((d.nome.as_str(), &d.percorso), ("Le mie cose", &archivio));
        assert!(riga(&f, "Le mie cose").sotto.contains("92 GB liberi"), "{}", riga(&f, "Le mie cose").sotto);
        assert_eq!(std::fs::read_dir(&archivio).unwrap().count(), 0, "la prova di scrittura non lascia niente");

        // Il nome si cambia, e la destinazione resta quella: le categorie la trovano ancora.
        premi(&f, "Modifica Le mie cose");
        scrive(&f, "Nome", "Archivio");
        conferma_con(&f, "Salva");
        arriva(&s);
        let dopo = salvata(&s).destinazioni;
        assert_eq!((dopo.len(), dopo[0].nome.as_str(), &dopo[0].id), (1, "Archivio", &d.id));

        premi(&f, "Togli Archivio");
        conferma_con(&f, "Togli");
        arriva(&s);
        assert!(salvata(&s).destinazioni.is_empty());
    }

    #[test]
    fn aggiungi_e_togli_categorie() {
        let s = pronta();
        let quante = salvata(&s).categorie.len();
        let f = aperte(&s);
        premi(&f, "Categorie");
        assert_eq!(righe(&f).len(), quante);
        premi(&f, "Nuova categoria…");
        scrive(&f, "Nome", "Disegni");
        scrive(&f, "Tipi di file", ".DWG, dxf");
        scrive(&f, "Sottocartella", "Lavoro/Disegni");
        conferma_con(&f, "Aggiungi");
        arriva(&s);
        let c = salvata(&s).categorie.last().unwrap().clone();
        assert_eq!((c.nome.as_str(), c.estensioni.join(" "), c.sotto.as_str(), c.destinazione.is_none()), ("Disegni", "dwg dxf".into(), r"Lavoro\Disegni", true));

        premi(&f, "Modifica Disegni");
        scrive(&f, "Nome", "Progetti");
        conferma_con(&f, "Salva");
        arriva(&s);
        let dopo = salvata(&s).categorie.last().unwrap().clone();
        assert_eq!((dopo.nome.as_str(), dopo.id == c.id, dopo.estensioni == c.estensioni), ("Progetti", true, true));

        premi(&f, "Togli Progetti");
        conferma_con(&f, "Togli");
        arriva(&s);
        assert_eq!(salvata(&s).categorie.len(), quante);
    }

    /// Ciò che non va si dice accanto al campo, e non si salva né si aggiusta di nascosto.
    #[test]
    fn categoria_rifiutata_dice_perche() {
        let s = pronta();
        let prima = byte(&s);
        let gia = salvata(&s).categorie[0].clone();
        let f = aperte(&s);
        premi(&f, "Categorie");
        premi(&f, "Nuova categoria…");
        let errori = |f: &FinestraImpostazioni| f.global::<DiscoImp>().get_campi().iter().map(|c| c.errore.to_string()).collect::<Vec<_>>();
        conferma_con(&f, "Aggiungi");
        assert_eq!(errori(&f), ["Scrivi un nome.", "Scrivi almeno un tipo di file.", ""]);
        scrive(&f, "Nome", &gia.nome.to_uppercase());
        scrive(&f, "Tipi di file", &gia.estensioni[0]);
        scrive(&f, "Sottocartella", r"..\fuori");
        conferma_con(&f, "Aggiungi");
        assert_eq!(
            errori(&f),
            ["C'è già una categoria con questo nome.".to_owned(), format!("«{}» è già in «{}».", gia.estensioni[0], gia.nome), "Questa sottocartella non si può usare.".into()]
        );
        assert_eq!(byte(&s), prima);
    }

    #[test]
    fn destinazione_rifiutata_dice_perche() {
        let s = con(|b, c| c.escluse = vec![b.cartella("privata")]);
        let prima = byte(&s);
        let f = aperte(&s);
        premi(&f, "Destinazioni");
        premi(&f, "Nuova destinazione…");
        let dentro = s.b.cartella("privata/dentro");
        for (cartella, frase) in [
            (r"R:\Archivio".to_owned(), "Per ora solo cartelle su questo PC."),
            (r"E:\Archivio".to_owned(), "Per ora solo cartelle su questo PC."),
            (dentro, "Questa cartella è dentro una che hai escluso."),
            (s.b.cartella("sistema-finto/x"), "Qui isola non mette file"),
            (s.b.percorso("mai-vista"), "Questa cartella non c'è"),
        ] {
            premi(&f, "Sfoglia: scegli la cartella");
            sceglie(&s, Some(&cartella));
            arriva(&s);
            let avviso = riga(&f, "Cartella").avviso;
            assert!(avviso.contains(frase), "{cartella}: «{avviso}»");
            assert_eq!(trova(&f, "Aggiungi").unwrap().accessible_enabled(), Some(false));
        }
        assert_eq!(byte(&s), prima);
    }

    /// Una cartella da guardare che il motore non vorrebbe si rifiuta prima di salvarla.
    #[test]
    fn guardata_rifiutata_dice_perche() {
        let s = pronta();
        let prima = byte(&s);
        let f = aperte(&s);
        premi(&f, "Cartelle da guardare");
        let disco = s.b.base.ancestors().last().unwrap().to_str().unwrap().to_owned();
        for (cartella, frase) in [
            (disco, "Un disco intero non si può guardare"),
            (s.b.cartella("sistema-finto/x"), "è di Windows, dei programmi o dei dati delle app"),
            (r"R:\Foto".to_owned(), "Per ora solo cartelle su questo PC."),
            (s.b.percorso("mai-vista"), "Questa cartella non c'è"),
        ] {
            premi(&f, "Aggiungi una cartella…");
            sceglie(&s, Some(&cartella));
            arriva(&s);
            assert!(dice(&f).contains(frase), "{cartella}: «{}»", dice(&f));
            assert!(f.global::<DiscoImp>().get_esito_errore());
        }
        assert_eq!(byte(&s), prima);
    }

    /// Togliendo una destinazione, le categorie che la usano restano senza: lo dice prima, e lo ripete dopo.
    #[test]
    fn tolta_la_destinazione_le_categorie_restano_senza() {
        let s = con(|b, c| {
            let p = b.cartella("archivio");
            c.destinazioni = vec![Destinazione { id: "d1".into(), nome: "Archivio".into(), volume: b.volume(Path::new(&p)).unwrap(), percorso: p, extra: Default::default() }];
            c.categorie[0].destinazione = Some("d1".into());
            c.categorie[1].destinazione = Some("d1".into());
        });
        let nomi: Vec<String> = salvata(&s).categorie[..2].iter().map(|c| c.nome.clone()).collect();
        let tutte = nomi.join(" e ");
        let f = aperte(&s);
        premi(&f, "Destinazioni");
        premi(&f, "Togli Archivio");
        let chiede = righe(&f)[0].clone();
        assert_eq!(chiede.conseguenza, format!("{tutte} resteranno senza destinazione. I file restano dove sono.").as_str());
        conferma_con(&f, "Togli");
        arriva(&s);
        let c = salvata(&s);
        assert!(c.destinazioni.is_empty() && c.categorie.iter().all(|g| g.destinazione.is_none()));
        assert_eq!(dice(&f), format!("{tutte} adesso non hanno una destinazione."));
    }

    /// La destinazione di una categoria si sceglie nell'elenco, e «Nessuna» la toglie.
    #[test]
    fn destinazione_di_una_categoria() {
        let s = con(|b, c| {
            let p = b.cartella("archivio");
            c.destinazioni = vec![Destinazione { id: "d1".into(), nome: "Archivio".into(), volume: b.volume(Path::new(&p)).unwrap(), percorso: p, extra: Default::default() }];
        });
        let f = aperte(&s);
        premi(&f, "Categorie");
        let nome = salvata(&s).categorie[0].nome.clone();
        let vecchio = riga(&f, &nome).scelta;
        assert_eq!(f.global::<DiscoImp>().get_destinazioni().iter().collect::<Vec<_>>(), ["Nessuna", "Archivio"]);
        f.global::<DiscoImp>().invoke_scegli(vecchio.clone(), 1);
        arriva(&s);
        assert_eq!((salvata(&s).categorie[0].destinazione.as_deref(), riga(&f, &nome).indice), (Some("d1"), 1));
        // Il segno di prima non vale più.
        f.global::<DiscoImp>().invoke_scegli(vecchio, 0);
        s.fino_a_vuoto();
        assert_eq!(salvata(&s).categorie[0].destinazione.as_deref(), Some("d1"));
        f.global::<DiscoImp>().invoke_scegli(riga(&f, &nome).scelta, 0);
        arriva(&s);
        assert_eq!(salvata(&s).categorie[0].destinazione, None);
    }

    /// Togliere una protezione chiede: il fuoco nasce su «Annulla», e né due Invio né due azioni di Narrator di fila la tolgono.
    #[test]
    fn togli_esclusa_chiede() {
        for (elenco, pagina, si, frase) in [
            (Elenco::Escluse, "Cartelle escluse", "Non escluderla più", "Non escludere più «privata»?"),
            (Elenco::Cloud, "Cartelle nel cloud", "Togli il segno", "Togliere il segno a «privata»?"),
        ] {
            let s = con(|b, c| *c.elenco_mut(elenco) = vec![b.cartella("privata")]);
            let prima = byte(&s);
            let f = aperte(&s);
            premi(&f, pagina);
            premi(&f, "Togli privata");
            let r = righe(&f)[0].clone();
            assert_eq!((r.domanda.as_str(), r.nome.as_str(), r.si_testo.as_str()), (frase, "", si));
            assert_eq!(etichetta_col_fuoco(&f), "Annulla");
            // Invio di nuovo: è «Annulla», e il fuoco torna da dove era partito.
            tasto(&f, Key::Return);
            tempo(20);
            assert!(etichetta_col_fuoco(&f).starts_with("Togli privata, "), "{}", etichetta_col_fuoco(&f));
            // Invio apre, e tenuto premuto non risponde sì.
            for _ in 0..5 {
                tasto(&f, Key::Return);
                tempo(20);
            }
            assert_eq!(etichetta_col_fuoco(&f), "Annulla");
            // Esc è un «no», e chiude solo la domanda.
            tasto(&f, Key::Escape);
            tempo(20);
            assert!(righe(&f)[0].domanda.is_empty() && titolo(&f) == pagina);
            // Narrator: la prima azione porta il fuoco, la seconda risponde.
            premi(&f, "Togli privata");
            premi(&f, si);
            s.fino_a_vuoto();
            assert_eq!((byte(&s), etichetta_col_fuoco(&f).as_str()), (prima, si), "ancora niente");
            premi(&f, si);
            arriva(&s);
            assert!(salvata(&s).elenco(elenco).is_empty());
            assert_eq!(etichetta_col_fuoco(&f), "Aggiungi una cartella…", "il fuoco non si perde");
        }
    }

    /// Il giro in corso si ferma se cambiano le cartelle, e uno nuovo parte con quelle nuove; se cambia altro continua.
    #[test]
    fn cambio_ferma_il_giro() {
        let s = pronta();
        s.passano(GIORNO);
        let f = aperte(&s);
        let m = s.comincia();
        premi(&f, "Soglie");
        scrive(&f, "Spazio libero, in %", "20");
        conferma_con(&f, "Salva");
        arriva(&s);
        assert_eq!(salvata(&s).soglie.spazio_percento, 20);
        assert!(s.p.disco.dentro.borrow().giro.is_some(), "le soglie non fermano il giro");

        premi(&f, "Cartelle escluse");
        premi(&f, "Aggiungi una cartella…");
        let nuova = s.b.cartella("prima/privata");
        let secondo = s.finti.nuovo();
        sceglie(&s, Some(&nuova));
        arriva(&s);
        assert_eq!(salvata(&s).escluse, std::slice::from_ref(&nuova));
        // Chiuso: il motore non sente più nessuno.
        while m.riceve().is_some() {}
        // R43: si ricontrolla subito, e la richiesta ha l'esclusa.
        secondo.dice(&riga_da_evento(&Evento::Pronto { versione: VERSIONE }));
        let Ok(Comando::Avvia(r)) = comando_da_riga(&secondo.riceve().expect("un giro nuovo")) else { panic!("non è partito") };
        assert_eq!(r.escluse, [nuova]);
    }

    /// Con un'azione in corso il nuovo controllo aspetta che finisca.
    #[test]
    fn cambio_con_un_azione_in_corso() {
        let s = pronta();
        let f = aperte(&s);
        {
            let mut d = s.p.disco.dentro.borrow_mut();
            d.coda = VecDeque::from([(1, Ordine::Rimetti(vec![(20, s.b.percorso("x.pdf"))]))]);
            d.in_corso = true;
        }
        premi(&f, "Cartelle escluse");
        premi(&f, "Aggiungi una cartella…");
        sceglie(&s, Some(&s.b.cartella("privata")));
        arriva(&s);
        let d = s.p.disco.dentro.borrow();
        assert!(d.chiesto && d.giro.is_none(), "chiesto, non ancora partito");
    }

    /// Il disco che non scrive: si dice, e a schermo resta ciò che c'è davvero.
    #[test]
    fn non_salvata_lo_dice() {
        let s = pronta();
        let f = aperte(&s);
        let (c, prima) = (salvata(&s), byte(&s));
        let file = s.b.dati().join("disco.json");
        let sola_lettura = |si: bool| {
            let mut p = std::fs::metadata(&file).unwrap().permissions();
            p.set_readonly(si);
            std::fs::set_permissions(&file, p).unwrap();
        };
        sola_lettura(true);
        premi(&f, "Cartelle escluse");
        premi(&f, "Aggiungi una cartella…");
        sceglie(&s, Some(&s.b.cartella("privata")));
        arriva(&s);
        assert_eq!(dice(&f), "Non sono riuscito a salvare: le impostazioni sono rimaste com'erano.");
        assert!(f.global::<DiscoImp>().get_esito_errore());
        assert_eq!((byte(&s), nomi(&f)), (prima, Vec::new()));
        // In un modulo ciò che si è scritto resta, per riprovare.
        premi(&f, "Indietro");
        premi(&f, "Soglie");
        scrive(&f, "Doppioni da, in KB", "300");
        conferma_con(&f, "Salva");
        arriva(&s);
        assert_eq!((titolo(&f).as_str(), f.global::<DiscoImp>().get_campi().row_data(1).unwrap().testo.as_str()), ("Soglie", "300"));
        assert!(dice(&f).starts_with("Non sono riuscito a salvare"));
        sola_lettura(false);
        conferma_con(&f, "Salva");
        arriva(&s);
        assert_eq!((salvata(&s).soglie.doppioni_kb, dice(&f).as_str()), (300, ""));
        assert_eq!(salvata(&s).guarda, c.guarda);
    }

    /// Le impostazioni cambiate da un'altra parte mentre la pagina è aperta: niente si scrive sopra, e si vede com'è adesso.
    #[test]
    fn cambiate_da_fuori_non_si_sovrascrivono() {
        let s = pronta();
        let f = aperte(&s);
        premi(&f, "Cartelle escluse");
        let mut c = salvata(&s);
        c.escluse.push(s.b.cartella("da-fuori"));
        salva_con(&s.b.dati(), &c, &s.b).unwrap();
        let prima = byte(&s);
        premi(&f, "Aggiungi una cartella…");
        sceglie(&s, Some(&s.b.cartella("privata")));
        arriva(&s);
        assert_eq!(dice(&f), "Intanto le impostazioni sono cambiate: guarda come sono adesso, e riprova.");
        assert_eq!((byte(&s), nomi(&f)), (prima, vec!["da-fuori".to_owned()]));
    }

    /// Soglie e tempi: i limiti sono quelli della configurazione, e un valore fuori si rifiuta con la frase.
    #[test]
    fn fuori_limite_si_rifiuta() {
        let s = pronta();
        let prima = byte(&s);
        let f = aperte(&s);
        let errore = |f: &FinestraImpostazioni, n: usize| f.global::<DiscoImp>().get_campi().row_data(n).unwrap().errore.to_string();
        for (pagina, campo, n, limiti, sbagliati) in [
            ("Soglie", "Spazio libero, in %", 0, (u32::from(crate::agente_disco::config::SPAZIO_PERCENTO.0), u32::from(crate::agente_disco::config::SPAZIO_PERCENTO.1)), ["", "abc", "-1"]),
            ("Soglie", "Doppioni da, in KB", 1, crate::agente_disco::config::DOPPIONI_KB, ["", "1,5", "99999999999999"]),
            ("Quando lavorare", "Minuti senza usare il PC", 0, (u32::from(crate::agente_disco::config::MINUTI.0), u32::from(crate::agente_disco::config::MINUTI.1)), ["", "x", "0.5"]),
        ] {
            premi(&f, pagina);
            let frase = format!("Scrivi un numero intero da {} a {}.", limiti.0, limiti.1);
            let oltre = (limiti.1 + 1).to_string();
            for testo in sbagliati.into_iter().chain([oltre.as_str()]) {
                scrive(&f, campo, testo);
                conferma_con(&f, "Salva");
                assert_eq!((errore(&f, n), titolo(&f).as_str()), (frase.clone(), pagina), "«{testo}»");
            }
            assert_eq!(byte(&s), prima);
            premi(&f, "Annulla");
            assert_eq!(etichetta_col_fuoco(&f), pagina, "il fuoco torna sulla riga");
        }
        // Il limite giusto va bene.
        premi(&f, "Quando lavorare");
        scrive(&f, "Minuti senza usare il PC", &crate::agente_disco::config::MINUTI.1.to_string());
        premi(&f, "Solo se collegato alla corrente");
        conferma_con(&f, "Salva");
        arriva(&s);
        let q = salvata(&s).quando;
        assert_eq!((q.inattivo_minuti, q.solo_a_corrente), (crate::agente_disco::config::MINUTI.1, false));
    }

    /// «Non si legge: è dentro «X»».
    #[test]
    fn guardata_dentro_un_esclusa() {
        let s = con(|b, c| {
            c.guarda = vec![b.cartella("prima"), b.cartella("privata/foto")];
            c.escluse = vec![b.cartella("privata")];
        });
        let f = aperte(&s);
        assert_eq!(riga(&f, "Cartelle da guardare").avviso, "Una non si legge.");
        premi(&f, "Cartelle da guardare");
        assert_eq!((riga(&f, "prima").avviso.as_str(), riga(&f, "foto").avviso.as_str()), ("", "Non si legge: è dentro «privata»."));
    }

    /// Nota 16: ciò che si cambia da qui è già confermato. In pagina non esce la domanda pensata per le modifiche fatte da fuori.
    #[test]
    fn cambiate_da_qui_non_si_riconfermano() {
        let s = con(|b, c| c.escluse = vec![b.cartella("privata")]);
        let f = aperte(&s);
        premi(&f, "Cartelle escluse");
        premi(&f, "Togli privata");
        conferma_con(&f, "Non escluderla più");
        arriva(&s);
        premi(&f, "Indietro");
        premi(&f, "Cartelle da guardare");
        premi(&f, "Aggiungi una cartella…");
        sceglie(&s, Some(&s.b.cartella("privata")));
        arriva(&s);
        s.fino_a_vuoto();
        assert_eq!(s.p.disco.dentro.borrow().stato, Stato::Pronta);
        assert!(matches!(leggi_con(&s.b.dati(), true, &s.b), Lettura::Pronta(_)));
    }

    /// A modulo spento la sezione non c'è, e non si legge niente: nemmeno se la finestra la chiedesse lo stesso.
    #[test]
    fn sezione_assente_da_spento() {
        let b = Banco::nuovo();
        letta(&b, |_| {});
        let s = prova_su(b, SPENTO);
        s.p.avvia_disco();
        let f = finestra(&s);
        assert!(!c_e_la_sezione(&f) && trova(&f, "Collegamenti").is_some());
        let letti = s.sistemi.load(Ordering::SeqCst);
        f.set_sezione(SEZIONE_DISCO);
        tempo(20);
        f.global::<DiscoImp>().invoke_aperta(true, true);
        tempo(20);
        assert!(s.arrivi.recv_timeout(Duration::from_millis(200)).is_err());
        assert_eq!((s.sistemi.load(Ordering::SeqCst), righe(&f).len()), (letti, 0));
        f.set_sezione(0);

        // Acceso, la sezione c'è; spento di nuovo mentre la si guarda, sparisce e si va altrove.
        s.p.cambia_modulo_attivo("disco", true);
        tempo(20);
        f.set_sezione(SEZIONE_DISCO);
        tempo(20);
        arriva(&s);
        assert_eq!((nomi(&f).len(), c_e_la_sezione(&f)), (7, true));
        s.p.cambia_modulo_attivo("disco", false);
        tempo(20);
        assert!(!c_e_la_sezione(&f) && f.get_sezione() != SEZIONE_DISCO);
    }

    fn c_e_la_sezione(f: &FinestraImpostazioni) -> bool {
        let voce = |e: &ElementHandle| e.accessible_role() == Some(AccessibleRole::Tab) && e.accessible_label().is_some_and(|l| l == "Disco");
        !ElementQuery::from_root(f).match_descendants().match_predicate(voce).find_all().is_empty()
    }

    /// Prima accensione: si propone, e niente si legge né si scrive finché la persona non preme «Comincia».
    #[test]
    fn prima_accensione() {
        let mut b = Banco::nuovo();
        for (nota, nome) in [("Download", "utente/Download"), ("Desktop", "utente/Desktop"), ("Utente", "utente")] {
            let p = b.cartella(nome).into();
            b.note.insert(nota, p);
        }
        b.cartella("utente/.ssh");
        let s = prova_su(b, DA_IMPOSTARE);
        s.p.avvia_disco();
        let f = aperte(&s);
        assert_eq!((titolo(&f).as_str(), nomi(&f)), ("Quali cartelle posso guardare?", vec!["Download".to_owned(), "Desktop".into()]));
        assert!(righe(&f).iter().all(|r| r.acceso));
        // Spenta e riaccesa torna al suo posto; il fuoco non si perde.
        premi(&f, "Download");
        assert_eq!((nomi(&f), riga(&f, "Download").acceso), (vec!["Download".to_owned(), "Desktop".into()], false));
        premi(&f, "Desktop");
        assert_eq!(trova(&f, "Comincia").unwrap().accessible_enabled(), Some(false), "senza cartelle non si comincia");
        premi(&f, "Desktop");
        // Tutta la cartella dell'utente: le delicate si escludono, si vedono, e si dice.
        premi(&f, "Aggiungi una cartella…");
        let utente = s.b.percorso("utente");
        sceglie(&s, Some(&utente));
        arriva(&s);
        assert_eq!((dice(&f).as_str(), riga(&f, ".ssh").gruppo.as_str()), ("Dentro ci sono cartelle delicate, e le ho escluse: .ssh.", "Qui non guardo mai"));
        assert!(!riga(&f, "Download").acceso, "la spenta resta spenta");
        // Altre impostazioni, sempre sulla bozza.
        premi(&f, "Altre impostazioni");
        premi(&f, "Soglie");
        scrive(&f, "Spazio libero, in %", "12");
        conferma_con(&f, "Salva");
        arriva(&s);
        premi(&f, "Indietro");
        assert_eq!((byte(&s), s.p.casa.con_config(|c| c.disco_configurato), s.p.disco.dentro.borrow().officina.is_none()), (None, false, true), "ancora niente");

        let _m = s.finti.nuovo();
        conferma_con(&f, "Comincia");
        arriva(&s);
        let c = salvata(&s);
        assert_eq!((c.guarda, c.escluse, c.soglie.spazio_percento), (vec![s.b.percorso("utente/Desktop"), utente], vec![s.b.percorso("utente/.ssh")], 12));
        assert!(s.p.casa.con_config(|c| c.disco_configurato));
        assert_eq!((titolo(&f).as_str(), nomi(&f).len()), ("Disco", 7));
    }

    /// Prima accensione con Download e Desktop, ancora da cominciare.
    fn da_cominciare() -> Scena {
        let mut b = Banco::nuovo();
        for nome in ["Download", "Desktop"] {
            let p = b.cartella(nome).into();
            b.note.insert(nome, p);
        }
        let s = prova_su(b, DA_IMPOSTARE);
        s.p.avvia_disco();
        s
    }

    /// Ciò che fa la persona, o il PC, fra la scelta e «Comincia». Dà la finestra che resta.
    type Strada = fn(&Scena, FinestraImpostazioni) -> FinestraImpostazioni;

    /// Una cartella spenta prima di «Comincia» resta spenta, qualunque cosa faccia rileggere: e «Comincia» non la guarda.
    #[test]
    fn bozza_toccata_resta() {
        let strade: [(&str, Strada); 6] = [
            ("riaperta da un'altra parte", |s, f| {
                s.p.disco_azione(carta::IMPOSTA);
                f.global::<DiscoImp>().invoke_aperta(true, true);
                arriva(s);
                f
            }),
            ("un'altra sezione, e ritorno", |s, f| {
                f.set_sezione(0);
                tempo(20);
                f.set_sezione(SEZIONE_DISCO);
                tempo(20);
                arriva(s);
                f
            }),
            ("finestra chiusa e riaperta", |s, f| {
                s.p.finestra_chiusa();
                drop(f);
                aperte(s)
            }),
            ("una pagina interna, e ritorno", |s, f| {
                premi(&f, "Altre impostazioni");
                premi(&f, "Cartelle da guardare");
                s.p.disco_imp_da_capo(true);
                arriva(s);
                assert_eq!(nomi(&f), ["Desktop"]);
                premi(&f, "Indietro");
                premi(&f, "Indietro");
                f
            }),
            ("la cartella dei dati che manca per un po'", |s, f| {
                s.senza_dati.store(true, Ordering::SeqCst);
                s.p.disco_imp_da_capo(true);
                arriva(s);
                s.senza_dati.store(false, Ordering::SeqCst);
                premi(&f, "Riprova");
                arriva(s);
                f
            }),
            ("il modulo ripartito", |s, f| {
                s.p.disco_modulo(true);
                arriva(s);
                f
            }),
        ];
        for (strada, fai) in strade {
            let s = da_cominciare();
            let f = aperte(&s);
            premi(&f, "Download");
            let f = fai(&s, f);
            assert_eq!(titolo(&f), "Quali cartelle posso guardare?", "{strada}");
            assert_eq!((nomi(&f), riga(&f, "Download").acceso, dice(&f).as_str()), (vec!["Download".to_owned(), "Desktop".into()], false, ""), "{strada}");
            let _m = s.finti.nuovo();
            conferma_con(&f, "Comincia");
            arriva(&s);
            assert_eq!(salvata(&s).guarda, [s.b.percorso("Desktop")], "{strada}");
        }
    }

    /// Una lettura chiesta prima, che arriva dopo la scelta, non la cancella.
    #[test]
    fn lettura_in_ritardo_non_cancella_la_scelta() {
        let s = da_cominciare();
        let f = aperte(&s);
        let fermo = blocca(&s.dischi_lenti);
        s.p.disco_imp_da_capo(true);
        premi(&f, "Download");
        drop(fermo);
        arriva(&s);
        assert_eq!((nomi(&f), riga(&f, "Download").acceso), (vec!["Download".to_owned(), "Desktop".into()], false));
    }

    /// Se intanto le impostazioni sono arrivate da fuori la bozza non vale più: si dice, e un «Comincia» già in volo non le conferma.
    #[test]
    fn bozza_da_rifare_lo_dice() {
        for comincia in [false, true] {
            let s = da_cominciare();
            let f = aperte(&s);
            premi(&f, "Download");
            let vecchio = f.global::<DiscoImp>().get_segno_primario();
            premi(&f, "Comincia");
            assert_eq!(etichetta_col_fuoco(&f), "Comincia");
            let da_fuori = ConfigDisco { guarda: vec![s.b.cartella("altrove"), s.b.percorso("Download")], ..ConfigDisco::di_serie(&s.b) };
            salva_con(&s.b.dati(), &da_fuori, &s.b).unwrap();
            let prima = byte(&s);
            if comincia {
                premi(&f, "Comincia");
            } else {
                s.p.disco_imp_da_capo(true);
            }
            arriva(&s);
            assert_eq!(dice(&f), "Intanto le impostazioni sono cambiate: guarda come sono adesso, e riprova.");
            assert_eq!(nomi(&f), ["altrove", "Download"], "ciò che c'è, una volta sola");
            assert!(righe(&f).iter().all(|r| r.acceso));
            assert_ne!(etichetta_col_fuoco(&f), "Comincia", "un altro Invio non risponde a ciò che non si è visto");
            f.global::<DiscoImp>().invoke_comando(vecchio);
            s.fino_a_vuoto();
            assert_eq!((byte(&s), s.p.casa.con_config(|c| c.disco_configurato)), (prima, false));
        }
    }

    /// Una spenta riaggiunta a mano si riaccende dov'è, una riga sola; e una spenta dentro una guardata lo dice.
    #[test]
    fn spente_ed_elenco_d_accordo() {
        let mut b = Banco::nuovo();
        for nome in ["Download", "Desktop"] {
            let p = b.cartella(&format!("utente/{nome}")).into();
            b.note.insert(nome, p);
        }
        let s = prova_su(b, DA_IMPOSTARE);
        s.p.avvia_disco();
        let f = aperte(&s);
        premi(&f, "Download");
        premi(&f, "Aggiungi una cartella…");
        sceglie(&s, Some(&s.b.percorso("utente/Download")));
        arriva(&s);
        assert_eq!((nomi(&f), riga(&f, "Download").acceso), (vec!["Download".to_owned(), "Desktop".into()], true));
        premi(&f, "Download");
        assert_eq!(riga(&f, "Download").avviso, "");
        premi(&f, "Aggiungi una cartella…");
        sceglie(&s, Some(&s.b.percorso("utente")));
        arriva(&s);
        let r = riga(&f, "Download");
        assert_eq!((r.acceso, r.avviso.as_str()), (false, "La guardo lo stesso: è dentro «utente». Se non vuoi, aggiungila alle escluse."));
    }

    /// Una destinazione provata mentre le impostazioni cambiano da fuori: si dice, e si vedono quelle nuove.
    #[test]
    fn provata_su_impostazioni_cambiate() {
        let s = pronta();
        let f = aperte(&s);
        premi(&f, "Destinazioni");
        premi(&f, "Nuova destinazione…");
        let mut c = salvata(&s);
        let p = s.b.cartella("da-fuori");
        c.destinazioni.push(Destinazione { id: "f".into(), nome: "Da fuori".into(), volume: s.b.volume(Path::new(&p)).unwrap(), percorso: p, extra: Default::default() });
        salva_con(&s.b.dati(), &c, &s.b).unwrap();
        premi(&f, "Sfoglia: scegli la cartella");
        sceglie(&s, Some(&s.b.cartella("archivio")));
        arriva(&s);
        assert_eq!(dice(&f), "Intanto le impostazioni sono cambiate: guarda come sono adesso, e riprova.");
        assert_eq!((titolo(&f).as_str(), nomi(&f)), ("Destinazioni", vec!["Da fuori".to_owned()]));
    }

    /// Un interruttore premuto, e una voce presa da un elenco aperto, non valgono se intanto sono di altre impostazioni.
    #[test]
    fn interruttore_e_selettore_cambiati_sotto_il_dito() {
        let s = da_cominciare();
        let f = aperte(&s);
        let dove = centro_di(&f, "Desktop");
        mouse(&f, dove);
        giu(&f, dove);
        premi(&f, "Download");
        su(&f, dove);
        tempo(20);
        assert!(riga(&f, "Desktop").acceso, "il clic era per la bozza di prima");
        clic_in(&f, dove);
        assert!(!riga(&f, "Desktop").acceso);

        let s = con(|b, c| {
            let p = b.cartella("archivio");
            c.destinazioni = vec![Destinazione { id: "d1".into(), nome: "Archivio".into(), volume: b.volume(Path::new(&p)).unwrap(), percorso: p, extra: Default::default() }];
        });
        let f = aperte(&s);
        premi(&f, "Categorie");
        let e = riga(&f, &nomi(&f)[0]).scelta_nome.to_string();
        for cambia in [true, false] {
            clic_in(&f, centro_di(&f, &e));
            tempo(300);
            tasto(&f, Key::DownArrow);
            if cambia {
                let mut c = salvata(&s);
                c.soglie.spazio_percento = 9;
                salva_con(&s.b.dati(), &c, &s.b).unwrap();
                s.p.disco_imp_da_capo(true);
                arriva(&s);
            }
            tasto(&f, Key::Return);
            tempo(20);
            if cambia {
                s.fino_a_vuoto();
            } else {
                arriva(&s);
            }
            assert_eq!(salvata(&s).categorie[0].destinazione.is_some(), !cambia);
        }
    }

    /// «Comincia» che non riesce a salvare: niente è cominciato, la bozza resta com'era, e si può riprovare.
    #[test]
    fn comincia_non_salvata() {
        let s = da_cominciare();
        let f = aperte(&s);
        premi(&f, "Download");
        // Una cartella al posto del file provvisorio: si legge, ma non si scrive.
        let provvisorio = s.b.dati().join("disco.json.tmp");
        std::fs::create_dir(&provvisorio).unwrap();
        conferma_con(&f, "Comincia");
        arriva(&s);
        assert_eq!(dice(&f), "Non sono riuscito a salvare: non ho cominciato niente. Riprova.");
        assert_eq!((nomi(&f), riga(&f, "Download").acceso), (vec!["Download".to_owned(), "Desktop".into()], false));
        assert_eq!((byte(&s), s.p.casa.con_config(|c| c.disco_configurato), s.argomenti()), (None, false, 0));
        std::fs::remove_dir(&provvisorio).unwrap();
        let _m = s.finti.nuovo();
        conferma_con(&f, "Comincia");
        arriva(&s);
        assert_eq!(salvata(&s).guarda, [s.b.percorso("Desktop")]);
    }

    /// Il clic: vale solo se ciò che si preme è ancora ciò che si vedeva premendo.
    #[test]
    fn clic_su_un_comando_cambiato() {
        let s = con(|b, c| c.escluse = vec![b.cartella("privata"), b.cartella("altra")]);
        let f = aperte(&s);
        premi(&f, "Cartelle escluse");
        premi(&f, "Togli privata");
        let si = centro_di(&f, "Non escluderla più");
        // Il puntatore è già lì, fermo: la domanda è nata sotto di lui.
        f.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(si.0, si.1) });
        giu(&f, si);
        su(&f, si);
        s.fino_a_vuoto();
        assert_eq!(salvata(&s).escluse.len(), 2, "senza un movimento non vale");
        // Premuto su una domanda, rilasciato quando le impostazioni sono altre.
        mouse(&f, si);
        giu(&f, si);
        let mut c = salvata(&s);
        c.soglie.spazio_percento = 9;
        salva_con(&s.b.dati(), &c, &s.b).unwrap();
        s.p.disco_imp_da_capo(true);
        arriva(&s);
        assert!(trova(&f, "Non escluderla più").is_some(), "la domanda è ancora lì, ma di altre impostazioni");
        su(&f, si);
        s.fino_a_vuoto();
        assert_eq!(salvata(&s).escluse.len(), 2, "il clic era per quella di prima");
        // Adesso sì.
        clic_in(&f, si);
        arriva(&s);
        assert_eq!(salvata(&s).escluse, [s.b.percorso("altra")]);
    }

    /// Un segno di prima, o due clic di fila, non fanno niente.
    #[test]
    fn segno_vecchio_non_vale() {
        let s = con(|b, c| c.escluse = vec![b.cartella("privata"), b.cartella("altra")]);
        let f = aperte(&s);
        premi(&f, "Cartelle escluse");
        premi(&f, "Togli privata");
        let g = f.global::<DiscoImp>();
        let si = righe(&f)[0].si.clone();
        premi(&f, "Annulla");
        g.invoke_comando(si.clone());
        g.invoke_comando("inventato".into());
        g.invoke_comando("".into());
        s.fino_a_vuoto();
        assert_eq!(salvata(&s).escluse.len(), 2);
        premi(&f, "Togli privata");
        g.invoke_comando(si.clone());
        g.invoke_comando(si);
        arriva(&s);
        s.fino_a_vuoto();
        assert_eq!(salvata(&s).escluse, [s.b.percorso("altra")]);
    }

    /// Chiusa la finestra, una cartella ancora da provare non si aggiunge più; una conferma già data sì.
    #[test]
    fn chiusa_mentre_si_prova() {
        for togli in [false, true] {
            let s = con(|b, c| c.escluse = vec![b.cartella("privata")]);
            let f = aperte(&s);
            premi(&f, "Cartelle escluse");
            let fermo = blocca(&s.dischi_lenti);
            if togli {
                premi(&f, "Togli privata");
                conferma_con(&f, "Non escluderla più");
            } else {
                premi(&f, "Aggiungi una cartella…");
                sceglie(&s, Some(&s.b.cartella("nuova")));
            }
            f.set_sezione(0);
            tempo(20);
            s.p.finestra_chiusa();
            drop(fermo);
            s.fino(|n| matches!(n, Notizia::Impostazioni(..)));
            let attese: Vec<String> = if togli { Vec::new() } else { vec![s.b.percorso("privata")] };
            assert_eq!(salvata(&s).escluse, attese);
        }
    }

    /// La cartella scelta dopo essere andati altrove non si aggiunge a niente.
    #[test]
    fn scelta_arrivata_tardi() {
        let s = pronta();
        let prima = byte(&s);
        let f = aperte(&s);
        premi(&f, "Cartelle da guardare");
        premi(&f, "Aggiungi una cartella…");
        premi(&f, "Indietro");
        premi(&f, "Cartelle escluse");
        sceglie(&s, Some(&s.b.cartella("nuova")));
        s.fino_a_vuoto();
        assert_eq!((byte(&s), nomi(&f).len()), (prima, 0));
    }

    /// Con la sola tastiera: si entra, si va, si torna; Esc un livello per volta, e il fuoco torna da dove si era partiti.
    #[test]
    fn tastiera_e_narratore() {
        let s = con(|b, c| c.escluse = vec![b.cartella("privata")]);
        s.p.disco_apri_impostazioni(None);
        assert_eq!(punto_in_attesa(), None, "non si apre: la richiesta si dimentica");
        let f = finestra(&s);
        f.set_campo_chiesto(PUNTO_DISCO.campo.into());
        f.set_sezione(PUNTO_DISCO.sezione);
        tempo(20);
        arriva(&s);
        assert_eq!((etichetta_col_fuoco(&f).as_str(), f.get_campo_chiesto().as_str()), ("Cartelle da guardare", ""), "chiesta da fuori, il fuoco è dentro");
        tasto(&f, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&f), "Cartelle escluse");
        tasto(&f, Key::Return);
        tempo(20);
        assert_eq!((titolo(&f).as_str(), etichetta_col_fuoco(&f).as_str()), ("Cartelle escluse", "Indietro"));
        tasto(&f, Key::Tab);
        assert!(etichetta_col_fuoco(&f).starts_with("Togli privata, "), "Narrator sente quale: {}", etichetta_col_fuoco(&f));
        tasto(&f, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&f), "Aggiungi una cartella…");
        tasto(&f, Key::Escape);
        tempo(20);
        assert_eq!((titolo(&f).as_str(), etichetta_col_fuoco(&f).as_str()), ("Disco", "Cartelle escluse"));
        // Ogni riga che apre dice anche ciò che si legge sotto.
        let e = trova(&f, "Cartelle escluse").unwrap();
        assert!(e.accessible_description().unwrap().contains("privata"), "{:?}", e.accessible_description());
        // Da un campo del modulo Esc lo chiude, Invio salva.
        premi(&f, "Soglie");
        assert_eq!(etichetta_col_fuoco(&f), "Spazio libero, in %");
        tasto(&f, Key::Escape);
        tempo(20);
        assert_eq!((titolo(&f).as_str(), etichetta_col_fuoco(&f).as_str()), ("Disco", "Soglie"));
        premi(&f, "Soglie");
        scrive(&f, "Spazio libero, in %", "11");
        tasto(&f, Key::Return);
        arriva(&s);
        assert_eq!(salvata(&s).soglie.spazio_percento, 11);
        // Qui non c'è più niente da chiudere: Esc è della finestra.
        assert!(!f.global::<DiscoImp>().invoke_esci());
    }

    /// Impostazioni cambiate da fuori, da confermare: qui non si tocca niente, e si va alla pagina Disco.
    #[test]
    fn ferma_rimanda_alla_pagina() {
        let s = pronta();
        std::fs::write(s.b.dati().join("disco.json"), "{ rotto").unwrap();
        let f = aperte(&s);
        let g = f.global::<DiscoImp>();
        assert_eq!((righe(&f).len(), g.get_primario().as_str(), g.get_segno_aggiungi().as_str()), (0, "Apri la pagina Disco", ""));
        let p = sulla_pagina(&s);
        p.set_vista("".into());
        conferma_con(&f, "Apri la pagina Disco");
        assert_eq!(p.get_vista(), "disco");
        assert_eq!(byte(&s).unwrap(), b"{ rotto");
    }

    /// Senza la cartella dei dati si dice perché, e si può riprovare.
    #[test]
    fn senza_cartella_dei_dati() {
        let b = Banco::nuovo();
        letta(&b, |_| {});
        let s = prova_su(b, ACCESO);
        s.senza_dati.store(true, Ordering::SeqCst);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Stato { stato: Stato::SenzaDati(_), .. }));
        let f = aperte(&s);
        assert!(f.global::<DiscoImp>().get_vuoto().contains("cloud"), "{}", f.global::<DiscoImp>().get_vuoto());
        s.senza_dati.store(false, Ordering::SeqCst);
        premi(&f, "Riprova");
        arriva(&s);
        assert_eq!(nomi(&f).len(), 7);
    }

    /// I tre pulsanti della pagina Disco per una cartella protetta che non si trova.
    mod non_si_trova {
        use super::*;

        fn sul(p: &crate::Pannello, nome: &str) -> bool {
            posto_di(p, nome).is_some()
        }

        fn premi_li(p: &crate::Pannello, nome: &str) {
            let n = nome.to_owned();
            let e = ElementQuery::from_root(p)
                .match_descendants()
                .match_predicate(move |e| e.accessible_role() == Some(AccessibleRole::Button) && e.accessible_label().is_some_and(|l| l == n.as_str()))
                .find_all();
            // La prima azione porta il fuoco, la seconda risponde.
            for _ in 0..2 {
                if sul(p, nome) {
                    e.first().unwrap_or_else(|| panic!("manca «{nome}»")).invoke_accessible_default_action();
                    tempo(20);
                }
            }
            tempo(1000);
        }

        /// La seconda esclusa non si trova più, e il motore si è fermato lì.
        fn sparita(elenco: Elenco) -> Scena {
            let s = con(|b, c| *c.elenco_mut(elenco) = vec![b.cartella("altra"), b.cartella("privata")]);
            s.passano(GIORNO);
            std::fs::remove_dir(s.b.percorso("privata")).unwrap();
            let m = s.comincia();
            let quale = if elenco == Elenco::Cloud { Quale::Cloud(1) } else { Quale::Esclusa(1) };
            m.dice(&riga_da_evento(&Evento::Errore { codice: Codice::RadiceRifiutata, quale: Some(quale) }));
            m.esce();
            s.fino(|n| matches!(n, Notizia::GiroFinito { .. }));
            s
        }

        #[test]
        fn non_proteggerla_piu() {
            for (elenco, bottone, si) in [(Elenco::Escluse, "Non escluderla più", "Non escluderla più"), (Elenco::Cloud, "Toglile il segno", "Togli il segno")] {
                let s = sparita(elenco);
                let prima = byte(&s);
                let p = sulla_pagina(&s);
                premi_li(&p, bottone);
                assert!(sul(&p, "Annulla") && p.get_disco_dettaglio().testo.contains("privata"), "chiede, e nomina la cartella");
                assert_eq!((byte(&s), etichetta_col_fuoco(&p).as_str()), (prima.clone(), "Annulla"));
                premi_li(&p, "Annulla");
                assert!(sul(&p, "Indica dov'è ora") && byte(&s) == prima);
                premi_li(&p, bottone);
                premi_li(&p, si);
                s.fino(|n| matches!(n, Notizia::Impostazioni(..)));
                assert_eq!(salvata(&s).elenco(elenco), &[s.b.percorso("altra")]);
                assert_eq!(s.p.disco.dentro.borrow().stato, Stato::Pronta);
                assert!(s.p.disco.dentro.borrow().chiesto || s.p.disco.dentro.borrow().giro.is_some(), "si ricontrolla");
            }
        }

        #[test]
        fn indica_dov_e_ora() {
            let s = sparita(Elenco::Escluse);
            let prima = byte(&s);
            let p = sulla_pagina(&s);
            // Annullata: resta tutto com'era.
            premi_li(&p, "Indica dov'è ora");
            sceglie(&s, None);
            assert!(sul(&p, "Indica dov'è ora"));
            // Una che non va: si dice perché, dopo il sì.
            premi_li(&p, "Indica dov'è ora");
            sceglie(&s, Some(r"R:\Altrove"));
            tempo(1000);
            premi_li(&p, "Usa questa");
            s.fino(|n| matches!(n, Notizia::Impostazioni(..)));
            assert_eq!(byte(&s), prima);
            assert!(s.p.disco.dentro.borrow().nota_cartella.starts_with("Per ora solo cartelle su questo PC."));
            assert!(posto_di(&p, "Indica dov'è ora").is_some());
            tempo(1000);
            let nuova = s.b.cartella("spostata");
            premi_li(&p, "Indica dov'è ora");
            sceglie(&s, Some(&nuova));
            tempo(1000);
            let testo = p.get_disco_dettaglio().testo.to_string();
            assert!(testo.contains("privata") && testo.contains("spostata"), "{testo}");
            assert_eq!((byte(&s), etichetta_col_fuoco(&p).as_str()), (prima, "Annulla"), "ancora da confermare");
            premi_li(&p, "Usa questa");
            s.fino(|n| matches!(n, Notizia::Impostazioni(..)));
            assert_eq!(salvata(&s).escluse, [s.b.percorso("altra"), nuova]);
        }

        /// Salvata a metà: la frase resta in pagina, anche se intanto si chiede un controllo nuovo.
        #[test]
        fn salvata_a_meta_si_dice() {
            let s = sparita(Elenco::Escluse);
            let p = sulla_pagina(&s);
            let confermata = s.b.dati().join("disco-confermata.json");
            let sola_lettura = |si: bool| {
                let mut p = std::fs::metadata(&confermata).unwrap().permissions();
                p.set_readonly(si);
                std::fs::set_permissions(&confermata, p).unwrap();
            };
            sola_lettura(true);
            premi_li(&p, "Non escluderla più");
            premi_li(&p, "Non escluderla più");
            s.fino(|n| matches!(n, Notizia::Impostazioni(..)));
            sola_lettura(false);
            assert_eq!(p.get_disco_avviso(), "Non sono riuscito a salvare tutto: guarda come sono adesso.");
        }

        /// La cartella indicata tardi, quando la pagina parla d'altro, non conta; e il sì vale solo per quella che si vedeva.
        #[test]
        fn vale_solo_per_quella_mostrata() {
            let s = sparita(Elenco::Escluse);
            let prima = byte(&s);
            let p = sulla_pagina(&s);
            premi_li(&p, "Indica dov'è ora");
            premi_li(&p, "Non escluderla più");
            sceglie(&s, Some(&s.b.cartella("spostata")));
            tempo(1000);
            assert!(sul(&p, "Non escluderla più") && !sul(&p, "Usa questa"), "la risposta tardiva non cambia la domanda");
            // Intanto il motore si lamenta di un'altra.
            s.p.disco.dentro.borrow_mut().stato = Stato::Rifiutata(Some((QualeCartella::Esclusa, s.b.percorso("altra"))));
            s.p.disco_azione_pagina(vista::RIPIEGO_SI, "");
            s.fino_a_vuoto();
            assert_eq!(byte(&s), prima);
        }
    }

    /// «Scegli le cartelle» e «Apri Impostazioni» portano al punto giusto: per una da guardare, al suo elenco.
    #[test]
    fn si_apre_al_punto_giusto() {
        let s = pronta();
        s.p.disco.dentro.borrow_mut().stato = Stato::Rifiutata(Some((QualeCartella::Guardata, s.b.percorso("prima"))));
        s.p.disco_azione(carta::IMPOSTA);
        let f = aperte(&s);
        assert_eq!(titolo(&f), "Cartelle da guardare");
        s.p.disco.dentro.borrow_mut().stato = Stato::DaImpostare;
        s.p.disco_azione(carta::IMPOSTA);
        tempo(20);
        assert_eq!(titolo(&f), "Disco");
    }

    /// Ciò che viaggia fra i thread non mostra percorsi nemmeno nella diagnosi.
    #[test]
    fn debug_senza_percorsi() {
        let n = Notizia::CartellaIndicata(3, CartellaScelta(Some(r"C:\segreto".into())));
        assert!(!format!("{n:?}").contains("segreto"), "{n:?}");
        let n = Notizia::Stato { stato: Stato::Rifiutata(Some((QualeCartella::Esclusa, r"C:\segreto".into()))), storia: Storia::default(), quando: None };
        assert!(!format!("{n:?}").contains("segreto"), "{n:?}");
        let s = con(|b, c| c.escluse = vec![b.cartella("segreto")]);
        let f = finestra(&s);
        f.set_sezione(SEZIONE_DISCO);
        tempo(20);
        let (_, n) = s.arrivi.recv_timeout(LARGO).unwrap();
        assert!(!format!("{n:?}").contains("segreto"), "{n:?}");
    }

    const CINQUE: [&str; 5] = ["Download", "Desktop", "Documenti", "Immagini", "Video"];

    /// Prima accensione con le cinque cartelle di Windows.
    fn cinque() -> Scena {
        let mut b = Banco::nuovo();
        for nome in CINQUE {
            let p = b.cartella(nome).into();
            b.note.insert(nome, p);
        }
        let s = prova_su(b, DA_IMPOSTARE);
        s.p.avvia_disco();
        s
    }

    /// Il comando dell'interruttore, senza passare dal puntatore.
    #[track_caller]
    fn commuta(f: &FinestraImpostazioni, nome: &str) {
        f.global::<DiscoImp>().invoke_comando(riga(f, nome).interruttore);
    }

    fn accese(f: &FinestraImpostazioni) -> Vec<String> {
        righe(f).iter().filter(|r| r.acceso).map(|r| r.nome.to_string()).collect()
    }

    fn in_ogni_ordine(resto: &[&'static str]) -> Vec<Vec<&'static str>> {
        if resto.is_empty() {
            return vec![Vec::new()];
        }
        let mut tutti = Vec::new();
        for (n, primo) in resto.iter().enumerate() {
            let altri: Vec<_> = resto.iter().enumerate().filter(|(k, _)| *k != n).map(|(_, a)| *a).collect();
            tutti.extend(in_ogni_ordine(&altri).into_iter().map(|mut v| {
                v.insert(0, primo);
                v
            }));
        }
        tutti
    }

    /// Le righe non si scambiano mai di posto, e si guardano proprio quelle accese.
    #[test]
    fn spente_e_riaccese_in_ogni_ordine() {
        let s = cinque();
        let f = aperte(&s);
        for spente in in_ogni_ordine(&CINQUE) {
            let al_contrario: Vec<_> = spente.iter().rev().copied().collect();
            for riaccese in [spente.clone(), al_contrario, CINQUE.to_vec()] {
                for (n, nome) in spente.iter().chain(&riaccese).enumerate() {
                    commuta(&f, nome);
                    let dove = format!("spente {spente:?}, riaccese {riaccese:?}, clic {n}");
                    assert_eq!(nomi(&f), CINQUE, "{dove}");
                    assert_eq!(riga(&f, nome).acceso, n >= CINQUE.len(), "{dove}");
                    let guarda: Vec<String> = s.p.disco.impostazioni.borrow().guarda().iter().map(|p| nome_a_schermo(p)).collect();
                    assert_eq!(guarda, accese(&f), "{dove}");
                }
            }
        }
    }

    /// Le due sequenze della revisione, col puntatore, fino a ciò che si salva.
    #[test]
    fn tre_spente_dall_alto() {
        for (clic, restano) in [(&["Download", "Desktop", "Documenti"][..], &["Immagini", "Video"][..]), (&["Documenti", "Download", "Desktop", "Immagini", "Documenti"], &["Documenti", "Video"])] {
            let s = cinque();
            let f = aperte(&s);
            let posti: Vec<_> = CINQUE.iter().map(|n| centro_di(&f, n)).collect();
            for nome in clic {
                clic_in(&f, posti[CINQUE.iter().position(|n| n == nome).unwrap()]);
                assert_eq!(nomi(&f), CINQUE, "dopo {nome}");
            }
            assert_eq!(accese(&f), restano);
            let _m = s.finti.nuovo();
            conferma_con(&f, "Comincia");
            arriva(&s);
            let attese: Vec<String> = restano.iter().map(|n| s.b.percorso(n)).collect();
            assert_eq!(salvata(&s).guarda, attese);
        }
    }

    /// Spenta e riaccesa, una cartella che non si legge continua a dirlo; anche se è diventata così mentre era spenta.
    #[test]
    fn riaccesa_tiene_il_suo_avviso() {
        for prima_spenta in [false, true] {
            let mut b = Banco::nuovo();
            for nome in ["Download", "Desktop"] {
                let p = b.cartella(&format!("utente/{nome}")).into();
                b.note.insert(nome, p);
            }
            let s = prova_su(b, DA_IMPOSTARE);
            s.p.avvia_disco();
            let f = aperte(&s);
            if prima_spenta {
                premi(&f, "Download");
            }
            premi(&f, "Altre impostazioni");
            premi(&f, "Cartelle escluse");
            premi(&f, "Aggiungi una cartella…");
            sceglie(&s, Some(&s.b.percorso("utente/Download")));
            arriva(&s);
            premi(&f, "Indietro");
            premi(&f, "Indietro");
            if !prima_spenta {
                premi(&f, "Download");
            }
            premi(&f, "Download");
            let r = righe(&f)[0].clone();
            assert_eq!((r.nome.as_str(), r.acceso, r.avviso.as_str()), ("Download", true, "Non si legge: è dentro «Download»."), "spenta prima: {prima_spenta}");
        }
    }

    /// Un `disco.json` che c'è già ma non si può usare, e nessuno che abbia mai premuto «Comincia» su questo PC.
    fn da_riprendere(rovina: impl FnOnce(&Path)) -> (Scena, Vec<u8>) {
        let mut b = Banco::nuovo();
        let p = b.cartella("Download").into();
        b.note.insert("Download", p);
        letta(&b, |c| c.escluse = vec![b.cartella("privata")]);
        let file = b.dati().join("disco.json");
        let buono = std::fs::read(&file).unwrap();
        rovina(&file);
        let s = prova_su(b, DA_IMPOSTARE);
        s.p.avvia_disco();
        (s, buono)
    }

    /// Niente è partito, e niente può partire da solo: nemmeno un altro giorno, né riaprendo isola.
    #[track_caller]
    fn niente_parte(s: &Scena, quando: &str) {
        for riaperta in [false, true] {
            if riaperta {
                s.p.disco_modulo(false);
                s.p.disco_modulo(true);
            }
            s.fino_a_vuoto();
            for _ in 0..3 {
                s.passano(GIORNO);
                s.passa();
                s.fino_a_vuoto();
            }
            assert_eq!(s.argomenti(), 0, "{quando}: è partito un processo");
            assert!(!s.p.casa.con_config(|c| c.disco_configurato), "{quando}: risulta impostato senza «Comincia»");
            assert!(s.p.disco.dentro.borrow().officina.is_none(), "{quando}");
        }
    }

    /// Nota 6: solo «Comincia» dice che Disco è impostato. Il file rotto torna a posto da solo: nessun processo parte.
    #[test]
    fn file_rimesso_a_posto_aspetta_comincia() {
        for rovinato in ["{ rotto", "sparito", "ridotto"] {
            let (s, buono) = da_riprendere(|file| match rovinato {
                "sparito" => std::fs::remove_file(file).unwrap(),
                "ridotto" => {
                    let mut c: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
                    c["escluse"] = serde_json::json!([]);
                    std::fs::write(file, c.to_string()).unwrap();
                }
                testo => std::fs::write(file, testo).unwrap(),
            });
            let f = aperte(&s);
            let g = f.global::<DiscoImp>();
            assert_eq!(righe(&f).len(), 0, "{rovinato}");
            g.invoke_comando(g.get_segno_primario());
            s.fino_a_vuoto();
            niente_parte(&s, rovinato);
            std::fs::write(s.b.dati().join("disco.json"), &buono).unwrap();
            niente_parte(&s, &format!("{rovinato}, rimesso a posto"));
            s.p.finestra_chiusa();
            drop(f);
            let f = aperte(&s);
            assert_eq!((titolo(&f).as_str(), nomi(&f)), ("Quali cartelle posso guardare?", vec!["prima".to_owned(), "seconda".into(), "privata".into()]), "{rovinato}");
            assert_eq!(byte(&s).unwrap(), buono, "{rovinato}");
            niente_parte(&s, &format!("{rovinato}, riaperto"));
        }
    }

    fn rotto(file: &Path) {
        std::fs::write(file, "{ rotto").unwrap();
    }

    /// Quanti file nella cartella dei dati contengono questo testo.
    fn copie_con(s: &Scena, testo: &str) -> usize {
        std::fs::read_dir(s.b.dati()).unwrap().filter(|f| std::fs::read_to_string(f.as_ref().unwrap().path()).is_ok_and(|t| t.contains(testo))).count()
    }

    /// Da un `disco.json` rotto si esce da qui: si riprendono le cartelle di prima o si ricomincia, le si vede, e scrive solo «Comincia».
    #[test]
    fn uscire_da_un_file_rotto() {
        for (bottone, frase, righe, guarda, escluse) in [
            ("Riprendi quelle di prima", "Sono le cartelle di prima.", &["prima", "seconda", "privata"][..], &["prima", "seconda"][..], &["privata"][..]),
            ("Ricomincia da capo", "Riparto da queste. Quando premi «Comincia» tengo una copia di quelle di prima.", &["Download"], &["Download"], &[]),
        ] {
            let (s, _) = da_riprendere(rotto);
            let f = aperte(&s);
            assert_eq!(etichetta_col_fuoco(&f), "", "{bottone}");
            // Il pulsante bianco, come ovunque, con Narrator vuole due azioni.
            if f.global::<DiscoImp>().get_primario() == bottone {
                conferma_con(&f, bottone);
            } else {
                premi(&f, bottone);
            }
            arriva(&s);
            assert_eq!((titolo(&f).as_str(), dice(&f).as_str()), ("Quali cartelle posso guardare?", frase));
            assert_eq!((nomi(&f), etichetta_col_fuoco(&f).as_str()), (righe.iter().map(|r| r.to_string()).collect(), "Aggiungi una cartella…"));
            // Una rilettura non la butta, e fin qui niente è scritto né letto.
            s.p.disco_modulo(true);
            arriva(&s);
            assert_eq!((titolo(&f).as_str(), nomi(&f).len()), ("Quali cartelle posso guardare?", righe.len()), "{bottone}");
            assert_eq!((byte(&s).unwrap().as_slice(), s.p.casa.con_config(|c| c.disco_configurato), s.argomenti()), (&b"{ rotto"[..], false, 0), "{bottone}");
            let _m = s.finti.nuovo();
            conferma_con(&f, "Comincia");
            arriva(&s);
            assert_eq!(dice(&f), "Fatto: comincio a guardare.", "{bottone}");
            let c = salvata(&s);
            let percorsi = |n: &[&str]| n.iter().map(|n| s.b.percorso(n)).collect::<Vec<_>>();
            assert_eq!((c.guarda, c.escluse), (percorsi(guarda), percorsi(escluse)), "{bottone}");
            assert!(s.p.casa.con_config(|c| c.disco_configurato) && copie_con(&s, "{ rotto") == 1, "{bottone}: ciò che c'era resta in una copia");
        }
    }

    /// Il file torna a posto mentre si guarda la ripresa: «Comincia» non ci scrive sopra, e si vede che cosa c'è adesso.
    #[test]
    fn rimesso_a_posto_prima_di_comincia() {
        let (s, buono) = da_riprendere(rotto);
        let f = aperte(&s);
        premi(&f, "Ricomincia da capo");
        arriva(&s);
        std::fs::write(s.b.dati().join("disco.json"), &buono).unwrap();
        conferma_con(&f, "Comincia");
        arriva(&s);
        assert_eq!(dice(&f), "Intanto le impostazioni sono cambiate: guarda come sono adesso, e riprova.");
        assert_eq!((nomi(&f), byte(&s).unwrap()), (vec!["prima".to_owned(), "seconda".into(), "privata".into()], buono));
        assert!(!s.p.casa.con_config(|c| c.disco_configurato));
        // Lo stesso al clic: ciò che c'è adesso, non ciò che c'era.
        let (s, buono) = da_riprendere(rotto);
        let f = aperte(&s);
        std::fs::write(s.b.dati().join("disco.json"), &buono).unwrap();
        premi(&f, "Ricomincia da capo");
        arriva(&s);
        assert_eq!(nomi(&f), ["prima", "seconda", "privata"]);
    }

    const SCEGLI_DI_NUOVO: &str = "Intanto le impostazioni sono cambiate: scegli da dove ripartire. Ciò che avevi scelto qui va rifatto.";

    /// Chi preme «Comincia» o una delle due scelte: il pulsante bianco con Narrator vuole due azioni.
    #[track_caller]
    fn sceglie_da_dove(s: &Scena, f: &FinestraImpostazioni, bottone: &str) {
        if f.global::<DiscoImp>().get_primario() == bottone {
            conferma_con(f, bottone);
        } else {
            premi(f, bottone);
        }
        arriva(s);
    }

    /// N1: il file è cambiato ma non si può ancora usare. Si torna alla scelta, dicendo perché e che cosa va rifatto.
    #[test]
    fn cambiato_e_ancora_da_riprendere_lo_dice() {
        let (s, _) = da_riprendere(rotto);
        let f = aperte(&s);
        assert_eq!(dice(&f), "", "la prima volta non c'è niente da rifare");
        sceglie_da_dove(&s, &f, "Ricomincia da capo");
        premi(&f, "Aggiungi una cartella…");
        sceglie(&s, Some(&s.b.cartella("nuova")));
        arriva(&s);
        assert_eq!(nomi(&f), ["Download", "nuova"]);
        let file = s.b.dati().join("disco.json");
        std::fs::write(&file, "{ un altro").unwrap();
        sceglie_da_dove(&s, &f, "Comincia");
        let g = f.global::<DiscoImp>();
        assert_eq!((g.get_primario().as_str(), dice(&f).as_str(), g.get_esito_errore()), ("Riprendi quelle di prima", SCEGLI_DI_NUOVO, true));
        assert_eq!(byte(&s).unwrap(), b"{ un altro");
        // Riaprendo lo dice ancora: è ancora vero.
        g.invoke_aperta(false, false);
        g.invoke_aperta(true, false);
        arriva(&s);
        assert_eq!(dice(&f), SCEGLI_DI_NUOVO);
        // Tornato com'era, la bozza vale di nuovo, con ciò che la persona aveva aggiunto.
        rotto(&file);
        s.p.disco_modulo(true);
        arriva(&s);
        assert_eq!((nomi(&f), dice(&f).as_str()), (vec!["Download".to_owned(), "nuova".into()], ""));
        // Scelta un'altra strada, la frase non vale più.
        std::fs::write(&file, "{ un altro").unwrap();
        sceglie_da_dove(&s, &f, "Comincia");
        sceglie_da_dove(&s, &f, "Riprendi quelle di prima");
        assert_eq!((nomi(&f), dice(&f).as_str()), (vec!["prima".to_owned(), "seconda".into(), "privata".into()], "Sono le cartelle di prima."));
        niente_parte(&s, "mai cominciato");
    }

    /// N2: `disco.json` è scritto e la confermata no. Lo si dice, la bozza resta, e riprovando si finisce.
    #[test]
    fn salvata_a_meta_e_riprovata() {
        for (caso, bottone) in [("rotto", "Ricomincia da capo"), ("rotto", "Riprendi quelle di prima"), ("mai", "")] {
            let quale = format!("{caso}, {bottone}");
            let s = if caso == "mai" { da_cominciare() } else { da_riprendere(rotto).0 };
            let f = aperte(&s);
            if !bottone.is_empty() {
                sceglie_da_dove(&s, &f, bottone);
            }
            let (mie, prima) = (nomi(&f), byte(&s));
            let intralcio = s.b.dati().join("disco-confermata.json.tmp");
            std::fs::create_dir(&intralcio).unwrap();
            sceglie_da_dove(&s, &f, "Comincia");
            assert_ne!(byte(&s), prima, "{quale}: la prova vuole un salvataggio a metà");
            assert_eq!((dice(&f).as_str(), nomi(&f)), ("Non sono riuscito a salvare tutto: non ho cominciato niente. Riprova.", mie.clone()), "{quale}");
            assert!(!s.p.casa.con_config(|c| c.disco_configurato) && s.argomenti() == 0, "{quale}");
            // Una rilettura, o la finestra chiusa e riaperta, non la buttano.
            s.p.disco_modulo(true);
            arriva(&s);
            assert_eq!(nomi(&f), mie, "{quale}");
            f.global::<DiscoImp>().invoke_aperta(false, false);
            f.global::<DiscoImp>().invoke_aperta(true, false);
            arriva(&s);
            assert_eq!(nomi(&f), mie, "{quale}");
            // Non riesce di nuovo, e poi sì.
            sceglie_da_dove(&s, &f, "Comincia");
            assert_eq!(dice(&f), "Non sono riuscito a salvare tutto: non ho cominciato niente. Riprova.", "{quale}");
            std::fs::remove_dir(&intralcio).unwrap();
            let _m = s.finti.nuovo();
            sceglie_da_dove(&s, &f, "Comincia");
            assert_eq!(dice(&f), "Fatto: comincio a guardare.", "{quale}");
            assert!(s.p.casa.con_config(|c| c.disco_configurato), "{quale}");
            let _ = salvata(&s);
            let copie = std::fs::read_dir(s.b.dati()).unwrap().filter(|v| v.as_ref().unwrap().file_name().to_string_lossy().starts_with("disco.json.")).count();
            assert_eq!(copie, usize::from(caso == "rotto"), "{quale}: una copia di ciò che c'era, e nessuna di ciò che ho scritto io");
        }
    }

    /// m1: con `disco.json` salvato e la confermata no, rileggere non la scrive al posto di «Comincia». Dopo «Comincia» invece
    /// un'esclusa aggiunta da fuori ci entra appena si rilegge (R29).
    #[test]
    fn la_confermata_aspetta_comincia() {
        let (s, _) = da_riprendere(rotto);
        let f = aperte(&s);
        sceglie_da_dove(&s, &f, "Riprendi quelle di prima");
        // Un'esclusa in più: `disco.json` si legge, e la confermata resta indietro.
        premi(&f, "Altre impostazioni");
        premi(&f, "Cartelle escluse");
        premi(&f, "Aggiungi una cartella…");
        sceglie(&s, Some(&s.b.cartella("nuova")));
        arriva(&s);
        premi(&f, "Indietro");
        premi(&f, "Indietro");
        let confermata = || std::fs::read(s.b.dati().join("disco-confermata.json")).unwrap();
        let prima = confermata();
        let intralcio = s.b.dati().join("disco-confermata.json.tmp");
        std::fs::create_dir(&intralcio).unwrap();
        sceglie_da_dove(&s, &f, "Comincia");
        assert_eq!(dice(&f), "Non sono riuscito a salvare tutto: non ho cominciato niente. Riprova.");
        std::fs::remove_dir(&intralcio).unwrap();
        // La sezione chiusa e riaperta, e una rilettura.
        f.global::<DiscoImp>().invoke_aperta(false, false);
        f.global::<DiscoImp>().invoke_aperta(true, false);
        arriva(&s);
        s.p.disco_modulo(true);
        arriva(&s);
        assert!(confermata() == prima, "scritta senza «Comincia»");

        let _m = s.finti.nuovo();
        sceglie_da_dove(&s, &f, "Comincia");
        assert_eq!(dice(&f), "Fatto: comincio a guardare.");
        assert!(confermata() != prima);
        // Col modulo spento rilegge solo la sezione.
        s.p.disco_modulo(false);
        s.fino_a_vuoto();
        f.global::<DiscoImp>().invoke_aperta(false, false);
        let mut c = salvata(&s);
        c.escluse.push(s.b.cartella("da-fuori"));
        std::fs::write(s.b.dati().join("disco.json"), serde_json::to_vec(&c).unwrap()).unwrap();
        assert!(!String::from_utf8(confermata()).unwrap().contains("da-fuori"));
        f.global::<DiscoImp>().invoke_aperta(true, false);
        arriva(&s);
        assert!(String::from_utf8(confermata()).unwrap().contains("da-fuori"), "R29");
    }

    /// N2 e N3: isola riaperta dopo un salvataggio a metà, o un file cambiato a mano. Prima di «Comincia» non c'è niente da
    /// confermare, e non si sa chi l'ha cambiato: non lo si dice.
    #[test]
    fn da_riprendere_non_accusa_nessuno() {
        let (s, _) = da_riprendere(rotto);
        let f = aperte(&s);
        sceglie_da_dove(&s, &f, "Ricomincia da capo");
        std::fs::create_dir(s.b.dati().join("disco-confermata.json.tmp")).unwrap();
        sceglie_da_dove(&s, &f, "Comincia");
        // Isola riaperta: la bozza stava solo in memoria.
        *s.p.disco.impostazioni.borrow_mut() = Default::default();
        f.global::<DiscoImp>().invoke_aperta(true, false);
        arriva(&s);
        let g = f.global::<DiscoImp>();
        let detto = g.get_vuoto();
        assert!(!detto.contains("da isola") && !detto.contains("conferm"), "{detto}");
        assert_eq!(detto, "Le impostazioni di Disco sono cambiate. Scegli da dove ripartire: ti faccio vedere le cartelle, e comincio solo quando premi «Comincia».");
        assert_eq!((g.get_primario().as_str(), g.get_secondario().as_str()), ("Riprendi quelle di prima", "Ricomincia da capo"));
    }

    /// Come un altro programma: cambia `disco.json` e lascia stare la confermata.
    fn cambiato_a_mano(file: &Path, cambia: impl FnOnce(&mut serde_json::Value)) {
        let mut c: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        cambia(&mut c);
        std::fs::write(file, c.to_string()).unwrap();
    }

    /// N3: un `disco.json` che si legge ma è cambiato a mano si sostituisce solo dopo averne tenuto una copia, uguale.
    #[test]
    fn cambiato_a_mano_resta_in_una_copia() {
        for bottone in ["Riprendi quelle di prima", "Ricomincia da capo"] {
            let (s, _) = da_riprendere(|file| cambiato_a_mano(file, |c| c["escluse"] = serde_json::json!([])));
            let a_mano = byte(&s).unwrap();
            let f = aperte(&s);
            let detto = f.global::<DiscoImp>().get_vuoto();
            assert!(!detto.contains("conferm") && detto.contains("«privata» non è più fra quelle escluse"), "{detto}");
            sceglie_da_dove(&s, &f, bottone);
            assert_eq!(byte(&s).unwrap(), a_mano, "{bottone}: fin qui non si scrive");
            let _m = s.finti.nuovo();
            sceglie_da_dove(&s, &f, "Comincia");
            assert_eq!(dice(&f), "Fatto: comincio a guardare.", "{bottone}");
            let copie = std::fs::read_dir(s.b.dati()).unwrap().filter(|v| std::fs::read(v.as_ref().unwrap().path()).is_ok_and(|b| b == a_mano)).count();
            assert_eq!(copie, 1, "{bottone}");
        }
    }

    /// N4: scelta una strada si può tornare a scegliere l'altra. Non si scrive niente, e la bozza si butta.
    #[test]
    fn indietro_fino_alla_scelta() {
        for (una, altra) in [("Riprendi quelle di prima", "Ricomincia da capo"), ("Ricomincia da capo", "Riprendi quelle di prima")] {
            let (s, _) = da_riprendere(rotto);
            let f = aperte(&s);
            sceglie_da_dove(&s, &f, una);
            assert_eq!(f.global::<DiscoImp>().get_indietro(), "‹ Indietro");
            premi(&f, "Aggiungi una cartella…");
            sceglie(&s, Some(&s.b.cartella("nuova")));
            arriva(&s);
            premi(&f, "Altre impostazioni");
            premi(&f, "Indietro");
            assert!(nomi(&f).contains(&"nuova".to_owned()), "dalle altre impostazioni si torna qui, non alla scelta");
            premi(&f, "Indietro");
            arriva(&s);
            let g = f.global::<DiscoImp>();
            assert_eq!((g.get_primario().as_str(), g.get_secondario().as_str(), dice(&f).as_str()), ("Riprendi quelle di prima", "Ricomincia da capo", ""));
            assert_eq!(etichetta_col_fuoco(&f), una, "il fuoco torna su ciò che si era scelto");
            assert_eq!(byte(&s).unwrap(), b"{ rotto");
            sceglie_da_dove(&s, &f, altra);
            assert!(!nomi(&f).contains(&"nuova".to_owned()), "{una}: la bozza si è buttata");
            assert_eq!(nomi(&f).contains(&"Download".to_owned()), altra == "Ricomincia da capo");
            niente_parte(&s, una);
        }
        // Dove non c'è stata una scelta non c'è dove tornare.
        let s = da_cominciare();
        let f = aperte(&s);
        assert_eq!(f.global::<DiscoImp>().get_segno_indietro(), "");
        let (s, _) = da_riprendere(|file| std::fs::remove_file(file.with_file_name("disco-confermata.json")).unwrap());
        let f = aperte(&s);
        assert_eq!((titolo(&f).as_str(), f.global::<DiscoImp>().get_segno_indietro().as_str()), ("Quali cartelle posso guardare?", ""));
    }
    /// Senza quelle di prima si può solo ricominciare, o riprovare; di una versione più nuova non si tocca niente; e mai confermate
    /// si vedono subito, perché le conferma «Comincia».
    #[test]
    fn che_cosa_si_puo_fare_prima_di_cominciare() {
        let (s, _) = da_riprendere(|file| {
            rotto(file);
            std::fs::remove_file(file.with_file_name("disco-confermata.json")).unwrap();
        });
        let f = aperte(&s);
        let g = f.global::<DiscoImp>();
        assert_eq!((g.get_primario().as_str(), g.get_secondario().as_str()), ("Ricomincia da capo", "Riprova"));

        let (s, _) = da_riprendere(|file| std::fs::write(file, r#"{"versione":99}"#).unwrap());
        let f = aperte(&s);
        let g = f.global::<DiscoImp>();
        assert!(g.get_vuoto().contains("Aggiorna isola") && g.get_segno_primario().is_empty(), "{}", g.get_vuoto());

        let (s, buono) = da_riprendere(|file| std::fs::remove_file(file.with_file_name("disco-confermata.json")).unwrap());
        let f = aperte(&s);
        assert_eq!(nomi(&f), ["prima", "seconda", "privata"]);
        let _m = s.finti.nuovo();
        conferma_con(&f, "Comincia");
        arriva(&s);
        assert_eq!(salvata(&s).escluse, [s.b.percorso("privata")]);
        assert_eq!(serde_json::from_slice::<ConfigDisco>(&buono).unwrap().guarda, salvata(&s).guarda);
    }

    /// A destra di ogni voce che è un elenco c'è quante sono; Narrator lo dice.
    #[test]
    fn quante_sono() {
        let s = con(|b, c| c.escluse = vec![b.cartella("privata")]);
        let f = aperte(&s);
        for (voce, quante) in [("Cartelle da guardare", 2), ("Cartelle escluse", 1), ("Cartelle nel cloud", 0), ("Destinazioni", 0), ("Categorie", salvata(&s).categorie.len())] {
            let detto = trova(&f, voce).unwrap().accessible_description().unwrap();
            assert!(detto.ends_with(&format!(" In elenco: {quante}.")), "{voce}: {detto}");
        }
        for voce in ["Quando lavorare", "Soglie"] {
            assert!(!trova(&f, voce).unwrap().accessible_description().unwrap().contains("In elenco"), "{voce}");
        }
    }

    /// Una destinazione ancora da provare quando la lettura riparte da capo: l'attesa finisce, e lo dice.
    #[test]
    fn prova_superata_da_una_rilettura() {
        let s = pronta();
        let f = aperte(&s);
        premi(&f, "Destinazioni");
        premi(&f, "Nuova destinazione…");
        premi(&f, "Sfoglia: scegli la cartella");
        let fermo = blocca(&s.dischi_lenti);
        sceglie(&s, Some(&s.b.cartella("archivio")));
        assert_eq!(riga(&f, "Cartella").sotto, "Guardo se ci posso scrivere…");
        s.p.disco_modulo(true);
        drop(fermo);
        arriva(&s);
        s.fino_a_vuoto();
        let r = riga(&f, "Cartella");
        assert_eq!((r.sotto.as_str(), r.avviso.as_str()), ("Nessuna", "Non ho finito di guardarla: scegli di nuovo la cartella."));
    }

    /// Una rilettura chiesta da altri mentre si salva non butta via ciò che si salva, né la frase se non riesce.
    #[test]
    fn rilettura_mentre_si_salva() {
        for scrive in [true, false] {
            let s = pronta();
            let f = aperte(&s);
            premi(&f, "Cartelle escluse");
            premi(&f, "Aggiungi una cartella…");
            let nuova = s.b.cartella("privata");
            let file = s.b.dati().join("disco.json");
            let sola_lettura = |si: bool| {
                let mut p = std::fs::metadata(&file).unwrap().permissions();
                p.set_readonly(si);
                std::fs::set_permissions(&file, p).unwrap();
            };
            sola_lettura(!scrive);
            let fermo = blocca(&s.dischi_lenti);
            sceglie(&s, Some(&nuova));
            s.p.disco_azione(carta::IMPOSTA);
            f.global::<DiscoImp>().invoke_aperta(true, true);
            drop(fermo);
            arriva(&s);
            s.fino_a_vuoto();
            sola_lettura(false);
            assert_eq!(salvata(&s).escluse.len(), usize::from(scrive));
            assert_eq!(dice(&f), if scrive { "" } else { "Non sono riuscito a salvare: le impostazioni sono rimaste com'erano." });
        }
    }

    /// Il thread dei lavori muore mentre si salva: non si aspetta per sempre, si dice che non si sa, e si va avanti.
    #[test]
    fn salvataggio_senza_risposta() {
        let s = pronta();
        let f = aperte(&s);
        premi(&f, "Soglie");
        scrive(&f, "Spazio libero, in %", "20");
        s.rotto.store(true, Ordering::SeqCst);
        conferma_con(&f, "Salva");
        std::thread::sleep(Duration::from_millis(200));
        s.rotto.store(false, Ordering::SeqCst);
        s.fino_a_vuoto();
        tempo(20);
        assert!(!f.global::<DiscoImp>().get_occupato(), "aspetta ancora");
        assert_eq!(dice(&f), "Non so se ho salvato: guarda come sono adesso.");
        // Si riprova, e funziona.
        if titolo(&f) != "Soglie" {
            premi(&f, "Soglie");
        }
        scrive(&f, "Spazio libero, in %", "21");
        conferma_con(&f, "Salva");
        arriva(&s);
        assert_eq!(salvata(&s).soglie.spazio_percento, 21);
    }

    /// Le impostazioni cambiano mentre si scrive in un modulo: si chiude, ma non in silenzio.
    #[test]
    fn modulo_chiuso_lo_dice() {
        let s = pronta();
        let f = aperte(&s);
        premi(&f, "Soglie");
        scrive(&f, "Spazio libero, in %", "20");
        let mut c = salvata(&s);
        c.quando.inattivo_minuti = 7;
        salva_con(&s.b.dati(), &c, &s.b).unwrap();
        s.p.disco_imp_da_capo(true);
        arriva(&s);
        assert_eq!((titolo(&f).as_str(), dice(&f).as_str()), ("Disco", "Intanto le impostazioni sono cambiate: guarda come sono adesso, e riprova."));
    }

    /// Il selettore sta accanto al nome, sulla riga dei pulsanti; dove non ci sta scende con loro, e il nome ha tutta la riga.
    #[test]
    fn selettore_accanto_al_nome() {
        let s = pronta();
        let f = aperte(&s);
        premi(&f, "Categorie");
        for (largo, accanto) in [(760.0, true), (720.0, true), (600.0, false)] {
            f.window().set_size(slint::LogicalSize::new(largo, 520.0));
            tempo(20);
            let nome = nomi(&f)[0].clone();
            let (scelta, modifica, togli) = (centro_di(&f, &format!("Destinazione di {nome}")), centro_di(&f, &format!("Modifica {nome}")), centro_di(&f, &format!("Togli {nome}")));
            assert!((scelta.1 - modifica.1).abs() < 1.0 && scelta.0 < modifica.0 && modifica.0 < togli.0, "{largo}: {scelta:?} {modifica:?}");
            let ultimo = trova(&f, &format!("Togli {nome}")).unwrap();
            let fine = ultimo.absolute_position().x + ultimo.size().width;
            assert!(fine <= largo - 28.0 - 14.0 + 0.5, "{largo}: «Togli…» arriva a {fine}");
            let testo = ElementQuery::from_root(&f).match_descendants().match_predicate({
                let nome = nome.clone();
                move |e| e.accessible_role() == Some(AccessibleRole::Text) && e.accessible_label().is_some_and(|l| l == nome.as_str())
            }).find_all().into_iter().next().expect("il nome");
            let sopra = testo.absolute_position().y + testo.size().height < scelta.1 - 15.0;
            assert_eq!(sopra, !accanto, "{largo}");
        }
    }

    /// Le immagini del rapporto: `FOTO_IMP_DISCO=<cartella> cargo test foto_delle_impostazioni_disco -- --ignored`.
    #[test]
    #[ignore = "scrive le foto del rapporto: si lancia a mano con FOTO_IMP_DISCO"]
    fn foto_delle_impostazioni_disco() {
        let Some(cartella) = std::env::var_os("FOTO_IMP_DISCO") else { return };
        crate::test_ui::piattaforma_che_disegna();
        for (scala, suffisso) in [(1.0_f32, "100"), (1.75, "175")] {
            let misura = |f: &FinestraImpostazioni, l: f32, a: f32| {
                f.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scala });
                f.global::<crate::Tema>().set_scala(scala);
                f.window().set_size(slint::PhysicalSize::new((l * scala).round() as u32, (a * scala).round() as u32));
                // Il banco darebbe la misura fisica come se fosse logica.
                f.window().dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(l, a) });
                tempo(300);
            };
            let scatta = |f: &FinestraImpostazioni, nome: &str| {
                tempo(300);
                let foto = f.window().take_snapshot().expect("il disegno delle Impostazioni");
                let byte: Vec<u8> = foto.as_slice().iter().flat_map(|px| [px.r, px.g, px.b, px.a]).collect();
                let dove = Path::new(&cartella).join(format!("{nome}-{suffisso}.png"));
                image::save_buffer(dove, &byte, foto.width(), foto.height(), image::ExtendedColorType::Rgba8).expect("foto scritta");
            };
            // Prima accensione.
            let mut b = Banco::nuovo();
            for (nota, nome) in [("Download", "Download"), ("Desktop", "Desktop"), ("Documenti", "Documenti"), ("Immagini", "Immagini"), ("Video", "Video")] {
                let p = b.cartella(nome).into();
                b.note.insert(nota, p);
            }
            let s = prova_su(b, DA_IMPOSTARE);
            s.p.avvia_disco();
            let f = aperte(&s);
            misura(&f, 760.0, 640.0);
            scatta(&f, "inizio");
            premi(&f, "Immagini");
            scatta(&f, "inizio-una-spenta");
            for nome in ["Download", "Desktop", "Documenti"] {
                premi(&f, nome);
            }
            scatta(&f, "inizio-quattro-spente");
            for nome in ["Download", "Desktop", "Documenti"] {
                premi(&f, nome);
            }
            premi(&f, "Altre impostazioni");
            scatta(&f, "inizio-altre");
            for (nome, pagina) in [("escluse-vuote", "Cartelle escluse"), ("cloud-vuote", "Cartelle nel cloud"), ("destinazioni-vuote", "Destinazioni")] {
                premi(&f, pagina);
                scatta(&f, nome);
                premi(&f, "Indietro");
            }
            premi(&f, "Indietro");
            let sopra = s.b.base.to_string_lossy().into_owned();
            premi(&f, "Aggiungi una cartella…");
            sceglie(&s, Some(&sopra));
            arriva(&s);
            scatta(&f, "inizio-spenta-dentro");
            salva_con(&s.b.dati(), &ConfigDisco::di_serie(&s.b), &s.b).unwrap();
            s.p.disco_imp_da_capo(true);
            arriva(&s);
            scatta(&f, "inizio-da-rifare");

            // Un `disco.json` rotto prima di «Comincia».
            let (s, _) = da_riprendere(rotto);
            let f = aperte(&s);
            misura(&f, 760.0, 640.0);
            scatta(&f, "riprendere");
            conferma_con(&f, "Riprendi quelle di prima");
            arriva(&s);
            scatta(&f, "riprendere-di-prima");
            premi(&f, "Indietro");
            arriva(&s);
            sceglie_da_dove(&s, &f, "Ricomincia da capo");
            scatta(&f, "riprendere-da-capo");
            let intralcio = s.b.dati().join("disco-confermata.json.tmp");
            std::fs::create_dir(&intralcio).unwrap();
            sceglie_da_dove(&s, &f, "Comincia");
            scatta(&f, "salvata-a-meta");
            std::fs::remove_dir(&intralcio).unwrap();
            rotto(&s.b.dati().join("disco.json"));
            sceglie_da_dove(&s, &f, "Comincia");
            scatta(&f, "riprendere-di-nuovo");
            let (s, _) = da_riprendere(|file| cambiato_a_mano(file, |c| c["escluse"] = serde_json::json!([])));
            let f = aperte(&s);
            misura(&f, 760.0, 640.0);
            scatta(&f, "riprendere-cambiato-a-mano");
            let (s, _) = da_riprendere(|file| std::fs::write(file, r#"{"versione":99}"#).unwrap());
            let f = aperte(&s);
            misura(&f, 760.0, 640.0);
            scatta(&f, "riprendere-piu-nuova");

            // Configurato.
            let s = con(|b, c| {
                c.guarda = ["Download", "Desktop", "Documenti", "Privato/Foto"].map(|n| b.cartella(n)).into();
                c.escluse = ["Privato", "Lavoro/Contabilità riservata"].map(|n| b.cartella(n)).into();
                c.cloud = vec![b.cartella("Google Drive")];
                let d = |id: &str, nome: &str, p: String| Destinazione { id: id.into(), nome: nome.into(), volume: b.volume(Path::new(&p)).unwrap(), percorso: p, extra: Default::default() };
                let sparita = b.percorso("Vecchio archivio");
                c.destinazioni = vec![d("a", "Archivio", b.cartella("Archivio")), Destinazione { percorso: sparita, ..d("v", "Vecchio archivio", b.cartella("Archivio")) }];
                c.categorie[0].destinazione = Some("a".into());
                c.categorie[0].sotto = "Fatture".into();
            });
            let f = aperte(&s);
            misura(&f, 760.0, 640.0);
            scatta(&f, "principale");
            misura(&f, 600.0, 510.0);
            scatta(&f, "principale-minima");
            misura(&f, 760.0, 640.0);
            misura(&f, 600.0, 510.0);
            premi(&f, "Cartelle da guardare");
            scatta(&f, "guarda-minima");
            premi(&f, "Indietro");
            misura(&f, 760.0, 640.0);
            for (nome, pagina, togli) in [
                ("guarda", "Cartelle da guardare", "Togli Documenti"),
                ("escluse", "Cartelle escluse", "Togli Privato"),
                ("cloud", "Cartelle nel cloud", "Togli Google Drive"),
                ("destinazioni", "Destinazioni", "Togli Archivio"),
            ] {
                premi(&f, pagina);
                scatta(&f, nome);
                premi(&f, togli);
                tasto(&f, Key::Tab);
                tasto(&f, Key::Backtab);
                scatta(&f, &format!("{nome}-togli"));
                premi(&f, "Annulla");
                premi(&f, "Indietro");
            }
            premi(&f, "Categorie");
            scatta(&f, "categorie");
            misura(&f, 600.0, 510.0);
            scatta(&f, "categorie-minima");
            misura(&f, 720.0, 520.0);
            scatta(&f, "categorie-di-serie");
            misura(&f, 760.0, 640.0);
            premi(&f, "Togli Documenti");
            scatta(&f, "categorie-togli");
            premi(&f, "Annulla");
            premi(&f, "Modifica Documenti");
            scatta(&f, "categoria-modifica");
            premi(&f, "Annulla");
            premi(&f, "Nuova categoria…");
            scatta(&f, "categoria-nuova");
            conferma_con(&f, "Aggiungi");
            scatta(&f, "categoria-errori");
            premi(&f, "Annulla");
            premi(&f, "Indietro");
            premi(&f, "Destinazioni");
            premi(&f, "Nuova destinazione…");
            scatta(&f, "destinazione-nuova");
            for (nome, dove) in [("destinazione-rifiutata", r"R:\Archivio".to_owned()), ("destinazione-provata", s.b.cartella("Nuovo archivio"))] {
                premi(&f, "Sfoglia: scegli la cartella");
                sceglie(&s, Some(&dove));
                scatta(&f, &format!("{nome}-prova"));
                arriva(&s);
                scatta(&f, nome);
            }
            premi(&f, "Annulla");
            premi(&f, "Indietro");
            premi(&f, "Quando lavorare");
            scatta(&f, "quando");
            premi(&f, "Annulla");
            premi(&f, "Soglie");
            scrive(&f, "Spazio libero, in %", "500");
            conferma_con(&f, "Salva");
            scatta(&f, "soglie-errore");
            premi(&f, "Annulla");
            premi(&f, "Cartelle da guardare");
            premi(&f, "Aggiungi una cartella…");
            let nuova = s.b.cartella("sistema-finto/x");
            sceglie(&s, Some(&nuova));
            arriva(&s);
            scatta(&f, "guarda-rifiutata");
            std::fs::write(s.b.dati().join("disco.json"), "{ rotto").unwrap();
            s.p.disco_imp_da_capo(true);
            arriva(&s);
            scatta(&f, "ferma");
            s.senza_dati.store(true, Ordering::SeqCst);
            s.p.disco_modulo(false);
            s.p.disco_modulo(true);
            f.global::<DiscoImp>().invoke_aperta(true, false);
            s.fino_a_vuoto();
            scatta(&f, "senza-dati");
        }
    }
}
