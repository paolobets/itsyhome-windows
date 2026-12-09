//! La Coda come funzione pura (ridisegno F5, Task 4; spec §5.7): dalle voci «In attesa» le righe
//! che l'elenco mostra, i numeri dei filtri e il titolo di un gruppo. Nessun tempo, nessuna
//! interfaccia: le disegna `ui/impianti/elenco.slint`, le scrive `Ponte::coda_scrivi` (Task 5).
//!
//! - **Nessuna intestazione di livello** (Giro grafico, Task 11a, 2B: il livello lo dice il segno
//!   della riga); l'unica è «FATTO» sopra le voci «Claude ha finito», in fondo al loro livello. Un
//!   filtro di livello mostra solo le voci di quel livello.
//! - **Gruppi** (D3): più di 2 voci dello stesso livello con la stessa `raggruppa_come` diventano
//!   una riga, al posto della più recente; chi la apre (`aperti`) vede le sue voci subito sotto.
//!   **Un permesso non si raggruppa mai**, qualunque sia la sua `raggruppa_come`: lo controlla
//!   questo modulo, non si fida di chi crea le voci (il testo intero va letto prima di decidere).

use crate::attenzione::{self, Attese, Livello, Voce};
use std::collections::HashSet;

/// Più di così voci uguali diventano un gruppo.
pub const SOGLIA_GRUPPO: usize = 2;

/// L'unico verbo per togliere una voce che non è un permesso (giro grafico, A12): prima c'erano
/// «Ho capito» e «Archivia» per la stessa cosa. L'id del pulsante resta quello di prima
/// (`PULSANTE_HO_CAPITO`, `PULSANTE_ARCHIVIA`): cambia solo la parola che si legge.
pub const VERBO_TOGLI: &str = "Archivia";

/// Quanti caratteri al più ha il motivo nella seconda riga di una voce: più lungo non ci sta.
const MASSIMO_MOTIVO: usize = 40;

/// L'id della voce a cui va il bianco della Coda (giro grafico, A2; «un bianco per vista»): solo
/// l'azione consigliata, cioè il primo pulsante della voce più urgente, FRA LE RIGHE CHE SI VEDONO
/// (`righe`, col filtro attivo), che non è un'informazione e ne ha uno. Niente bianco se c'è un
/// permesso, in qualunque punto della Coda: «Nega» e «Consenti» restano neutri e nessun altro
/// pulsante deve chiamare più di loro (decisione del coordinatore, ruling 2).
pub fn voce_primaria<'a>(attese: &'a Attese, righe: &[RigaCoda]) -> Option<&'a str> {
    if attese.ordinate().iter().any(|v| v.permesso.is_some() || v.pulsanti.iter().any(|p| p.delicato)) {
        return None;
    }
    righe.iter().find_map(|r| match r {
        RigaCoda::Voce { id } => attese
            .voce(id)
            .filter(|v| v.livello != Livello::Informazione && !v.pulsanti.is_empty())
            .map(|v| v.id.as_str()),
        _ => None,
    })
}

/// Il titolo con cui la Coda mostra un permesso (giro grafico, A22): chi chiede e che cosa, come
/// nelle bozze («my-shop vuole eseguire un comando»); il comando sta sotto, in mono. Lo strumento
/// è quello in italiano di `claude::strumento_italiano`.
pub fn titolo_permesso(d: &attenzione::DatiPermesso) -> String {
    let cosa = match d.strumento.as_str() {
        "Comando" => "eseguire un comando",
        "Modifica" => "modificare un file",
        "Scrive" => "scrivere un file",
        "Legge" => "leggere un file",
        "Cerca" => "cercare nei file",
        "Web" => "usare il web",
        "Agente" => "avviare un agente",
        altro => return format!("{} vuole usare {altro}", d.sessione),
    };
    format!("{} vuole {cosa}", d.sessione)
}

/// Il motivo di una voce di Claude, per la seconda riga della Coda (giro grafico, A13): la prima
/// frase del dettaglio, se è breve. Un permesso non ne ha (sotto ha il comando).
pub fn motivo(v: &Voce) -> Option<String> {
    if v.permesso.is_some() || v.fonte != attenzione::Fonte::Claude {
        return None;
    }
    let frase = v.dettaglio.split(". ").next()?.trim().trim_end_matches('.');
    (!frase.is_empty() && frase.chars().count() <= MASSIMO_MOTIVO).then(|| frase.to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FiltroCoda {
    Tutte,
    Livello(Livello),
}

#[derive(Debug, Clone, PartialEq)]
pub enum RigaCoda {
    /// «FATTO» sopra le voci «Claude ha finito» (Giro grafico, Task 11a, 2B): l'unica intestazione,
    /// il livello delle altre voci lo dice il segno della riga.
    IntestazioneFatto,
    Voce { id: String },
    Gruppo { chiave: String, livello: Livello, modulo: &'static str, quante: usize, aperto: bool },
}

/// «Claude ha finito»: la voce è un fatto (nella Coda sta in fondo al suo livello, sotto «FATTO»).
fn e_fatto(v: &Voce) -> bool {
    crate::claude::voce_e_fatto(&v.id)
}

/// Le righe della Coda, nell'ordine di `Attese::ordinate` (livello, poi la più recente), con in
/// fondo a ogni livello le voci «Claude ha finito», precedute da «FATTO». Nessuna intestazione di
/// livello: lo dice il segno della riga.
pub fn righe(attese: &Attese, filtro: FiltroCoda, aperti: &HashSet<String>) -> Vec<RigaCoda> {
    let mut voci: Vec<&Voce> = attese
        .ordinate()
        .into_iter()
        .filter(|v| match filtro {
            FiltroCoda::Tutte => true,
            FiltroCoda::Livello(l) => v.livello == l,
        })
        .collect();
    // Stabile: dentro livello e fatto resta l'ordine per recenza.
    voci.sort_by_key(|v| (livello_indice(v.livello), e_fatto(v)));
    let mut righe = Vec::with_capacity(voci.len() + 1);
    let mut nei_fatti = false;
    // Gruppi già emessi: il loro posto è quello della prima voce (la più recente) che si incontra.
    let mut emessi: HashSet<(&str, usize)> = HashSet::new();
    for v in &voci {
        if e_fatto(v) != nei_fatti {
            nei_fatti = e_fatto(v);
            if nei_fatti {
                righe.push(RigaCoda::IntestazioneFatto);
            }
        }
        let Some(chiave) = chiave_di_gruppo(v) else {
            righe.push(RigaCoda::Voce { id: v.id.clone() });
            continue;
        };
        let del_gruppo: Vec<&&Voce> =
            voci.iter().filter(|x| x.livello == v.livello && chiave_di_gruppo(x) == Some(chiave)).collect();
        if del_gruppo.len() <= SOGLIA_GRUPPO {
            righe.push(RigaCoda::Voce { id: v.id.clone() });
            continue;
        }
        let aperto = aperti.contains(&chiave_apertura(chiave, v.livello));
        // Le voci di un gruppo aperto stanno tutte sotto la sua riga, nell'ordine di `ordinate`.
        if emessi.insert((chiave, livello_indice(v.livello))) {
            righe.push(RigaCoda::Gruppo {
                chiave: chiave.to_owned(),
                livello: v.livello,
                modulo: v.fonte.modulo(),
                quante: del_gruppo.len(),
                aperto,
            });
            if aperto {
                righe.extend(del_gruppo.iter().map(|x| RigaCoda::Voce { id: x.id.clone() }));
            }
        }
    }
    righe
}

/// La chiave con cui `v` si raggruppa: mai per un permesso (D3), qualunque sia `raggruppa_come`.
fn chiave_di_gruppo(v: &Voce) -> Option<&str> {
    if v.permesso.is_some() {
        return None;
    }
    v.raggruppa_come.as_deref()
}

fn livello_indice(l: Livello) -> usize {
    match l {
        Livello::Bloccante => 0,
        Livello::Attenzione => 1,
        Livello::Informazione => 2,
    }
}

/// I numeri dei filtri: Tutte, Aspetta te, Guarda presto, Quando vuoi. Contano le voci, non le
/// righe (un gruppo di 3 vale 3).
pub fn conteggi(attese: &Attese) -> [usize; 4] {
    let mut n = [0; 4];
    for v in attese.ordinate() {
        n[0] += 1;
        n[1 + livello_indice(v.livello)] += 1;
    }
    n
}

/// Come un gruppo sta dentro `aperti`: la coppia chiave + livello («casa.notifica|2»), così due
/// gruppi con la stessa chiave e livelli diversi si aprono uno alla volta. Il livello è il suo
/// indice (0 aspetta te, 1 guarda presto, 2 quando vuoi).
pub fn chiave_apertura(chiave: &str, livello: Livello) -> String {
    format!("{chiave}|{}", livello_indice(livello))
}

/// Il titolo della riga del gruppo, secondo la chiave: «Notifiche di Casa: 3 avvisi»,
/// «Dispositivi Bluetooth scarichi: 3», «Scorciatoie da sistemare: 3». Una chiave sconosciuta:
/// «<nome del modulo>: 3 avvisi».
pub fn titolo_gruppo(chiave: &str, modulo_nome: &str, quante: usize) -> String {
    match chiave {
        attenzione::RAGGRUPPA_NOTIFICA => format!("Notifiche di {modulo_nome}: {quante} avvisi"),
        attenzione::RAGGRUPPA_BT => format!("Dispositivi Bluetooth scarichi: {quante}"),
        attenzione::RAGGRUPPA_SCORCIATOIA => format!("Scorciatoie da sistemare: {quante}"),
        _ => format!("{modulo_nome}: {quante} avvisi"),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::attenzione::{self, test::voce, DatiPermesso, Fonte};
    use std::time::{Duration, Instant};

    const S: fn(u64) -> Duration = Duration::from_secs;

    fn notifica(id: &str, livello: Livello, creata: Instant) -> Voce {
        Voce {
            fonte: Fonte::Casa,
            destinazione: "casa",
            raggruppa_come: Some(attenzione::RAGGRUPPA_NOTIFICA.into()),
            ..voce(id, livello, creata)
        }
    }

    fn attese(voci: Vec<Voce>) -> Attese {
        let mut a = Attese::default();
        for v in voci {
            a.metti(v);
        }
        a
    }

    fn id(i: &str) -> RigaCoda {
        RigaCoda::Voce { id: i.into() }
    }

    fn nessuno() -> HashSet<String> {
        HashSet::new()
    }

    /// Giro grafico, Task 11a (2B): nessuna intestazione di livello, il livello lo dice il segno.
    #[test]
    fn tutte_senza_intestazioni_di_livello() {
        let t = Instant::now();
        let a = attese(vec![
            voce("info", Livello::Informazione, t),
            voce("att1", Livello::Attenzione, t + S(1)),
            voce("blocca", Livello::Bloccante, t),
            voce("att2", Livello::Attenzione, t + S(2)),
        ]);
        assert_eq!(righe(&a, FiltroCoda::Tutte, &nessuno()), vec![id("blocca"), id("att2"), id("att1"), id("info")]);
        assert!(righe(&Attese::default(), FiltroCoda::Tutte, &nessuno()).is_empty(), "nessuna voce, nessuna riga");
    }

    /// Giro grafico, Task 11a (2B): le voci «Claude ha finito» stanno in fondo al loro livello,
    /// sotto l'unica intestazione, «FATTO»; con più fatti, una sola intestazione; senza fatti nessuna.
    #[test]
    fn fatto_in_fondo_al_livello_sotto_la_sua_intestazione() {
        let t = Instant::now();
        let [_, _, fatto_a] = crate::claude::id_voci("sessione-a");
        let [_, _, fatto_b] = crate::claude::id_voci("sessione-b");
        let a = attese(vec![
            voce(&fatto_a, Livello::Attenzione, t + S(5)),
            voce("att", Livello::Attenzione, t),
            voce(&fatto_b, Livello::Attenzione, t + S(3)),
            voce("info", Livello::Informazione, t + S(9)),
        ]);
        assert_eq!(
            righe(&a, FiltroCoda::Tutte, &nessuno()),
            vec![id("att"), RigaCoda::IntestazioneFatto, id(&fatto_a), id(&fatto_b), id("info")],
            "il fatto in fondo al livello (anche se più recente), una sola intestazione"
        );
        // Col filtro del livello la stessa cosa, e un filtro senza fatti non ha intestazione.
        assert_eq!(
            righe(&a, FiltroCoda::Livello(Livello::Attenzione), &nessuno()),
            vec![id("att"), RigaCoda::IntestazioneFatto, id(&fatto_a), id(&fatto_b)]
        );
        assert_eq!(righe(&a, FiltroCoda::Livello(Livello::Informazione), &nessuno()), vec![id("info")]);
    }

    #[test]
    fn filtro_di_livello_senza_intestazioni() {
        let t = Instant::now();
        let a = attese(vec![
            voce("info", Livello::Informazione, t),
            voce("att1", Livello::Attenzione, t + S(1)),
            voce("att2", Livello::Attenzione, t + S(2)),
        ]);
        assert_eq!(righe(&a, FiltroCoda::Livello(Livello::Attenzione), &nessuno()), vec![id("att2"), id("att1")]);
        assert!(righe(&a, FiltroCoda::Livello(Livello::Bloccante), &nessuno()).is_empty());
    }

    #[test]
    fn tre_uguali_diventano_un_gruppo() {
        let t = Instant::now();
        let a = attese(vec![
            notifica("casa.notifica.a", Livello::Informazione, t),
            notifica("casa.notifica.b", Livello::Informazione, t + S(1)),
            notifica("casa.notifica.c", Livello::Informazione, t + S(2)),
            voce("altra", Livello::Informazione, t + S(1)),
        ]);
        // Il gruppo prende il posto della voce più recente; «altra» (a t+1) resta dove sarebbe.
        assert_eq!(
            righe(&a, FiltroCoda::Tutte, &nessuno()),
            vec![
                RigaCoda::Gruppo {
                    chiave: "casa.notifica".into(),
                    livello: Livello::Informazione,
                    modulo: "casa",
                    quante: 3,
                    aperto: false
                },
                id("altra"),
            ]
        );
    }

    #[test]
    fn due_uguali_restano_due() {
        let t = Instant::now();
        let a = attese(vec![
            notifica("casa.notifica.a", Livello::Informazione, t),
            notifica("casa.notifica.b", Livello::Informazione, t + S(1)),
        ]);
        assert_eq!(
            righe(&a, FiltroCoda::Livello(Livello::Informazione), &nessuno()),
            vec![id("casa.notifica.b"), id("casa.notifica.a")]
        );
    }

    #[test]
    fn il_gruppo_conta_dentro_il_filtro_e_il_livello() {
        let t = Instant::now();
        // Tre notifiche, ma di due livelli: nessun livello arriva a più di 2.
        let a = attese(vec![
            notifica("casa.notifica.a", Livello::Informazione, t),
            notifica("casa.notifica.b", Livello::Informazione, t + S(1)),
            notifica("casa.notifica.c", Livello::Attenzione, t + S(2)),
        ]);
        let tutte = righe(&a, FiltroCoda::Tutte, &nessuno());
        assert!(tutte.iter().all(|r| !matches!(r, RigaCoda::Gruppo { .. })), "{tutte:?}");
    }

    #[test]
    fn gruppo_aperto_mostra_le_voci() {
        let t = Instant::now();
        let a = attese(vec![
            notifica("casa.notifica.a", Livello::Informazione, t),
            notifica("casa.notifica.b", Livello::Informazione, t + S(1)),
            notifica("casa.notifica.c", Livello::Informazione, t + S(2)),
        ]);
        let aperti: HashSet<String> = [chiave_apertura("casa.notifica", Livello::Informazione)].into();
        assert_eq!(
            righe(&a, FiltroCoda::Tutte, &aperti),
            vec![
                RigaCoda::Gruppo {
                    chiave: "casa.notifica".into(),
                    livello: Livello::Informazione,
                    modulo: "casa",
                    quante: 3,
                    aperto: true
                },
                id("casa.notifica.c"),
                id("casa.notifica.b"),
                id("casa.notifica.a"),
            ]
        );
    }

    #[test]
    fn permesso_mai_raggruppato() {
        let t = Instant::now();
        // Tre permessi con la chiave di raggruppamento forzata (D3): restano tre voci, anche se
        // il costruttore sbaglia. Il permesso lo dice `permesso.is_some()`, non l'id né i pulsanti.
        let permesso = |i: &str, creata| Voce {
            fonte: Fonte::Claude,
            destinazione: "agenti",
            raggruppa_come: Some("forzata".into()),
            permesso: Some(DatiPermesso::default()),
            ..voce(i, Livello::Bloccante, creata)
        };
        let a = attese(vec![permesso("p1", t), permesso("p2", t + S(1)), permesso("p3", t + S(2))]);
        let aperti: HashSet<String> = [chiave_apertura("forzata", Livello::Bloccante)].into();
        for aperti in [nessuno(), aperti] {
            assert_eq!(
                righe(&a, FiltroCoda::Livello(Livello::Bloccante), &aperti),
                vec![id("p3"), id("p2"), id("p1")]
            );
        }
    }

    #[test]
    fn un_permesso_non_entra_nel_gruppo_degli_altri() {
        let t = Instant::now();
        // Tre voci con la stessa chiave, una è un permesso: restano due raggruppabili, quindi
        // nessun gruppo.
        let mut v = vec![
            notifica("n1", Livello::Bloccante, t),
            notifica("n2", Livello::Bloccante, t + S(1)),
            notifica("n3", Livello::Bloccante, t + S(2)),
        ];
        v[2].permesso = Some(DatiPermesso::default());
        let a = attese(v);
        assert_eq!(righe(&a, FiltroCoda::Livello(Livello::Bloccante), &nessuno()), vec![id("n3"), id("n2"), id("n1")]);
    }

    #[test]
    fn conteggi_per_livello() {
        let t = Instant::now();
        assert_eq!(conteggi(&Attese::default()), [0, 0, 0, 0]);
        let a = attese(vec![
            voce("b", Livello::Bloccante, t),
            voce("a1", Livello::Attenzione, t),
            voce("a2", Livello::Attenzione, t),
            notifica("casa.notifica.a", Livello::Informazione, t),
            notifica("casa.notifica.b", Livello::Informazione, t),
            notifica("casa.notifica.c", Livello::Informazione, t),
        ]);
        // Contano le voci, non le righe: un gruppo di 3 vale 3.
        assert_eq!(conteggi(&a), [6, 1, 2, 3]);
    }

    #[test]
    fn titolo_del_gruppo() {
        assert_eq!(titolo_gruppo(attenzione::RAGGRUPPA_NOTIFICA, "Casa", 3), "Notifiche di Casa: 3 avvisi");
        assert_eq!(titolo_gruppo(attenzione::RAGGRUPPA_BT, "PC", 4), "Dispositivi Bluetooth scarichi: 4");
        assert_eq!(titolo_gruppo(attenzione::RAGGRUPPA_SCORCIATOIA, "PC", 3), "Scorciatoie da sistemare: 3");
        assert_eq!(titolo_gruppo("altra.cosa", "Agenti", 5), "Agenti: 5 avvisi");
    }

    #[test]
    fn due_gruppi_con_la_stessa_chiave_si_aprono_uno_alla_volta() {
        let t = Instant::now();
        let a = attese(vec![
            notifica("a1", Livello::Attenzione, t),
            notifica("a2", Livello::Attenzione, t + S(1)),
            notifica("a3", Livello::Attenzione, t + S(2)),
            notifica("i1", Livello::Informazione, t),
            notifica("i2", Livello::Informazione, t + S(1)),
            notifica("i3", Livello::Informazione, t + S(2)),
        ]);
        let gruppo = |livello, aperto| RigaCoda::Gruppo {
            chiave: "casa.notifica".into(),
            livello,
            modulo: "casa",
            quante: 3,
            aperto,
        };
        let aperti: HashSet<String> = [chiave_apertura("casa.notifica", Livello::Informazione)].into();
        assert_eq!(
            righe(&a, FiltroCoda::Tutte, &aperti),
            vec![
                gruppo(Livello::Attenzione, false),
                gruppo(Livello::Informazione, true),
                id("i3"),
                id("i2"),
                id("i1"),
            ]
        );
    }

    #[test]
    fn gruppo_aperto_con_una_voce_estranea_in_mezzo() {
        let t = Instant::now();
        let a = attese(vec![
            notifica("n1", Livello::Informazione, t),
            voce("altra", Livello::Informazione, t + S(1)),
            notifica("n2", Livello::Informazione, t + S(2)),
            notifica("n3", Livello::Informazione, t + S(3)),
        ]);
        let aperti: HashSet<String> = [chiave_apertura("casa.notifica", Livello::Informazione)].into();
        let r = righe(&a, FiltroCoda::Livello(Livello::Informazione), &aperti);
        assert_eq!(r[1..], [id("n3"), id("n2"), id("n1"), id("altra")]);
        assert!(matches!(r[0], RigaCoda::Gruppo { aperto: true, quante: 3, .. }));
    }

    /// Giro grafico, A12: un verbo solo per togliere una voce che non è un permesso. «Ho capito» (le
    /// voci di sistema) e «Archivia» (Casa) facevano la stessa cosa con due nomi: ora tutte dicono
    /// `VERBO_TOGLI`. L'id del pulsante non cambia (lo ascoltano i gestori).
    #[test]
    fn un_verbo_solo_per_togliere() {
        use crate::attenzione::{voce_notifica, SorveglianzaBatteria, PULSANTE_ARCHIVIA, PULSANTE_HO_CAPITO};
        use crate::claude::{voce_decisione_tardiva, voce_terminale_mancante, voce_terminale_rifiutato};
        use crate::pc_stats::{LetturaBatteria, StatoBatteria};
        use crate::sistema::batterie_bt::{voce_bt, LetturaBt};
        use crate::sistema::scorciatoie::{voce_non_attiva, Scorciatoia};

        assert_eq!(VERBO_TOGLI, "Archivia");
        let t = Instant::now();
        let mut batteria = SorveglianzaBatteria::default();
        let bassa = batteria
            .osserva(&LetturaBatteria { percentuale: 15.0, stato: StatoBatteria::Scarica }, None, t)
            .expect("sotto il 20%");
        let voci = vec![
            voce_notifica("lavatrice", "Lavatrice", "Finita", t),
            bassa,
            voce_bt(&LetturaBt { impronta: "ab".into(), nome: "Cuffie".into(), percentuale: 9, connesso: true }, t),
            voce_non_attiva(Scorciatoia::Apri, true, t),
            voce_non_attiva(Scorciatoia::Ritirata, false, t),
            voce_decisione_tardiva(t),
            voce_terminale_rifiutato(t),
            voce_terminale_mancante(t),
        ];
        for v in &voci {
            assert!(v.permesso.is_none(), "{}: non è un permesso", v.id);
            assert!(v.pulsanti.iter().all(|p| p.testo != "Ho capito"), "{}: «Ho capito»", v.id);
            let toglie: Vec<_> =
                v.pulsanti.iter().filter(|p| p.id == PULSANTE_HO_CAPITO || p.id == PULSANTE_ARCHIVIA).collect();
            assert_eq!(toglie.len(), 1, "{}: un pulsante per togliere", v.id);
            assert_eq!(toglie[0].testo, VERBO_TOGLI, "{}", v.id);
        }
    }

    /// Giro grafico, A2: il bianco della Coda va solo all'azione della voce più urgente che chiede
    /// qualcosa; «Archivia» e «Apri il terminale» delle voci informative e fatte sono grigi. Con un
    /// permesso nella Coda nessun altro è bianco: «Nega» e «Consenti» restano neutri e non devono
    /// avere un concorrente (ruling 2 del coordinatore).
    #[test]
    fn un_bianco_per_vista_nella_coda() {
        use crate::attenzione::Pulsante;
        let t = Instant::now();
        let con = |id: &str, livello, s: u64, pulsanti: Vec<Pulsante>| Voce {
            fonte: Fonte::Claude,
            destinazione: "agenti",
            pulsanti,
            ..voce(id, livello, t + S(s))
        };
        let apri = || Pulsante::new("terminale", "Apri il terminale");
        let toglie = || Pulsante::new(attenzione::PULSANTE_HO_CAPITO, VERBO_TOGLI);
        let mut v = vec![
            con("i1", Livello::Informazione, 1, vec![toglie()]),
            con("i2", Livello::Informazione, 2, vec![apri()]),
            con("fatto", Livello::Informazione, 3, vec![apri(), toglie()]),
        ];
        let primaria = |v: Vec<Voce>, filtro| {
            let a = attese(v);
            let r = righe(&a, filtro, &nessuno());
            voce_primaria(&a, &r).map(str::to_owned)
        };
        let tutte = FiltroCoda::Tutte;
        let s = |x: &str| Some(x.to_owned());
        // Solo informazione (e «fatto»): nessun bianco, qualunque azione abbiano.
        assert_eq!(primaria(v.clone(), tutte), None);
        // Una che aspetta (attenzione, «Apri il terminale»): è lei, e solo lei.
        v.push(con("aspetta", Livello::Attenzione, 0, vec![apri()]));
        assert_eq!(primaria(v.clone(), tutte), s("aspetta"));
        // Una più urgente ma senza pulsanti non porta via il bianco a chi ne ha uno.
        v.push(con("errore", Livello::Attenzione, 9, vec![]));
        assert_eq!(primaria(v.clone(), tutte), s("aspetta"));
        // Il bianco si sceglie fra le righe che si vedono: col filtro «Quando vuoi» non c'è;
        // un'altra voce che chiede, nascosta da «Guarda presto», non lo prende alla visibile.
        assert_eq!(primaria(v.clone(), FiltroCoda::Livello(Livello::Informazione)), None);
        let mut altra = v.clone();
        altra.push(con("altra", Livello::Bloccante, 5, vec![apri()]));
        assert_eq!(primaria(altra.clone(), tutte), s("altra"), "la più urgente");
        assert_eq!(primaria(altra, FiltroCoda::Livello(Livello::Attenzione)), s("aspetta"), "la più urgente che si vede");        // Con un permesso nella Coda nessun altro è primario, qualunque sia il suo livello.
        v.push(Voce {
            permesso: Some(DatiPermesso::default()),
            pulsanti: vec![Pulsante::new("nega", "Nega"), Pulsante::delicato("consenti", "Consenti")],
            ..voce("claude.permesso.1", Livello::Bloccante, t)
        });
        assert_eq!(primaria(v.clone(), tutte), None, "col permesso nessun altro bianco");
        // Il veto vale anche se il filtro nasconde il permesso.
        assert_eq!(primaria(v.clone(), FiltroCoda::Livello(Livello::Attenzione)), None);
        // Anche un permesso senza i dati divisi (un pulsante delicato basta a riconoscerlo).
        let mut v2 = v.clone();
        v2.pop();
        v2.push(Voce {
            pulsanti: vec![Pulsante::new("nega", "Nega"), Pulsante::delicato("consenti", "Consenti")],
            ..voce("p", Livello::Bloccante, t)
        });
        assert_eq!(primaria(v2, tutte), None);
    }

    /// Giro grafico, A22: «<sessione> vuole eseguire un comando», per ogni strumento la sua frase.
    #[test]
    fn titolo_del_permesso_dice_chi() {
        let dati = |strumento: &str| DatiPermesso { sessione: "my-shop".into(), strumento: strumento.into(), ..Default::default() };
        assert_eq!(titolo_permesso(&dati("Comando")), "my-shop vuole eseguire un comando");
        assert_eq!(titolo_permesso(&dati("Modifica")), "my-shop vuole modificare un file");
        assert_eq!(titolo_permesso(&dati("Web")), "my-shop vuole usare il web");
        assert_eq!(titolo_permesso(&dati("mcp__x")), "my-shop vuole usare mcp__x", "uno strumento che non conosciamo");
    }

    /// Giro grafico, A13: il motivo è la prima frase del dettaglio, solo per le voci di Claude e se è
    /// breve; un permesso non ne ha.
    #[test]
    fn il_motivo_e_la_prima_frase_breve() {
        let t = Instant::now();
        let claude = |dettaglio: &str| Voce { fonte: Fonte::Claude, dettaglio: dettaglio.into(), ..voce("x", Livello::Informazione, t) };
        assert_eq!(motivo(&claude("Ha finito di rispondere.")).as_deref(), Some("Ha finito di rispondere"));
        assert_eq!(
            motivo(&claude("Aggiornalo da Impostazioni › Claude. Le voci in settings.json non corrispondono più.")).as_deref(),
            Some("Aggiornalo da Impostazioni › Claude"),
            "«settings.json» non chiude la frase"
        );
        assert_eq!(motivo(&claude(&"molto lunga ".repeat(10))), None, "troppo lunga per la riga");
        assert_eq!(motivo(&claude("")), None);
        assert_eq!(motivo(&Voce { fonte: Fonte::Casa, ..claude("Breve.") }), None, "solo Claude");
        assert_eq!(motivo(&Voce { permesso: Some(DatiPermesso::default()), ..claude("Breve.") }), None);
    }

    /// Per ogni costruttore di voce di oggi: la pagina del «vai» e la chiave di raggruppamento.
    #[test]
    fn destinazione_dalle_voci() {
        use crate::attenzione::{voce_di_prova, voce_notifica, SorveglianzaBatteria, SorveglianzaCasa};
        use crate::pc_stats::{LetturaBatteria, StatoBatteria};
        use crate::sistema::batterie_bt::{voce_bt, LetturaBt};
        use crate::sistema::scorciatoie::{voce_non_attiva, Scorciatoia};
        use casa_core::eventi::StatoConnessione;

        let t = Instant::now();
        let scarica = |percentuale| LetturaBatteria { percentuale, stato: StatoBatteria::Scarica };
        let mut casa = SorveglianzaCasa::new(t);
        let offline = casa.voce(t + Duration::from_secs(10 * 60)).expect("da oltre 5 minuti");
        casa.ricevi(&StatoConnessione::TokenMancante, t);
        let token = casa.voce(t).expect("token mancante");
        let mut batteria = SorveglianzaBatteria::default();
        let critica = batteria.osserva(&scarica(5.0), None, t).expect("sotto il 10%");
        let mut batteria = SorveglianzaBatteria::default();
        let bassa = batteria.osserva(&scarica(15.0), None, t).expect("sotto il 20%");
        let bt = voce_bt(&LetturaBt { impronta: "ab".into(), nome: "Cuffie".into(), percentuale: 9, connesso: true }, t);

        let tabella: Vec<(Voce, &str, Option<&str>)> = vec![
            (token, "casa", None),
            (offline, "casa", None),
            (voce_notifica("lavatrice", "Lavatrice", "Finita", t), "casa", Some("casa.notifica")),
            (critica, "pc", None),
            (bassa, "pc", None),
            (bt, "pc", Some("pc.bt")),
            (voce_non_attiva(Scorciatoia::Apri, true, t), "pc", Some("sistema.scorciatoia")),
            (voce_non_attiva(Scorciatoia::Ritirata, false, t), "pc", Some("sistema.scorciatoia")),
            (voce_di_prova(Livello::Attenzione, false, t), "coda", None),
        ];
        for (v, destinazione, chiave) in tabella {
            assert_eq!((v.destinazione, v.raggruppa_come.as_deref()), (destinazione, chiave), "{}", v.id);
        }
        // Le voci di Claude sono nel test di `claude` (hanno lì i loro costruttori di prova).
    }
}
