//! Misure e preparazioni che si lanciano a mano, in rilascio e senza compilazioni in corso. Non provano niente: scrivono numeri.

#[cfg(test)]
mod test {
    use std::path::Path;
    use std::time::Instant;

    use disco_protocollo::azioni::Prova;
    use disco_protocollo::{evento_da_riga, riga_da_evento, Esito, Evento, Gruppo, Nuvola, Scaricato, VoceFile, FILE_PER_GRUPPO, GRUPPI_MASSIMI, SCARICATI_MASSIMI};

    use super::super::{pronta, sulla_pagina, tempo, GIORNO, ORA};
    use crate::agente_disco::config::{leggi_con, salva_con, valida_cartella, ConfigDisco, Elenco, Lettura};
    use crate::agente_disco::processi::NovitaGiro;
    use crate::agente_disco::proposte::{Arrivo, Genere};
    use crate::agente_disco::prove::Banco;
    use crate::agente_disco::quando::Storia;
    use crate::agente_disco::SistemaVero;

    /// La memoria privata di questo processo.
    fn privata() -> usize {
        use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: una struttura di soli numeri, grande quanto dice `cb`; la maniglia è quella di questo processo.
        unsafe {
            let mut m: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            m.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            assert_ne!(K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.cb), 0);
            m.PagefileUsage
        }
    }

    /// Percorsi di circa 120 caratteri, come quelli veri un po' lunghi.
    fn file(n: usize, impronta: Option<String>) -> VoceFile {
        let percorso = format!(r"C:\inventata\Documenti di lavoro inventati\Cartella numero {:03}\{n:06} un documento inventato per la misura firmato.pdf", n / 1000);
        VoceFile { percorso, byte: 5_000_000 + n as u64, modificato: ORA - 30 * GIORNO, nuvola: Nuvola::No, impronta }
    }

    /// `gruppi` di doppioni e altrettanti di versioni, pieni, e tutti gli scaricati.
    fn esito(gruppi: usize) -> Esito {
        let gruppo = |g: usize, da: usize, uguali: bool| Gruppo {
            file: (0..FILE_PER_GRUPPO).map(|i| VoceFile { byte: 5_000_000, ..file(da + g * FILE_PER_GRUPPO + i, uguali.then(|| format!("{g:064x}"))) }).collect(),
            byte_recuperabili: 0,
        };
        let scaricato = |n| Scaricato { file: file(900_000 + n, None), sito: Some("scaricamenti.inventati.example".into()), installer: None };
        Esito {
            completo: true,
            doppioni: (0..gruppi).map(|g| gruppo(g, 0, true)).collect(),
            versioni: (0..gruppi).map(|g| gruppo(g, 400_000, false)).collect(),
            scaricati: (0..SCARICATI_MASSIMI).map(scaricato).collect(),
            ..Default::default()
        }
    }

    /// Quanto occupa l'ultimo esito, che isola tiene finché resta aperta: letto da una riga, come arriva dal motore.
    #[test]
    #[ignore = "si lancia a mano, in rilascio"]
    fn memoria_dell_esito() {
        for (nome, gruppi) in [("piccolo", 20), ("il più grande possibile", GRUPPI_MASSIMI)] {
            let riga = riga_da_evento(&Evento::Esito(esito(gruppi)));
            let prima = privata();
            let tenuti: Vec<Evento> = (0..5).map(|_| evento_da_riga(&riga).unwrap()).collect();
            let uno = (privata() - prima) as f64 / tenuti.len() as f64 / 1024.0 / 1024.0;
            println!("{nome}: {gruppi} gruppi di doppioni e {gruppi} di versioni da {FILE_PER_GRUPPO}, {SCARICATI_MASSIMI} scaricati; riga {:.1} MB, in memoria {uno:.1} MB", riga.len() as f64 / 1024.0 / 1024.0);
        }
    }

    /// Quanto costa riscrivere la pagina, col pannello aperto lì: calcolo, proprietà, e poi disposizione e disegno.
    #[test]
    #[ignore = "si lancia a mano, in rilascio"]
    fn ridisegno_della_pagina() {
        use slint::ComponentHandle;
        crate::test_ui::piattaforma_che_disegna();
        let s = pronta();
        s.giro(esito(10));
        let p = sulla_pagina(&s);
        for (caso, cambia, tutti) in [("niente è cambiato", false, false), ("cambia la proposta scelta", true, false), ("cambia, con tutti gli scaricati in una", true, true)] {
            if tutti {
                // La proposta più lunga che ci sia: uno spostamento di tutti gli scaricati.
                let mut d = s.p.disco.dentro.borrow_mut();
                let q = &mut d.proposte[0];
                (q.genere, q.tieni) = (Genere::Sposta, None);
                q.dove = Some(Arrivo { destinazione: "a".into(), cartella: r"C:\inventata\Archivio".into() });
                q.file = (0..SCARICATI_MASSIMI).map(|n| file(900_000 + n, None)).map(|v| Prova { percorso: v.percorso, byte: v.byte, modificato: v.modificato, impronta: None }).collect();
            }
            let quante: Vec<_> = s.p.disco.dentro.borrow().proposte.iter().map(|q| q.file.len()).collect();
            let (mut scrive, mut disegna) = (Vec::new(), Vec::new());
            for giro in 0..40 {
                if cambia {
                    let chiave = s.chiavi()[giro % 2].clone();
                    s.p.disco.sguardo.borrow_mut().riga[0] = (chiave, giro % 2);
                }
                let da = Instant::now();
                s.p.disco_mostra();
                scrive.push(da.elapsed().as_secs_f64() * 1000.0);
                let da = Instant::now();
                tempo(20);
                p.window().take_snapshot().unwrap();
                disegna.push(da.elapsed().as_secs_f64() * 1000.0);
            }
            let di = |v: &mut Vec<f64>| {
                v.sort_by(f64::total_cmp);
                format!("mediana {:.2} ms, massimo {:.2} ms", v[v.len() / 2], v[v.len() - 1])
            };
            println!("{caso}, {} proposte di {quante:?} file: scrivere {}; disporre e disegnare {}", quante.len(), di(&mut scrive), di(&mut disegna));
        }
    }

    /// Per misurare isola a riposo col modulo acceso: scrive in `MISURA_DISCO_DATI` ciò che scriverebbe isola dopo «Comincia» su
    /// `MISURA_DISCO_GUARDA` e un controllo riuscito adesso. Il sistema è quello vero: se la cartella non va bene, lo dice qui.
    #[test]
    #[ignore = "si lancia a mano, dallo script delle misure"]
    fn prepara_modulo_acceso() {
        let [dati, guarda] = ["MISURA_DISCO_DATI", "MISURA_DISCO_GUARDA"].map(|n| std::env::var(n).unwrap());
        let (dati, s) = (Path::new(&dati), SistemaVero::default());
        // Di serie quelle di un banco finto, che non ne ha: le cartelle vere non c'entrano.
        let mut c = ConfigDisco::di_serie(&Banco::nuovo());
        c.guarda = vec![valida_cartella(&guarda, Elenco::Guarda, &c, &s).unwrap()];
        salva_con(dati, &c, &s).unwrap();
        assert!(matches!(leggi_con(dati, true, &s), Lettura::Pronta(_)));
        let mut storia = Storia::default();
        let ora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        storia.segna(&NovitaGiro::Esito(Esito { completo: true, ..Default::default() }), ora);
        storia.salva(dati).unwrap();
        println!("pronto");
    }
}