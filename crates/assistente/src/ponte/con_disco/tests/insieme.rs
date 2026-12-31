//! L'agente intero: isola, il motore e le azioni, coi due processi veri, su una cartella temporanea con file inventati.
//!
//! Spostare e rimettere da una cartella normale non chiamano mai la shell né il Cestino (`disco_azioni::azioni`): quella parte
//! gira ovunque. Ciò che passa dal Cestino gira solo su GitHub Actions, come `catena_vera_sposta_cestina_e_rimette`.

#[cfg(test)]
mod test {
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::super::{prova_con, Accolta, Notizia, NovitaAzioni, RispostaDisco, Scena, ACCESO};
    use crate::agente_disco::config::{ConfigDisco, Destinazione};
    use crate::agente_disco::processi::prove::{esempio, letta, senza_onedrive};
    use crate::agente_disco::processi::{comando, Avviatore, Figlio};
    use crate::agente_disco::proposte::Genere;
    use crate::agente_disco::prove::Banco;
    use crate::agente_disco::registro::{Azione, StatoAzione};

    /// I due programmi d'esempio al posto di isola stessa: il codice è quello, il perimetro è solo la cartella della prova.
    struct Veri(PathBuf);

    impl Avviatore for Veri {
        fn avvia(&self, argomento: &str) -> std::io::Result<Box<dyn Figlio>> {
            Ok(Box::new(match argomento {
                "--motore-disco" => senza_onedrive(&mut comando(&esempio("motore"), "--prova")),
                "--azioni-disco" => senza_onedrive(comando(&esempio("azioni"), "--prova").arg(&self.0)),
                altro => panic!("un processo mai visto: {altro}"),
            }?))
        }
    }

    /// Ogni file sotto `base`, dati di isola esclusi: contenuto e data.
    fn contenuti(base: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
        let (mut tutti, mut da_vedere) = (BTreeMap::new(), vec![base.to_path_buf()]);
        while let Some(c) = da_vedere.pop() {
            for voce in std::fs::read_dir(c).unwrap() {
                let p = voce.unwrap().path();
                if p == base.join("dati") {
                    continue;
                }
                if p.is_dir() {
                    da_vedere.push(p);
                } else {
                    let quando = std::fs::metadata(&p).unwrap().modified().unwrap();
                    tutti.insert(p.clone(), (std::fs::read(&p).unwrap(), quando));
                }
            }
        }
        tutti
    }

    /// Un controllo fatto dal motore vero, su due documenti scaricati, due copie dello stesso file e due versioni di un testo.
    fn controllata() -> Scena {
        let mut b = Banco::nuovo();
        for (nota, nome) in [("Download", "scaricati"), ("Desktop", "scrivania")] {
            let p = b.cartella(nome).into();
            b.note.insert(nota, p);
        }
        b.cartella("lavoro");
        let archivio = b.cartella("archivio");
        for (nome, dentro) in [
            ("scaricati/bolletta inventata.pdf", "una bolletta".repeat(200)),
            ("scaricati/ricevuta inventata.pdf", "una ricevuta".repeat(300)),
            ("lavoro/foto.bin", "la stessa foto".repeat(4000)),
            ("scrivania/foto.bin", "la stessa foto".repeat(4000)),
            ("lavoro/relazione.txt", "prima stesura".into()),
            ("lavoro/relazione v2.txt", "seconda stesura".into()),
        ] {
            let p = b.percorso(nome);
            std::fs::write(&p, dentro).unwrap();
            // Di tre giorni fa: ciò che è di oggi non si tocca.
            let quando = SystemTime::now() - Duration::from_secs(72 * 3600);
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(quando).unwrap();
        }
        letta(&b, |c: &mut ConfigDisco| {
            c.guarda = ["scaricati", "scrivania", "lavoro"].map(|n| b.percorso(n)).into();
            c.soglie.doppioni_kb = 1;
            c.destinazioni = vec![Destinazione { id: "a".into(), nome: "Archivio".into(), percorso: archivio, volume: b.volume.borrow().clone(), extra: Default::default() }];
            for k in &mut c.categorie {
                (k.destinazione, k.sotto) = (Some("a".into()), "Sistemati".into());
            }
        });
        let base = b.base.clone();
        let s = prova_con(b, ACCESO, |_| Arc::new(Veri(base)));
        // Il processo delle azioni guarda l'orologio vero.
        s.ora.store(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64, Ordering::SeqCst);
        s.p.avvia_disco();
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        s.p.disco_controlla_ora();
        s.fino(|n| matches!(n, Notizia::Proposte { nuovo: true, .. }));
        s.fino(|n| matches!(n, Notizia::Spazio { .. }));
        s
    }

    fn chiave(s: &Scena, genere: Genere) -> String {
        s.p.disco.dentro.borrow().proposte.iter().find(|p| p.genere == genere).expect("manca la proposta").chiave.clone()
    }

    /// Aspetta la fine di un ordine, e dà le azioni che il registro ne ricorda.
    fn finita(s: &Scena) -> Vec<Azione> {
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::Finita { .. })));
        s.fino(|n| matches!(n, Notizia::Azioni(_, NovitaAzioni::Elenco(Some(_)))));
        s.p.disco.dentro.borrow().registro.clone().expect("il registro")
    }

    fn quali(azioni: &[Azione]) -> Vec<(u64, String)> {
        azioni.iter().map(|a| (a.id, a.da.clone())).collect()
    }

    /// Un controllo, tre proposte, sì allo spostamento, «Rimetti a posto»: gli stessi file, negli stessi posti, uguali.
    #[test]
    fn dal_controllo_al_rimetti_a_posto() {
        let s = controllata();
        let prima = contenuti(&s.b.base);
        assert_eq!(prima.len(), 6);
        let mut generi: Vec<_> = s.p.disco.dentro.borrow().proposte.iter().map(|p| (p.genere, p.file.len())).collect();
        generi.sort();
        assert_eq!(generi, [(Genere::Doppioni, 2), (Genere::Sposta, 2), (Genere::Versioni, 2)]);

        assert_eq!(s.p.disco_risposta(&chiave(&s, Genere::Sposta), RispostaDisco::Si { tieni: None }), Accolta::Si);
        let fatte = finita(&s);
        assert!(fatte.len() == 2 && fatte.iter().all(|a| a.stato == StatoAzione::Fatta), "{fatte:?}");
        // Solo quei due, nella cartella vista; gli altri, di cui nessuno ha detto sì, sono dov'erano.
        let mut attesi = prima.clone();
        for nome in ["bolletta inventata.pdf", "ricevuta inventata.pdf"] {
            let f = attesi.remove(Path::new(&s.b.percorso(&format!("scaricati/{nome}")))).unwrap();
            attesi.insert(s.b.percorso(&format!("archivio/Sistemati/{nome}")).into(), f);
        }
        assert!(contenuti(&s.b.base) == attesi, "spostati male: {:?}", contenuti(&s.b.base).keys());

        s.p.disco_rimetti(&quali(&fatte));
        let rimesse = finita(&s);
        assert!(rimesse.len() == 2 && rimesse.iter().all(|a| a.stato == StatoAzione::Rimessa), "{rimesse:?}");
        assert!(contenuti(&s.b.base) == prima, "rimessi male: {:?}", contenuti(&s.b.base).keys());
        // La cartella nata per loro resta, vuota: isola non elimina cartelle.
        assert_eq!(std::fs::read_dir(s.b.percorso("archivio/Sistemati")).unwrap().count(), 0);
    }

    /// Lo stesso coi doppioni, che passano dal Cestino vero: due sì, e la copia tolta torna uguale.
    #[test]
    fn dal_controllo_al_cestino_e_ritorno() {
        let gira = std::env::var_os("CI").is_some();
        let che_cosa = if gira { "GIRA" } else { "SALTATO: gira solo su GitHub Actions (usa il Cestino vero)" };
        let _ = std::io::stderr().write_all(format!("\n{che_cosa}: dal_controllo_al_cestino_e_ritorno\n").as_bytes());
        if !gira {
            return;
        }
        let s = controllata();
        let prima = contenuti(&s.b.base);
        let doppioni = chiave(&s, Genere::Doppioni);
        assert_eq!(s.p.disco_risposta(&doppioni, RispostaDisco::Si { tieni: None }), Accolta::DaConfermare);
        assert!(contenuti(&s.b.base) == prima, "un sì solo non basta");
        assert_eq!(s.p.disco_conferma(&doppioni, None), Accolta::Si);
        let fatte = finita(&s);
        assert!(fatte.len() == 1 && fatte[0].stato == StatoAzione::Fatta, "{fatte:?}");
        // Resta quella che non sta sul Desktop.
        let mut attesi = prima.clone();
        attesi.remove(Path::new(&s.b.percorso("scrivania/foto.bin"))).unwrap();
        assert!(contenuti(&s.b.base) == attesi, "{:?}", contenuti(&s.b.base).keys());

        s.p.disco_rimetti(&quali(&fatte));
        let rimesse = finita(&s);
        assert!(rimesse.len() == 1 && rimesse[0].stato == StatoAzione::Rimessa, "{rimesse:?}");
        assert!(contenuti(&s.b.base) == prima, "{:?}", contenuti(&s.b.base).keys());
    }
}