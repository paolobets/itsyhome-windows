//! Controlli sull'interfaccia (`.slint`) che girano in `cargo test`, senza finestre: i sorgenti
//! (colori a mano) e i componenti creati col backend di prova di Slint (misure, accessibilità).

use crate::{finestre, sistema, Pannello, Pillola};
use std::cell::Cell;
use std::path::{Path, PathBuf};

thread_local! {
    static PIATTAFORMA: Cell<bool> = const { Cell::new(false) };
}

/// Il backend di prova di Slint per questo thread (ogni test ha il suo): nessuna finestra, nessun
/// ciclo di eventi, il tempo delle animazioni è finto.
pub fn piattaforma_di_prova() {
    if !PIATTAFORMA.with(|p| p.replace(true)) {
        i_slint_backend_testing::init_no_event_loop();
    }
}

/// Come `piattaforma_di_prova`, ma le finestre disegnano davvero (skia senza schermo): per i test
/// che controllano i colori disegnati (`Window::take_snapshot`). Va chiamata per prima nel test:
/// il backend vale per tutto il thread.
pub fn piattaforma_che_disegna() {
    assert!(!PIATTAFORMA.with(|p| p.replace(true)), "il backend di questo thread c'è già");
    i_slint_core::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            renderer_name: Some("skia".into()),
            ..Default::default()
        },
    )))
    .expect("backend che disegna");
}

/// Il backend vero di isola (winit), per le prove che aprono finestre vere: si lanciano una per volta,
/// perché winit ammette un solo ciclo eventi per processo.
#[cfg(windows)]
pub fn piattaforma_vera() {
    use slint::winit_030::winit::platform::windows::EventLoopBuilderExtWindows;
    assert!(!PIATTAFORMA.with(|p| p.replace(true)), "il backend di questo thread c'è già");
    let mut ciclo = slint::winit_030::winit::event_loop::EventLoop::<slint::winit_030::SlintEvent>::with_user_event();
    // Le prove non girano sul thread principale.
    ciclo.with_any_thread(true);
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("skia-software".into())
        .with_winit_event_loop_builder(ciclo)
        .select()
        .expect("backend winit");
}

/// Un tasto premuto e rilasciato sulla finestra del pannello (o di un'altra finestra, come la card
/// del velo). Uno solo per tutti i test dell'interfaccia (anche quelli dei ponti): `testo` è una
/// stringa o un `Key`.
pub(crate) fn tasto(p: &impl slint::ComponentHandle, testo: impl Into<slint::SharedString> + Clone) {
    use slint::platform::WindowEvent;
    p.window().dispatch_event(WindowEvent::KeyPressed { text: testo.clone().into() });
    p.window().dispatch_event(WindowEvent::KeyReleased { text: testo.into() });
}

/// Il nome accessibile dell'elemento col fuoco, o del primo suo antenato che ne ha uno.
pub(crate) fn etichetta_col_fuoco(p: &impl slint::ComponentHandle) -> String {
    use i_slint_core::accessibility::AccessibleStringProperty;
    use i_slint_core::item_tree::ParentItemTraversalMode;
    let mut corrente = i_slint_core::window::WindowInner::from_pub(p.window()).focus_item.borrow().upgrade();
    while let Some(item) = corrente {
        if let Some(e) = item.accessible_string_property(AccessibleStringProperty::Label).filter(|e| !e.is_empty()) {
            return e.to_string();
        }
        corrente = item.parent_item(ParentItemTraversalMode::StopAtPopups);
    }
    String::new()
}

/// Una card di prova dei Comandi (ridisegno F3, Task 4b), come la scrive Rust: un interruttore
/// spento (luce, o presa per un `switch.`), una scena, una lettura (sola lettura, una serratura
/// chiusa) o un lancio. Il nome per Narrator è quello di `pagina_casa::card`.
pub(crate) fn card_casa(id: &str, nome: &str, tipo: crate::TipoCardUi) -> crate::CardUi {
    use crate::{GenereUi, TipoCardUi};
    let presa = id.starts_with("switch.");
    let (genere, stato, toccabile) = match tipo {
        TipoCardUi::Interruttore => (if presa { GenereUi::Presa } else { GenereUi::Luce }, if presa { "Spento" } else { "Spenta" }, true),
        TipoCardUi::Scena => (GenereUi::Scena, "Scena", true),
        TipoCardUi::Lettura => (GenereUi::Casa, "Chiusa", false),
        TipoCardUi::Lancio => (GenereUi::Casa, "nas.lan", true),
        // Una delicata aperta (garage): «Chiudi» tenendo premuto; mai toccabile.
        TipoCardUi::Delicata => (GenereUi::Casa, "Aperta", false),
    };
    let narratore = match tipo {
        TipoCardUi::Lettura => format!("{nome}, {stato}, sola lettura"),
        TipoCardUi::Delicata => format!("{nome}, aperta, tieni premuto 4 secondi per chiudere"),
        _ => format!("{nome}, {stato}"),
    };
    let delicata = tipo == TipoCardUi::Delicata;
    crate::CardUi {
        id: id.into(),
        tipo,
        genere,
        nome: nome.into(),
        stato: stato.into(),
        toccabile,
        narratore: narratore.into(),
        verbo: if delicata { "Chiudi" } else { "" }.into(),
        azione: if delicata { format!("{id}/chiudi") } else { String::new() }.into(),
        ..Default::default()
    }
}

/// Un filtro di prova dei Comandi: senza numero, l'icona della casa, il nome per Narrator.
pub(crate) fn filtro(id: &str, nome: &str) -> crate::FiltroUi {
    crate::FiltroUi { id: id.into(), nome: nome.into(), icona: -5, numero: Default::default(), filo: false, narratore: nome.into() }
}

/// Un pannello mostrato sulla pagina `modulo` dell'impianto Comandi, con questi filtri, card e
/// scene, la pagina piena e la tastiera pronta (il fuoco sulle card). Restituisce gli eventi
/// verso Rust: «filtro-pagina {modulo} {filtro}», «tocca-card {modulo} {id}», «azione-pagina
/// {modulo} {azione}», «chiudi pannello». Uno solo per tutti i test dell'interfaccia.
pub(crate) fn pannello_comandi(
    modulo: &str,
    filtri: Vec<crate::FiltroUi>,
    card: Vec<crate::CardUi>,
    scene: Vec<crate::CardUi>,
) -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
    use slint::{ComponentHandle, ModelRc, VecModel};
    piattaforma_di_prova();
    let p = Pannello::new().expect("pannello");
    crate::pannello::collega_fuoco(&p);
    let debole = p.as_weak();
    p.on_indice_voce(move |id| debole.upgrade().map_or(-1, |p| crate::pannello::indice_voce(&p.get_attese(), &id)));
    p.set_aperto(true);
    p.show().expect("pannello mostrato nel backend di prova");
    let registro = crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::di_f1());
    p.set_schede(ModelRc::new(VecModel::from(crate::pannello::schede_ui(&registro, modulo))));
    p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
    p.global::<crate::Fuochi>().set_pronti(true);
    p.set_comandi_modulo(modulo.into());
    p.set_comandi_sintesi(crate::SintesiUi { titolo: "Prova".into(), azione_icona: crate::pannello::icona("nessuna"), ..Default::default() });
    p.set_comandi_stato(crate::StatoPaginaUi { tipo: crate::TipoStatoPaginaUi::Pieno, ..Default::default() });
    p.set_comandi_filtri(ModelRc::new(VecModel::from(filtri)));
    p.set_comandi_card(ModelRc::new(VecModel::from(card)));
    p.set_comandi_scene(ModelRc::new(VecModel::from(scene)));
    p.set_vista(modulo.into());
    let eventi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let (e1, e2, e3, e4) = (eventi.clone(), eventi.clone(), eventi.clone(), eventi.clone());
    p.on_filtro_pagina(move |m, f| e1.borrow_mut().push(format!("filtro-pagina {m} {f}")));
    p.on_tocca_card(move |m, id| e2.borrow_mut().push(format!("tocca-card {m} {id}")));
    p.on_azione_pagina(move |m, a, _| e3.borrow_mut().push(format!("azione-pagina {m} {a}")));
    p.on_chiudi(move || e4.borrow_mut().push("chiudi pannello".into()));
    (p, eventi)
}

/// La riga della Coda per la voce `v` al posto `i` quando non ci sono intestazioni né gruppi: ciò
/// che farebbe il ponte con un solo livello (`ponte::con_coda::un_livello_solo_non_ha_intestazioni`
/// e `l_helper_dei_test_come_il_ponte` lo controllano): genere 1, passo 32 (la riga `i` a `32 i`;
/// `righe_coda_da_voci_con_y` tiene conto dei permessi da 40), nessun rientro, nessun «vai» (i test
/// dei permessi non ne hanno uno).
pub(crate) fn riga_coda_da_voce(i: usize, v: crate::VoceAttesaUi) -> crate::RigaCodaUi {
    crate::RigaCodaUi { genere: 1, voce: v, y: i as f32 * 32.0, ..Default::default() }
}

/// Le righe di una Coda senza intestazioni né gruppi, con la posizione di ognuna come la scrive il
/// ponte: un permesso (che tiene la sua forma) 40, ogni altra voce 32 (Giro grafico, Task 11a, 2B).
pub(crate) fn righe_coda_da_voci_con_y(voci: &[crate::VoceAttesaUi]) -> Vec<crate::RigaCodaUi> {
    let mut y = 0.0;
    voci.iter()
        .map(|v| {
            let riga = crate::RigaCodaUi { genere: 1, voce: v.clone(), y, ..Default::default() };
            y += if slint::Model::iter(&v.pulsanti).take(2).any(|p| p.delicato) { 40.0 } else { 32.0 };
            riga
        })
        .collect()
}

/// Le righe della Coda sempre in pari con le voci: un modello che ne rispecchia un altro, una riga
/// per voce, nello stesso ordine (anche quando il modello delle voci cambia dopo).
struct RigheDaVoci(slint::ModelRc<crate::VoceAttesaUi>);

impl slint::Model for RigheDaVoci {
    type Data = crate::RigaCodaUi;

    fn row_count(&self) -> usize {
        self.0.row_count()
    }

    fn row_data(&self, riga: usize) -> Option<Self::Data> {
        let voci: Vec<crate::VoceAttesaUi> = (0..=riga).filter_map(|i| self.0.row_data(i)).collect();
        (voci.len() == riga + 1).then(|| righe_coda_da_voci_con_y(&voci).remove(riga))
    }

    fn model_tracker(&self) -> &dyn slint::ModelTracker {
        self.0.model_tracker()
    }
}

/// Il pannello di prova non ha un ponte che scriva le righe della Coda: le righe sono quelle delle
/// `voci`, una per voce (`riga_coda_da_voce`). Una riga di preparazione dei test della Coda coi
/// permessi (fonte: «Task 5, opzione A», voluta da Paolo il 04/12).
pub(crate) fn righe_coda_da_voci(p: &Pannello, voci: slint::ModelRc<crate::VoceAttesaUi>) {
    p.set_righe_coda(slint::ModelRc::new(RigheDaVoci(voci)));
}

/// Tutti i file `.slint` dell'assistente e della cornice della gestione.
fn file_slint() -> Vec<PathBuf> {
    fn raccogli(cartella: &Path, file: &mut Vec<PathBuf>) {
        for voce in std::fs::read_dir(cartella).expect("cartella dell'interfaccia leggibile") {
            let percorso = voce.expect("voce leggibile").path();
            if percorso.is_dir() {
                raccogli(&percorso, file);
            } else if percorso.extension().is_some_and(|e| e == "slint") {
                file.push(percorso);
            }
        }
    }
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut file = Vec::new();
    raccogli(&crate_dir.join("ui"), &mut file);
    raccogli(&crate_dir.join("../gestione/ui"), &mut file);
    assert!(file.len() >= 10, "trovati solo {} file .slint", file.len());
    file
}

/// Un sorgente `.slint` senza i commenti di riga.
fn senza_commenti(sorgente: &str) -> String {
    sorgente.lines().map(senza_commento).collect::<Vec<_>>().join("\n")
}

/// Il codice di una riga senza il commento `//`, tagliato solo fuori dalle stringhe (un URL in un
/// `text:` non è un commento).
fn senza_commento(riga: &str) -> &str {
    let mut in_stringa = false;
    let mut prima = ' ';
    for (i, c) in riga.char_indices() {
        if c == '"' && prima != '\\' {
            in_stringa = !in_stringa;
        } else if !in_stringa && c == '/' && prima == '/' {
            return &riga[..i - 1];
        }
        prima = c;
    }
    riga
}

/// Un colore scritto a mano nel codice: `#` seguito da 3–8 cifre esadecimali, `rgb(` / `rgba(`,
/// `hsv(` o i colori per nome di Slint (`Colors.red`).
fn colore_a_mano(codice: &str) -> bool {
    if ["rgb(", "rgba(", "hsv(", "Colors."].iter().any(|m| codice.contains(m)) {
        return true;
    }
    codice.match_indices('#').any(|(i, _)| {
        let cifre = codice[i + 1..].chars().take_while(char::is_ascii_hexdigit).count();
        (3..=8).contains(&cifre)
    })
}

/// I pezzi fra virgolette di una riga di codice (Slint o Rust), senza il commento `//`. Capisce
/// `"\\"` (la barra rovesciata è un carattere, non protegge la virgoletta dopo) e i caratteri
/// `'"'` / `'\"'`. Limiti noti: non vede le stringhe su più righe (`\` a capo) né le raw string.
fn stringhe_della_riga(riga: &str) -> Vec<String> {
    let c: Vec<char> = riga.chars().collect();
    let mut trovate = Vec::new();
    let mut corrente: Option<String> = None;
    let mut i = 0;
    while i < c.len() {
        if let Some(s) = corrente.as_mut() {
            if c[i] == '\\' {
                s.push('\\');
                if let Some(&dopo) = c.get(i + 1) {
                    s.push(dopo);
                }
                i += 2;
                continue;
            }
            if c[i] == '"' {
                trovate.extend(corrente.take());
            } else {
                s.push(c[i]);
            }
            i += 1;
            continue;
        }
        match c[i] {
            '"' => corrente = Some(String::new()),
            '/' if c.get(i + 1) == Some(&'/') => break,
            '\'' if c.get(i + 1) == Some(&'"') && c.get(i + 2) == Some(&'\'') => i += 2,
            '\'' if c.get(i + 1) == Some(&'\\') && c.get(i + 3) == Some(&'\'') => i += 3,
            _ => {}
        }
        i += 1;
    }
    trovate
}

/// Il sorgente Rust senza il blocco di test in fondo (`#[cfg(test)]` subito seguito da
/// `mod nome {`, anche con la visibilità: `pub(crate) mod test {`). Un `#[cfg(test)]` a metà file
/// davanti a una funzione, a un `use` o a `mod x;` (un file a parte) non lo chiude: il resto del
/// file, dove stanno i testi per l'utente, si controlla.
fn senza_modulo_di_test(testo: &str) -> String {
    let apre_un_modulo = |riga: &str| {
        let riga = riga.trim();
        let senza_visibilita = match riga.strip_prefix("pub") {
            Some(resto) if resto.starts_with('(') => resto.split_once(')').map_or(resto, |(_, dopo)| dopo),
            Some(resto) => resto,
            None => riga,
        };
        senza_visibilita.trim_start().strip_prefix("mod ").is_some_and(|nome| nome.trim_end().ends_with('{'))
    };
    let righe: Vec<&str> = testo.lines().collect();
    let fine = righe
        .windows(2)
        .position(|w| w[0].trim() == "#[cfg(test)]" && apre_un_modulo(w[1]))
        .unwrap_or(righe.len());
    righe[..fine].join("\n")
}

/// Le stringhe per l'utente che nominano un «ambiente»: nei `.slint` ogni stringa (testi ed etichette
/// per Narrator); nei sorgenti Rust dell'assistente quelle fuori dai test (il
/// blocco `#[cfg(test)] mod …` in fondo e `test_ui.rs` non contano). Fanno eccezione solo i due nomi interni elencati.
fn stringhe_con_ambiente() -> Vec<String> {
    // Non arrivano all'utente: la base dell'id di una casa senza nome e il nome del tipo nel Debug.
    const INTERNE: [&str; 2] = ["ambiente", "Ambiente"];
    let mut trovate = Vec::new();
    let cerca = |origine: &str, testo: &str, trovate: &mut Vec<String>| {
        for (n, riga) in testo.lines().enumerate() {
            for s in stringhe_della_riga(riga) {
                if s.to_lowercase().contains("ambient") && !INTERNE.contains(&s.as_str()) {
                    trovate.push(format!("{origine}:{}: «{s}»", n + 1));
                }
            }
        }
    };
    for percorso in file_slint() {
        let testo = std::fs::read_to_string(&percorso).expect("file .slint leggibile");
        cerca(&percorso.display().to_string(), &testo, &mut trovate);
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut rust = Vec::new();
    let mut cartelle = vec![src];
    while let Some(c) = cartelle.pop() {
        for voce in std::fs::read_dir(&c).expect("cartella dei sorgenti leggibile") {
            let p = voce.expect("voce leggibile").path();
            if p.is_dir() {
                cartelle.push(p);
            } else if p.extension().is_some_and(|e| e == "rs") && p.file_name().is_some_and(|n| n != "test_ui.rs") {
                rust.push(p);
            }
        }
    }
    for percorso in rust {
        let testo = std::fs::read_to_string(&percorso).expect("sorgente leggibile");
        cerca(&percorso.display().to_string(), &senza_modulo_di_test(&testo), &mut trovate);
    }
    trovate
}

#[test]
fn riconosce_le_stringhe_con_ambiente() {
    assert_eq!(stringhe_della_riga(r#"text: "Nessun ambiente"; // un ambiente"#), ["Nessun ambiente"]);
    assert_eq!(stringhe_della_riga(r#"a("uno", "due \" tre")"#).len(), 2);
    assert!(stringhe_della_riga("let ambiente = 1; // «ambiente»").is_empty());
    // Il carattere virgoletta e la barra rovesciata non scombinano il resto della riga.
    assert_eq!(stringhe_della_riga(r#"['"', 'x'] + "Ambiente rimosso""#), ["Ambiente rimosso"]);
    assert_eq!(stringhe_della_riga(r#"['\"'] + "ambiente""#), ["ambiente"]);
    assert_eq!(stringhe_della_riga(r#"a("\\") + "ambiente""#), ["\\\\", "ambiente"]);
    assert_eq!(stringhe_della_riga(r#"url("https://x.it") // "ambiente""#), ["https://x.it"]);
}

#[test]
fn il_blocco_di_test_si_taglia_solo_in_fondo() {
    let testo = "fn a() { \"uno\" }\n#[cfg(test)]\nfn solo_prova() {}\nfn b() { \"Ambiente rimosso\" }\n\n#[cfg(test)]\nmod test {\n    \"ambiente\"\n}\n";
    let tenuto = senza_modulo_di_test(testo);
    assert!(tenuto.contains("Ambiente rimosso"), "dopo un #[cfg(test)] a metà file si guarda ancora");
    assert!(!tenuto.contains("\"ambiente\""), "il modulo di test in fondo si salta");
    assert_eq!(senza_modulo_di_test("fn a() {}\r\nfn b() {}\r\n"), "fn a() {}\nfn b() {}", "senza modulo di test");
    // N1 (revisione finale): `#[cfg(test)] mod x;` dichiara un file a parte, non chiude il sorgente.
    let testo = "#[cfg(test)]\nmod test_ui;\nfn c() { \"Ambiente dopo\" }\n#[cfg(test)]\nmod test {\n    \"ambiente\"\n}\n";
    let tenuto = senza_modulo_di_test(testo);
    assert!(tenuto.contains("Ambiente dopo"), "dopo `mod x;` si guarda ancora");
    assert!(!tenuto.contains("\"ambiente\""), "il blocco di test in fondo si salta");
    // N2: il modulo di test con la visibilità (`pub(crate) mod test {`) si riconosce.
    for testa in ["pub(crate) mod test {", "pub mod test {", "pub(super) mod test{"] {
        let tenuto = senza_modulo_di_test(&format!("fn d() {{}}\n#[cfg(test)]\n{testa}\n    \"ambiente\"\n}}\n"));
        assert_eq!(tenuto, "fn d() {}", "«{testa}»");
    }
}

#[test]
fn nessun_testo_per_l_utente_dice_ambiente() {
    // R1-21: per l'utente la casa si chiama «Casa»; «ambiente» resta solo negli identificativi.
    let trovate = stringhe_con_ambiente();
    assert!(trovate.is_empty(), "la parola «ambiente» arriva all'utente:\n{}", trovate.join("\n"));
}

/// Luminanza relativa WCAG di un colore `#rrggbb`.
fn luminanza(esadecimale: &str) -> f64 {
    let c = |i: usize| {
        let v = f64::from(u8::from_str_radix(&esadecimale[1 + 2 * i..3 + 2 * i], 16).expect("cifre esadecimali")) / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * c(0) + 0.7152 * c(1) + 0.0722 * c(2)
}

fn contrasto(a: &str, b: &str) -> f64 {
    let (la, lb) = (luminanza(a), luminanza(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Il sorgente di `tema.slint`.
/// Il colore di un token di `Tema` come (r, g, b), per i test degli altri moduli.
pub(crate) fn colore_del_token_rgb(nome: &str) -> (u8, u8, u8) {
    let c = colore_del_token(&tema_slint(), nome);
    (u8::from_str_radix(&c[1..3], 16).unwrap(), u8::from_str_radix(&c[3..5], 16).unwrap(), u8::from_str_radix(&c[5..7], 16).unwrap())
}

fn tema_slint() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/tema.slint")).expect("tema.slint leggibile")
}

/// Il colore `#rrggbb` di un token di `Tema`: se il token è definito come un altro token
/// (`attivo: caldo-2`) si segue l'alias fino al letterale.
fn colore_del_token(tema: &str, nome: &str) -> String {
    let cerca = format!("out property <color> {nome}:");
    let i = tema.find(&cerca).unwrap_or_else(|| panic!("token {nome} non trovato")) + cerca.len();
    let valore = tema[i..].split(';').next().expect("fine del token").trim();
    if valore.starts_with('#') && valore.len() == 7 {
        valore.to_string()
    } else if valore.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        colore_del_token(tema, valore)
    } else {
        panic!("il token {nome} vale «{valore}»: né un colore #rrggbb né l'alias di un altro token");
    }
}

#[test]
fn iniziali_dei_collegamenti_leggibili_sul_loro_cerchio() {
    // R1-23: l'iniziale (Tema.nero, scura) sul cerchio (tavolozza di `colore-collegamento` in
    // tema.slint) deve avere almeno 4,5:1 (WCAG AA, testo normale), per ogni colore.
    let tema = tema_slint();
    let colore = |nome: &str| colore_del_token(&tema, nome);
    let inizio = tema.find("function colore-collegamento").expect("funzione colore-collegamento");
    let corpo = &tema[inizio..];
    let corpo = &corpo[..corpo.find("\n    }").expect("fine della funzione")];
    let toni: Vec<&str> = corpo.split("return ").skip(1).map(|r| r.split(';').next().unwrap().trim()).collect();
    assert_eq!(toni.len(), crate::collegamenti::TONI, "un colore per ogni tono");
    let lettera = colore("nero");
    for t in toni {
        let sfondo = colore(t);
        let c = contrasto(&lettera, &sfondo);
        assert!(c >= 4.5, "{t} ({sfondo}) con la lettera {lettera}: {c:.2}:1");
    }
}

#[test]
fn contrasti_dei_token() {
    // Ridisegno F1, Task 1: parola ≥ 4,5:1, segno e bordo di controllo ≥ 3:1, sui fondi veri
    // (nero della finestra, g1 carta, g2 riga scelta).
    let tema = tema_slint();
    let colore = |nome: &str| colore_del_token(&tema, nome);
    let mut sotto = Vec::new();
    let mut verifica = |sopra: &str, fondo: &str, minimo: f64| {
        let c = contrasto(&colore(sopra), &colore(fondo));
        if c < minimo {
            sotto.push(format!("{sopra} su {fondo}: {c:.2}:1 (minimo {minimo}:1)"));
        }
    };
    for testo in ["testo-2", "testo-tenue"] {
        for fondo in ["nero", "g1", "g2"] {
            verifica(testo, fondo, 4.5);
        }
    }
    for tono in ["attivo", "aspetta", "guarda", "fatto", "errore"] {
        for fondo in ["nero", "g1"] {
            verifica(tono, fondo, 4.5);
        }
    }
    verifica("bordo-ctl", "g1", 3.0);
    // Ridisegno F2, Task 4: il testo di un pulsante inerte (tenue sul fondo neutro, g3) si legge.
    verifica("testo-tenue", "g3", 4.5);
    verifica("testo-su-primario", "primario", 4.5);
    assert!(sotto.is_empty(), "contrasti sotto soglia:\n{}", sotto.join("\n"));
}

#[test]
fn menu_fondo_passaggio_scelta_in_ordine_crescente() {
    // Fix round 1: sul fondo del menu «⋯» la riga sotto il mouse e quella evidenziata devono
    // staccarsi, e in quest'ordine: fondo < passaggio < scelta (luminanza), con le righe del
    // menu che usano proprio quei token.
    let tema = tema_slint();
    let l = |nome: &str| luminanza(&colore_del_token(&tema, nome));
    let (fondo, passaggio, scelta) = (l("menu-fondo"), l("menu-sopra"), l("menu-scelta"));
    assert!(fondo < passaggio && passaggio < scelta, "ordine: fondo {fondo:.4}, passaggio {passaggio:.4}, scelta {scelta:.4}");
    let menu = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/menu.slint")).expect("menu.slint leggibile");
    assert!(!menu.contains("Tema.g3") && !menu.contains("Tema.g2"), "le righe del menu usano menu-sopra e menu-scelta");
}

/// Il corpo di un componente Slint (`component {nome} …` fino al componente seguente) nel file
/// `ui/{file}` dell'assistente.
fn componente_slint(file: &str, nome: &str) -> String {
    let testo = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("ui").join(file)).expect("file leggibile");
    let inizio = testo.find(&format!("component {nome} ")).unwrap_or_else(|| panic!("componente {nome} non trovato in {file}"));
    let resto = &testo[inizio + 1..];
    let fine = ["\ncomponent ", "\nexport component "].iter().filter_map(|m| resto.find(m)).min().unwrap_or(resto.len());
    resto[..fine].to_string()
}

#[test]
fn contrasti_delle_superfici_vecchie() {
    // Ridisegno F1, Task 10: le coppie testo/fondo delle pagine di oggi (Casa, Agenti, PC,
    // Collegamenti), della pillola, delle Impostazioni e della gestione sulla base nera. Parola
    // ≥ 4,5:1, segno e bordo ≥ 3:1; una superficie sopra un'altra si stacca di luminanza.
    let tema = tema_slint();
    let colore = |nome: &str| colore_del_token(&tema, nome);
    let mut sotto = Vec::new();
    let mut verifica = |sopra: &str, fondo: &str, minimo: f64| {
        let c = contrasto(&colore(sopra), &colore(fondo));
        if c < minimo {
            sotto.push(format!("{sopra} su {fondo}: {c:.2}:1 (minimo {minimo}:1)"));
        }
    };
    // Testi: carte e righe (g1), righe sotto il mouse (g2), sovrapposizioni e suggerimenti.
    for testo in ["testo", "testo-2", "testo-tenue"] {
        for fondo in ["nero", "g1", "g2", "menu-fondo"] {
            verifica(testo, fondo, 4.5);
        }
    }
    verifica("segnaposto", "g1", 4.5);
    verifica("testo", "suggerimento", 4.5);
    verifica("testo", "menu-sopra", 4.5);
    verifica("testo", "menu-scelta", 4.5);
    // Pulsanti: grigio (neutro) col testo bianco, bianco (azione) col testo nero.
    for fondo in ["g3", "g4"] {
        verifica("testo", fondo, 4.5);
    }
    for fondo in ["azione-fondo", "azione-sopra"] {
        verifica("testo-su-primario", fondo, 4.5);
    }
    // Lo stato della riga di una sessione e i livelli (pillola, Coda, Impostazioni), anche sulla
    // riga sotto il mouse.
    for tono in ["attivo", "bloccante", "attenzione", "informazione", "errore", "caldo-1", "caldo-2"] {
        for fondo in ["nero", "g1", "g2"] {
            verifica(tono, fondo, 4.5);
        }
    }
    // Segni e bordi: bordo dei campi, icona spenta, interruttore acceso.
    for fondo in ["g1", "g2"] {
        verifica("bordo-ctl", fondo, 3.0);
        verifica("icona-spenta", fondo, 3.0);
        verifica("interruttore-acceso", fondo, 3.0);
    }
    verifica("icona-spenta", "nero", 3.0);
    // Barre e archi: il pieno si legge sulla traccia e sulla carta (la traccia, come nelle bozze, è
    // un grigio appena sopra la carta: il valore lo dice il pieno, e la parola accanto).
    for pieno in ["petalo-2", "caldo-2", "attenzione", "fatto", "testo", "batteria-carica"] {
        for fondo in ["traccia", "g1", "nero"] {
            verifica(pieno, fondo, 3.0);
        }
    }
    // L'anello di Windows: bianco sul nero e sulle carte, il filo nero esterno sul primario bianco.
    verifica("anello", "nero", 3.0);
    verifica("anello", "g1", 3.0);
    verifica("anello-esterno", "primario", 3.0);
    assert!(sotto.is_empty(), "contrasti sotto soglia:\n{}", sotto.join("\n"));

    // Una superficie sopra un'altra se ne stacca (non solo col filo): le sovrapposizioni (menu,
    // elenco a comparsa, scelta dell'icona, conferma) sopra le righe g1; il suggerimento sopra la
    // riga sotto il mouse.
    let l = |nome: &str| luminanza(&colore(nome));
    assert!(l("menu-fondo") > l("g1"), "sovrapposizioni più chiare delle righe");
    assert!(l("suggerimento") > l("g2"), "il suggerimento sopra la riga sotto il mouse si stacca");
    // Il fondo del menu è un grigio scritto a sé, non l'alias del suggerimento (Task 1).
    let riga = tema.lines().find(|r| r.contains("out property <color> menu-fondo:")).expect("token menu-fondo");
    assert!(!riga.contains("suggerimento"), "menu-fondo alias del suggerimento: {riga}");
}

/// Ridisegno F4, Task 3: la pillola non ha più l'aura (veli, iride coi petali, anello) né il
/// timer che la muoveva: a riposo l'unico timer è il battito degli occhi (in `Occhi`).
#[test]
fn pillola_senza_aura_ne_timer() {
    let sorgente = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/pillola.slint")).expect("pillola.slint leggibile");
    let codice: String = sorgente.lines().map(senza_commento).collect::<Vec<_>>().join("\n");
    for vietato in ["Velo", "iride", "intensita-aura", "in-moto", "battito", "Timer", "animation-tick", "petalo-"] {
        assert!(!codice.contains(vietato), "pillola.slint usa ancora «{vietato}»");
    }
}

#[test]
fn sovrapposizioni_staccate_dalle_righe() {
    // Task 1, minore rimandato: la scelta dell'icona, la conferma dell'eliminazione e l'elenco
    // del selettore stanno sopra righe g1; il loro fondo è quello dei menu (g2) con l'ombra, e la
    // cella sotto il mouse e quella evidenziata usano i gradini del menu (si vedono sul g2).
    // (Task 11b: la conferma dell'eliminazione non è più una sovrapposizione: è in linea, dentro la
    // riga, senza ombra; non è più in questo elenco.)
    for (file, nome) in [("impostazioni.slint", "SceltaIcona"), ("componenti.slint", "Scelta")] {
        let corpo = componente_slint(file, nome);
        assert!(corpo.contains("background: Tema.menu-fondo"), "{nome}: il fondo non è menu-fondo");
        assert!(corpo.contains("drop-shadow-color: Tema.menu-ombra"), "{nome}: senza ombra");
        assert!(!corpo.contains("background: Tema.g1"), "{nome}: ancora g1 sopra le righe g1");
        assert!(!corpo.contains("Tema.g2"), "{nome}: il passaggio g2 sparisce sul fondo g2");
    }
}

#[test]
fn bordo_dei_campi_come_i_controlli() {
    // Task 10: la casella di un campo delle Impostazioni sta su una card g1; il suo bordo è quello
    // dei controlli (≥ 3:1 sulla carta), non il filo fra le superfici (≈ 1,2:1).
    // Il campo è `CampoTesto` (componenti.slint): lo usano le Impostazioni e la ricerca.
    let campo = componente_slint("componenti.slint", "CampoTesto");
    assert!(campo.contains("Tema.errore : Tema.bordo-ctl"), "il bordo della casella non è bordo-ctl");
}

/// Il valore di `text:` di ogni `EtichettaMono { … }` (mono maiuscolo) nel sorgente, fino al `;`.
fn testi_delle_etichette(sorgente: &str, marcatori: &[&str]) -> Vec<String> {
    let mut testi = Vec::new();
    for marcatore in marcatori.iter().copied() {
        let mut resto = sorgente;
        while let Some(i) = resto.find(marcatore) {
            let dopo = &resto[i..];
            if let Some(t) = dopo.find("text:") {
                // Solo il `text:` di questa etichetta: prima della `}` che la chiude.
                if dopo.find('}').is_none_or(|c| t < c) {
                    let valore = &dopo[t + 5..];
                    testi.push(valore[..valore.find(';').unwrap_or(valore.len())].trim().to_string());
                }
            }
            resto = &dopo[1..];
        }
    }
    testi
}

#[test]
fn riconosce_i_testi_delle_etichette() {
    let s = "a := EtichettaMono {\n  text: \"CPU\";\n}\nEtichettaMono { x: 1; }\nText { text: \"no\"; }\nEtichettaMono {\n text: a\n   ? b : c;\n}";
    assert_eq!(testi_delle_etichette(s, &["EtichettaMono {"]), ["\"CPU\"", "a\n   ? b : c"]);
    // Anche l'etichetta dei gruppi delle Impostazioni.
    assert_eq!(testi_delle_etichette("EtichettaGruppo {\n text: \"SISTEMA\";\n}", &["EtichettaGruppo {"]), ["\"SISTEMA\""]);
}

#[test]
fn etichette_mono_in_maiuscolo() {
    // Ridisegno F1 (spec §13.10): il mono è sempre maiuscolo con tracking. Un'etichetta col testo
    // scritto è già maiuscola; con un testo che arriva da fuori (nome di una stanza, colonna della
    // gestione) passa da `to-uppercase()`.
    let mut sbagliate = Vec::new();
    for file in file_slint() {
        let sorgente = std::fs::read_to_string(&file).expect("leggibile");
        // `EtichettaGruppo` (Impostazioni, i gruppi) ovunque; `EtichettaMono` (colonne e gruppi) solo
        // nella gestione: altrove il suo testo arriva già trasformato (misura, carte).
        let gestione = file.to_string_lossy().replace('\\', "/").contains("gestione/ui");
        let marcatori: &[&str] = if gestione { &["EtichettaMono {", "EtichettaGruppo {"] } else { &["EtichettaGruppo {"] };
        for testo in testi_delle_etichette(&sorgente, marcatori) {
            let maiuscolo = |t: &str| {
                let t = t.trim();
                t.starts_with('"') && t.ends_with('"') && t.matches('"').count() == 2 && t == t.to_uppercase()
            };
            // Un testo scritto, o una scelta fra testi scritti (`a ? "UNO" : "DUE"`), già maiuscoli.
            let scritti = testo.rsplit_once('?').map_or(testo.as_str(), |(_, rami)| rami).split(':').all(maiuscolo);
            let buono = scritti || testo.contains("to-uppercase()");
            if !buono {
                sbagliate.push(format!("{}: {testo}", file.file_name().unwrap().to_string_lossy()));
            }
        }
    }
    assert!(sbagliate.is_empty(), "etichette mono non maiuscole:\n{}", sbagliate.join("\n"));
}

#[test]
fn caratteri_incorporati() {
    // Ridisegno F1, Task 1: Inter 500/700 e JetBrains Mono NL 500, e nient'altro.
    let tema = tema_slint();
    let importati: Vec<&str> = tema
        .lines()
        .map(senza_commento)
        .filter_map(|r| r.trim().strip_prefix("import \"").and_then(|r| r.strip_suffix("\";")))
        .filter(|p| p.ends_with(".ttf"))
        .collect();
    assert_eq!(
        importati,
        ["../assets/font/Inter-Medium.ttf", "../assets/font/Inter-Bold.ttf", "../assets/font/JetBrainsMonoNL-Medium.ttf"],
        "i caratteri che tema.slint incorpora"
    );

    let mut vecchi = Vec::new();
    for percorso in file_slint() {
        let testo = std::fs::read_to_string(&percorso).expect("file .slint leggibile");
        for (n, riga) in testo.lines().enumerate() {
            // Pesi di prima: 400 e 600 non esistono più (500 e 700), anche dentro un ternario.
            let peso_vecchio = senza_commento(riga).split_once("font-weight:").is_some_and(|(_, dopo)| {
                dopo.split(|c: char| !c.is_ascii_digit()).any(|p| p == "400" || p == "600")
            });
            if riga.contains("Inter Tight") || peso_vecchio {
                vecchi.push(format!("{}:{}: {}", percorso.display(), n + 1, riga.trim()));
            }
        }
    }
    assert!(vecchi.is_empty(), "caratteri o pesi di prima:\n{}", vecchi.join("\n"));

    let cartella = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/font");
    let mut nomi: Vec<String> = std::fs::read_dir(&cartella)
        .expect("cartella dei caratteri leggibile")
        .map(|v| v.expect("voce leggibile").file_name().to_string_lossy().into_owned())
        .collect();
    nomi.sort();
    assert_eq!(
        nomi,
        ["Inter-Bold.ttf", "Inter-Medium.ttf", "JetBrainsMonoNL-Medium.ttf", "OFL-Inter.txt", "OFL-JetBrainsMono.txt"],
        "assets/font: tre caratteri e le due licenze, nient'altro"
    );
}

#[test]
fn finestre_col_peso_500() {
    // Ridisegno F1, Task 1: ogni finestra parte dal peso 500 (il «normale» del ridisegno); il 700
    // si chiede dove serve. Letto dal sorgente: una `Window` senza `default-font-weight: 500`
    // userebbe il 400, che non è incorporato.
    let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
    let finestre = [
        ("Pannello", ui.join("pannello.slint")),
        ("Pillola", ui.join("pillola.slint")),
        ("FinestraImpostazioni", ui.join("impostazioni.slint")),
        ("Cornice", ui.join("../../gestione/ui/cornice.slint")),
    ];
    for (nome, file) in finestre {
        let testo = std::fs::read_to_string(&file).expect("file .slint leggibile");
        let inizio = testo
            .find(&format!("export component {nome} inherits Window {{"))
            .unwrap_or_else(|| panic!("finestra {nome} non trovata"));
        let componente = &testo[inizio..];
        let componente = &componente[..componente.find("\n}\n").unwrap_or(componente.len())];
        assert!(
            componente.lines().map(senza_commento).any(|r| r.trim() == "default-font-weight: 500;"),
            "{nome} senza default-font-weight: 500"
        );
    }
    let tema = tema_slint();
    assert!(tema.contains("out property <string> carattere: \"Inter\";"), "carattere dell'interfaccia: Inter");
    assert!(
        tema.contains("out property <string> carattere-mono: \"JetBrains Mono NL\";"),
        "carattere dei numeri e delle etichette: JetBrains Mono NL"
    );
}

#[test]
fn riconosce_i_colori_a_mano() {
    assert!(colore_a_mano("background: #fb923c;"));
    assert!(colore_a_mano("color: rgba(255, 255, 255, 0.04);"));
    assert!(colore_a_mano("color: Colors.red;"));
    assert!(colore_a_mano("color: Colors.hsv(120, 0.5, 0.5);"));
    assert!(!colore_a_mano("background: Tema.g1;"));
    assert!(!colore_a_mano("text: \"+\" + altre;"));
    // Il commento si toglie solo fuori dalle stringhe.
    assert!(colore_a_mano(senza_commento("text: \"https://slint.dev\"; color: #fff;")));
    assert!(!colore_a_mano(senza_commento("color: Tema.testo; // era #fff")));
}

#[test]
fn ui_senza_colori_a_mano() {
    // FE7: i colori stanno solo in tema.slint, come token di ruolo.
    let mut trovati = Vec::new();
    for percorso in file_slint() {
        if percorso.file_name().is_some_and(|n| n == "tema.slint") {
            continue;
        }
        let testo = std::fs::read_to_string(&percorso).expect("file .slint leggibile");
        for (n, riga) in testo.lines().enumerate() {
            if colore_a_mano(senza_commento(riga)) {
                trovati.push(format!("{}:{}: {}", percorso.display(), n + 1, riga.trim()));
            }
        }
    }
    assert!(trovati.is_empty(), "colori scritti a mano fuori da tema.slint:\n{}", trovati.join("\n"));
}

/// Un token `out property <length> nome: Npx;` di `Tema`, in pixel.
fn lunghezza_del_token(tema: &str, nome: &str) -> f32 {
    let cerca = format!("out property <length> {nome}:");
    let i = tema.find(&cerca).unwrap_or_else(|| panic!("token {nome} non trovato")) + cerca.len();
    let valore = tema[i..].split(';').next().unwrap_or("").trim();
    valore.trim_end_matches("px").parse().unwrap_or_else(|_| panic!("token {nome}: «{valore}» non è una misura"))
}

#[test]
fn pulsante_default_32_r9_700() {
    // Giro grafico, Task 2: un `Pulsante` senza proprietà è alto 32, raggio 9, peso 700 (`grande`:
    // 40 e 12). I numeri stanno nei token; il componente li legge e basta.
    let tema = tema_slint();
    assert_eq!(lunghezza_del_token(&tema, "pulsante-alto"), 32.0);
    assert_eq!(lunghezza_del_token(&tema, "pulsante-raggio"), 9.0);
    assert_eq!(lunghezza_del_token(&tema, "pulsante-alto-grande"), 40.0);
    assert_eq!(lunghezza_del_token(&tema, "pulsante-raggio-grande"), 12.0);
    assert!(tema.contains("out property <int> peso-pulsante: 700;"), "il peso dei pulsanti non è 700");
    let pulsante = componente_slint("componenti.slint", "Pulsante");
    assert!(pulsante.contains("in property <length> altezza: grande ? Tema.pulsante-alto-grande : Tema.pulsante-alto;"), "altezza di default");
    assert!(pulsante.contains("in property <length> raggio: grande ? Tema.pulsante-raggio-grande : Tema.pulsante-raggio;"), "raggio di default");
    assert!(pulsante.contains("font-weight: Tema.peso-pulsante;"), "il testo non è a peso-pulsante");
}

/// Dove comincia un nome di proprietà `distanza` seguito subito dai due punti, fuori dai commenti
/// (`distanza-lato:` della pillola è un'altra cosa).
fn distanze_dell_anello(testo: &str) -> Vec<usize> {
    let mut trovate = Vec::new();
    for (n, riga) in testo.lines().enumerate() {
        let codice = senza_commento(riga);
        for (i, _) in codice.match_indices("distanza:") {
            let prima = codice[..i].chars().next_back();
            if !prima.is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                trovate.push(n + 1);
            }
        }
    }
    trovate
}

#[test]
fn riconosce_le_distanze_dell_anello() {
    assert_eq!(distanze_dell_anello("Anello { distanza: -2px; }\n a distanza: 1px\n"), [1, 2]);
    assert!(distanze_dell_anello("property <length> distanza-lato: 12px; // distanza: 3px").is_empty());
    assert!(distanze_dell_anello("Anello { dentro: true; }").is_empty());
}

#[test]
fn nessuna_distanza_anello_numerica() {
    // L'anello ha tre modi con nome (`fuori`, `dentro`, `stretto`): nessun `distanza:` a numero.
    let mut trovate = Vec::new();
    for percorso in file_slint() {
        let testo = std::fs::read_to_string(&percorso).expect("file .slint leggibile");
        for n in distanze_dell_anello(&testo) {
            trovate.push(format!("{}:{n}", percorso.display()));
        }
    }
    assert!(trovate.is_empty(), "`distanza:` scritta a mano (usare `dentro`, `stretto` o niente):\n{}", trovate.join("\n"));
}

/// Eccezioni con nome del recinto delle misure (`ui_senza_misure_a_mano`): `(file relativo ai
/// crate, frammento della violazione, quante volte scatta, motivo)`. Una violazione è esente se è
/// in quel file e il suo testo contiene il frammento; il numero dev'essere esatto. Le note «Task N»
/// dicono quale task del giro grafico le toglie.
const ECCEZIONI_MISURE: &[(&str, &str, usize, &str)] = &[
    // Glifi disegnati a pixel, non componenti: la forma è la misura.
    ("assistente/ui/componenti.slint", "border-radius: 2px", 1, "glifo della batteria: contorno 17 × 8"),
    ("assistente/ui/componenti.slint", "border-radius: 1px", 1, "glifo della batteria: riempimento"),
    ("assistente/ui/componenti.slint", "border-top-right-radius: 1px", 1, "glifo della batteria: punta"),
    ("assistente/ui/componenti.slint", "border-bottom-right-radius: 1px", 1, "glifo della batteria: punta"),
    ("assistente/ui/guscio/segno_livello.slint", "border-radius: 1px", 1, "segno del livello «informazione»: trattino 11 × 2"),
    ("assistente/ui/pillola.slint", "border-radius: 3px", 1, "barra del volume della pillola: 40 × 6, raggio metà altezza"),
    ("assistente/ui/pillola.slint", "Tema.caldo-2", 1, "occhi: il bagliore dell'allerta ha la tinta degli occhi"),
    // Barre e tracce sottili: il raggio è metà dello spessore (2 su 4, 1,5 su 3).
    ("assistente/ui/impianti/misure.slint", "border-radius: 2px", 4, "tracce da 4 px delle misure e del volume: raggio metà spessore"),
];

/// Il primo letterale `px` diverso da zero in un valore, se c'è. `0px` è «niente», non una
/// misura. Un `Tema.x` o un'espressione senza `px` non conta.
fn px_a_mano(valore: &str) -> Option<String> {
    let c: Vec<char> = valore.chars().collect();
    let mut j = 0;
    while j < c.len() {
        // Un numero (anche negativo o decimale) non attaccato a un nome (`filo-1`, `a_2`).
        let nel_nome = j > 0
            && (c[j - 1].is_alphanumeric()
                || c[j - 1] == '_'
                || c[j - 1] == '.'
                || (c[j - 1] == '-' && j >= 2 && c[j - 2].is_alphabetic()));
        if c[j].is_ascii_digit() && !nel_nome {
            let mut f = j;
            while f < c.len() && (c[f].is_ascii_digit() || c[f] == '.') {
                f += 1;
            }
            let numero: String = c[j..f].iter().collect();
            let seguito_da_px = c[f..].iter().take(2).collect::<String>() == "px";
            if seguito_da_px && numero.parse::<f64>().is_ok_and(|n| n != 0.0) {
                return Some(format!("{numero}px"));
            }
            j = f;
        } else {
            j += 1;
        }
    }
    None
}

/// Le misure scritte a mano in un testo `.slint` intero: `(riga di partenza, istruzione)`.
/// Le proprietà di misura sono `font-size`, `letter-spacing`, `border-width`, ogni `…-radius` e
/// il `raggio` dei componenti. Il valore va dai due punti al `;`, anche su più righe (il commento
/// `//` è tolto prima), e la riga è quella in cui comincia la proprietà.
fn misure_nel_testo(testo: &str) -> Vec<(usize, String)> {
    let pulito: String = testo.lines().map(senza_commento).collect::<Vec<_>>().join("\n");
    let mut trovate = Vec::new();
    for chiave in ["font-size:", "radius:", "letter-spacing:", "border-width:", "raggio:"] {
        for (i, _) in pulito.match_indices(chiave) {
            // Il nome intero della proprietà: risale finché i caratteri sono di un identificatore.
            let inizio = pulito[..i]
                .char_indices()
                .rev()
                .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '-' || *c == '_'))
                .map_or(0, |(p, c)| p + c.len_utf8());
            let nome = &pulito[inizio..i + chiave.len()];
            // `radius:` vale solo come `…-radius:`; `raggio:` solo se è proprio quel nome.
            if (chiave == "radius:" && !nome.ends_with("-radius:")) || (chiave == "raggio:" && nome != chiave) {
                continue;
            }
            let valore = pulito[i + chiave.len()..].split(';').next().unwrap_or("");
            if px_a_mano(valore).is_some() {
                let riga = pulito[..i].matches('\n').count() + 1;
                trovate.push((riga, format!("{nome} {}", valore.split_whitespace().collect::<Vec<_>>().join(" "))));
            }
        }
    }
    trovate.sort();
    trovate
}

#[test]
fn riconosce_le_misure_a_mano() {
    let a_mano = |t: &str| !misure_nel_testo(t).is_empty();
    assert!(a_mano("font-size: 18px;"));
    assert!(a_mano("letter-spacing: -0.27px;"));
    assert!(a_mano("border-width: errore != \"\" ? 2px : 1px;"));
    assert!(a_mano("border-width: Tema.sul-pixel(1.5px);"));
    assert!(!a_mano("border-radius: root.h / 2;"));
    assert!(!a_mano("border-width: root.scelta ? Tema.filo-1 : 0px;"));
    assert!(!a_mano("font-size: root.numerica ? Tema.testo-valore : Tema.testo-corpo;"));
    // Un nome di token che contiene una cifra non è un letterale.
    assert!(!a_mano("border-width: Tema.filo-1;"));
    assert!(!a_mano("height: 18px; font-size: Tema.testo-piccolo;"));
    // Un `raggio` con un altro nome (`alto-raggio`) non è la proprietà dei componenti.
    assert!(!a_mano("alto-raggio: 20px;"));
}

#[test]
fn misure_a_mano_anche_a_capo_e_nel_raggio() {
    // Un valore che va a capo prima del `;` è ancora il valore della proprietà.
    assert_eq!(misure_nel_testo("font-size: tessera ? Tema.testo-tessera\n    : 18px;\n").len(), 1);
    assert_eq!(misure_nel_testo("letter-spacing: a ? Tema.x\n    : (b ? Tema.y\n    : -0.27px);").len(), 1);
    // Anche la proprietà `raggio:` dei componenti e le varianti `border-*-radius:`.
    assert_eq!(misure_nel_testo("if x: Anello { raggio: 20px; }").len(), 1);
    assert_eq!(misure_nel_testo("border-top-right-radius: 1px;").len(), 1);
    // La riga della proprietà è quella di partenza.
    assert_eq!(misure_nel_testo("a;\nfont-size: x\n  : 18px;")[0].0, 2);
    // Niente falsi positivi: token, zero, commento, misure di altre proprietà.
    assert!(misure_nel_testo("font-size: x\n    : Tema.testo-valore;\nheight: 18px;").is_empty());
    assert!(misure_nel_testo("border-radius: Tema.raggio-xl; // era 16px").is_empty());
    assert!(misure_nel_testo("raggio: Tema.raggio-carta;\nborder-width: 0px;").is_empty());
}

#[test]
fn ui_senza_misure_a_mano() {
    // Giro grafico, Task 1: raggi, corpi, tracking e bordi stanno solo in tema.slint, come
    // token. Fuori, né un letterale `px` in `font-size`, `border-radius`, `letter-spacing` e
    // `border-width`, né la tavolozza grezza (`caldo-*`, `petalo-*`) o i colori dei dispositivi
    // accesi (`luce-accesa`, `presa-accesa`) usati per dire uno stato. Le eccezioni stanno, con
    // nome e motivo, in `ECCEZIONI_MISURE`; una eccezione che non scatta più è un errore (la
    // lista non deve invecchiare).
    let radice = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("cartella dei crate").to_path_buf();
    let mut trovati = Vec::new();
    let mut usate = vec![0usize; ECCEZIONI_MISURE.len()];
    for percorso in file_slint() {
        // Percorso relativo ai crate, senza `..`: `assistente/ui/pillola.slint`, `gestione/ui/…`.
        let nome = percorso.to_string_lossy().replace('\\', "/").replace("assistente/../gestione", "gestione");
        let nome = nome.strip_prefix(&radice.to_string_lossy().replace('\\', "/")).unwrap_or(&nome).trim_start_matches('/').to_string();
        if nome == "assistente/ui/tema.slint" {
            continue;
        }
        let testo = std::fs::read_to_string(&percorso).expect("file .slint leggibile");
        let mut violazioni: Vec<(usize, String)> = misure_nel_testo(&testo);
        for (n, riga) in testo.lines().enumerate() {
            let codice = senza_commento(riga);
            for tavolozza in ["Tema.caldo-", "Tema.petalo-", "Tema.luce-accesa", "Tema.presa-accesa"] {
                if codice.contains(tavolozza) {
                    violazioni.push((n + 1, format!("colore grezzo {tavolozza}… {}", codice.trim())));
                }
            }
        }
        // Ogni violazione cerca la sua eccezione (file uguale, frammento contenuto).
        for (riga, testo_violazione) in violazioni {
            let esente = ECCEZIONI_MISURE.iter().position(|(file, frammento, _, _)| *file == nome && testo_violazione.contains(frammento));
            match esente {
                Some(k) => usate[k] += 1,
                None => trovati.push(format!("{nome}:{riga}: {testo_violazione}")),
            }
        }
    }
    // Ogni eccezione scatta esattamente quante volte dichiarato: né di meno (è invecchiata) né
    // di più (si è infilata una riga nuova sotto la sua ombra).
    let sbagliate: Vec<String> = ECCEZIONI_MISURE
        .iter()
        .zip(&usate)
        .filter(|((_, _, attese, _), trovate)| attese != *trovate)
        .map(|((file, frammento, attese, _), trovate)| format!("{file}: «{frammento}» scatta {trovate} volte, attese {attese}"))
        .collect();
    assert!(trovati.is_empty(), "misure o colori grezzi fuori da tema.slint:\n{}", trovati.join("\n"));
    assert!(sbagliate.is_empty(), "eccezioni da aggiornare:\n{}", sbagliate.join("\n"));
}

/// I vecchi nomi dei grigi e il nome canonico di ognuno (Giro grafico, Task 11c, FE B1): erano
/// alias di `g1`…`g4` e `filo`; chi li usava ora scrive il grigio.
const ALIAS_DEI_GRIGI: &[(&str, &str)] = &[
    ("scheda-sopra", "g2"),
    ("scheda-attiva", "g3"),
    ("vetro-bordo", "filo"),
    ("card-fondo", "g1"),
    ("riquadro-fondo", "g1"),
    ("neutro-fondo", "g3"),
    ("neutro-sopra", "g4"),
];

/// Dove nel codice (senza commenti) compare `Tema.{nome}` come nome intero (`Tema.g1` non è
/// `Tema.g10`).
fn usi_del_token(codice: &str, nome: &str) -> usize {
    let cerca = format!("Tema.{nome}");
    codice
        .match_indices(&cerca)
        .filter(|(i, _)| !codice[i + cerca.len()..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .count()
}

#[test]
fn riconosce_gli_usi_di_un_token() {
    assert_eq!(usi_del_token("a: Tema.g1; b: Tema.g10; c: Tema.g1-x;", "g1"), 1);
    assert_eq!(usi_del_token("Tema.card-fondo", "card-fondo"), 1);
    assert_eq!(usi_del_token("", "g1"), 0);
}

#[test]
fn un_nome_per_grigio() {
    // Giro grafico, Task 11c (FE B1): un grigio ha un nome solo. Gli alias di ruolo (`scheda-sopra`,
    // `scheda-attiva`, `vetro-bordo`, `card-fondo`, `riquadro-fondo`, `neutro-fondo`, `neutro-sopra`)
    // non esistono più: né definiti in tema.slint né usati altrove (assistente e gestione).
    let mut trovati = Vec::new();
    for percorso in file_slint() {
        let testo = std::fs::read_to_string(&percorso).expect("file .slint leggibile");
        let codice = senza_commenti(&testo);
        for (alias, canonico) in ALIAS_DEI_GRIGI {
            let usi = usi_del_token(&codice, alias);
            if usi > 0 {
                trovati.push(format!("{}: {usi} usi di Tema.{alias} (scrivere Tema.{canonico})", percorso.display()));
            }
            if codice.contains(&format!("<color> {alias}:")) {
                trovati.push(format!("{}: definisce ancora il token {alias}", percorso.display()));
            }
        }
    }
    assert!(trovati.is_empty(), "alias dei grigi ancora vivi:\n{}", trovati.join("\n"));
}

#[test]
fn sovrapposizioni_raggio_menu() {
    // Giro grafico, Task 11c (FE B7): il menu «⋯», il suo sottomenu «Schermo», il popup di `Scelta`
    // e le sovrapposizioni delle Impostazioni (scelta dell'icona, conferma in linea, conferma nella
    // card) hanno lo stesso fondo (`menu-fondo`) e lo stesso raggio: `raggio-menu`, non il `raggio-l`
    // o `raggio-m` o `raggio-xl` di chi li ha scritti per primo.
    assert_eq!(lunghezza_del_token(&tema_slint(), "raggio-menu"), 12.0);
    let mut viste = 0;
    let mut storte = Vec::new();
    for percorso in file_slint() {
        let testo = std::fs::read_to_string(&percorso).expect("file .slint leggibile");
        let codice = senza_commenti(&testo);
        let righe: Vec<&str> = codice.lines().collect();
        for (i, riga) in righe.iter().enumerate() {
            if riga.trim() != "background: Tema.menu-fondo;" {
                continue;
            }
            viste += 1;
            // Il raggio dello stesso rettangolo: poche righe prima o dopo il fondo.
            let finestra = &righe[i.saturating_sub(6)..(i + 4).min(righe.len())];
            let raggi: Vec<&str> = finestra.iter().map(|r| r.trim()).filter(|r| r.starts_with("border-radius:")).collect();
            if raggi != ["border-radius: Tema.raggio-menu;"] {
                storte.push(format!("{}:{}: {raggi:?}", percorso.display(), i + 1));
            }
        }
    }
    assert_eq!(viste, 6, "i sei fondi di sovrapposizione (menu, Schermo, Scelta, SceltaIcona, due conferme)");
    assert!(storte.is_empty(), "sovrapposizioni senza `Tema.raggio-menu`:\n{}", storte.join("\n"));
}

#[test]
fn fascia_del_cursore_dal_tema() {
    // Giro grafico, Task 11c: nel piano B di Gestione (testo semplice) il testo lascia a destra la
    // fascia della barra di scorrimento; i suoi 12 px sono un token di `Tema`, non un letterale.
    assert_eq!(lunghezza_del_token(&tema_slint(), "fascia-cursore"), 12.0);
    let cornice = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../gestione/ui/cornice.slint")).expect("cornice di gestione leggibile");
    let codice = senza_commenti(&cornice);
    let flick = &codice[codice.find("piano-flick := Flickable").expect("il Flickable del piano B")..];
    let flick = &flick[..flick.find("content-height").expect("la sua altezza")];
    assert!(flick.contains("width: parent.width - Tema.fascia-cursore;"), "la fascia del piano B non usa il token: {flick}");
}

#[test]
fn codice_morto_tolto() {
    // Giro grafico, Task 11c: l'insieme `claude_ripiego` (solo scritto, mai letto fuori dai test),
    // la rilettura della raggiungibilità che lo teneva e il campo `nota` di `RigaModuloUi` (sempre
    // vuoto da quando la riga non dice più il ripiego) non esistono più.
    let leggi = |file: &str| std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
    for file in ["src/ponte.rs", "src/ponte/con_claude.rs"] {
        let testo = leggi(file);
        for morto in ["claude_ripiego", "claude_rileggi_ripiego", "fn raggiungibili", "ISTANTANEE_PROVA", "RAGGIUNGIBILE_PROVA"] {
            assert!(!testo.contains(morto), "{file} ha ancora «{morto}»");
        }
    }
    let voci = leggi("ui/voci.slint");
    let inizio = voci.find("export struct RigaModuloUi {").expect("RigaModuloUi");
    let struttura = &voci[inizio..inizio + voci[inizio..].find("\n}").expect("fine della struttura")];
    assert!(!senza_commenti(struttura).contains("nota:"), "RigaModuloUi ha ancora il campo nota");
    assert!(!senza_commenti(&leggi("ui/impianti/elenco_dettaglio.slint")).contains("riga.nota"), "il dettaglio legge ancora riga.nota");
    assert!(!leggi("src/moduli/pagina_agenti.rs").contains("nota: \"\".into()"), "pagina_agenti scrive ancora la nota vuota");
}

/// Il sorgente delle Impostazioni senza i commenti.
fn impostazioni_slint() -> String {
    let testo = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/impostazioni.slint")).expect("impostazioni.slint leggibile");
    senza_commenti(&testo)
}

#[test]
fn errori_in_rosa() {
    // Giro grafico, Task 9 (FE A2): l'errore delle Impostazioni è `errore` (il rosa), mai
    // `caldo-1` («ti aspetta») o `caldo-2` («al lavoro»); l'esito positivo è `fatto`; il pallino di
    // `Stato` dice `fatto`, `aspetta` ed `errore`. Il recinto del Task 1 non ha più eccezioni
    // «Task 9».
    let codice = impostazioni_slint();
    for vietato in ["Tema.caldo-", "Tema.presa-accesa", "Tema.luce-accesa", "Tema.attenzione", "Tema.bloccante"] {
        assert!(!codice.contains(vietato), "impostazioni.slint usa ancora «{vietato}»");
    }
    // Tredici testi d'errore (elenco, conferma di rimozione, modulo, due righe dei collegamenti, il
    // loro esito, avvisi e esiti di Claude e della chiave, le due soglie, il file non salvato,
    // «Cancella lo storico» non riuscita: H1 Task 8, SG2, l'esito di Account Google: H3 Task 4) e il pallino di `Stato`.
    assert_eq!(codice.matches("Tema.errore").count(), 16, "i punti d'errore");
    assert_eq!(codice.matches("Tema.aspetta").count(), 1, "il pallino «attesa»");
    assert!(codice.matches("Tema.fatto").count() >= 2, "il pallino «ok» e l'esito della prova");
    assert!(
        !ECCEZIONI_MISURE.iter().any(|(_, _, _, motivo)| motivo.contains("Task 9")),
        "il recinto ha ancora eccezioni «Task 9»"
    );
}

#[test]
fn rosa_leggibile() {
    // Il rosa dell'errore, a 13 px (corpo del testo d'errore), si legge sui fondi delle Impostazioni:
    // la finestra, la carta g1 e il fondo dei menu (la conferma di «Togli»).
    let tema = tema_slint();
    for fondo in ["nero", "g1", "menu-fondo"] {
        let c = contrasto(&colore_del_token(&tema, "errore"), &colore_del_token(&tema, fondo));
        assert!(c >= 4.5, "errore su {fondo}: {c:.2}:1");
    }
}

#[test]
fn una_sola_traccia_delle_etichette() {
    // Giro grafico, Task 9: il tracking delle etichette mono è uno solo, `traccia-etichetta`
    // (.08em di 11 px); `etichetta-spaziatura` (0,77) non esiste più, in nessun file.
    let tema = tema_slint();
    assert!(tema.contains("out property <length> traccia-etichetta: 0.88px;"), "il token unico");
    assert!(!tema.contains("etichetta-spaziatura"), "tema.slint ha ancora l'alias");
    for percorso in file_slint() {
        let testo = std::fs::read_to_string(&percorso).expect("leggibile");
        assert!(!testo.contains("etichetta-spaziatura"), "{} usa ancora l'alias", percorso.display());
    }
    // EtichettaMono, la carta e il permesso scrivono il token unico.
    let mono = componente_slint("componenti.slint", "EtichettaMono");
    assert!(mono.contains("letter-spacing: Tema.traccia-etichetta;"), "EtichettaMono");
    // La carta e il permesso: l'assenza dell'alias non basta, devono scrivere il token unico.
    for file in ["guscio/carta.slint", "guscio/permesso.slint"] {
        let testo = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("ui").join(file)).expect("leggibile");
        assert!(senza_commenti(&testo).contains("Tema.traccia-etichetta"), "{file} non scrive Tema.traccia-etichetta");
    }
}

#[test]
fn misure_slint_e_rust() {
    // FE10: le misure che Rust usa per posizione, ritaglio e scarti degli occhi coincidono con
    // quelle di faccia.slint, pillola.slint e pannello.slint (prima: solo debug_assert all'avvio).
    piattaforma_di_prova();
    let pillola = Pillola::new().expect("pillola creata col backend di prova");
    assert_eq!(pillola.get_margine_aura(), finestre::MARGINE_AURA, "margine attorno alla pillola");
    // Ridisegno F4, Task 3 (spec §5.8): orecchie di 10 come l'isola del pannello, riposo 116 × 32,
    // bloccante 540 × 40, finestra = bloccante + orecchie + margine.
    assert_eq!(pillola.get_orecchio(), finestre::ORECCHIO, "orecchie della pillola");
    assert_eq!(finestre::ORECCHIO, 10.0);
    assert_eq!((pillola.get_larghezza_riposo(), pillola.get_altezza_riposo()), (116.0, 32.0));
    assert_eq!((pillola.get_larghezza_bloccante(), pillola.get_altezza_bloccante()), (540.0, 40.0));
    assert_eq!(pillola.get_altezza_attenzione(), 36.0);
    assert_eq!(
        pillola.get_larghezza_finestra(),
        540.0 + 2.0 * finestre::ORECCHIO + 2.0 * finestre::MARGINE_AURA,
        "finestra: bloccante, orecchie e margine"
    );
    assert_eq!(
        (pillola.get_larghezza_riposo(), pillola.get_altezza_riposo()),
        (finestre::LARGHEZZA_PILLOLA, finestre::ALTEZZA_PILLOLA),
        "pillola a riposo"
    );
    assert_eq!(
        (pillola.get_larghezza_attenzione(), pillola.get_altezza_attenzione()),
        (finestre::LARGHEZZA_ATTENZIONE, finestre::ALTEZZA_ATTENZIONE),
        "pillola che chiama"
    );
    // Ridisegno F4, Task 4: attività e fatto alti 36, larghi fermi per tipo.
    assert_eq!(
        (pillola.get_larghezza_attivita(), pillola.get_larghezza_fatto(), pillola.get_altezza_attivita()),
        (finestre::LARGHEZZA_ATTIVITA, finestre::LARGHEZZA_FATTO, finestre::ALTEZZA_ATTIVITA),
        "attività e fatto"
    );
    assert_eq!(finestre::ALTEZZA_ATTIVITA, 36.0);
    assert_eq!(
        (pillola.get_larghezza_bloccante(), pillola.get_altezza_bloccante()),
        (finestre::LARGHEZZA_BLOCCANTE, finestre::ALTEZZA_BLOCCANTE),
        "pillola bloccante"
    );
    assert_eq!(
        (pillola.get_larghezza_finestra(), pillola.get_altezza_finestra()),
        (finestre::LARGHEZZA_FINESTRA_PILLOLA, finestre::ALTEZZA_FINESTRA_PILLOLA),
        "finestra della pillola"
    );
    assert_eq!(
        (pillola.get_scarto_occhi_attenzione(), pillola.get_scarto_occhi_attenzione_y()),
        finestre::SCARTO_OCCHI_ATTENZIONE,
        "occhi della pillola che chiama"
    );
    assert_eq!(
        (pillola.get_scarto_occhi_bloccante(), pillola.get_scarto_occhi_bloccante_y()),
        finestre::SCARTO_OCCHI_BLOCCANTE,
        "occhi della pillola bloccante"
    );
    assert_eq!(
        (pillola.get_larghezza_linea(), pillola.get_altezza_linea()),
        (sistema::ritirata::LARGHEZZA_LINEA, sistema::ritirata::ALTEZZA_LINEA),
        "linea della ritirata"
    );

    // Ridisegno F1: finestra 820 × 340 (isola 800 più le orecchie), riga alta 44.
    let pannello = Pannello::new().expect("pannello creato col backend di prova");
    assert_eq!(pannello.get_larghezza_finestra(), finestre::LARGHEZZA_FINESTRA_PANNELLO, "finestra del pannello");
    assert_eq!(pannello.get_larghezza_finestra(), 820.0);
    assert_eq!(pannello.get_larghezza_isola(), finestre::LARGHEZZA_PANNELLO, "isola del pannello");
    assert_eq!(pannello.get_altezza_pannello(), finestre::ALTEZZA_PANNELLO, "altezza del pannello");
    assert_eq!(pannello.get_altezza_pannello(), 340.0);
    assert_eq!(pannello.get_altezza_riga(), finestre::ALTEZZA_RIGA_PANNELLO, "riga alta del pannello");
    assert_eq!(pannello.get_altezza_riga(), 44.0);
    // Il corpo: 752 × 224 a (34, 44), tutto per la vista (Task 10).
    assert_eq!((pannello.get_centro_x(), pannello.get_centro_y(), pannello.get_centro_l()), (34.0, 44.0, 752.0));
    assert_eq!(pannello.get_centro_a(), 224.0);
    drop((pillola, pannello));
}

#[test]
fn misura_rust_come_slint() {
    // La misura dei testi in Rust (somma degli avanzamenti) sta entro `MARGINE` dalla resa di Slint.
    use crate::moduli::misura::{larghezza, Stile, MARGINE};
    piattaforma_di_prova();
    let misura = crate::MisuraTesto::new().expect("misura creata col backend di prova");
    let stili = [Stile::Titolo, Stile::TitoloNumerico, Stile::Riga, Stile::Etichetta, Stile::Capsula];
    let testi = [
        "Tutto regolare.",
        "4 luci accese",
        "AGENTI",
        "Al lavoro",
        "88:88:88",
        "Collega Claude",
        "7 giorni 61 %",
        "Perché è già così? Àèìòù",
    ];
    for (indice, stile) in stili.into_iter().enumerate() {
        for testo in testi {
            misura.set_testo(testo.into());
            misura.set_stile(indice as i32);
            let slint = misura.get_larghezza();
            let rust = larghezza(testo, stile);
            assert!(
                (rust - slint).abs() <= MARGINE,
                "«{testo}» {stile:?}: Rust {rust}, Slint {slint}"
            );
        }
    }
}

#[test]
fn linea_riempita_a_meta() {
    // M2 Task 5: a pillola ritirata con riempimento 0.5 il riempimento è largo metà linea (150 px);
    // senza avanzamento (1.0) è tutta la linea, come in M1.
    piattaforma_di_prova();
    let pillola = Pillola::new().expect("pillola creata col backend di prova");
    pillola.set_ritirata(true);
    assert_eq!(pillola.get_larghezza_riempimento(), sistema::ritirata::LARGHEZZA_LINEA, "linea piena di partenza");
    pillola.set_riempimento_linea(0.5);
    assert_eq!(pillola.get_larghezza_riempimento(), 150.0, "riempimento a metà");
    pillola.set_riempimento_linea(0.0);
    assert_eq!(pillola.get_larghezza_riempimento(), 0.0, "riempimento vuoto");
}

mod accessibilita {
    //! FE13/FE16: ruoli, nomi e stati che Narrator legge (UI Automation li riceve da AccessKit).
    use super::{etichetta_col_fuoco, piattaforma_di_prova, righe_coda_da_voci, tasto};
    use crate::{
        AspettoPillolaUi, FinestraImpostazioni, LivelloUi, Pannello, Pillola, PulsanteUi, SchedaBarraUi,
        VoceAttesaUi,
    };
    use i_slint_backend_testing::{AccessibleRole, ElementHandle};
    use slint::{ComponentHandle, Model, ModelRc, VecModel};

    fn elemento(radice: &impl i_slint_backend_testing::ElementRoot, nome: &str) -> ElementHandle {
        ElementHandle::find_by_accessible_label(radice, nome)
            .next()
            .unwrap_or_else(|| panic!("nessun elemento accessibile «{nome}»"))
    }

    /// Un pannello aperto nel backend di prova (finestra finta): le parti create con `if` e `for`
    /// esistono solo in una finestra mostrata.
    fn pannello() -> Pannello {
        let p = Pannello::new().expect("pannello");
        // Tab nella Panoramica: l'ordine lo calcola Rust, come nel pannello vero.
        crate::pannello::collega_fuoco(&p);
        // La tastiera della ricerca; Alt vero è spento (i test non leggono la tastiera di chi li
        // lancia), i test di AltGr lo accendono con `alt_premuto`.
        crate::pannello::collega_tastiera(&p);
        p.on_alt_premuto(|| false);
        // Dove sta una voce fra le attese, come lo dice il ponte (`indice_voce` sul modello).
        let debole = p.as_weak();
        p.on_indice_voce(move |id| debole.upgrade().map_or(-1, |p| crate::pannello::indice_voce(&p.get_attese(), &id)));
        // Chi entra nella Coda dalla Panoramica («+N», «Apri») la trova con una riga per voce,
        // com'era prima delle intestazioni e dei gruppi (senza ponte nessuno scrive le righe).
        let debole = p.as_weak();
        // La risposta è per id, come quella del ponte (`indice_riga_voce`): mai l'identità.
        p.on_riga_di_voce(move |i| {
            let Some(p) = debole.upgrade() else { return -1 };
            if p.get_righe_coda().row_count() == 0 {
                righe_coda_da_voci(&p, p.get_attese());
            }
            let voce = usize::try_from(i).ok().and_then(|i| p.get_attese().row_data(i));
            voce.map_or(-1, |v| crate::pannello::indice_riga_voce(&p.get_righe_coda(), &v.id))
        });
        // Lo stesso per chi cambia vista da sé: la Coda trova le righe delle voci di adesso (se un
        // test le ha già scritte lui, restano le sue).
        let debole = p.as_weak();
        p.on_vista_cambiata(move || {
            if let Some(p) = debole.upgrade().filter(|p| p.get_vista() == "coda" && p.get_righe_coda().row_count() == 0) {
                righe_coda_da_voci(&p, p.get_attese());
            }
        });
        p.set_aperto(true);
        p.show().expect("pannello mostrato nel backend di prova");
        p
    }

    /// Le schede della barra di un registro coi quattro moduli di F1 (Panoramica, Agenti, Casa, PC,
    /// Collegamenti; senza la Musica di Windows), con la vista `vista` aperta.
    fn schede_di(vista: &str) -> ModelRc<SchedaBarraUi> {
        let registro = crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::di_f1());
        ModelRc::new(VecModel::from(crate::pannello::schede_ui(&registro, vista)))
    }

    fn schede() -> ModelRc<SchedaBarraUi> {
        schede_di("panoramica")
    }

    /// Ridisegno F1, Task 3: l'ordine del registro mette Agenti per primo dopo la Panoramica; i
    /// nomi per Narrator dicono la posizione («scheda 2 di 5»).
    #[test]
    fn dock_e_puntini_sono_schede_con_lo_stato() {
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        let panoramica = elemento(&p, "Panoramica, scheda 1 di 5");
        assert_eq!(panoramica.accessible_role(), Some(AccessibleRole::Tab));
        assert_eq!(panoramica.accessible_item_selected(), Some(true));
        let agenti = elemento(&p, "Agenti, scheda 2 di 5");
        assert_eq!(agenti.accessible_role(), Some(AccessibleRole::Tab));
        assert_eq!(agenti.accessible_item_selected(), Some(false));
        let casa = elemento(&p, "Casa, scheda 3 di 5");
        assert_eq!(casa.accessible_item_selected(), Some(false));
        // Ridisegno F1, Task 8: niente più puntini dei layout.
        assert!(ElementHandle::find_by_accessible_label(&p, "Layout della Panoramica").next().is_none());
        assert_eq!(elemento(&p, "Pannello di ItsyHome").accessible_role(), Some(AccessibleRole::Groupbox));
        // La vista `agenti` è la scheda Agenti.
        p.set_vista("agenti".into());
        assert_eq!(elemento(&p, "Agenti, scheda 2 di 5").accessible_item_selected(), Some(true));
    }

    /// Ridisegno F3, Task 4a (m6): lo stile «etichetta» di `MisuraTesto` è proprio un
    /// `EtichettaMono`, lo stesso componente con cui si disegnano il nome della scheda e quello della
    /// carta: la misura di Rust (`Stile::Etichetta`) è la sua, per «AGENTI», «COLLEGAMENTI», «SCENE».
    #[test]
    fn etichetta_mono_come_stile_etichetta() {
        use crate::moduli::misura::{larghezza, Stile, MARGINE};
        piattaforma_di_prova();
        let misura = crate::MisuraTesto::new().expect("misura creata col backend di prova");
        misura.set_stile(3);
        assert_eq!(ElementHandle::find_by_element_type_name(&misura, "EtichettaMono").count(), 1, "lo stile 3 misura un EtichettaMono");
        for testo in ["AGENTI", "COLLEGAMENTI", "SCENE"] {
            misura.set_testo(testo.into());
            let (slint, rust) = (misura.get_larghezza(), larghezza(testo, Stile::Etichetta));
            assert!((rust - slint).abs() <= MARGINE, "«{testo}»: Rust {rust}, Slint {slint}");
            assert!(slint > 20.0, "«{testo}» ha una larghezza vera: {slint}");
        }
        // Gli altri stili non lo usano per misurare (nessun doppio testo che pesa sulla misura).
        misura.set_stile(0);
        misura.set_testo("AGENTI".into());
        assert!((misura.get_larghezza() - larghezza("AGENTI", Stile::Titolo)).abs() <= MARGINE);

        // Chi disegna il nome della scheda e della carta usa lo stesso componente.
        let p = pannello();
        p.set_schede(schede());
        let registro = crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::di_f1());
        p.set_moduli(ModelRc::new(VecModel::from(registro.moduli_ui())));
        let nomi = ElementHandle::find_by_element_type_name(&p, "EtichettaMono").count();
        // 5 nomi di scheda (invisibili o no sono nell'albero) e 4 nomi di carta.
        assert!(nomi >= 9, "scheda e carta usano EtichettaMono: {nomi}");
        // Ma nessuno è un secondo nome per Narrator: il nome lo dà la scheda o la carta.
        for nome in ["PANORAMICA", "AGENTI", "CASA", "PC", "COLLEG.", "COLLEGAMENTI"] {
            assert!(ElementHandle::find_by_accessible_label(&p, nome).next().is_none(), "«{nome}» non è un nome per Narrator");
        }
    }

    /// Ridisegno F3, Task 4a: i filtri della Casa che non sono una stanza hanno la loro icona:
    /// Preferiti la stella, Luci accese la lampadina, Tutta la casa e «Altro» la casa; le scene la
    /// loro. I codici negativi (`pagina_casa::ICONA_*`) cadevano tutti sulla casa.
    #[test]
    fn icone_dei_filtri_della_casa() {
        use crate::moduli::pagina_casa::{ICONA_ALTRO, ICONA_LUCI, ICONA_PREFERITI, ICONA_TUTTA};
        use crate::Icone;
        piattaforma_di_prova();
        let p = Pannello::new().expect("pannello");
        let icone = p.global::<Icone>();
        let di = |codice: i32| icone.invoke_di_stanza(codice);
        assert!(di(ICONA_PREFERITI) == icone.get_stella(), "Preferiti: la stella");
        assert!(di(ICONA_LUCI) == icone.get_luce(), "Luci accese: la lampadina");
        assert!(di(ICONA_TUTTA) == icone.get_casa(), "Tutta la casa: la casa");
        assert!(di(ICONA_ALTRO) == icone.get_casa(), "Altro: la casa");
        assert!(di(-2) == icone.get_scena(), "le scene");
        // Tre icone diverse fra loro (nessuna cade sul resto).
        assert!(di(ICONA_PREFERITI) != di(ICONA_LUCI) && di(ICONA_LUCI) != di(ICONA_TUTTA) && di(ICONA_PREFERITI) != di(ICONA_TUTTA));
        // Una stanza vera: la sua, dall'indice.
        assert!(di(0) == icone.get_stanze().row_data(0).expect("la prima stanza"));
        assert!(di(0) != di(1));
    }

    /// Ridisegno F1, Task 6: nella barra le schede (ruolo Tab, i nomi del modello), la ricerca
    /// («Cerca, Ctrl K») e il volume («Volume 40 %») sono pulsanti; Tab dalle schede
    /// arriva a ricerca, volume e «⋯», nell'ordine.
    #[test]
    fn barra_con_schede_ricerca_e_volume() {
        use slint::platform::Key;
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.set_volume_disponibile(true);
        p.set_volume(0.4);
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        for nome in ["Panoramica, scheda 1 di 5", "Agenti, scheda 2 di 5", "Casa, scheda 3 di 5", "PC, scheda 4 di 5", "Collegamenti, scheda 5 di 5"] {
            assert_eq!(elemento(&p, nome).accessible_role(), Some(AccessibleRole::Tab), "{nome}");
        }
        let cerca = elemento(&p, "Cerca, Ctrl K");
        assert_eq!(cerca.accessible_role(), Some(AccessibleRole::Button));
        let volume = elemento(&p, "Volume 40 %");
        assert_eq!(volume.accessible_role(), Some(AccessibleRole::Button));
        // Barra in fondo: ricerca a sinistra, volume a destra, schede al centro.
        let y = cerca.absolute_position().y;
        assert!(y > 340.0 - 64.0 && y + cerca.size().height <= 340.0, "ricerca nella barra: {y}");
        assert!(cerca.absolute_position().x < 100.0 && volume.absolute_position().x > 700.0);
        let agenti = elemento(&p, "Agenti, scheda 2 di 5");
        let centro_schede = (elemento(&p, "Panoramica, scheda 1 di 5").absolute_position().x
            + elemento(&p, "Collegamenti, scheda 5 di 5").absolute_position().x
            + 36.0)
            / 2.0;
        assert!((centro_schede - 410.0).abs() <= 1.0, "schede centrate: {centro_schede}");
        assert!(agenti.absolute_position().y > 340.0 - 64.0);

        // Panoramica senza carte (ridisegno F1, Task 8: una scheda per Tab) → le cinque schede →
        // ricerca → volume → «⋯».
        for nome in ["Panoramica, scheda 1 di 5", "Agenti, scheda 2 di 5", "Casa, scheda 3 di 5", "PC, scheda 4 di 5", "Collegamenti, scheda 5 di 5"] {
            tasto(&p, Key::Tab);
            assert_eq!(etichetta_col_fuoco(&p), nome);
        }
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Cerca, Ctrl K");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Volume 40 %");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Altre opzioni");
        // E indietro.
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Volume 40 %");
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Cerca, Ctrl K");
        // Invio sulla ricerca apre il velo (F5, Task 2), non cambia pagina; Esc riporta il fuoco qui.
        tasto(&p, Key::Return);
        assert!(p.get_ricerca_aperta());
        assert_eq!(p.get_vista(), "panoramica");
        tasto(&p, Key::Escape);
        assert!(!p.get_ricerca_aperta());
        assert_eq!(etichetta_col_fuoco(&p), "Cerca, Ctrl K");
    }

    /// Il pulsante del volume: clic = muto sì/no; la rotella in su ±2 punti per scatto (con
    /// l'impostazione accesa), fermo al limite; spenta l'impostazione la rotella passa.
    #[test]
    fn volume_clic_muto_e_rotella() {
        use slint::platform::{PointerEventButton, WindowEvent};
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.set_volume_disponibile(true);
        p.set_volume(0.40);
        p.set_rotella_volume(true);
        let muti = std::rc::Rc::new(std::cell::RefCell::new(Vec::<bool>::new()));
        let m = muti.clone();
        p.on_muto_volume(move |si| m.borrow_mut().push(si));
        let livelli = std::rc::Rc::new(std::cell::RefCell::new(Vec::<i32>::new()));
        let l = livelli.clone();
        p.on_imposta_volume(move |v| l.borrow_mut().push((v * 100.0).round() as i32));

        let volume = elemento(&p, "Volume 40 %");
        let (pos, lato) = (volume.absolute_position(), volume.size());
        let centro = slint::LogicalPosition::new(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
        p.window().dispatch_event(WindowEvent::PointerMoved { position: centro });
        p.window().dispatch_event(WindowEvent::PointerPressed { position: centro, button: PointerEventButton::Left });
        p.window().dispatch_event(WindowEvent::PointerReleased { position: centro, button: PointerEventButton::Left });
        assert_eq!(*muti.borrow(), [true], "il clic chiede il muto");

        // Uno scatto della rotella (60 px) in su: +2 punti.
        volume.scroll(0.0, 60.0);
        assert_eq!(*livelli.borrow(), [42]);
        assert!((p.get_volume() - 0.42).abs() < 1e-6, "il pannello lo mostra subito");
        volume.scroll(0.0, -60.0);
        assert_eq!(*livelli.borrow(), [42, 40]);
        // Al limite resta lì, senza comandi.
        p.set_volume(1.0);
        elemento(&p, "Volume 100 %").scroll(0.0, 60.0);
        assert_eq!(p.get_volume(), 1.0);
        assert_eq!(*livelli.borrow(), [42, 40], "a 100 nessun comando");
        // Impostazione spenta: la rotella non cambia il volume.
        p.set_rotella_volume(false);
        p.set_volume(0.40);
        elemento(&p, "Volume 40 %").scroll(0.0, 60.0);
        assert_eq!(*livelli.borrow(), [42, 40]);
    }

    /// Senza uscita audio (o fuori da Windows) il pulsante non c'è (nessun elemento «Volume…») e
    /// le schede restano dove sono.
    #[test]
    fn volume_assente_geometria_ferma() {
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.set_volume_disponibile(true);
        p.set_volume(0.4);
        let posti = |p: &Pannello| -> Vec<f32> {
            ["Panoramica, scheda 1 di 5", "Agenti, scheda 2 di 5", "Collegamenti, scheda 5 di 5"]
                .iter()
                .map(|n| elemento(p, n).absolute_position().x)
                .collect()
        };
        let con_volume = posti(&p);
        assert!(elementi_volume(&p) > 0);
        p.set_volume_disponibile(false);
        assert_eq!(elementi_volume(&p), 0, "nessun elemento «Volume…»");
        assert_eq!(posti(&p), con_volume, "schede ferme");
        assert!(ElementHandle::find_by_accessible_label(&p, "Cerca, Ctrl K").next().is_some());
    }

    /// Il muto premuto da fuori (tastiera del PC): il nome per Narrator diventa «Volume, muto».
    #[test]
    fn volume_muto_da_fuori_cambia_il_nome() {
        piattaforma_di_prova();
        let p = pannello();
        p.set_volume_disponibile(true);
        p.set_volume(0.4);
        assert!(ElementHandle::find_by_accessible_label(&p, "Volume 40 %").next().is_some());
        p.set_volume_muto(true);
        let muto = elemento(&p, "Volume, muto");
        assert_eq!(muto.accessible_role(), Some(AccessibleRole::Button));
        assert!(ElementHandle::find_by_accessible_label(&p, "Volume 40 %").next().is_none());
        p.set_volume_muto(false);
        assert!(ElementHandle::find_by_accessible_label(&p, "Volume 40 %").next().is_some());
    }

    /// Review Focus 2: l'uscita audio sparisce col fuoco sul volume (cuffie staccate). Il fuoco va
    /// sulla ricerca, il vicino, e il Tab seguente non si perde: porta a «Altre opzioni».
    #[test]
    fn volume_che_sparisce_col_fuoco_addosso() {
        use slint::platform::Key;
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.set_volume_disponibile(true);
        p.set_volume(0.4);
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        // Contenuto → le cinque schede → ricerca → volume.
        for _ in 0..7 {
            tasto(&p, Key::Tab);
        }
        assert_eq!(etichetta_col_fuoco(&p), "Volume 40 %");
        p.set_volume_disponibile(false);
        // I `changed` girano al giro seguente del ciclo d'eventi.
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Cerca, Ctrl K", "il fuoco va al vicino");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Altre opzioni", "il Tab seguente non si perde");
    }

    /// La scheda col segno: «Agenti, ti aspetta, scheda 2 di 5», selezionata quando la vista è
    /// `agenti`, allargata col nome breve; la capsula sta sotto di lei.
    #[test]
    fn scheda_attiva_ha_il_nome_e_lo_stato() {
        piattaforma_di_prova();
        let p = pannello();
        let mut registro = crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::di_f1());
        registro.livelli_voci(&[("agenti", crate::attenzione::Livello::Bloccante)]);
        p.set_schede(ModelRc::new(VecModel::from(crate::pannello::schede_ui(&registro, "panoramica"))));
        let agenti = elemento(&p, "Agenti, ti aspetta, scheda 2 di 5");
        assert_eq!(agenti.accessible_role(), Some(AccessibleRole::Tab));
        assert_eq!(agenti.accessible_item_selected(), Some(false));
        assert_eq!(agenti.size().width, 36.0);
        p.set_vista("agenti".into());
        p.set_schede(ModelRc::new(VecModel::from(crate::pannello::schede_ui(&registro, "agenti"))));
        let agenti = elemento(&p, "Agenti, ti aspetta, scheda 2 di 5");
        assert_eq!(agenti.accessible_item_selected(), Some(true));
        assert!(agenti.size().width > 36.0, "attiva: col nome");
        assert!(ElementHandle::find_by_accessible_label(&p, "AGENTI").next().is_none(), "il nome visibile non è un secondo nome per Narrator");
    }

    /// Ondata finale F1 (I1): col movimento ridotto la barra non scivola. Cambiando pagina le
    /// schede, le icone, il gruppo centrato, la capsula e il divisore sono subito al loro posto
    /// finale (0 ms); con le animazioni accese, subito dopo il cambio sono ancora a metà strada.
    #[test]
    fn barra_salta_senza_scivolare_col_movimento_ridotto() {
        piattaforma_di_prova();
        // Posizione e larghezza di ogni pezzo della barra che si muove cambiando pagina.
        let geometria = |p: &Pannello| -> Vec<(String, f32, f32)> {
            let mut v = Vec::new();
            for nome in ["Panoramica, scheda 1 di 5", "Agenti, scheda 2 di 5", "Casa, scheda 3 di 5", "PC, scheda 4 di 5", "Collegamenti, scheda 5 di 5", "Moduli"] {
                let e = elemento(p, nome);
                v.push((nome.to_string(), e.absolute_position().x, e.size().width));
            }
            for id in ["SchedaBarra::icona", "Barra::capsula", "Barra::divisore"] {
                let mut trovati = 0;
                for e in ElementHandle::find_by_element_id(p, id) {
                    v.push((id.to_string(), e.absolute_position().x, e.size().width));
                    trovati += 1;
                }
                assert!(trovati > 0, "nessun «{id}»");
            }
            v
        };
        for ridotto in [false, true] {
            let p = pannello();
            p.global::<crate::Movimento>().set_ridotto(ridotto);
            p.set_schede(schede_di("panoramica"));
            avanza(400);
            let prima = geometria(&p);
            p.set_vista("agenti".into());
            p.set_schede(schede_di("agenti"));
            slint::platform::update_timers_and_animations();
            let subito = geometria(&p);
            avanza(400);
            let fine = geometria(&p);
            assert_ne!(prima, fine, "ridotto={ridotto}: la pagina nuova cambia la barra");
            if ridotto {
                let diversi: Vec<_> = subito.iter().zip(&fine).filter(|(a, b)| a != b).collect();
                assert!(diversi.is_empty(), "col movimento ridotto la barra scivola ancora: {diversi:?}");
            } else {
                // Ogni pezzo che si muove è ancora in viaggio subito dopo il cambio (la prova
                // può fallire: senza animazione `subito` sarebbe già `fine`).
                for id in ["Agenti, scheda 2 di 5", "Moduli", "SchedaBarra::icona", "Barra::capsula", "Barra::divisore"] {
                    let in_viaggio = subito.iter().zip(&fine).zip(&prima).any(|((a, b), c)| a.0 == id && a != b && b != c);
                    assert!(in_viaggio, "con le animazioni «{id}» dovrebbe scivolare");
                }
            }
        }
    }

    /// Una voce di prova per la Coda: `permesso` le dà «Nega» e il delicato «Consenti».
    fn voce_coda(id: &str, titolo: &str, livello: LivelloUi, sotto: &str, permesso: bool) -> VoceAttesaUi {
        let pulsanti = if permesso {
            vec![
                PulsanteUi { id: "nega".into(), testo: "Nega".into(), delicato: false },
                PulsanteUi { id: "consenti".into(), testo: "Consenti".into(), delicato: true },
            ]
        } else {
            vec![]
        };
        VoceAttesaUi {
            id: id.into(),
            livello,
            titolo: titolo.into(),
            sotto: sotto.into(),
            modulo: "Agenti".into(),
            dettaglio: "Il testo completo".into(),
            icona: Default::default(),
            pulsanti: ModelRc::new(VecModel::from(pulsanti)),
            permesso: Default::default(),
        }
    }

    /// Un pannello aperto sulla Coda con queste voci, la tastiera pronta; restituisce le azioni
    /// arrivate. Ridisegno F2, Task 3 (pre-flight C3): ascolta tutte e due le callback in un solo
    /// registro. Le decisioni su un permesso passano dalla guardia di Rust (`azione-voce`) e si
    /// registrano col solo id del pulsante («nega», «consenti»); un'`azione` diretta col prefisso
    /// («azione riprova»). Così un test che aspetta «consenti» fallisce se il consenso salta la
    /// guardia, e un test che aspetta il registro vuoto vede anche le azioni dirette.
    fn pannello_in_coda(voci: ModelRc<VoceAttesaUi>) -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        piattaforma_di_prova();
        let p = pannello();
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        p.set_attese(voci.clone());
        righe_coda_da_voci(&p, voci);
        let azioni = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let a = azioni.clone();
        p.on_azione(move |_, id| a.borrow_mut().push(format!("azione {id}")));
        let a = azioni.clone();
        p.on_azione_voce(move |_, id| a.borrow_mut().push(id.to_string()));
        p.set_vista("coda".into());
        (p, azioni)
    }

    /// Il permesso del guscio è aperto nella Coda (il suo riquadro si vede).
    fn permesso_aperto(p: &Pannello) -> bool {
        ElementHandle::find_by_element_id(p, "Permesso::riquadro").next().is_some()
    }

    /// Un permesso di Claude Code coi dati divisi (Task 2): sessione e cartella «my-shop»,
    /// strumento «Comando», chiesto «alle 14:32».
    fn permesso_con_dati(id: &str, comando: &str) -> VoceAttesaUi {
        VoceAttesaUi {
            dettaglio: format!("{comando}\nSessione: my-shop").into(),
            permesso: crate::PermessoUi {
                sessione: "my-shop".into(),
                strumento: "Comando".into(),
                campo: "TERMINALE".into(),
                comando: comando.into(),
                cartella: "my-shop".into(),
                chiesto: "alle 14:32".into(),
            },
            ..voce_coda(id, &format!("Claude chiede: Comando {comando}"), LivelloUi::Bloccante, "Ti aspetta · Agenti", true)
        }
    }

    /// Un elemento visibile `nome` dentro il rettangolo di `dentro` (per intero).
    fn sta_dentro(e: &ElementHandle, dentro: &ElementHandle) -> bool {
        let (a, la, b, lb) = (e.absolute_position(), e.size(), dentro.absolute_position(), dentro.size());
        a.x >= b.x - 0.5 && a.y >= b.y - 0.5 && a.x + la.width <= b.x + lb.width + 0.5 && a.y + la.height <= b.y + lb.height + 0.5
    }

    /// Un elemento del permesso per id (visibile), o il panico.
    fn parte(p: &Pannello, id: &str) -> ElementHandle {
        ElementHandle::find_by_element_id(p, &format!("Permesso::{id}")).next().unwrap_or_else(|| panic!("nessun «{id}» visibile"))
    }

    /// Ridisegno F2, Task 3: un permesso coi dati divisi si apre nel componente del guscio.
    /// Capsula «Chiede il permesso», «chiesto alle 14:32» accanto (mai sotto i pulsanti, che con
    /// `pulsanti-in-alto` stanno nello stesso angolo: pre-flight C13), «TERMINALE», «$» e il
    /// comando, sotto la sessione; Narrator legge «Ti aspetta · Agenti: my-shop chiede: Comando»
    /// col comando e la sessione come descrizione, una volta sola (fix 1: i testi del comando e
    /// della sessione non hanno un nome loro). La cartella si vede solo se c'è e non è la sessione;
    /// «$» solo per lo strumento «Comando» (requisito del Task 2).
    #[test]
    fn permesso_mostra_comando_e_cartella() {
        use slint::platform::Key;
        let voci = std::rc::Rc::new(VecModel::from(vec![permesso_con_dati("claude.permesso.1", "npm test -- checkout")]));
        let (p, azioni) = pannello_in_coda(ModelRc::from(voci.clone()));
        tasto(&p, Key::Return);
        lascia_girare(&p);
        let gruppo = elemento(&p, "Ti aspetta · Agenti: my-shop chiede: Comando");
        assert_eq!(gruppo.accessible_role(), Some(AccessibleRole::Groupbox));
        assert_eq!(gruppo.accessible_description().as_deref(), Some("npm test -- checkout\nmy-shop"));
        let riquadro = parte(&p, "riquadro");
        assert!(sta_dentro(&elemento(&p, "TERMINALE"), &riquadro));
        for id in ["dollaro", "comando", "sessione"] {
            let e = parte(&p, id);
            assert!(sta_dentro(&e, &riquadro), "«{id}» fuori dal riquadro");
            assert_eq!(e.accessible_role(), Some(AccessibleRole::None), "«{id}» letto due volte da Narrator");
        }
        // Il comando non ha un nome suo: Narrator lo legge una volta, nella descrizione.
        assert!(ElementHandle::find_by_accessible_label(&p, "npm test -- checkout").next().is_none());
        // La capsula del tono sta nel permesso, sopra il riquadro (decorativa: il tono lo dice il nome).
        let capsula = ElementHandle::find_by_element_type_name(&p, "Capsula")
            .find(|c| sta_dentro(c, &gruppo))
            .expect("la capsula «Chiede il permesso»");
        assert!(capsula.absolute_position().y + capsula.size().height <= riquadro.absolute_position().y);
        assert!(include_str!("../ui/guscio/permesso.slint").contains("parola: \"Chiede il permesso\""));
        // «chiesto alle 14:32» accanto alla capsula, a sinistra di «Nega».
        let chiesto = elemento(&p, "chiesto alle 14:32");
        let nega = elemento(&p, "Nega");
        assert!(chiesto.absolute_position().x >= capsula.absolute_position().x + capsula.size().width);
        assert!(chiesto.absolute_position().x + chiesto.size().width <= nega.absolute_position().x, "«chiesto» sotto «Nega»");
        // Una cartella diversa dalla sessione si vede dopo il punto.
        let mut v = voci.row_data(0).unwrap();
        v.permesso.cartella = "shop-api".into();
        voci.set_row_data(0, v.clone());
        slint::platform::update_timers_and_animations();
        assert_eq!(elemento(&p, "Ti aspetta · Agenti: my-shop chiede: Comando").accessible_description().as_deref(), Some("npm test -- checkout\nmy-shop · shop-api"));
        // Un altro strumento (un percorso, un indirizzo): niente «$», e la sua etichetta.
        v.permesso.strumento = "Modifica".into();
        v.permesso.campo = "FILE".into();
        voci.set_row_data(0, v);
        slint::platform::update_timers_and_animations();
        assert!(ElementHandle::find_by_element_id(&p, "Permesso::dollaro").next().is_none(), "«$» per uno strumento che non è un comando");
        assert!(parte(&p, "comando").absolute_position().x <= riquadro.absolute_position().x + 16.0);
        assert!(ElementHandle::find_by_accessible_label(&p, "TERMINALE").next().is_none(), "«TERMINALE» per un file");
        assert!(sta_dentro(&elemento(&p, "FILE"), &riquadro));
        assert!(azioni.borrow().is_empty());
    }

    /// Fix 1 del Task 3 (ruling del coordinatore): l'etichetta sopra il campo dice cos'è il testo —
    /// «TERMINALE» per un comando, «FILE» per Legge/Modifica/Scrive, «INDIRIZZO» per WebFetch,
    /// «RICERCA» per WebSearch; nessuna per gli altri strumenti. La sceglie Rust dal nome vero
    /// dello strumento (`claude::campo_del_permesso`), qui si mostra quella che arriva.
    #[test]
    fn etichetta_del_campo_dallo_strumento() {
        use slint::platform::Key;
        for campo in ["TERMINALE", "FILE", "INDIRIZZO", "RICERCA", ""] {
            let mut v = permesso_con_dati("claude.permesso.1", "qualcosa");
            v.permesso.campo = campo.into();
            let (p, _) = pannello_in_coda(ModelRc::new(VecModel::from(vec![v])));
            tasto(&p, Key::Return);
            lascia_girare(&p);
            let riquadro = parte(&p, "riquadro");
            for altro in ["TERMINALE", "FILE", "INDIRIZZO", "RICERCA"] {
                let visto = ElementHandle::find_by_accessible_label(&p, altro).next();
                if altro == campo {
                    assert!(visto.is_some_and(|e| sta_dentro(&e, &riquadro)), "«{campo}» manca");
                } else {
                    assert!(visto.is_none(), "«{altro}» al posto di «{campo}»");
                }
            }
            // «$» solo per il terminale.
            assert_eq!(ElementHandle::find_by_element_id(&p, "Permesso::dollaro").next().is_some(), campo == "TERMINALE", "«$» con «{campo}»");
        }
    }

    /// Ridisegno F2, Task 3 (Review Focus 5): un permesso senza dati di sessione (la voce di prova,
    /// domani un agente che non dà la cartella) mostra titolo e dettaglio intero in mono, nessun
    /// campo vuoto a vista («TERMINALE», «$», capsula), con le stesse regole: Ctrl+Invio concede
    /// solo dopo il fondo del testo.
    #[test]
    fn permesso_senza_dati_mostra_il_dettaglio() {
        use slint::platform::Key;
        let voce = permesso_lungo(12);
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![voce.clone()])));
        tasto(&p, Key::Return);
        lascia_girare(&p);
        let gruppo = elemento(&p, &format!("Ti aspetta · Agenti: {}", voce.titolo));
        assert_eq!(gruppo.accessible_role(), Some(AccessibleRole::Groupbox));
        assert_eq!(gruppo.accessible_description().as_deref(), Some(voce.dettaglio.as_str()));
        for vuoto in ["TERMINALE", "$", "chiesto alle 14:32"] {
            assert!(ElementHandle::find_by_accessible_label(&p, vuoto).next().is_none(), "«{vuoto}» senza dati");
        }
        assert!(ElementHandle::find_by_element_type_name(&p, "Capsula").all(|c| !sta_dentro(&c, &gruppo)), "capsula senza dati");
        let titolo = ElementHandle::find_by_element_id(&p, "Permesso::titolo").next().expect("il titolo");
        let dettaglio = ElementHandle::find_by_element_id(&p, "Permesso::dettaglio").next().expect("il dettaglio");
        assert!(dettaglio.absolute_position().y >= titolo.absolute_position().y + titolo.size().height);
        assert!(ElementHandle::find_by_element_id(&p, "Permesso::comando").next().is_none(), "il comando senza dati");
        // Ctrl+Invio prima del fondo: nulla; il consenso non si raggiunge.
        con_modificatori(&p, &[Key::Control], Key::Return);
        tasto(&p, Key::RightArrow);
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(azioni.borrow().is_empty(), "concesso senza aver letto: {:?}", azioni.borrow());
        tasto(&p, Key::UpArrow);
        for _ in 0..40 {
            if ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_some() {
                break;
            }
            tasto(&p, Key::DownArrow);
            lascia_girare(&p);
        }
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(*azioni.borrow(), ["consenti"]);
    }

    /// Ridisegno F2, Task 3 (Review Focus 2): un comando di 2000 caratteri senza spazi va a capo
    /// nel riquadro (nessun testo oltre il bordo destro: tante righe, non una), la sessione resta
    /// leggibile e «Consenti» c'è solo dopo ↓ fino in fondo.
    #[test]
    fn permesso_lungo_su_una_riga_si_legge_tutto() {
        use slint::platform::Key;
        let comando = "x".repeat(2000);
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_con_dati("claude.permesso.1", &comando)])));
        tasto(&p, Key::Return);
        lascia_girare(&p);
        let riquadro = ElementHandle::find_by_element_id(&p, "Permesso::riquadro").next().expect("il riquadro");
        let testo = ElementHandle::find_by_element_id(&p, "Permesso::comando").next().expect("il comando");
        let (r, lr, t, lt) = (riquadro.absolute_position(), riquadro.size(), testo.absolute_position(), testo.size());
        assert!(t.x + lt.width <= r.x + lr.width, "il comando passa il bordo destro");
        assert!(lt.height > 10.0 * 16.0, "il comando non va a capo: alto {}", lt.height);
        assert!(sta_dentro(&parte(&p, "sessione"), &riquadro), "la sessione si legge");
        assert!(ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none());
        tasto(&p, Key::UpArrow);
        let mut passi = 0;
        while ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none() {
            con_modificatori(&p, &[Key::Control], Key::Return);
            tasto(&p, Key::DownArrow);
            lascia_girare(&p);
            passi += 1;
            assert!(passi < 200, "il fondo del testo non arriva");
        }
        assert!(passi > 1, "il testo doveva scorrere: {passi} passi");
        assert!(azioni.borrow().is_empty(), "concesso prima del fondo: {:?}", azioni.borrow());
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::RightArrow);
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(*azioni.borrow(), ["consenti"]);
    }

    /// Ridisegno F2, Task 3 (rimandato di F1, pre-flight C14): il permesso aperto alla riga 1 e la
    /// voce 0 tolta: resta aperto (la validità la decide l'id, non la riga), il fuoco resta sul
    /// suo bersaglio e «Nega» non si sposta. Un permesso diverso al suo posto lo chiude e il fuoco
    /// torna sulla riga.
    #[test]
    fn permesso_che_cambia_posto_resta_aperto() {
        use slint::platform::Key;
        let voci = std::rc::Rc::new(VecModel::from(vec![
            voce_coda("a", "Primo", LivelloUi::Bloccante, "Ti aspetta · Agenti", true),
            permesso_con_dati("claude.permesso.2", "npm test"),
            voce_coda("c", "Terzo", LivelloUi::Bloccante, "Ti aspetta · Agenti", true),
        ]));
        let (p, azioni) = pannello_in_coda(ModelRc::from(voci.clone()));
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Claude chiede: Comando npm test, Ti aspetta · Agenti", "la riga 1");
        tasto(&p, Key::Return);
        lascia_girare(&p);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        let nega = elemento(&p, "Nega");
        let prima = (nega.absolute_position(), nega.size());
        voci.remove(0);
        slint::platform::update_timers_and_animations();
        lascia_girare(&p);
        assert!(permesso_aperto(&p), "il permesso spostato si è chiuso");
        let gruppi: Vec<String> = ElementHandle::find_by_element_type_name(&p, "Permesso")
            .filter_map(|e| e.accessible_label().map(|s| s.to_string()))
            .collect();
        assert_eq!(gruppi, ["Ti aspetta · Agenti: my-shop chiede: Comando"], "lo stesso permesso");
        assert_eq!(etichetta_col_fuoco(&p), "Consenti", "il fuoco resta sul suo bersaglio");
        let nega = elemento(&p, "Nega");
        assert_eq!((nega.absolute_position(), nega.size()), prima, "«Nega» si è spostato");
        // Esc: di nuovo la sua riga, alla posizione nuova.
        tasto(&p, Key::Escape);
        lascia_girare(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Claude chiede: Comando npm test, Ti aspetta · Agenti");
        // Riaperto, un permesso diverso al suo posto lo chiude: il fuoco torna sulla riga.
        tasto(&p, Key::Return);
        lascia_girare(&p);
        assert!(permesso_aperto(&p));
        voci.set_row_data(0, permesso_con_dati("claude.permesso.3", "rm -rf build"));
        slint::platform::update_timers_and_animations();
        lascia_girare(&p);
        assert!(!permesso_aperto(&p), "un altro permesso al suo posto: si chiude");
        assert_eq!(etichetta_col_fuoco(&p), "Claude chiede: Comando rm -rf build, Ti aspetta · Agenti");
        assert_eq!(ruolo_col_fuoco(&p), i_slint_core::items::AccessibleRole::ListItem);
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(azioni.borrow().is_empty(), "{:?}", azioni.borrow());
    }

    /// Ridisegno F2, Task 3: nella Coda ogni decisione su un permesso (clic e Invio su «Nega»,
    /// Ctrl+Invio su «Consenti», nel permesso aperto e nella riga) passa da `azione-voce`, la
    /// guardia dei 600 ms di Rust; nessuna da `azione`.
    #[test]
    fn decisioni_del_permesso_passano_dalla_guardia() {
        use slint::platform::Key;
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_con_dati("claude.permesso.1", "npm test")])));
        tasto(&p, Key::Return);
        lascia_girare(&p);
        let (x, y) = centro(&elemento(&p, "Nega"));
        clic_deciso(&p, x, y);
        // Fix 1 (minor 5): dopo un clic l'anello da tastiera si spegne, il fuoco torna al pannello.
        assert_eq!(etichetta_col_fuoco(&p), "Pannello di ItsyHome");
        tasto(&p, Key::Return);
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "il tasto seguente riparte da «Nega»");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        con_modificatori(&p, &[Key::Control], Key::Return);
        // La riga chiusa: «Nega» da tastiera e col clic.
        tasto(&p, Key::Escape);
        lascia_girare(&p);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        tasto(&p, Key::Return);
        let (x, y) = centro(&elemento(&p, "Nega"));
        clic_in(&p, x, y);
        assert_eq!(*azioni.borrow(), ["nega", "nega", "consenti", "nega", "nega"]);
    }

    /// Ridisegno F2, Task 4: il pulsante `id` del componente (`Permesso::nega`,
    /// `VoceInAttesa::altro`…) è inerte per Narrator (`accessible-enabled` falso) o attivo.
    fn inerte(p: &Pannello, id: &str) -> bool {
        let e = ElementHandle::find_by_element_id(p, id).next().unwrap_or_else(|| panic!("nessun «{id}»"));
        match e.accessible_enabled() {
            Some(attivo) => !attivo,
            None => panic!("«{id}» senza accessible-enabled"),
        }
    }

    /// Un clic al centro del pulsante `id` (col puntatore mosso: lo ferma solo l'inerzia) e
    /// un'azione predefinita di Narrator.
    fn premi_in_ogni_modo(p: &Pannello, id: &str) {
        let e = ElementHandle::find_by_element_id(p, id).next().unwrap_or_else(|| panic!("nessun «{id}»"));
        let (x, y) = centro(&e);
        clic_deciso(p, x, y);
        e.invoke_accessible_default_action();
    }

    /// Un permesso aperto nella Coda («npm test»: «Consenti» c'è subito), passati i suoi 600 ms.
    fn coda_col_permesso_aperto() -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        use slint::platform::Key;
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_con_dati("claude.permesso.1", "npm test")])));
        tasto(&p, Key::Return);
        lascia_girare(&p);
        avanza(700);
        slint::platform::update_timers_and_animations();
        assert!(permesso_aperto(&p));
        (p, azioni)
    }

    /// Ridisegno F2, Task 4 (F1 m2: «Nega» muto senza segno): a ogni riarmo (`armamenti` + 1)
    /// «Nega» e «Consenti» del permesso aperto sono inerti per 600 ms — Narrator li sente spenti,
    /// clic e Narrator non producono eventi —, poi tornano attivi e il clic decide.
    #[test]
    fn permesso_inerte_per_600_ms() {
        let (p, azioni) = coda_col_permesso_aperto();
        assert!(!inerte(&p, "Permesso::nega") && !inerte(&p, "Permesso::altro"), "armato: attivi");
        p.set_armamenti(p.get_armamenti() + 1);
        slint::platform::update_timers_and_animations();
        assert!(inerte(&p, "Permesso::nega") && inerte(&p, "Permesso::altro"), "riarmato: inerti");
        premi_in_ogni_modo(&p, "Permesso::nega");
        premi_in_ogni_modo(&p, "Permesso::altro");
        assert!(azioni.borrow().is_empty(), "inerti, eppure: {:?}", azioni.borrow());
        avanza(590);
        slint::platform::update_timers_and_animations();
        assert!(inerte(&p, "Permesso::nega"), "a 590 ms ancora inerte");
        avanza(20);
        slint::platform::update_timers_and_animations();
        assert!(!inerte(&p, "Permesso::nega") && !inerte(&p, "Permesso::altro"), "dopo 600 ms attivi");
        let (x, y) = centro(&parte(&p, "nega"));
        clic_deciso(&p, x, y);
        assert_eq!(*azioni.borrow(), ["nega"], "attivo, il clic decide");
        // Un riarmo durante l'inerzia la fa ripartire da lì (come `dal`).
        p.set_armamenti(p.get_armamenti() + 1);
        slint::platform::update_timers_and_animations();
        avanza(400);
        slint::platform::update_timers_and_animations();
        p.set_armamenti(p.get_armamenti() + 1);
        slint::platform::update_timers_and_animations();
        avanza(400);
        slint::platform::update_timers_and_animations();
        assert!(inerte(&p, "Permesso::altro"), "400 ms dal secondo riarmo: ancora inerte");
        avanza(210);
        slint::platform::update_timers_and_animations();
        assert!(!inerte(&p, "Permesso::altro"));
    }

    /// Ridisegno F2, Task 4 (pre-flight C2): sulla strada vera l'apertura del permesso chiama
    /// `consenti-compare`, Rust sposta `dal` e conta un armamento (qui uno stub che fa lo stesso):
    /// «Nega» e «Consenti» nascono già inerti, senza un istante attivi mentre Rust li ignora.
    #[test]
    fn permesso_inerte_all_apertura() {
        use slint::platform::Key;
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_con_dati("claude.permesso.1", "npm test")])));
        let debole = p.as_weak();
        p.on_consenti_compare(move || {
            if let Some(p) = debole.upgrade() {
                p.set_armamenti(p.get_armamenti() + 1);
            }
        });
        avanza(700);
        slint::platform::update_timers_and_animations();
        tasto(&p, Key::Return);
        assert!(p.get_armamenti() > 0, "l'apertura ha chiesto il riarmo");
        assert!(inerte(&p, "Permesso::nega"), "«Nega» inerte appena aperto, prima di un fotogramma");
        lascia_girare(&p);
        assert!(inerte(&p, "Permesso::nega") && inerte(&p, "Permesso::altro"), "aperto: inerti");
        premi_in_ogni_modo(&p, "Permesso::nega");
        premi_in_ogni_modo(&p, "Permesso::altro");
        assert!(azioni.borrow().is_empty(), "{:?}", azioni.borrow());
        avanza(610);
        slint::platform::update_timers_and_animations();
        assert!(!inerte(&p, "Permesso::nega") && !inerte(&p, "Permesso::altro"));
        let (x, y) = centro(&parte(&p, "nega"));
        clic_deciso(&p, x, y);
        assert_eq!(*azioni.borrow(), ["nega"]);
    }

    /// Ridisegno F2, Task 4: lo stesso sulla voce che ti aspetta della Panoramica (F1 Task 8 m2).
    /// «Apri» non passa dalla guardia (porta solo alla Coda): resta attivo, mai nascosto.
    #[test]
    fn voce_inerte_per_600_ms() {
        let (p, azioni) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![permesso_corto()])));
        avanza(700);
        slint::platform::update_timers_and_animations();
        assert!(!inerte(&p, "VoceInAttesa::nega") && !inerte(&p, "VoceInAttesa::altro"));
        p.set_armamenti(p.get_armamenti() + 1);
        slint::platform::update_timers_and_animations();
        assert!(inerte(&p, "VoceInAttesa::nega") && inerte(&p, "VoceInAttesa::altro"), "riarmata: inerti");
        premi_in_ogni_modo(&p, "VoceInAttesa::nega");
        premi_in_ogni_modo(&p, "VoceInAttesa::altro");
        assert!(azioni.borrow().is_empty(), "{:?}", azioni.borrow());
        avanza(610);
        slint::platform::update_timers_and_animations();
        assert!(!inerte(&p, "VoceInAttesa::nega") && !inerte(&p, "VoceInAttesa::altro"));
        let e = ElementHandle::find_by_element_id(&p, "VoceInAttesa::nega").next().unwrap();
        let (x, y) = centro(&e);
        clic_deciso(&p, x, y);
        assert_eq!(*azioni.borrow(), ["nega"]);
        // Testo lungo: il secondo pulsante è «Apri», che non decide: non diventa inerte.
        let (p, _) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![permesso_lungo(2)])));
        p.set_armamenti(p.get_armamenti() + 1);
        slint::platform::update_timers_and_animations();
        assert_eq!(elemento(&p, "Apri").accessible_enabled(), Some(true), "«Apri» resta attivo");
        assert!(inerte(&p, "VoceInAttesa::nega"));
    }

    /// Ruling del Task 4 (dubbio 4), fatto nel Task 7: le righe della Coda col permesso hanno il
    /// loro «Nega» che passa dalla guardia di Rust (`azione-voce`), e si vede inerte come quello
    /// del permesso; «Apri» (porta solo al permesso) e i pulsanti delle altre voci (`azione`, senza
    /// guardia) restano attivi.
    #[test]
    fn coda_righe_col_permesso_inerti() {
        let mut casa = voce_coda("r", "Casa non raggiungibile", LivelloUi::Attenzione, "Guarda presto · Casa", false);
        casa.pulsanti = ModelRc::new(VecModel::from(vec![PulsanteUi { id: "riprova".into(), testo: "Riprova".into(), delicato: false }]));
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_con_dati(VOCE_P, "npm test"), casa])));
        fine_arrivo();
        avanza(700);
        slint::platform::update_timers_and_animations();
        let attivo = |p: &Pannello, nome: &str| elemento(p, nome).accessible_enabled();
        assert_eq!((attivo(&p, "Nega"), attivo(&p, "Apri"), attivo(&p, "Riprova")), (Some(true), Some(true), Some(true)));
        p.set_armamenti(p.get_armamenti() + 1);
        slint::platform::update_timers_and_animations();
        assert_eq!(attivo(&p, "Nega"), Some(false), "«Nega» della riga inerte");
        assert_eq!((attivo(&p, "Apri"), attivo(&p, "Riprova")), (Some(true), Some(true)), "«Apri» e «Riprova» attivi");
        let (x, y) = centro(&elemento(&p, "Nega"));
        clic_in(&p, x, y);
        elemento(&p, "Nega").invoke_accessible_default_action();
        assert!(azioni.borrow().is_empty(), "{:?}", azioni.borrow());
        avanza(610);
        slint::platform::update_timers_and_animations();
        assert_eq!(attivo(&p, "Nega"), Some(true));
        clic_in(&p, x, y);
        assert_eq!(*azioni.borrow(), ["nega"]);
    }

    /// Ruling del Task 4 (dubbio 4; revisione m4, m5): un solo `Inerzia`, fisso nel pannello (mai
    /// dentro un `if` o un `for`: un'istanza nata dopo un incremento resterebbe inerte), che passa
    /// `inerte` a voce, permessi, righe della Coda e dettaglio di Agenti. Nessun componente ne ha
    /// uno suo.
    #[test]
    fn una_sola_inerzia_nel_pannello() {
        let senza_commenti = |s: &str| s.lines().map(super::senza_commento).collect::<Vec<_>>().join("\n");
        let pannello = senza_commenti(include_str!("../ui/pannello.slint"));
        assert_eq!(pannello.matches("Inerzia {").count(), 1, "un solo `Inerzia` nel pannello");
        fuori_dagli_if(include_str!("../ui/pannello.slint"), "inerzia := Inerzia", 1);
        for (nome, sorgente) in [
            ("permesso", include_str!("../ui/guscio/permesso.slint")),
            ("voce", include_str!("../ui/guscio/voce.slint")),
            ("panoramica", include_str!("../ui/guscio/panoramica.slint")),
            ("elenco", include_str!("../ui/impianti/elenco.slint")),
            ("elenco_dettaglio", include_str!("../ui/impianti/elenco_dettaglio.slint")),
        ] {
            assert!(!senza_commenti(sorgente).contains("Inerzia {"), "`Inerzia` in {nome}.slint");
        }
    }

    /// Ridisegno F2, Task 4: col movimento ridotto nulla si muove (il cambio d'aspetto è di colpo
    /// anche senza), ma i 600 ms restano: sono il tempo in cui Rust ignora i pulsanti, non un moto.
    #[test]
    fn inerte_anche_col_movimento_ridotto() {
        let (p, azioni) = coda_col_permesso_aperto();
        p.global::<crate::Movimento>().set_ridotto(true);
        p.set_armamenti(p.get_armamenti() + 1);
        slint::platform::update_timers_and_animations();
        avanza(300);
        slint::platform::update_timers_and_animations();
        assert!(inerte(&p, "Permesso::nega") && inerte(&p, "Permesso::altro"), "dopo 300 ms ancora inerti");
        premi_in_ogni_modo(&p, "Permesso::nega");
        assert!(azioni.borrow().is_empty(), "{:?}", azioni.borrow());
        avanza(310);
        slint::platform::update_timers_and_animations();
        assert!(!inerte(&p, "Permesso::nega"), "dopo 600 ms attivo");
    }

    /// Il rettangolo di un elemento in coordinate della finestra: (sinistra, alto, destra, basso).
    fn rettangolo(e: &ElementHandle) -> (f32, f32, f32, f32) {
        let (a, l) = (e.absolute_position(), e.size());
        (a.x, a.y, a.x + l.width, a.y + l.height)
    }

    /// Due rettangoli staccati di almeno `spazio` px su uno dei quattro lati.
    fn staccati(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32), spazio: f32) -> bool {
        a.2 + spazio <= b.0 || b.2 + spazio <= a.0 || a.3 + spazio <= b.1 || b.3 + spazio <= a.1
    }

    /// I bersagli del clic nel corpo del pannello (fra la riga alta e la barra): righe d'elenco e
    /// pulsanti visibili, col nome e il rettangolo.
    /// Ognuno una volta sola: la ricerca per discendenti ritrova lo stesso elemento più volte
    /// (revisione del Task 7, m4).
    fn bersagli_nel_corpo(p: &Pannello) -> Vec<(String, (f32, f32, f32, f32))> {
        let mut v: Vec<_> = i_slint_backend_testing::ElementQuery::from_root(p)
            .match_descendants()
            .match_predicate(|e| matches!(e.accessible_role(), Some(AccessibleRole::Button | AccessibleRole::ListItem)))
            .find_all()
            .into_iter()
            .map(|e| (e.accessible_label().unwrap_or_default().to_string(), rettangolo(&e)))
            .filter(|(_, r)| r.1 >= 44.0 - 0.5 && r.3 <= 44.0 + 224.0 + 0.5 && r.2 > r.0 && r.3 > r.1)
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)));
        v.dedup();
        v
    }

    /// Lascia finire l'arrivo della vista (il timer da 16 ms, poi i 280 ms dello scorrimento).
    fn fine_arrivo() {
        slint::platform::update_timers_and_animations();
        avanza(20);
        slint::platform::update_timers_and_animations();
        avanza(400);
        slint::platform::update_timers_and_animations();
    }

    /// Fix 1 del Task 3 (revisione I1, regola M3): nessun pulsante del permesso aperto («Nega»,
    /// «Consenti», «Torna all'elenco») nasce sotto un bersaglio del fotogramma prima, per tutto il
    /// suo rettangolo (quattro lati, a fine arrivo) e con almeno 2 px di stacco: né sotto una riga
    /// della Coda o i suoi pulsanti, né sotto «Apri» e «Nega» della voce che ti aspetta da cui si
    /// arriva. Prima del fix i pulsanti alti 40 coprivano i 4 px alti della riga 0.
    #[test]
    fn pulsanti_del_permesso_fuori_dai_bersagli_di_prima() {
        // Dalla Coda: un permesso breve (il suo «Consenti» c'è subito) fra altre righe.
        let mut voci = vec![permesso_con_dati("claude.permesso.1", "npm test")];
        voci.extend((0..5).map(|i| {
            let mut v = voce_coda(&format!("r{i}"), &format!("Avviso {i}"), LivelloUi::Attenzione, "Guarda presto · Casa", false);
            v.pulsanti = ModelRc::new(VecModel::from(vec![PulsanteUi { id: "riprova".into(), testo: "Riprova".into(), delicato: false }]));
            v
        }));
        let (p, _) = pannello_in_coda(ModelRc::new(VecModel::from(voci)));
        fine_arrivo();
        let prima = bersagli_nel_corpo(&p);
        assert!(prima.iter().any(|(n, _)| n == "Apri") && prima.len() >= 6, "i bersagli dell'elenco: {prima:?}");
        let (x, y) = centro(&elemento(&p, "Apri"));
        clic_in(&p, x, y);
        lascia_girare(&p);
        fine_arrivo();
        let dopo = bersagli_nel_corpo(&p);
        for nome in ["Nega", "Consenti", "Torna all'elenco"] {
            assert!(dopo.iter().any(|(n, _)| n == nome), "«{nome}» manca nel permesso aperto: {dopo:?}");
        }
        for (n, r) in &dopo {
            for (m, q) in &prima {
                assert!(staccati(*r, *q, 2.0), "«{n}» {r:?} nasce sotto «{m}» {q:?}");
            }
        }
        // Dalla voce che ti aspetta: «Apri» porta al permesso aperto nella Coda.
        let (p, _) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![permesso_con_dati("claude.permesso.1", "npm test")])));
        fine_arrivo();
        let prima = bersagli_nel_corpo(&p);
        assert!(prima.iter().any(|(n, _)| n == "Apri"), "{prima:?}");
        let (x, y) = centro(&elemento(&p, "Apri"));
        clic_in(&p, x, y);
        lascia_girare(&p);
        fine_arrivo();
        assert!(permesso_aperto(&p));
        for (n, r) in bersagli_nel_corpo(&p) {
            for (m, q) in &prima {
                assert!(staccati(r, *q, 2.0), "«{n}» {r:?} nasce sotto «{m}» {q:?} della Panoramica");
            }
        }
    }

    /// Fix 1 del Task 3 (revisione I1): un doppio clic sul bordo alto della riga 0 (dove i
    /// pulsanti alti 40 la coprivano), in tutta la sua larghezza: il primo clic apre il permesso,
    /// il secondo non decide nulla.
    #[test]
    fn doppio_clic_sul_bordo_della_riga_non_decide() {
        use slint::platform::Key;
        let voci = vec![
            permesso_con_dati("claude.permesso.1", "npm test"),
            voce_coda("b", "Secondo", LivelloUi::Bloccante, "Ti aspetta · Agenti", true),
        ];
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(voci)));
        fine_arrivo();
        let riga = rettangolo(&elemento(&p, "Claude chiede: Comando npm test, Ti aspetta · Agenti"));
        // I pulsanti della riga che decidono da soli al primo clic («Nega»): lì il primo clic è
        // già una decisione voluta, non il caso da provare.
        let decidono: Vec<_> = bersagli_nel_corpo(&p).into_iter().filter(|(n, _)| n == "Nega").map(|(_, r)| r).collect();
        let mut prove = 0;
        for dy in [0.5f32, 2.0, 4.0] {
            let mut x = riga.0 + 2.0;
            while x < riga.2 - 1.0 {
                let y = riga.1 + dy;
                if decidono.iter().any(|r| x >= r.0 - 1.0 && x <= r.2 + 1.0 && y >= r.1 - 1.0 && y <= r.3 + 1.0) {
                    x += 12.0;
                    continue;
                }
                clic_in(&p, x, y);
                lascia_girare(&p);
                assert!(permesso_aperto(&p), "il primo clic a ({x}, {y}) non ha aperto");
                clic_in(&p, x, y);
                lascia_girare(&p);
                assert!(azioni.borrow().is_empty(), "il doppio clic a ({x}, {y}) ha deciso: {:?}", azioni.borrow());
                if permesso_aperto(&p) {
                    tasto(&p, Key::Escape);
                    lascia_girare(&p);
                }
                x += 12.0;
                prove += 1;
            }
        }
        assert!(prove > 150, "{prove} prove");
    }

    /// Fix 1 del Task 3 (revisione I2a): «Consenti» si disegna neutro come «Nega» (regola M3,
    /// decisione di Paolo): il colore del fondo dei due pulsanti, letto dal disegno vero (skia
    /// senza schermo), è il grigio neutro dei token; con la tinta d'azione sarebbe bianco.
    #[test]
    fn consenti_disegnato_neutro_come_nega() {
        use slint::platform::Key;
        super::piattaforma_che_disegna();
        let (p, _) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_con_dati("claude.permesso.1", "npm test")])));
        fine_arrivo();
        tasto(&p, Key::Return);
        lascia_girare(&p);
        fine_arrivo();
        let foto = p.window().take_snapshot().expect("il disegno del pannello");
        let scala = foto.width() as f32 / p.window().size().to_logical(p.window().scale_factor()).width;
        let colore = |nome: &str| {
            let (x0, y0, _, y1) = rettangolo(&elemento(&p, nome));
            let (x, y) = (((x0 + 8.0) * scala) as usize, (((y0 + y1) / 2.0) * scala) as usize);
            let px = foto.as_slice()[y * foto.width() as usize + x];
            (px.r, px.g, px.b)
        };
        let neutro = super::colore_del_token(&super::tema_slint(), "g3");
        let atteso = (
            u8::from_str_radix(&neutro[1..3], 16).unwrap(),
            u8::from_str_radix(&neutro[3..5], 16).unwrap(),
            u8::from_str_radix(&neutro[5..7], 16).unwrap(),
        );
        let vicino = |c: (u8, u8, u8)| c.0.abs_diff(atteso.0) <= 3 && c.1.abs_diff(atteso.1) <= 3 && c.2.abs_diff(atteso.2) <= 3;
        let (nega, consenti) = (colore("Nega"), colore("Consenti"));
        assert!(vicino(nega), "«Nega» disegnato {nega:?}, atteso il neutro {atteso:?}");
        assert!(vicino(consenti), "«Consenti» disegnato {consenti:?}, atteso il neutro {atteso:?}");
    }

    /// Ridisegno F2, Task 4: l'inerzia si vede nel disegno vero (skia senza schermo). Il punto più
    /// chiaro dentro «Nega» e «Consenti» è il testo: attivi è bianco (`testo`), inerti non va oltre
    /// il tenue (`testo-tenue`) e il fondo resta il neutro.
    #[test]
    fn inerte_disegnato_tenue() {
        use slint::platform::Key;
        super::piattaforma_che_disegna();
        let (p, _) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_con_dati("claude.permesso.1", "npm test")])));
        fine_arrivo();
        tasto(&p, Key::Return);
        lascia_girare(&p);
        fine_arrivo();
        let piu_chiaro = |p: &Pannello, nome: &str| {
            let foto = p.window().take_snapshot().expect("il disegno del pannello");
            let scala = foto.width() as f32 / p.window().size().to_logical(p.window().scale_factor()).width;
            let (x0, y0, x1, y1) = rettangolo(&elemento(p, nome));
            let mut massimo = 0u8;
            for y in ((y0 + 2.0) * scala) as usize..((y1 - 2.0) * scala) as usize {
                for x in ((x0 + 2.0) * scala) as usize..((x1 - 2.0) * scala) as usize {
                    massimo = massimo.max(foto.as_slice()[y * foto.width() as usize + x].r);
                }
            }
            massimo
        };
        let tenue = u8::from_str_radix(&super::colore_del_token(&super::tema_slint(), "testo-tenue")[1..3], 16).unwrap();
        for nome in ["Nega", "Consenti"] {
            assert!(piu_chiaro(&p, nome) > tenue + 40, "«{nome}» attivo: testo bianco");
        }
        p.set_armamenti(p.get_armamenti() + 1);
        slint::platform::update_timers_and_animations();
        for nome in ["Nega", "Consenti"] {
            let c = piu_chiaro(&p, nome);
            assert!(c <= tenue + 2, "«{nome}» inerte disegnato fino a {c}, atteso al più il tenue {tenue}");
        }
        avanza(610);
        slint::platform::update_timers_and_animations();
        assert!(piu_chiaro(&p, "Nega") > tenue + 40, "di nuovo attivo");
    }

    /// Fix 1 del Task 3 (revisione I2b, minor 1): letto A fino in fondo, un altro permesso B
    /// (lungo) arriva nello stesso componente senza un giro del ciclo d'eventi in mezzo: «Consenti»
    /// non c'è, né subito né dopo, finché non si vede il fondo di B. `visto` vale per l'id.
    #[test]
    fn visto_riparte_con_un_altro_permesso() {
        use slint::platform::Key;
        let lungo = |id: &str, parola: &str| permesso_con_dati(id, &format!("{parola} ").repeat(400));
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![
            lungo("claude.permesso.a", "alfa"),
            lungo("claude.permesso.b", "beta"),
        ])));
        tasto(&p, Key::Return);
        lascia_girare(&p);
        tasto(&p, Key::UpArrow);
        for _ in 0..200 {
            if ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_some() {
                break;
            }
            tasto(&p, Key::DownArrow);
            lascia_girare(&p);
        }
        assert!(ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_some(), "letto A, «Consenti» c'è");
        p.invoke_apri_coda_su(1);
        assert!(ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none(), "B appena arrivato: «Consenti» di A");
        lascia_girare(&p);
        let gruppo = elemento(&p, "Ti aspetta · Agenti: my-shop chiede: Comando");
        assert!(gruppo.accessible_description().unwrap_or_default().starts_with("beta"), "il permesso B");
        assert!(ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none(), "B non letto: «Consenti»");
        assert!(elemento(&p, "Leggi fino in fondo per consentire").accessible_role().is_some());
        con_modificatori(&p, &[Key::Control], Key::Return);
        tasto(&p, Key::RightArrow);
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(azioni.borrow().is_empty(), "concesso B senza leggerlo: {:?}", azioni.borrow());
    }

    /// Fix 1 del Task 3 (ruling del coordinatore): chi usa il mouse torna all'elenco della Coda
    /// con «Torna all'elenco» (fuori dalla fascia delle righe: lo prova
    /// `pulsanti_del_permesso_fuori_dai_bersagli_di_prima`). Non decide nulla.
    #[test]
    fn torna_all_elenco_col_mouse() {
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_con_dati("claude.permesso.1", "npm test")])));
        let (x, y) = centro(&elemento(&p, "Apri"));
        clic_in(&p, x, y);
        lascia_girare(&p);
        assert!(permesso_aperto(&p));
        let torna = elemento(&p, "Torna all'elenco");
        assert_eq!(torna.accessible_role(), Some(AccessibleRole::Button));
        let (x, y) = centro(&torna);
        clic_in(&p, x, y);
        lascia_girare(&p);
        assert!(!permesso_aperto(&p), "il permesso resta aperto");
        assert!(elemento(&p, "In attesa").accessible_role().is_some(), "l'elenco torna");
        assert!(azioni.borrow().is_empty());
    }

    /// Ridisegno F2, Task 3 (pre-flight C1, C2): il permesso della Coda è un'istanza fissa del
    /// pannello, mai dentro un `if` né un `for`. Un id dentro un `if` non si raggiunge da fuori
    /// (spike del Task 3: «Cannot access id»), e un componente creato al momento dell'apertura
    /// non vedrebbe l'incremento di `armamenti` che la accompagna (l'aspetto inerte del Task 4).
    /// Ridisegno F2, Task 7 (pre-flight C1): lo stesso per il secondo permesso fisso, quello del
    /// dettaglio di Agenti.
    #[test]
    fn permesso_fisso_fuori_dagli_if() {
        let sorgente = include_str!("../ui/pannello.slint");
        fuori_dagli_if(sorgente, "coda-permesso := Permesso", 2);
        fuori_dagli_if(sorgente, "agenti-permesso := Permesso", 2);
    }

    /// L'elemento che comincia con `inizio` in `sorgente` non sta dentro un `if` né un `for`, ed è
    /// dentro almeno `minimo` blocchi (il componente stesso è il primo).
    fn fuori_dagli_if(sorgente: &str, inizio: &str, minimo: usize) {
        let righe: Vec<&str> = sorgente.lines().map(super::senza_commento).collect();
        let i = righe.iter().position(|r| r.contains(inizio)).unwrap_or_else(|| panic!("manca «{inizio}»"));
        let mut profondita = 0i32;
        let mut contenitori = 0;
        for r in righe[..i].iter().rev() {
            profondita += r.matches('}').count() as i32 - r.matches('{').count() as i32;
            if profondita < 0 {
                let t = r.trim_start();
                assert!(!(t.starts_with("if ") && !t.starts_with("if (")) && !t.starts_with("for "), "il permesso sta dentro «{t}»");
                contenitori += 1;
                profondita = 0;
            }
        }
        assert!(contenitori >= minimo, "«{inizio}» dentro {contenitori} blocchi");
    }

    /// Ridisegno F1, Task 7: → su una riga di permesso porta il fuoco vero su «Nega» (mai su
    /// «Consenti»), qualunque sia l'ordine dei pulsanti; ← torna alla riga. All'ingresso della Coda
    /// il fuoco è sulla riga, non su un pulsante.
    #[test]
    fn coda_entra_su_nega() {
        use slint::platform::Key;
        for consenti_primo in [false, true] {
            let mut voce = voce_coda("p", "Permesso", LivelloUi::Bloccante, "Ti aspetta · Agenti", true);
            if consenti_primo {
                let v: Vec<PulsanteUi> = voce.pulsanti.iter().collect();
                voce.pulsanti = ModelRc::new(VecModel::from(vec![v[1].clone(), v[0].clone()]));
            }
            let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![voce])));
            tasto(&p, Key::DownArrow);
            assert_eq!(etichetta_col_fuoco(&p), "Permesso, Ti aspetta · Agenti", "consenti_primo={consenti_primo}: la riga");
            tasto(&p, Key::RightArrow);
            assert_eq!(etichetta_col_fuoco(&p), "Nega", "consenti_primo={consenti_primo}: si entra su «Nega»");
            tasto(&p, Key::Return);
            assert_eq!(*azioni.borrow(), ["nega"], "consenti_primo={consenti_primo}: Invio su «Nega» nega");
        }
        // Senza «Nega»: il primo pulsante.
        let mut voce = voce_coda("r", "Casa non raggiungibile", LivelloUi::Attenzione, "Guarda presto · Casa", false);
        voce.pulsanti = ModelRc::new(VecModel::from(vec![PulsanteUi { id: "riprova".into(), testo: "Riprova".into(), delicato: false }]));
        let (p, _) = pannello_in_coda(ModelRc::new(VecModel::from(vec![voce])));
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Riprova");
        tasto(&p, Key::LeftArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Casa non raggiungibile, Guarda presto · Casa", "← alla riga");
    }

    /// Un permesso col riassunto lungo (il comando) e la sessione, come lo scrive `voce_permesso`.
    fn permesso_lungo(righe: usize) -> VoceAttesaUi {
        let comando: Vec<String> =
            (0..righe).map(|i| format!("Remove-Item -Recurse -Force C:\\Work\\cartella-{i}\\sottocartella")).collect();
        VoceAttesaUi {
            dettaglio: format!("{}\nSessione: progetto-a", comando.join(" ; ")).into(),
            ..voce_coda(
                "claude.permesso.1",
                "Claude chiede: PowerShell Remove-Item -Recurse -Force C:\\Work\\cartella-0\\sottocartella ; Remove-Item -Recurse…",
                LivelloUi::Bloccante,
                "Aspetta te · Agenti",
                true,
            )
        }
    }

    /// Fix 1 del Task 7 (C1, sostituisce `titolo_della_voce_espansa_va_a_capo`): un permesso si
    /// apre col titolo a capo (più righe, non tagliato in una) e il testo intero (comando e
    /// sessione) per Narrator e sullo schermo; la riga chiusa non offre «Consenti» ma «Apri».
    /// Ridisegno F2, Task 3: lo apre il componente `Permesso` del guscio (senza dati divisi:
    /// titolo e dettaglio), non più `VoceAperta`.
    #[test]
    fn permesso_aperto_si_legge_intero() {
        let (p, _) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_lungo(2)])));
        assert!(ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none(), "nella riga niente «Consenti»");
        assert_eq!(elemento(&p, "Apri").accessible_role(), Some(AccessibleRole::Button));
        elemento(&p, "Apri").invoke_accessible_default_action();
        lascia_girare(&p);
        let titolo = ElementHandle::find_by_element_id(&p, "Permesso::titolo").next().expect("il titolo del permesso");
        assert!(titolo.size().height > 30.0, "titolo lungo a capo: {}", titolo.size().height);
        let voce = ElementHandle::find_by_accessible_label(&p, &format!("Ti aspetta · Agenti: {}", permesso_lungo(2).titolo))
            .find(|e| e.accessible_role() == Some(AccessibleRole::Groupbox))
            .expect("il permesso aperto");
        let descrizione = voce.accessible_description().unwrap_or_default();
        assert!(descrizione.contains("cartella-1") && descrizione.ends_with("Sessione: progetto-a"), "{descrizione}");
        // Il testo sta in un riquadro visibile sotto il titolo, in mono.
        let dettaglio = ElementHandle::find_by_element_id(&p, "Permesso::dettaglio").next().expect("il testo intero");
        assert!(dettaglio.size().height > 0.0 && dettaglio.absolute_position().y >= titolo.absolute_position().y + titolo.size().height);
        let sorgente = include_str!("../ui/guscio/permesso.slint");
        let inizio = sorgente.find("dettaglio := Text").expect("il testo intero");
        assert!(sorgente[inizio..inizio + 500].contains("font-family: Tema.carattere-mono"), "il comando in mono");
    }

    /// Un clic sinistro (premuto e rilasciato) in questo punto della finestra.
    fn clic_in(p: &Pannello, x: f32, y: f32) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let posizione = slint::LogicalPosition::new(x, y);
        p.window().dispatch_event(WindowEvent::PointerMoved { position: posizione });
        p.window().dispatch_event(WindowEvent::PointerPressed { position: posizione, button: PointerEventButton::Left });
        p.window().dispatch_event(WindowEvent::PointerReleased { position: posizione, button: PointerEventButton::Left });
    }

    /// Un clic voluto, come lo fa una mano: il puntatore arriva (un punto accanto), si posa sul
    /// punto e preme. Ruling del Task 7, I1: «Nega» e «Consenti» contano il clic solo col
    /// puntatore mosso sopra di loro dopo la comparsa.
    fn clic_deciso(p: &Pannello, x: f32, y: f32) {
        use slint::platform::WindowEvent;
        p.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x - 1.0, y) });
        clic_in(p, x, y);
    }

    /// Premuto e rilasciato senza alcun movimento (il puntatore è già lì).
    fn clic_fermo(p: &Pannello, x: f32, y: f32) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let posizione = slint::LogicalPosition::new(x, y);
        p.window().dispatch_event(WindowEvent::PointerPressed { position: posizione, button: PointerEventButton::Left });
        p.window().dispatch_event(WindowEvent::PointerReleased { position: posizione, button: PointerEventButton::Left });
    }

    /// Il centro di un elemento, in coordinate della finestra.
    fn centro(e: &ElementHandle) -> (f32, f32) {
        let (pos, lato) = (e.absolute_position(), e.size());
        (pos.x + lato.width / 2.0, pos.y + lato.height / 2.0)
    }

    /// Fix 2 del Task 7 (N1): nel permesso aperto «Nega» non si sposta mai. Prima del fondo del
    /// testo il posto di «Consenti» resta vuoto e inerte (nessun clic, nessun nome per Narrator);
    /// quando il fondo si vede «Consenti» nasce lì, e «Nega» è dove era. Un clic dove c'era «Nega»
    /// nega sempre.
    #[test]
    fn nega_non_si_sposta_quando_compare_consenti() {
        use slint::platform::Key;
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_lungo(12)])));
        tasto(&p, Key::Return);
        lascia_girare(&p);
        let nega_prima = elemento(&p, "Nega");
        let (prima, lato_prima) = (nega_prima.absolute_position(), nega_prima.size());
        assert!(ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none());
        tasto(&p, Key::UpArrow);
        for _ in 0..40 {
            if ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_some() {
                break;
            }
            tasto(&p, Key::DownArrow);
            lascia_girare(&p);
        }
        let consenti = elemento(&p, "Consenti");
        let nega = elemento(&p, "Nega");
        assert_eq!((nega.absolute_position(), nega.size()), (prima, lato_prima), "«Nega» non si è spostato");
        // Il clic dove si era visto «Nega» nega.
        clic_deciso(&p, prima.x + lato_prima.width / 2.0, prima.y + lato_prima.height / 2.0);
        assert_eq!(*azioni.borrow(), ["nega"], "il clic dove era «Nega» nega");
        // «Consenti» non sta sopra «Nega».
        let (cx, _) = centro(&consenti);
        assert!(cx > prima.x + lato_prima.width || cx < prima.x, "«Consenti» accanto, non sopra");
    }

    /// Fix 2 del Task 7 (N1, caso secondario): un doppio clic su «Apri» di una riga bassa non
    /// concede mai: il secondo clic non trova «Consenti» dove c'era «Apri». Ridisegno F2, Task 3
    /// (F1 Task 7 n3): era `doppio_clic_su_apri_non_consente`; prova la posizione, il nome lo dice.
    #[test]
    fn consenti_non_nasce_sotto_apri() {
        let mut voci: Vec<VoceAttesaUi> =
            (0..3).map(|i| voce_coda(&format!("i{i}"), &format!("Avviso {i}"), LivelloUi::Informazione, "Quando vuoi · PC", false)).collect();
        voci.push(voce_coda("claude.permesso.9", "Permesso basso", LivelloUi::Bloccante, "Aspetta te · Agenti", true));
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(voci)));
        let apri = elemento(&p, "Apri");
        let (x, y) = centro(&apri);
        clic_in(&p, x, y);
        lascia_girare(&p);
        assert!(permesso_aperto(&p), "il primo clic apre");
        clic_in(&p, x, y);
        lascia_girare(&p);
        assert!(azioni.borrow().iter().all(|a| a != "consenti"), "il doppio clic ha concesso: {:?}", azioni.borrow());
        // Anche il posto di «Consenti» non è mai dove era «Apri».
        let consenti = elemento(&p, "Consenti");
        let (pos, lato) = (consenti.absolute_position(), consenti.size());
        let dentro = x >= pos.x && x <= pos.x + lato.width && y >= pos.y && y <= pos.y + lato.height;
        assert!(!dentro, "«Consenti» sta dove era «Apri»");
    }

    /// Fix 1 del Task 7 (C1, dec. 11): dalla pillola («Apri» o clic su un permesso) il pannello
    /// nasce sulla Coda col permesso già aperto e il testo intero, il fuoco su «Nega». Dal Task 8
    /// di F2 è il ripiego (`DallaPillola::PermessoInCoda`): un permesso senza riga nella pagina
    /// Agenti.
    #[test]
    fn dalla_pillola_il_permesso_si_apre_intero() {
        use slint::platform::Key;
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![
            voce_coda("casa", "Casa non raggiungibile", LivelloUi::Attenzione, "Guarda presto · Casa", false),
            permesso_lungo(2),
        ])));
        p.set_vista("panoramica".into());
        p.invoke_apri_coda_su(1);
        lascia_girare(&p);
        assert_eq!(p.get_vista(), "coda");
        assert!(permesso_aperto(&p), "il testo intero");
        tasto(&p, Key::Escape);
        tasto(&p, Key::Return);
        lascia_girare(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "riaperto da tastiera, il fuoco su «Nega»");
        assert!(azioni.borrow().is_empty());
    }

    /// Fix 1 del Task 7 (C1): col testo più lungo del riquadro «Consenti» non c'è (né col clic né
    /// con la tastiera né con Ctrl+Invio) finché il fondo del testo non si è visto; scorso il
    /// testo fino in fondo compare, e solo Ctrl+Invio concede.
    #[test]
    fn consenso_impossibile_prima_del_fondo_del_testo() {
        use slint::platform::Key;
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_lungo(12)])));
        tasto(&p, Key::Return);
        lascia_girare(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        assert!(ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none(), "«Consenti» prima del fondo");
        assert!(ElementHandle::find_by_accessible_label(&p, "Leggi fino in fondo per consentire").next().is_some());
        // → e Ctrl+Invio non portano a nulla.
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "il consenso nascosto non si raggiunge");
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(azioni.borrow().is_empty(), "concesso senza aver letto: {:?}", azioni.borrow());
        // ↑ al testo, poi ↓ lo scorre fino in fondo; solo allora ↓ passa ai pulsanti.
        tasto(&p, Key::UpArrow);
        let mut passi = 0;
        while ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none() {
            assert_eq!(etichetta_col_fuoco(&p), format!("Ti aspetta · Agenti: {}", permesso_lungo(12).titolo), "sul testo");
            tasto(&p, Key::DownArrow);
            lascia_girare(&p);
            passi += 1;
            assert!(passi < 40, "il fondo del testo non arriva");
        }
        assert!(passi > 1, "il testo doveva scorrere: {passi} passi");
        assert!(azioni.borrow().is_empty());
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        tasto(&p, Key::Return);
        assert!(azioni.borrow().is_empty(), "Invio da solo non concede");
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(*azioni.borrow(), ["consenti"]);
        // Esc richiude il permesso: di nuovo la riga, senza «Consenti».
        tasto(&p, Key::Escape);
        lascia_girare(&p);
        assert!(ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none());
        assert_eq!(p.get_vista(), "coda");
    }

    /// Ondata finale F1 (Task 7 n2): il fondo di un testo LUNGO riarma «Consenti» da solo. Aprire
    /// il permesso chiede un riarmo; scorrere fino in fondo, dove «Consenti» nasce, ne chiede un
    /// altro (i 600 ms ripartono da lì, non dall'apertura). Senza `consenti-compare` in
    /// `visto-fondo` la seconda richiesta manca.
    #[test]
    fn fondo_del_testo_lungo_riarma_il_consenso() {
        use slint::platform::Key;
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_lungo(12)])));
        let riarmi = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let r = riarmi.clone();
        p.on_consenti_compare(move || r.set(r.get() + 1));
        tasto(&p, Key::Return);
        lascia_girare(&p);
        let all_apertura = riarmi.get();
        assert_eq!(all_apertura, 1, "aprire il permesso riarma una volta");
        tasto(&p, Key::UpArrow);
        let mut passi = 0;
        while ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none() {
            assert_eq!(riarmi.get(), all_apertura, "riarmato prima del fondo (passo {passi})");
            tasto(&p, Key::DownArrow);
            lascia_girare(&p);
            passi += 1;
            assert!(passi < 40, "il fondo del testo non arriva");
        }
        assert!(passi > 1, "il testo doveva scorrere: {passi} passi");
        assert_eq!(riarmi.get(), all_apertura + 1, "il fondo del testo riarma «Consenti»");
        assert!(azioni.borrow().is_empty());
    }

    /// Ridisegno F1, Task 7 (C1, regola M3): «Nega» e «Consenti» sono entrambi neutri, senza
    /// tinta d'azione; la tinta resta all'ultimo pulsante di una voce che non è un permesso
    /// («Apri», «Riprova»). Sostituisce `nega_e_consenti_sono_neutri` (la voce espansa non c'è più).
    #[test]
    fn coda_nega_e_consenti_sono_neutri() {
        use crate::{RegolaPulsanti, TipoPulsante};
        piattaforma_di_prova();
        let p = pannello();
        let regola = p.global::<RegolaPulsanti>();
        // «Nega» (primo, non delicato) e «Consenti» (ultimo, delicato): nessuno ha la tinta.
        assert_eq!(regola.invoke_tipo(false, false), TipoPulsante::Neutro, "Nega");
        assert_eq!(regola.invoke_tipo(true, true), TipoPulsante::Neutro, "Consenti");
        // Un'azione sicura in coda la mantiene.
        assert_eq!(regola.invoke_tipo(true, false), TipoPulsante::Azione, "Apri");
        // La regola vale solo se la Coda e la pillola la usano davvero: se tornassero a decidere da
        // sé (ultimo = azione) questo test deve fallire.
        for (nome, sorgente) in [
            ("impianti/elenco.slint", include_str!("../ui/impianti/elenco.slint")),
            ("guscio/permesso.slint", include_str!("../ui/guscio/permesso.slint")),
            ("pillola.slint", include_str!("../ui/pillola.slint")),
            ("guscio/voce.slint", include_str!("../ui/guscio/voce.slint")),
        ] {
            assert!(sorgente.contains("RegolaPulsanti.tipo("), "{nome} non usa RegolaPulsanti.tipo");
            assert!(!sorgente.contains("TipoPulsante.azione"), "{nome} decide la tinta da sé");
        }
    }

    /// Ridisegno F1, Task 7 (Review Focus 2): il fuoco su «Consenti» dell'ultima riga, e la riga
    /// sparisce (permesso risolto nel terminale). Il fuoco va sulla riga precedente, non si perde,
    /// e il tasto ↑ seguente funziona.
    #[test]
    fn ultima_voce_tolta_col_fuoco_addosso() {
        use slint::platform::Key;
        let voci = std::rc::Rc::new(VecModel::from(vec![
            voce_coda("a", "Primo", LivelloUi::Bloccante, "Ti aspetta · Agenti", true),
            voce_coda("b", "Secondo", LivelloUi::Bloccante, "Ti aspetta · Agenti", true),
            voce_coda("c", "Terzo", LivelloUi::Bloccante, "Ti aspetta · Agenti", true),
        ]));
        let (p, azioni) = pannello_in_coda(ModelRc::from(voci.clone()));
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        // Il terzo si apre (Invio), → su «Consenti».
        tasto(&p, Key::Return);
        lascia_girare(&p);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        voci.remove(2);
        // I `changed` girano al giro seguente del ciclo d'eventi.
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Secondo, Ti aspetta · Agenti", "il fuoco va sulla riga precedente");
        assert_eq!(ruolo_col_fuoco(&p), i_slint_core::items::AccessibleRole::ListItem, "sulla riga, non sul permesso chiuso");
        // Una riga che arriva dopo non si prende il fuoco da sola.
        voci.push(voce_coda("d", "Quarto", LivelloUi::Bloccante, "Ti aspetta · Agenti", true));
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Secondo, Ti aspetta · Agenti", "il fuoco resta dov'era");
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Primo, Ti aspetta · Agenti", "il tasto seguente non si perde");
        // Una voce diversa al posto di quella aperta (stesso numero di righe): il permesso si
        // chiude, il fuoco lascia «Consenti» e torna sulla riga, mai sul consenso di un'altra
        // richiesta.
        tasto(&p, Key::Return);
        lascia_girare(&p);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        voci.set_row_data(0, voce_coda("z", "Un altro", LivelloUi::Bloccante, "Ti aspetta · Agenti", true));
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Un altro, Ti aspetta · Agenti");
        assert_eq!(ruolo_col_fuoco(&p), i_slint_core::items::AccessibleRole::ListItem, "la riga, il permesso si è chiuso");
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(azioni.borrow().is_empty(), "Ctrl+Invio sulla riga non concede: {:?}", azioni.borrow());
    }

    /// Ridisegno F1, Task 7: la Coda scorre; la riga col fuoco sotto il bordo viene portata in
    /// vista, e risalendo anche la prima torna dentro.
    #[test]
    fn coda_porta_in_vista_la_riga_col_fuoco() {
        use slint::platform::Key;
        let (p, _) = pannello_in_coda(voci_attesa(8));
        let lista = elemento(&p, "In attesa");
        assert_eq!(lista.accessible_role(), Some(AccessibleRole::List));
        let (cima, fondo) = (lista.absolute_position().y, lista.absolute_position().y + lista.size().height);
        // Una riga ritagliata fuori dalla lista non si trova affatto: è fuori vista.
        let dentro = |i: usize| {
            ElementHandle::find_by_accessible_label(&p, &format!("Titolo {i}, Quando vuoi · prova")).next().is_some_and(|r| {
                let y = r.absolute_position().y;
                y >= cima - 0.5 && y + r.size().height <= fondo + 0.5
            })
        };
        assert!(!dentro(7), "l'ultima riga parte fuori vista");
        for _ in 0..8 {
            tasto(&p, Key::DownArrow);
            slint::platform::update_timers_and_animations();
        }
        assert_eq!(etichetta_col_fuoco(&p), "Titolo 7, Quando vuoi · prova");
        assert!(dentro(7), "la riga col fuoco è in vista");
        for _ in 0..8 {
            tasto(&p, Key::UpArrow);
            slint::platform::update_timers_and_animations();
        }
        assert!(dentro(0), "risalendo la prima torna in vista");
    }

    // ─── Coda e colori di stato (giro grafico, Task 3) ───

    /// Il pannello di prova che disegna, aperto sulla Coda con queste righe e senza filtri, e la sua
    /// foto con la scala (pixel per punto logico).
    fn coda_fotografata(righe: Vec<crate::RigaCodaUi>, filtri: Vec<crate::FiltroUi>) -> (Pannello, slint::SharedPixelBuffer<slint::Rgba8Pixel>, f32) {
        super::piattaforma_che_disegna();
        let (p, _, _) = pannello_coda_completa(righe, filtri);
        fine_arrivo();
        let foto = p.window().take_snapshot().expect("il disegno del pannello");
        let scala = foto.width() as f32 / p.window().size().to_logical(p.window().scale_factor()).width;
        (p, foto, scala)
    }

    /// Il punto (x, y) logico della foto: il colore del pixel.
    fn pixel(foto: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, scala: f32, x: f32, y: f32) -> (u8, u8, u8) {
        let px = foto.as_slice()[(y * scala) as usize * foto.width() as usize + (x * scala) as usize];
        (px.r, px.g, px.b)
    }

    /// Giro grafico, A1: «Quando vuoi» è neutro (`testo-tenue`), non il blu di «Guarda presto»:
    /// il livello nel token, il trattino della riga e quello del filtro nel disegno (Task 11a, 2B:
    /// l'intestazione del livello non c'è più, il livello lo dice il segno).
    #[test]
    fn quando_vuoi_e_neutro() {
        let tema = super::tema_slint();
        assert_eq!(
            super::colore_del_token(&tema, "informazione"),
            super::colore_del_token(&tema, "testo-tenue"),
            "il livello informazione è neutro"
        );
        assert_ne!(super::colore_del_token(&tema, "informazione"), super::colore_del_token(&tema, "petalo-3"));
        let righe = vec![riga_voce("i1", "Lavatrice finita", LivelloUi::Informazione, "Casa", "casa", &[("archivia", "Archivia")])];
        let (p, foto, scala) = coda_fotografata(righe, filtri_coda_di_prova(1, 0, 0, 1));
        let (tenue, blu) = (rgb_del_token("testo-tenue"), rgb_del_token("petalo-3"));
        let riga = rettangolo(&elemento(&p, "Lavatrice finita, Guarda presto · Casa"));
        let filtro = rettangolo(&elemento(&p, "Quando vuoi, 1 voce"));
        // Il trattino 11 × 2 del livello, al centro della riga da 32.
        let trattino_riga = (riga.0 + 10.0, riga.1 + 10.0, riga.0 + 26.0, riga.1 + 22.0);
        assert!(ha_il_colore(&foto, scala, trattino_riga, tenue), "il trattino della riga è tenue");
        assert!(!ha_il_colore(&foto, scala, trattino_riga, blu), "il trattino della riga non è blu");
        // Tutto il filtro e tutta la riga: nessun pixel blu.
        for (nome, r) in [("filtro", filtro), ("riga", riga)] {
            assert!(!ha_il_colore(&foto, scala, r, blu), "{nome}: blu di «guarda presto»");
        }
    }

    /// Il colore di sfondo di un pulsante (a sinistra del testo, dentro l'angolo arrotondato).
    fn fondo_del_pulsante(foto: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, scala: f32, e: &ElementHandle) -> (u8, u8, u8) {
        let (x0, y0, _, y1) = rettangolo(e);
        pixel(foto, scala, x0 + 5.0, (y0 + y1) / 2.0)
    }

    /// Giro grafico, A2, rivisto dal Task 11a (2B): la Coda non ha un'azione consigliata (il bianco
    /// della vista), quindi nessun pulsante è bianco: «Apri il terminale» (il rimedio, con la parola)
    /// è grigio (`g3`) anche sulla voce che aspetta, e «Archivia» è un'icona grigia (`g3`) uguale in ogni
    /// riga.
    #[test]
    fn la_coda_non_ha_pulsanti_bianchi() {
        let aspetta = riga_voce("a", "Claude ti aspetta · my-shop", LivelloUi::Attenzione, "Agenti", "agenti", &[("terminale", "Apri il terminale")]);
        let fatto = crate::RigaCodaUi {
            fatto: true,
            ..riga_voce("f", "Claude ha finito · blog", LivelloUi::Informazione, "Agenti", "agenti", &[("terminale", "Apri il terminale"), ("ho-capito", "Archivia")])
        };
        let righe = vec![
            aspetta,
            riga_voce("i1", "Lavatrice finita", LivelloUi::Informazione, "Casa", "casa", &[("archivia", "Archivia")]),
            fatto,
            riga_voce("i2", "Cuffie al 9 %", LivelloUi::Informazione, "PC", "pc", &[("ho-capito", "Archivia")]),
        ];
        let (p, foto, scala) = coda_fotografata(righe, vec![]);
        let grigio = rgb_del_token("g3");
        let parole: Vec<ElementHandle> = ElementHandle::find_by_accessible_label(&p, "Apri il terminale").collect();
        assert_eq!(parole.len(), 2, "i due rimedi con la parola");
        for e in &parole {
            assert_eq!(fondo_del_pulsante(&foto, scala, e), grigio, "il rimedio è grigio");
        }
        let archivia: Vec<ElementHandle> = ElementHandle::find_by_element_type_name(&p, "PulsanteArchivia").collect();
        assert_eq!(archivia.len(), 3, "un'icona «Archivia» per ogni riga archiviabile");
        for e in &archivia {
            assert_eq!(fondo_del_pulsante(&foto, scala, e), grigio, "l'icona è grigia g3, non bianca");
        }
    }

    /// Giro grafico, A2 con un permesso (ruling 2): nessun altro pulsante è bianco e quelli del
    /// permesso restano com'erano, entrambi neutri.
    #[test]
    fn con_un_permesso_nessun_bianco() {
        let permesso = crate::RigaCodaUi {
            genere: 1,
            voce: permesso_con_dati("claude.permesso.1", "npm test"),
            ..Default::default()
        };
        let righe = vec![
            permesso,
            riga_voce("i1", "Lavatrice finita", LivelloUi::Informazione, "Casa", "casa", &[("archivia", "Archivia")]),
            riga_voce("a", "Claude ti aspetta · blog", LivelloUi::Attenzione, "Agenti", "agenti", &[("terminale", "Apri il terminale")]),
        ];
        let (p, foto, scala) = coda_fotografata(righe, vec![]);
        let (bianco, grigio) = (rgb_del_token("primario"), rgb_del_token("g3"));
        for nome in ["Nega", "Apri", "Apri il terminale"] {
            let e = elemento(&p, nome);
            assert_ne!(fondo_del_pulsante(&foto, scala, &e), bianco, "«{nome}» è bianco con un permesso nella Coda");
            assert_eq!(fondo_del_pulsante(&foto, scala, &e), grigio, "«{nome}» è grigio");
        }
        // «Archivia» è un'icona (Task 11a, 2B) col nome della voce: grigia `g3` come gli altri, mai bianca.
        let archivia = elemento(&p, "Archivia Lavatrice finita");
        assert_ne!(fondo_del_pulsante(&foto, scala, &archivia), bianco, "«Archivia» è bianco con un permesso nella Coda");
        assert_eq!(fondo_del_pulsante(&foto, scala, &archivia), grigio, "«Archivia» è grigio");
    }

    /// Decisione di Paolo (10/12): il fatto non visto è verde acqua (`Tema.fatto`, `--fatto` della
    /// tavola), non più blu: il blu `petalo-3` resta per «guarda presto». Vale per il segno «^ ^» e
    /// il nome «FATTO» della Coda, la capsula della carta, gli occhi della riga alta e della pillola
    /// e la luce del fatto nuovo. Il contrasto regge anche per il testo (≥ 4,5:1 sui grigi di fondo).
    #[test]
    fn fatto_in_verde_acqua() {
        use crate::TonoModuloUi as T;
        let tema = super::tema_slint();
        let (acqua, blu) = (rgb_del_token("fatto"), rgb_del_token("petalo-3"));
        assert_eq!(acqua, (0x2d, 0xd4, 0xbf), "il verde acqua della tavola");
        let da_colore = |c: (u8, u8, u8)| slint::Color::from_rgb_u8(c.0, c.1, c.2);
        // Il segno «^ ^» di una voce fatta nella Coda.
        let fatto = crate::RigaCodaUi {
            fatto: true,
            ..riga_voce("f", "Claude ha finito · blog", LivelloUi::Informazione, "Agenti", "agenti", &[("terminale", "Apri il terminale")])
        };
        let (p, foto, scala) = coda_fotografata(vec![fatto], vec![]);
        let (x0, y0, _, y1) = rettangolo(&elemento(&p, "Claude ha finito · blog, Guarda presto · Agenti"));
        let segno = (x0 + 8.0, y0 + (y1 - y0) / 2.0 - 6.0, x0 + 28.0, y0 + (y1 - y0) / 2.0 + 6.0);
        assert!(ha_il_colore(&foto, scala, segno, acqua), "il «^ ^» è verde acqua");
        assert!(!ha_il_colore(&foto, scala, segno, blu), "non blu");
        // Gli occhi della riga alta, la luce della pillola e i suoi occhi.
        let (riga_alta, _) = pannello_casa();
        riga_alta.set_tono_isola(T::Fatto);
        assert_eq!(riga_alta.get_occhi_colore(), da_colore(rgb_del_token("occhio-fatto")), "occhi della riga alta");
        assert_ne!(rgb_del_token("occhio-fatto"), rgb_del_token("occhio-guarda"));
        assert_eq!(rgb_del_token("luce-fatto-nuovo"), acqua, "luce del fatto nuovo");
        // Il blu resta di «guarda presto».
        riga_alta.set_tono_isola(T::Guarda);
        assert_eq!(riga_alta.get_occhi_colore(), da_colore(rgb_del_token("occhio-guarda")));
        assert_eq!(rgb_del_token("guarda"), blu);
        // Contrasto del verde acqua sui fondi (WCAG: ≥ 3:1 per i segni, ≥ 4,5:1 per il testo).
        for fondo in ["g1", "g2", "g3"] {
            let c = super::contrasto(&super::colore_del_token(&tema, "fatto"), &super::colore_del_token(&tema, fondo));
            assert!(c >= 4.5, "il verde acqua su {fondo}: {c:.1}:1");
        }
    }

    /// Giro grafico, A3: la voce «Claude ha finito» ha il segno «^ ^» nel colore del fatto non
    /// visto (verde acqua, decisione di Paolo del 10/12), non il trattino né un colore di livello.
    #[test]
    fn claude_ha_finito_segno_fatto_icona_agenti() {
        let fatto = crate::RigaCodaUi {
            fatto: true,
            ..riga_voce("f", "Claude ha finito · blog", LivelloUi::Informazione, "Agenti", "agenti", &[("terminale", "Apri il terminale")])
        };
        let altra = riga_voce("i1", "Lavatrice finita", LivelloUi::Informazione, "Casa", "casa", &[("archivia", "Archivia")]);
        let (p, foto, scala) = coda_fotografata(vec![fatto, altra], vec![]);
        // La voce «fatto» c'è solo finché non è vista: nella Coda è un fatto non visto, verde acqua.
        let (acqua, blu, tenue) = (rgb_del_token("fatto"), rgb_del_token("petalo-3"), rgb_del_token("testo-tenue"));
        let segno = |nome: &str| {
            let (x0, y0, _, y1) = rettangolo(&elemento(&p, nome));
            (x0 + 8.0, y0 + (y1 - y0) / 2.0 - 6.0, x0 + 28.0, y0 + (y1 - y0) / 2.0 + 6.0)
        };
        let del_fatto = segno("Claude ha finito · blog, Guarda presto · Agenti");
        assert!(ha_il_colore(&foto, scala, del_fatto, acqua), "il «^ ^» è verde acqua, fatto non visto");
        assert!(!ha_il_colore(&foto, scala, del_fatto, blu) && !ha_il_colore(&foto, scala, del_fatto, tenue), "né blu né il trattino");
        let dell_altra = segno("Lavatrice finita, Guarda presto · Casa");
        assert!(ha_il_colore(&foto, scala, dell_altra, tenue) && !ha_il_colore(&foto, scala, dell_altra, blu), "le altre hanno il trattino");
    }

    /// Giro grafico, A13: il titolo di «collegamento da aggiornare» e il suo motivo (seconda riga)
    /// stanno nella misura della riga con i suoi pulsanti, senza ellissi. Misura: i caratteri
    /// incorporati (`moduli::misura`, `MARGINE` per la crenatura).
    #[test]
    fn titolo_voce_dentro_il_limite() {
        use crate::moduli::misura::{larghezza, Stile, MARGINE};
        let mut riga = riga_voce(
            "claude.aggiorna",
            crate::claude::TITOLO_AGGIORNA,
            LivelloUi::Informazione,
            "Agenti",
            "agenti",
            &[("impostazioni", "Impostazioni"), ("ho-capito", crate::coda::VERBO_TOGLI)],
        );
        riga.voce.sotto = format!("{} · Agenti", crate::claude::MOTIVO_AGGIORNA).into();
        // Coi filtri a sinistra, com'è la Coda vera: l'elenco è largo 564.
        let (p, _, _) = pannello_coda_completa(vec![riga], filtri_coda_di_prova(1, 0, 0, 1));
        let r = rettangolo(&elemento(&p, &format!("{}, {} · Agenti", crate::claude::TITOLO_AGGIORNA, crate::claude::MOTIVO_AGGIORNA)));
        assert_eq!(r.2 - r.0, 564.0, "la riga dell'elenco con i filtri");
        let impostazioni = rettangolo(&elemento(&p, "Impostazioni"));
        // Il testo parte a 60 dal bordo e si ferma 12 prima dei pulsanti (`RigaElenco`).
        let spazio = impostazioni.0 - (r.0 + 60.0) - 12.0;
        let titolo = larghezza(crate::claude::TITOLO_AGGIORNA, Stile::TitoloRiga);
        assert!(titolo + MARGINE <= spazio, "il titolo ({titolo:.1}) non sta in {spazio:.1}: ellissi");
        let sotto = larghezza(&format!("{} · Agenti", crate::claude::MOTIVO_AGGIORNA), Stile::Riga);
        assert!(sotto + MARGINE <= spazio, "il motivo ({sotto:.1}) non sta in {spazio:.1}: ellissi");
        // E quello di prima non ci stava: la prova che la misura può dire di no.
        // (Senza il «vai» lo spazio è cresciuto di 40: la prova negativa usa un titolo più lungo.)
        let prima = larghezza("Il collegamento con Claude Code di questo programma va aggiornato adesso", Stile::TitoloRiga);
        assert!(prima > spazio, "il titolo di prima ({prima:.1}) stava in {spazio:.1}; ora {titolo:.1}, motivo {sotto:.1}");
    }

    /// Giro grafico, A22: la riga di un permesso ha sotto il titolo il comando, in mono (non
    /// «livello · modulo» in Inter): la larghezza dei pixel accesi nella seconda riga è quella di
    /// «npm test» a 12 px mono (7,2 per carattere), non quella del nome per Narrator.
    #[test]
    fn voce_permesso_dice_chi() {
        let voce = VoceAttesaUi {
            titolo: "my-shop vuole eseguire un comando".into(),
            ..permesso_con_dati("claude.permesso.1", "npm test")
        };
        let (p, foto, scala) = coda_fotografata(vec![crate::test_ui::riga_coda_da_voce(0, voce)], vec![]);
        let (x0, y0, x1, _) = rettangolo(&elemento(&p, "my-shop vuole eseguire un comando, Ti aspetta · Agenti"));
        // La seconda riga: da y 22 a 36 della riga, a destra dell'icona (x 60) fino a «Nega».
        let nega = rettangolo(&elemento(&p, "Nega"));
        let limite = nega.0.min(x1) - 8.0;
        let accesi: Vec<f32> = (((x0 + 60.0) as usize)..(limite as usize))
            .filter(|&x| {
                ((y0 + 23.0) as usize..(y0 + 36.0) as usize).any(|y| {
                    let (r, g, b) = pixel(&foto, scala, x as f32, y as f32);
                    r.max(g).max(b) > 90
                })
            })
            .map(|x| x as f32)
            .collect();
        let larghezza_accesa = accesi.last().unwrap_or(&0.0) - accesi.first().unwrap_or(&0.0);
        assert!((50.0..=66.0).contains(&larghezza_accesa), "«npm test» in mono è largo ~58, non {larghezza_accesa}");
        // Il titolo, la riga col permesso per Narrator, resta quello che dice chi.
        assert!(ElementHandle::find_by_accessible_label(&p, "my-shop vuole eseguire un comando, Ti aspetta · Agenti").next().is_some());
    }

    /// Giro grafico, A17: con un comando di una riga il riquadro del terminale è alto quanto il
    /// contenuto, la cartella (la sessione) sta subito sotto il comando e «Ctrl Invio consente»
    /// subito sotto il riquadro (Coda) o sulla riga dei pulsanti (dettaglio di Agenti). «Nega» e
    /// «Consenti» stanno dov'erano (coordinate lette prima della modifica: M3).
    #[test]
    fn riquadro_terminale_alla_misura() {
        use slint::platform::Key;
        let comando = "npm test -- checkout --watch=false";
        let v = std::rc::Rc::new(VecModel::from(vec![permesso_con_dati("claude.permesso.1", comando)]));
        let (p, _) = pannello_in_coda(ModelRc::from(v));
        tasto(&p, Key::Return);
        lascia_girare(&p);
        // Le coordinate di prima: in alto a destra, alte 32, a 112 l'una e 8 fra loro.
        assert_eq!(rettangolo(&elemento(&p, "Nega")), (580.0, 44.0, 692.0, 76.0), "«Nega» della Coda");
        assert_eq!(rettangolo(&elemento(&p, "Consenti")), (700.0, 44.0, 812.0, 76.0), "«Consenti» della Coda");
        let riquadro = rettangolo(&parte(&p, "riquadro"));
        let (comando_r, sessione) = (rettangolo(&parte(&p, "comando")), rettangolo(&parte(&p, "sessione")));
        assert_eq!((riquadro.0, riquadro.1, riquadro.2), (60.0, 84.0, 812.0), "il riquadro parte dov'era");
        assert!(riquadro.3 - riquadro.1 < 100.0, "prima era alto 152, un comando di una riga non lo riempie: {riquadro:?}");
        // La cartella subito sotto il comando, il fondo del riquadro 12 sotto la cartella.
        assert!(sessione.1 >= comando_r.3 && sessione.1 - comando_r.3 <= 12.0, "cartella sotto il comando: {comando_r:?} {sessione:?}");
        assert!((riquadro.3 - sessione.3 - 12.0).abs() <= 0.6, "il riquadro finisce 12 sotto la cartella: {riquadro:?} {sessione:?}");
        // Il suggerimento sotto il riquadro.
        let chip = rettangolo(&elemento(&p, "Control Invio"));
        assert!(chip.1 >= riquadro.3 && chip.1 - riquadro.3 <= 12.0, "«Ctrl Invio» sotto il riquadro: {chip:?} {riquadro:?}");
        // Nel dettaglio di Agenti (pulsanti in basso): il suggerimento è sulla riga dei pulsanti.
        let (p, _, _) = agenti_col_permesso(
            vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0)],
            vec![permesso_con_dati(VOCE_P, comando)],
        );
        let (nega, consenti) = (rettangolo(&elemento(&p, "Nega")), rettangolo(&elemento(&p, "Consenti")));
        assert_eq!(nega, (554.0, 228.0, 666.0, 268.0), "«Nega» di Agenti");
        assert_eq!(consenti, (674.0, 228.0, 786.0, 268.0), "«Consenti» di Agenti");
        let chip = rettangolo(&elemento(&p, "Control Invio"));
        assert!(chip.1 >= nega.1 && chip.3 <= nega.3, "«Ctrl Invio» sulla riga dei pulsanti: {chip:?} {nega:?}");
        let riquadro = rettangolo(&parte(&p, "riquadro"));
        assert!(riquadro.3 <= nega.1 - 8.0 + 0.5, "il riquadro sta sopra la riga dei pulsanti: {riquadro:?}");
    }

    /// §13.1 (rimandato F5 Task 5 m2): se sparisce una voce sopra quella col fuoco, o ne arriva una,
    /// il fuoco resta sulla stessa voce, non sullo stesso numero di riga.
    #[test]
    fn fuoco_segue_la_voce_non_l_indice() {
        use slint::platform::Key;
        let voce = |id: &str, titolo: &str| voce_coda(id, titolo, LivelloUi::Attenzione, "Guarda presto · Agenti", false);
        let voci = std::rc::Rc::new(VecModel::from(vec![voce("a", "Primo"), voce("b", "Secondo"), voce("c", "Terzo"), voce("d", "Quarto")]));
        let (p, _) = pannello_in_coda(ModelRc::from(voci.clone()));
        // I `changed` girano a ogni giro del ciclo d'eventi: qui due, perché uno può scrivere ciò
        // che aspetta l'altro.
        let giro = || {
            slint::platform::update_timers_and_animations();
            slint::platform::update_timers_and_animations();
        };
        tasto(&p, Key::DownArrow);
        giro();
        assert_eq!(etichetta_col_fuoco(&p), "Secondo, Guarda presto · Agenti");
        // Sparisce quella sopra: il fuoco resta su «Secondo» (prima passava a «Terzo»).
        voci.remove(0);
        giro();
        assert_eq!(etichetta_col_fuoco(&p), "Secondo, Guarda presto · Agenti", "una voce sopra è sparita");
        // Ne arriva una sopra: il fuoco resta ancora su «Secondo».
        voci.insert(0, voce("z", "Nuovo"));
        giro();
        assert_eq!(etichetta_col_fuoco(&p), "Secondo, Guarda presto · Agenti", "una voce è arrivata sopra");
        // Una frecciata dopo parte da lì.
        tasto(&p, Key::DownArrow);
        giro();
        assert_eq!(etichetta_col_fuoco(&p), "Terzo, Guarda presto · Agenti");
        // Un'altra voce sparisce sotto quella col fuoco: nulla si muove.
        voci.remove(3);
        giro();
        assert_eq!(etichetta_col_fuoco(&p), "Terzo, Guarda presto · Agenti", "una voce sotto è sparita");
    }

    /// Revisione del Task 3 (I2, caso a): sparisce la voce col fuoco, il fuoco cade sulla voce che
    /// prende il suo posto e SI RIANCORA a lei: se poi ne arriva una sopra, il fuoco la segue.
    /// Dopo la ricaduta il tasto ↓ va alla voce che sta sotto quella ancorata.
    #[test]
    fn fuoco_si_riancora_dopo_la_ricaduta() {
        use slint::platform::Key;
        let voce = |id: &str, titolo: &str| voce_coda(id, titolo, LivelloUi::Attenzione, "Guarda presto · Agenti", false);
        let voci = std::rc::Rc::new(VecModel::from(vec![voce("a", "Primo"), voce("b", "Secondo"), voce("c", "Terzo"), voce("d", "Quarto")]));
        let (p, _) = pannello_in_coda(ModelRc::from(voci.clone()));
        let giro = || {
            slint::platform::update_timers_and_animations();
            slint::platform::update_timers_and_animations();
        };
        tasto(&p, Key::DownArrow);
        giro();
        // Sparisce proprio «Secondo»: il fuoco cade su «Terzo» (lo stesso indice).
        voci.remove(1);
        giro();
        // Arriva una voce sopra: il fuoco resta su «Terzo»; ↓ va a «Quarto» (con l'àncora vecchia
        // sarebbe andato da «Primo» a «Terzo»).
        voci.insert(0, voce("z", "Nuovo"));
        giro();
        tasto(&p, Key::DownArrow);
        giro();
        assert_eq!(etichetta_col_fuoco(&p), "Quarto, Guarda presto · Agenti", "il fuoco seguiva «Terzo»");
    }

    /// Revisione del Task 3 (I2, caso b): si entra nella Coda senza muovere il fuoco; arriva una
    /// voce sopra e il fuoco resta sulla prima voce di prima.
    #[test]
    fn fuoco_non_mosso_segue_la_prima_voce() {
        use slint::platform::Key;
        let voce = |id: &str, titolo: &str| voce_coda(id, titolo, LivelloUi::Attenzione, "Guarda presto · Agenti", false);
        let voci = std::rc::Rc::new(VecModel::from(vec![voce("a", "Primo"), voce("b", "Secondo")]));
        let (p, _) = pannello_in_coda(ModelRc::from(voci.clone()));
        let giro = || {
            slint::platform::update_timers_and_animations();
            slint::platform::update_timers_and_animations();
        };
        giro();
        voci.insert(0, voce("z", "Nuovo"));
        giro();
        tasto(&p, Key::DownArrow);
        giro();
        // Ancorato a «Primo» (ora in seconda riga): ↓ va a «Secondo»; seguendo l'indice sarebbe
        // andato a «Primo».
        assert_eq!(etichetta_col_fuoco(&p), "Secondo, Guarda presto · Agenti");
    }

    // ─── La Coda completa (ridisegno F5, Task 5): filtri, intestazioni, gruppi e «vai» ───

    /// Una voce della Coda come la scriverebbe il ponte (genere 1): `pulsanti` come (id, testo).
    fn riga_voce(id: &str, titolo: &str, livello: LivelloUi, modulo: &str, destinazione: &str, pulsanti: &[(&str, &str)]) -> crate::RigaCodaUi {
        let pulsanti: Vec<PulsanteUi> =
            pulsanti.iter().map(|(i, t)| PulsanteUi { id: (*i).into(), testo: (*t).into(), delicato: false }).collect();
        crate::RigaCodaUi {
            genere: 1,
            voce: VoceAttesaUi {
                modulo: modulo.into(),
                pulsanti: ModelRc::new(VecModel::from(pulsanti)),
                ..voce_coda(id, titolo, livello, &format!("Guarda presto · {modulo}"), false)
            },
            destinazione: destinazione.into(),
            ..Default::default()
        }
    }

    /// L'intestazione «FATTO» come la scrive Rust (`con_coda::righe_coda_ui`): l'unica che c'è.
    fn riga_intestazione_fatto() -> crate::RigaCodaUi {
        crate::RigaCodaUi {
            genere: 0,
            voce: VoceAttesaUi { livello: LivelloUi::Attenzione, ..Default::default() },
            titolo: "FATTO".into(),
            narratore: "Fatto".into(),
            ..Default::default()
        }
    }

    fn riga_gruppo(chiave: &str, aperto: bool) -> crate::RigaCodaUi {
        let sotto = if aperto { "aperte, premi Invio per chiuderle" } else { "raggruppate, premi Invio per aprirle" };
        crate::RigaCodaUi {
            genere: 2,
            voce: VoceAttesaUi { id: chiave.into(), livello: LivelloUi::Informazione, ..Default::default() },
            titolo: "Notifiche di Casa: 3 avvisi".into(),
            quante: 3,
            aperto,
            narratore: format!("Notifiche di Casa, 3 avvisi, {sotto}").into(),
            ..Default::default()
        }
    }

    /// Le righe con la loro posizione (24 l'intestazione «FATTO», 40 un permesso, 32 le altre), come
    /// le scrive Rust (`con_coda::righe_coda_ui`).
    fn posizionate(mut righe: Vec<crate::RigaCodaUi>) -> Vec<crate::RigaCodaUi> {
        let mut y = 0.0;
        for r in &mut righe {
            r.y = y;
            y += match r.genere {
                0 => 24.0,
                1 if slint::Model::iter(&r.voce.pulsanti).take(2).any(|p| p.delicato) => 40.0,
                _ => 32.0,
            };
        }
        righe
    }

    /// I filtri della Coda come li scrive Rust (`con_coda::filtri_ui`).
    fn filtri_coda_di_prova(tutte: usize, a: usize, g: usize, q: usize) -> Vec<crate::FiltroUi> {
        let f = |id: &str, nome: &str, n: usize, filo: bool, icona: i32| crate::FiltroUi {
            id: id.into(),
            nome: nome.into(),
            icona,
            numero: n.to_string().into(),
            filo,
            narratore: format!("{nome}, {n} {}", if n == 1 { "voce" } else { "voci" }).into(),
        };
        vec![
            f("tutte", "Tutte", tutte, false, -6),
            f("bloccante", "Aspetta te", a, true, 0),
            f("attenzione", "Guarda presto", g, false, 0),
            f("informazione", "Quando vuoi", q, false, 0),
        ]
    }

    /// Il pannello, gli eventi verso Rust e il modello delle righe (per cambiarlo come farebbe Rust).
    type CodaDiProva = (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>, std::rc::Rc<VecModel<crate::RigaCodaUi>>);

    /// Un pannello sulla Coda con queste righe e questi filtri (le schede della barra, la tastiera
    /// pronta). Gli eventi verso Rust: «azione {voce} {pulsante}», «filtro {i}», «gruppo {chiave}»,
    /// «apri-app {vista}».
    fn pannello_coda_completa(
        righe: Vec<crate::RigaCodaUi>,
        filtri: Vec<crate::FiltroUi>,
    ) -> CodaDiProva {
        piattaforma_di_prova();
        let p = pannello();
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        p.set_schede(schede_di("coda"));
        let modello = std::rc::Rc::new(VecModel::from(posizionate(righe)));
        p.set_righe_coda(ModelRc::from(modello.clone()));
        p.set_totale_coda(modello.iter().filter(|r| r.genere == 1).count() as i32);
        p.set_filtri_coda(ModelRc::new(VecModel::from(filtri)));
        p.set_moduli_in_attesa(2);
        let eventi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let e = eventi.clone();
        p.on_azione(move |v, id| e.borrow_mut().push(format!("azione {v} {id}")));
        let e = eventi.clone();
        p.on_scegli_filtro_coda(move |i| e.borrow_mut().push(format!("filtro {i}")));
        let e = eventi.clone();
        p.on_apri_gruppo(move |c| e.borrow_mut().push(format!("gruppo {c}")));
        let e = eventi.clone();
        p.on_apri_app(move |v| e.borrow_mut().push(format!("apri-app {v}")));
        p.set_vista("coda".into());
        slint::platform::update_timers_and_animations();
        (p, eventi, modello)
    }

    /// Tre voci su due livelli: una che ti aspetta, una batteria con «vai» al PC e una voce di Casa;
    /// il livello lo dice il segno della riga (nessuna intestazione, Task 11a, 2B).
    fn coda_di_cinque() -> Vec<crate::RigaCodaUi> {
        vec![
            riga_voce("a", "Primo", LivelloUi::Bloccante, "Agenti", "agenti", &[("nega", "Nega")]),
            riga_voce("batteria", "Batteria al 9 %", LivelloUi::Attenzione, "PC", "pc", &[("ok", "Ho capito")]),
            riga_voce("c", "Terzo", LivelloUi::Attenzione, "Casa", "casa", &[]),
        ]
    }

    /// F5, Task 5: la colonna dei filtri sta a sinistra (x 0, larga 172, nello stesso componente
    /// di Casa), l'elenco a x 188; «Tutte» col totale, un filo, i tre livelli col numero, ognuno col
    /// segno del suo livello al posto dell'icona (le forme: tondi, mandorla, trattino).
    #[test]
    fn coda_filtri_a_sinistra() {
        let (p, _, _) = pannello_coda_completa(coda_di_cinque(), filtri_coda_di_prova(3, 1, 2, 0));
        let nomi = ["Tutte, 3 voci", "Aspetta te, 1 voce", "Guarda presto, 2 voci", "Quando vuoi, 0 voci"];
        let filtri: Vec<ElementHandle> = nomi.iter().map(|n| elemento(&p, n)).collect();
        let x0 = filtri[0].absolute_position().x;
        for (i, f) in filtri.iter().enumerate() {
            assert_eq!(f.accessible_role(), Some(AccessibleRole::Tab), "{} è una scheda dell'elenco", nomi[i]);
            assert_eq!((f.absolute_position().x, f.size().width, f.size().height), (x0, 172.0, 32.0), "{}", nomi[i]);
        }
        // Passo 32; il filo dopo «Tutte» vale 9 in più.
        let ys: Vec<f32> = filtri.iter().map(|f| f.absolute_position().y).collect();
        assert_eq!([ys[1] - ys[0], ys[2] - ys[1], ys[3] - ys[2]], [41.0, 32.0, 32.0], "il filo sta sotto «Tutte»");
        // «Tutte» è il filtro scelto.
        assert_eq!(filtri[0].accessible_item_selected(), Some(true));
        assert_eq!(filtri[1].accessible_item_selected(), Some(false));
        // L'elenco a 188 dai filtri, sotto la stessa testata (cima 48).
        let riga = elemento(&p, "Primo, Guarda presto · Agenti");
        assert_eq!(riga.absolute_position().x - x0, 188.0, "l'elenco a x 188");
        assert_eq!(ys[0] - elemento(&p, "In attesa").absolute_position().y, 0.0, "stessa cima");
        // I segni: tre nella colonna dei filtri (uno per livello), nessuna icona di stanza.
        let in_colonna = |e: &ElementHandle| e.absolute_position().x < x0 + 172.0;
        let segni = ElementHandle::find_by_element_type_name(&p, "SegnoLivello").filter(|e| in_colonna(e)).count();
        assert_eq!(segni, 3, "un segno per livello al posto dell'icona");
        let icone = ElementHandle::find_by_element_type_name(&p, "Icona").filter(|e| in_colonna(e)).count();
        assert_eq!(icone, 0, "nessuna icona di stanza: «Tutte» non ne ha");
        // Il clic su un filtro lo sceglie e lo dice a Rust, una volta sola (il secondo clic sullo
        // stesso filtro non cambia nulla).
        let (p, eventi, _) = pannello_coda_completa(coda_di_cinque(), filtri_coda_di_prova(3, 1, 2, 0));
        elemento(&p, "Guarda presto, 2 voci").invoke_accessible_default_action();
        elemento(&p, "Guarda presto, 2 voci").invoke_accessible_default_action();
        assert_eq!(p.get_filtro_coda(), 2);
        assert_eq!(*eventi.borrow(), ["filtro 2"]);
    }

    /// Otto voci da guardare presto, tutte uguali (una riga sola ciascuna).
    fn otto_voci() -> Vec<crate::RigaCodaUi> {
        (0..8).map(|i| riga_voce(&format!("v{i}"), &format!("Voce {i}"), LivelloUi::Attenzione, "Casa", "casa", &[])).collect()
    }

    /// Giro grafico, Task 11a (2B): le righe della Coda sono alte 32 senza spazio fra l'una e
    /// l'altra, e nel corpo del pannello (224, sotto la testata) se ne vedono sei intere.
    #[test]
    fn coda_righe_32_sei_voci() {
        let (p, _, _) = pannello_coda_completa(otto_voci(), filtri_coda_di_prova(8, 0, 8, 0));
        // Le righe fuori dalla lista non sono visibili (né per Narrator): se ne vedono sei, la settima no.
        let righe: Vec<ElementHandle> = (0..6).map(|i| elemento(&p, &format!("Voce {i}, Guarda presto · Casa"))).collect();
        assert!(ElementHandle::find_by_accessible_label(&p, "Voce 6, Guarda presto · Casa").next().is_none(), "la settima è fuori");
        assert_eq!(righe.iter().map(|r| r.size().height).collect::<Vec<_>>(), [32.0; 6], "le righe 32");
        let y = |e: &ElementHandle| e.absolute_position().y;
        for k in 1..6 {
            assert_eq!(y(&righe[k]) - y(&righe[k - 1]), 32.0, "passo 32 (riga {k})");
        }
        assert_eq!(righe[0].accessible_role(), Some(AccessibleRole::ListItem));
        // La lista finisce dove finisce il corpo: cinque righe intere e la sesta quasi tutta (28 su 32).
        let lista = rettangolo(&elemento(&p, "In attesa"));
        let intere = righe.iter().filter(|r| rettangolo(r).3 <= lista.3 + 0.5).count();
        assert_eq!(intere, 5, "cinque intere: lista {lista:?}");
        assert!(rettangolo(&righe[5]).1 + 28.0 <= lista.3 + 0.5, "la sesta si vede per 28 px su 32");
        // Sotto la testata, che sta nei 32 sopra la lista.
        let testata = elemento(&p, "8 in attesa");
        assert!(testata.absolute_position().y + testata.size().height <= lista.1 + 0.5, "la testata non copre la prima riga");
        // I filtri a sinistra ci stanno tutti nello stesso corpo (4 da 32 più il filo).
        let ultimo = rettangolo(&elemento(&p, "Quando vuoi, 0 voci"));
        assert!(ultimo.3 <= lista.3, "i filtri nel corpo: {ultimo:?} contro {lista:?}");
    }

    /// Giro grafico, Task 11a (2B): il livello lo dice il solo segno. Una riga per voce, il segno a
    /// sinistra, il titolo che decide e il modulo tenue subito dopo; nessuna parola del livello in
    /// colonna e nessuna intestazione di livello; per Narrator la riga dice titolo, livello e modulo.
    #[test]
    fn coda_livello_col_segno() {
        // Il nome per Narrator dice il livello giusto di ogni riga (non lo stesso per tutte).
        let con_sotto = |mut r: crate::RigaCodaUi, sotto: &str| {
            r.voce.sotto = sotto.into();
            r
        };
        let righe = vec![
            con_sotto(riga_voce("a", "Garage aperto da 40 min", LivelloUi::Bloccante, "Casa", "casa", &[]), "Aspetta te · Casa"),
            con_sotto(riga_voce("b", "Batteria al 9 %", LivelloUi::Attenzione, "PC", "pc", &[]), "Guarda presto · PC"),
            con_sotto(riga_voce("c", "Lavatrice finita", LivelloUi::Informazione, "Casa", "casa", &[]), "Quando vuoi · Casa"),
        ];
        let (p, foto, scala) = coda_fotografata(righe, filtri_coda_di_prova(3, 1, 1, 1));
        let lista = rettangolo(&elemento(&p, "In attesa"));
        let segni: Vec<_> = ElementHandle::find_by_element_type_name(&p, "SegnoLivello")
            .filter(|s| s.absolute_position().x > lista.0)
            .collect();
        assert_eq!(segni.len(), 3, "un segno per riga, nessuno per le intestazioni (non ce ne sono)");
        let moduli: Vec<_> = ElementHandle::find_by_element_id(&p, "RigaElenco::modulo-el").collect();
        assert_eq!(moduli.len(), 3, "il modulo tenue in ogni riga");
        let tenue = rgb_del_token("testo-tenue");
        for (titolo, livello, modulo) in [
            ("Garage aperto da 40 min", "Aspetta te", "Casa"),
            ("Batteria al 9 %", "Guarda presto", "PC"),
            ("Lavatrice finita", "Quando vuoi", "Casa"),
        ] {
            let riga = elemento(&p, &format!("{titolo}, {livello} · {modulo}"));
            let r = rettangolo(&riga);
            // Il segno è dentro la riga, a sinistra; il modulo sta nella stessa riga, dopo il titolo.
            let segno = segni.iter().map(rettangolo).find(|s| s.1 >= r.1 && s.3 <= r.3).expect("il segno della riga");
            assert!(segno.0 < r.0 + 30.0, "il segno è a sinistra: {segno:?}");
            let m = moduli.iter().map(rettangolo).find(|m| m.1 >= r.1 && m.3 <= r.3).expect("il modulo della riga");
            assert!(m.0 > r.0 + 60.0, "il modulo dopo il titolo: {m:?}");
            // Tenue: nessun pixel più chiaro del grigio tenue dentro il suo riquadro.
            let piu_chiaro = (m.0 as usize..m.2 as usize)
                .flat_map(|x| (m.1 as usize..m.3 as usize).map(move |y| (x, y)))
                .map(|(x, y)| {
                    let c = pixel(&foto, scala, x as f32, y as f32);
                    c.0.max(c.1).max(c.2)
                })
                .max()
                .unwrap_or(0);
            assert!(piu_chiaro > 60 && piu_chiaro <= tenue.0.max(tenue.1).max(tenue.2) + 4, "«{modulo}» è tenue: {piu_chiaro}");
        }
        // Nessuna parola di livello a parte i filtri (schede) e nessuna intestazione.
        for parola in ["Aspetta te", "Guarda presto", "Quando vuoi"] {
            let testi = ElementHandle::find_by_accessible_label(&p, parola).filter(|e| e.accessible_role() == Some(AccessibleRole::Text)).count();
            assert_eq!(testi, 0, "nessuna colonna né intestazione con «{parola}»");
        }
    }

    /// Giro grafico, Task 11a (2B): l'unica intestazione è «FATTO», con gli occhietti «^ ^» e il suo
    /// colore, alta 24, subito sopra le voci fatte; le righe sotto vanno a 32.
    #[test]
    fn coda_intestazione_fatto() {
        let fatta = |id: &str, titolo: &str| crate::RigaCodaUi {
            fatto: true,
            ..riga_voce(id, titolo, LivelloUi::Attenzione, "Agenti", "agenti", &[("terminale", "Apri il terminale")])
        };
        let righe = vec![
            riga_voce("a", "Garage aperto da 40 min", LivelloUi::Attenzione, "Casa", "casa", &[]),
            riga_intestazione_fatto(),
            fatta("f1", "Aggiornare i test ha finito"),
            fatta("f2", "Sistemare il restyle ha finito"),
            riga_voce("i", "Lavatrice finita", LivelloUi::Informazione, "Casa", "casa", &[]),
        ];
        let (p, foto, scala) = coda_fotografata(righe, filtri_coda_di_prova(4, 0, 3, 1));
        let intestazione = ElementHandle::find_by_accessible_label(&p, "Fatto")
            .find(|e| e.accessible_role() == Some(AccessibleRole::Text))
            .expect("l'intestazione «FATTO»");
        let h = rettangolo(&intestazione);
        assert_eq!(intestazione.size().height, 24.0);
        let primo_fatto = rettangolo(&elemento(&p, "Aggiornare i test ha finito, Guarda presto · Agenti"));
        let secondo_fatto = rettangolo(&elemento(&p, "Sistemare il restyle ha finito, Guarda presto · Agenti"));
        let prima = rettangolo(&elemento(&p, "Garage aperto da 40 min, Guarda presto · Casa"));
        assert_eq!(h.1, prima.3, "l'intestazione subito sotto le voci da guardare");
        assert_eq!(primo_fatto.1, h.3, "e subito sopra la prima voce fatta");
        assert_eq!(secondo_fatto.1 - primo_fatto.1, 32.0, "una sola intestazione, poi passo 32");
        // Gli occhietti «^ ^» (il segno con il fatto) nell'intestazione, e il suo nome nel verde acqua del fatto.
        let blu = rgb_del_token("fatto");
        assert!(ha_il_colore(&foto, scala, (h.0 + 8.0, h.1 + 4.0, h.0 + 28.0, h.3), blu), "gli occhietti ^ ^ nel colore del fatto");
        assert!(ha_il_colore(&foto, scala, (h.0 + 34.0, h.1, h.0 + 80.0, h.3), blu), "«FATTO» nel colore del fatto");
        // Senza voci fatte nessuna intestazione: nessun testo «Fatto» nella Coda.
        let (p, _, _) = pannello_coda_completa(coda_di_cinque(), filtri_coda_di_prova(3, 1, 2, 0));
        assert!(ElementHandle::find_by_accessible_label(&p, "Fatto").next().is_none());
    }

    /// Giro grafico, Task 11a (2B): archiviare è un'icona grigia uguale in ogni riga (nome per
    /// Narrator «Archivia {titolo}»), a destra, 32 × 32; il pulsante con la parola è il rimedio, grigio,
    /// e sta prima. Il gesto di prima (`azione`) arriva a Rust con lo stesso id.
    #[test]
    fn coda_archivia_icona_uguale() {
        let righe = vec![
            riga_voce("i1", "Lavatrice finita", LivelloUi::Informazione, "Casa", "", &[("archivia", "Archivia")]),
            riga_voce("i2", "Cuffie al 9 %", LivelloUi::Informazione, "PC", "", &[("ho-capito", "Archivia")]),
            riga_voce("t", "Scorciatoia già usata", LivelloUi::Attenzione, "PC", "", &[("cambia", "Cambia scorciatoia"), ("ho-capito", "Archivia")]),
        ];
        let (p, eventi, _) = pannello_coda_completa(righe, vec![]);
        let nomi = ["Archivia Lavatrice finita", "Archivia Cuffie al 9 %", "Archivia Scorciatoia già usata"];
        let icone: Vec<ElementHandle> = nomi.iter().map(|n| elemento(&p, n)).collect();
        for (e, n) in icone.iter().zip(nomi) {
            assert_eq!(e.accessible_role(), Some(AccessibleRole::Button), "{n}");
            assert_eq!((e.size().width, e.size().height), (32.0, 32.0), "{n}: 32 × 32");
        }
        assert!(ElementHandle::find_by_accessible_label(&p, "Archivia").next().is_none(), "nessun pulsante con la parola «Archivia»");
        // A destra nella riga (senza «vai», che sta dopo), alla stessa distanza dal bordo: uguale.
        let bordo_destro = |e: &ElementHandle, riga: &str| rettangolo(&elemento(&p, riga)).2 - rettangolo(e).2;
        let distanze = [
            bordo_destro(&icone[0], "Lavatrice finita, Guarda presto · Casa"),
            bordo_destro(&icone[1], "Cuffie al 9 %, Guarda presto · PC"),
        ];
        assert_eq!(distanze[0], distanze[1], "la stessa posizione in ogni riga");
        assert!(distanze[0] <= 8.0, "in fondo alla riga: {distanze:?}");
        // Il rimedio con la parola sta prima, e l'icona dopo.
        let rimedio = rettangolo(&elemento(&p, "Cambia scorciatoia"));
        assert!(rimedio.2 <= rettangolo(&icone[2]).0, "il rimedio a sinistra dell'icona");
        // Il clic arriva a Rust con l'id di prima.
        icone[0].invoke_accessible_default_action();
        icone[1].invoke_accessible_default_action();
        assert_eq!(*eventi.borrow(), ["azione i1 archivia", "azione i2 ho-capito"]);
    }

    /// Giro di correzione 1 (minore 7): l'icona «Archivia» si raggiunge da tastiera (→ dalla riga, dopo
    /// il rimedio), prende il fuoco col nome «Archivia {titolo}» e Invio manda il gesto di prima.
    #[test]
    fn coda_archivia_da_tastiera() {
        use slint::platform::Key;
        let righe = vec![riga_voce("t", "Scorciatoia già usata", LivelloUi::Attenzione, "PC", "", &[("cambia", "Cambia scorciatoia"), ("ho-capito", "Archivia")])];
        let (p, eventi, _) = pannello_coda_completa(righe, vec![]);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Cambia scorciatoia");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Archivia Scorciatoia già usata");
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["azione t ho-capito"]);
        tasto(&p, Key::LeftArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Cambia scorciatoia");
    }

    /// Giro di correzione 1 (11a): non c'è più il pulsante «vai» (bozza B): la riga stessa porta alla
    /// destinazione della voce, col clic, con Narrator e con Invio; Narrator sa dove (descrizione
    /// «Invio apre PC»); → entra nei pulsanti e Invio lì li preme come prima; sulla riga senza
    /// destinazione Invio non porta altrove.
    #[test]
    fn la_riga_porta_alla_destinazione() {
        use slint::platform::Key;
        let (p, eventi, _) = pannello_coda_completa(coda_di_cinque(), filtri_coda_di_prova(3, 1, 2, 0));
        assert!(ElementHandle::find_by_accessible_label(&p, "Vai a PC").next().is_none(), "il pulsante «vai» non c'è più");
        let riga = elemento(&p, "Batteria al 9 %, Guarda presto · PC");
        let senza = elemento(&p, "Terzo, Guarda presto · Casa");
        assert!(riga.accessible_description().is_some_and(|d| d.starts_with("Invio apre PC.")), "{:?}", riga.accessible_description());
        assert!(senza.accessible_description().is_some_and(|d| d.starts_with("Invio apre Casa.")));
        // Narrator.
        riga.invoke_accessible_default_action();
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_vista().as_str(), "pc", "la riga porta al PC");
        assert!(eventi.borrow().contains(&"apri-app pc".to_string()), "e lo dice a Rust: {:?}", eventi.borrow());
        // Da tastiera: ↓ sulla riga della batteria, Invio porta al PC.
        let (p, eventi, _) = pannello_coda_completa(coda_di_cinque(), filtri_coda_di_prova(3, 1, 2, 0));
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Batteria al 9 %, Guarda presto · PC");
        tasto(&p, Key::Return);
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_vista().as_str(), "pc", "Invio sulla riga porta alla destinazione");
        assert!(eventi.borrow().iter().all(|e| !e.starts_with("azione")), "Invio sulla riga non preme «Ho capito»: {:?}", eventi.borrow());
        // → entra nei pulsanti, Invio lì preme «Ho capito» (e non porta altrove).
        let (p, eventi, _) = pannello_coda_completa(coda_di_cinque(), filtri_coda_di_prova(3, 1, 2, 0));
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Ho capito");
        tasto(&p, Key::Return);
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_vista().as_str(), "coda");
        assert_eq!(*eventi.borrow(), ["azione batteria ok"]);
    }

    /// H3, Task 7: la Mail non ha una pagina, e la sua voce porta alla Panoramica: Narrator dice quella.
    #[test]
    fn la_riga_della_mail_porta_alla_panoramica() {
        let righe = vec![riga_voce("mail.nuove", "3 nuove mail", LivelloUi::Informazione, "Mail", "panoramica", &[("apri-gmail", "Apri Gmail")])];
        let (p, _, _) = pannello_coda_completa(righe, vec![]);
        let riga = elemento(&p, "3 nuove mail, Guarda presto · Mail");
        assert!(riga.accessible_description().is_some_and(|d| d.starts_with("Invio apre la Panoramica.")), "{:?}", riga.accessible_description());
        riga.invoke_accessible_default_action();
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_vista().as_str(), "panoramica");
    }

    /// F5, Task 5 (D3): Invio sul gruppo dice `apri-gruppo(chiave)` e il fuoco resta sul gruppo, che
    /// si apra (le sue voci compaiono sotto) o si chiuda (spariscono).
    #[test]
    fn gruppo_si_apre_e_si_chiude() {
        use slint::platform::Key;
        let chiusa = || {
            vec![
                riga_gruppo("casa.notifica|2", false),
                riga_voce("z", "Ultima", LivelloUi::Informazione, "Casa", "casa", &[]),
            ]
        };
        let (p, eventi, modello) = pannello_coda_completa(chiusa(), filtri_coda_di_prova(4, 0, 0, 4));
        // Il fuoco parte sul gruppo (la prima riga); ↑ non si muove, ma accende il fuoco da tastiera.
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Notifiche di Casa, 3 avvisi, raggruppate, premi Invio per aprirle", "il fuoco parte sul gruppo");
        let gruppo = elemento(&p, "Notifiche di Casa, 3 avvisi, raggruppate, premi Invio per aprirle");
        assert_eq!(gruppo.accessible_expandable(), Some(true));
        assert_eq!(gruppo.accessible_expanded(), Some(false));
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["gruppo casa.notifica|2"], "la chiave di apertura, composta");
        // Rust riscrive: il gruppo aperto e le sue tre voci sotto, rientrate (sul posto: il gruppo
        // non si ricrea, il fuoco resta).
        let mut aperta = posizionate(vec![
            riga_gruppo("casa.notifica|2", true),
            riga_voce("n1", "Uno", LivelloUi::Informazione, "Casa", "casa", &[]),
            riga_voce("n2", "Due", LivelloUi::Informazione, "Casa", "casa", &[]),
            riga_voce("n3", "Tre", LivelloUi::Informazione, "Casa", "casa", &[]),
            riga_voce("z", "Ultima", LivelloUi::Informazione, "Casa", "casa", &[]),
        ]);
        for r in &mut aperta[1..4] {
            r.aperto = true;
        }
        modello.set_row_data(0, aperta[0].clone());
        for (k, r) in aperta[1..4].iter().enumerate() {
            modello.insert(1 + k, r.clone());
        }
        modello.set_row_data(4, aperta[4].clone());
        slint::platform::update_timers_and_animations();
        lascia_girare(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Notifiche di Casa, 3 avvisi, aperte, premi Invio per chiuderle", "il fuoco resta sul gruppo");
        assert_eq!(elemento(&p, "Notifiche di Casa, 3 avvisi, aperte, premi Invio per chiuderle").accessible_expanded(), Some(true));
        let uno = elemento(&p, "Uno, Guarda presto · Casa");
        let due = elemento(&p, "Due, Guarda presto · Casa");
        assert_eq!(due.absolute_position().y - uno.absolute_position().y, 32.0);
        // Il segno di livello di una voce del gruppo sta 14 più a destra di quello del gruppo.
        let segno_di = |riga: &ElementHandle| {
            ElementHandle::find_by_element_type_name(&p, "SegnoLivello")
                .map(|s| s.absolute_position())
                .find(|s| s.x >= riga.absolute_position().x && s.y >= riga.absolute_position().y && s.y < riga.absolute_position().y + 32.0)
                .expect("il segno della riga")
                .x
        };
        assert_eq!(segno_di(&uno) - segno_di(&gruppo), 14.0, "le voci del gruppo aperto rientrano");
        // Di nuovo Invio: lo richiude, il fuoco ancora lì.
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().len(), 2);
        for _ in 0..3 {
            modello.remove(1);
        }
        modello.set_row_data(0, riga_gruppo("casa.notifica|2", false));
        slint::platform::update_timers_and_animations();
        lascia_girare(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Notifiche di Casa, 3 avvisi, raggruppate, premi Invio per aprirle");
        // Il clic sul gruppo lo apre come Invio.
        elemento(&p, "Notifiche di Casa, 3 avvisi, raggruppate, premi Invio per aprirle").invoke_accessible_default_action();
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("gruppo casa.notifica|2"));
    }

    /// F5, Task 5 (§13.1): la riga col fuoco sparisce (la voce è risolta): il fuoco passa alla riga
    /// che prende il suo posto, o alla precedente se era l'ultima; mai perso.
    #[test]
    fn voce_che_sparisce_passa_il_fuoco() {
        use slint::platform::Key;
        let tre = || {
            vec![
                riga_voce("a", "Uno", LivelloUi::Attenzione, "Casa", "casa", &[("ok", "Ok")]),
                riga_voce("b", "Due", LivelloUi::Attenzione, "Casa", "casa", &[("ok", "Ok")]),
                riga_voce("c", "Tre", LivelloUi::Attenzione, "Casa", "casa", &[("ok", "Ok")]),
            ]
        };
        let (p, _, modello) = pannello_coda_completa(tre(), Vec::new());
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Due, Guarda presto · Casa");
        // La seconda sparisce: la terza prende il suo posto e il fuoco.
        modello.remove(1);
        for (i, r) in posizionate(modello.iter().collect()).into_iter().enumerate() {
            modello.set_row_data(i, r);
        }
        slint::platform::update_timers_and_animations();
        lascia_girare(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Tre, Guarda presto · Casa", "il fuoco passa a chi prende il posto");
        // Era l'ultima: il fuoco passa alla precedente.
        modello.remove(1);
        slint::platform::update_timers_and_animations();
        lascia_girare(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Uno, Guarda presto · Casa", "l'ultima tolta: la precedente");
        // Con l'ultima rimasta, via anche lei: la Coda è vuota e il fuoco non resta su nulla di sparito.
        modello.remove(0);
        slint::platform::update_timers_and_animations();
        lascia_girare(&p);
        assert!(!etichetta_col_fuoco(&p).contains("Guarda presto"), "nessun fuoco su una riga sparita: «{}»", etichetta_col_fuoco(&p));
    }

    /// F5, Task 5: Tab nella Coda: i filtri, la riga col fuoco, i suoi pulsanti, «vai», poi la barra
    /// (Maiusc+Tab il percorso inverso).
    #[test]
    fn tab_nella_coda() {
        use slint::platform::Key;
        let (p, _, _) = pannello_coda_completa(coda_di_cinque(), filtri_coda_di_prova(3, 1, 2, 0));
        // Parte sulle righe, dalla prima voce (non sull'intestazione); Maiusc+Tab porta ai filtri.
        // Maiusc+Tab arriva come `Backtab`.
        let maiusc_tab = |p: &Pannello| tasto(p, Key::Backtab);
        maiusc_tab(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Tutte, 3 voci", "Maiusc+Tab dalla riga ai filtri");
        // Avanti: la riga, i suoi pulsanti, la barra (nessun «vai»: la riga stessa porta alla destinazione).
        for atteso in ["Primo, Guarda presto · Agenti", "Nega"] {
            tasto(&p, Key::Tab);
            assert_eq!(etichetta_col_fuoco(&p), atteso);
        }
        tasto(&p, Key::Tab);
        assert!(etichetta_col_fuoco(&p).starts_with("Panoramica"), "dopo i pulsanti la barra: «{}»", etichetta_col_fuoco(&p));
        // E indietro dalla barra: si rientra nella Coda dalle righe (non dai filtri).
        maiusc_tab(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Primo, Guarda presto · Agenti");
        // Invio sul filtro lo sceglie e porta il fuoco alle righe.
        let (p, eventi, _) = pannello_coda_completa(coda_di_cinque(), filtri_coda_di_prova(3, 1, 2, 0));
        maiusc_tab(&p);
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Aspetta te, 1 voce");
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["filtro 1"]);
        assert_eq!(p.get_filtro_coda(), 1);
        assert_eq!(etichetta_col_fuoco(&p), "Primo, Guarda presto · Agenti", "il fuoco passa alle righe");
    }

    /// Ridisegno F1, Task 7: la Coda senza voci dice «Niente in attesa» e offre «Torna alla
    /// Panoramica» (clic, Narrator e tastiera).
    #[test]
    fn coda_vuota_ha_lo_stato_vuoto() {
        use slint::platform::Key;
        let (p, _) = pannello_in_coda(ModelRc::new(VecModel::from(Vec::<VoceAttesaUi>::new())));
        assert_eq!(elemento(&p, "Niente in attesa").accessible_role(), Some(AccessibleRole::Text));
        let torna = elemento(&p, "Torna alla Panoramica");
        assert_eq!(torna.accessible_role(), Some(AccessibleRole::Button));
        torna.invoke_accessible_default_action();
        assert_eq!(p.get_vista(), "panoramica");
        // Da tastiera: il fuoco è sul pulsante, Invio torna.
        p.set_vista("coda".into());
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Torna alla Panoramica");
        tasto(&p, Key::Return);
        assert_eq!(p.get_vista(), "panoramica");
    }

    /// Ridisegno F5, Task 3: la pagina di HIRIS (impianto Conversazione) è solo lo stato vuoto: il
    /// titolo «HIRIS», «HIRIS non è ancora disponibile» e «Torna alla Panoramica» (clic, Narrator e
    /// tastiera). Ci si arriva dalla ricerca (`vai-alla-vista`), non c'è una scheda.
    #[test]
    fn pagina_hiris_ha_lo_stato_vuoto() {
        use slint::platform::Key;
        piattaforma_di_prova();
        let p = pannello();
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        p.invoke_vai_alla_vista("hiris".into());
        assert_eq!(p.get_vista(), "hiris");
        assert_eq!(elemento(&p, "HIRIS").accessible_role(), Some(AccessibleRole::Text));
        assert_eq!(elemento(&p, "HIRIS non è ancora disponibile").accessible_role(), Some(AccessibleRole::Text));
        let torna = elemento(&p, "Torna alla Panoramica");
        assert_eq!(torna.accessible_role(), Some(AccessibleRole::Button));
        // Con un clic.
        torna.invoke_accessible_default_action();
        assert_eq!(p.get_vista(), "panoramica");
        // Da tastiera: il fuoco arriva sul pulsante, Invio torna.
        p.invoke_vai_alla_vista("hiris".into());
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Torna alla Panoramica");
        tasto(&p, Key::Return);
        assert_eq!(p.get_vista(), "panoramica");
        // Backspace: un livello, la Panoramica.
        p.invoke_vai_alla_vista("hiris".into());
        tasto(&p, Key::Backspace);
        assert_eq!(p.get_vista(), "panoramica");
        // Le altre pagine non mostrano il suo stato.
        assert!(ElementHandle::find_by_accessible_label(&p, "HIRIS non è ancora disponibile").next().is_none());
    }

    /// Ridisegno F1, Task 7: ogni riga della Coda è una voce d'elenco col nome «{titolo},
    /// {livello} · {modulo}» e il testo completo come descrizione; la testata si legge come testo.
    #[test]
    fn coda_righe_accessibili() {
        let (p, _) = pannello_in_coda(ModelRc::new(VecModel::from(vec![
            voce_coda("a", "Claude chiede: Comando ls", LivelloUi::Bloccante, "Ti aspetta · Agenti", true),
            voce_coda("b", "Casa non raggiungibile", LivelloUi::Attenzione, "Guarda presto · Casa", false),
            voce_coda("c", "Disco quasi pieno", LivelloUi::Informazione, "Quando vuoi · PC", false),
        ])));
        p.set_moduli_in_attesa(3);
        for (i, nome) in ["Claude chiede: Comando ls, Ti aspetta · Agenti", "Casa non raggiungibile, Guarda presto · Casa", "Disco quasi pieno, Quando vuoi · PC"]
            .iter()
            .enumerate()
        {
            let riga = elemento(&p, nome);
            assert_eq!(riga.accessible_role(), Some(AccessibleRole::ListItem), "{nome}");
            assert_eq!(riga.accessible_item_index(), Some(i), "{nome}");
            assert_eq!(riga.accessible_description().as_deref(), Some("Il testo completo"), "{nome}");
        }
        assert_eq!(elemento(&p, "3 in attesa").accessible_role(), Some(AccessibleRole::Text));
        assert_eq!(elemento(&p, "da 3 moduli").accessible_role(), Some(AccessibleRole::Text));
        p.set_moduli_in_attesa(1);
        assert_eq!(elemento(&p, "da 1 modulo").accessible_role(), Some(AccessibleRole::Text));
    }

    // ─── Ridisegno F1, Task 8: Panoramica a griglia, voce che ti aspetta, pool di fuoco ───

    /// I quattro moduli di F1 di un registro nuovo (primo avvio), come li scrive il ponte (senza la
    /// Musica di Windows).
    fn moduli_di_prova() -> ModelRc<crate::ModuloUi> {
        ModelRc::new(VecModel::from(crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::di_f1()).moduli_ui()))
    }

    /// Un modulo di prova: nome per Narrator «{nome}, {titolo}», l'azione «{azione}, {nome}».
    fn modulo(id: &str, nome: &str, titolo: &str, azione: Option<&str>) -> crate::ModuloUi {
        crate::ModuloUi {
            id: id.into(),
            nome: nome.into(),
            nome_breve: nome.into(),
            titolo: titolo.into(),
            sec: "Riga di prova".into(),
            con_azione: azione.is_some(),
            azione_id: azione.unwrap_or_default().into(),
            azione_testo: azione.unwrap_or_default().into(),
            narratore: format!("{nome}, {titolo}").into(),
            narratore_azione: azione.map(|a| format!("{a}, {nome}")).unwrap_or_default().into(),
            ..Default::default()
        }
    }

    /// Agenti (azione), Casa (azione), PC (senza), Collegamenti (azione).
    fn quattro_moduli() -> std::rc::Rc<VecModel<crate::ModuloUi>> {
        std::rc::Rc::new(VecModel::from(vec![
            modulo("agenti", "Agenti", "2 al lavoro", Some("Apri il terminale")),
            modulo("casa", "Casa", "4 luci", Some("Spegni tutte")),
            modulo("pc", "PC", "Tutto regolare", None),
            modulo("collegamenti", "Collegamenti", "6", Some("Apri NAS")),
        ]))
    }

    /// Il pannello sulla Panoramica con questi moduli, l'ora «09:45», la tastiera pronta.
    fn pannello_panoramica(moduli: ModelRc<crate::ModuloUi>) -> Pannello {
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.set_moduli(moduli);
        crate::pannello::scrivi_ora(&p, "09:45");
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        p
    }

    /// G1, Task 1 (spec Focus + Musica §5.2): una carta con `misura` 0,5 disegna in fondo una linea
    /// alta 2 larga metà della carta; con −1 nessuna linea.
    #[test]
    fn carta_con_avanzamento() {
        let moduli = quattro_moduli();
        let mut pc = moduli.row_data(2).expect("PC");
        pc.misura = 0.5;
        moduli.set_row_data(2, pc.clone());
        for k in [0, 1, 3] {
            let mut m = moduli.row_data(k).expect("modulo");
            m.misura = -1.0;
            moduli.set_row_data(k, m);
        }
        let p = pannello_panoramica(ModelRc::from(moduli.clone()));
        let linee: Vec<ElementHandle> =
            ElementHandle::find_by_element_id(&p, "CartaVista::linea").filter(|e| e.size().width > 0.0).collect();
        assert_eq!(linee.len(), 1, "una sola carta ha la linea");
        let carta = posti(&p).into_iter().nth(2).expect("la carta PC, terza");
        let (l, c) = (&linee[0], &carta);
        assert_eq!(l.size().width, c.size().width / 2.0, "metà della carta");
        assert_eq!(l.size().height, 2.0);
        assert_eq!(l.absolute_position().y + 2.0, c.absolute_position().y + c.size().height, "sul fondo");
        assert_eq!(l.absolute_position().x, c.absolute_position().x);
        pc.misura = -1.0;
        moduli.set_row_data(2, pc);
        assert!(ElementHandle::find_by_element_id(&p, "CartaVista::linea").all(|e| e.size().width == 0.0), "−1: nessuna linea");
        // Il colore: l'API dei test (`ElementHandle`) non legge lo sfondo di un elemento, quindi si
        // controlla il sorgente della linea: il token del tono, nessun colore scritto a mano.
        let sorgente = include_str!("../ui/guscio/carta.slint");
        let linea = &sorgente[sorgente.find("linea := Rectangle {").expect("la linea")..];
        let linea = &linea[..linea.find('}').expect("fine della linea")];
        assert!(linea.contains("background: Tema.colore-tono(root.modulo.tono);"), "{linea}");
        assert!(!linea.contains('#'), "nessun colore letterale");
    }

    /// I posti delle carte (visibili), nell'ordine: per riga, poi da sinistra.
    fn posti(p: &Pannello) -> Vec<ElementHandle> {
        let mut v: Vec<ElementHandle> =
            ElementHandle::find_by_element_type_name(p, "Posto").filter(|e| e.size().width > 0.0).collect();
        v.sort_by(|a, b| {
            let (pa, pb) = (a.absolute_position(), b.absolute_position());
            pa.y.total_cmp(&pb.y).then(pa.x.total_cmp(&pb.x))
        });
        v
    }

    /// G0.2: `n` moduli di prova («Prova 1»…) come li scrive il ponte, con la voce che ti aspetta
    /// mostrata o no (le carte coperte dicono «Aspetta»).
    fn carte_di_prova(n: usize, voce: bool) -> Vec<crate::ModuloUi> {
        let mut r = crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::prove(n));
        r.voce_mostrata(voce);
        r.moduli_ui()
    }

    /// L'elemento `id` dentro il posto della carta `k`.
    fn nella_carta(p: &Pannello, k: usize, id: &str) -> ElementHandle {
        let posto = &posti(p)[k];
        let (x0, x1) = (posto.absolute_position().x, posto.absolute_position().x + posto.size().width);
        ElementHandle::find_by_element_id(p, id)
            .find(|e| e.absolute_position().x >= x0 - 0.5 && e.absolute_position().x < x1)
            .unwrap_or_else(|| panic!("nessun {id} nella carta {k}"))
    }

    /// Giro grafico, Task 11a (6A): una carta da configurare (tono vuoto: «Non collegato»,
    /// «Nessuno») ha il valore e la riga in grigio tenue (`testo-tenue`), non nel bianco delle
    /// carte vive («Tutto regolare»); l'azione non si vede a riposo, solo al passaggio o col fuoco.
    #[test]
    fn carte_da_configurare_tenui() {
        use crate::TonoModuloUi as T;
        super::piattaforma_che_disegna();
        let mut moduli = vec![
            modulo("agenti", "Agenti", "Non collegato", Some("Collega")),
            modulo("casa", "Casa", "Non collegato", Some("Spegni tutte")),
            modulo("pc", "PC", "Tutto regolare", None),
            modulo("collegamenti", "Collegamenti", "Nessuno", Some("Aggiungi")),
        ];
        for (m, tono) in moduli.iter_mut().zip([T::Vuoto, T::Calmo, T::Calmo, T::Vuoto]) {
            m.tono = tono;
            m.sec = "Collega Claude Code ›".into();
        }
        let p = pannello_panoramica(ModelRc::new(VecModel::from(moduli)));
        fine_arrivo();
        let foto = p.window().take_snapshot().expect("il disegno del pannello");
        let scala = foto.width() as f32 / p.window().size().to_logical(p.window().scale_factor()).width;
        let tenue = rgb_del_token("testo-tenue");
        // Il più chiaro dei punti di una regione, in una carta: il valore (24 sopra la riga) o la riga.
        let chiarezza = |k: usize, (da, a): (f32, f32)| -> u8 {
            let r = rettangolo(&posti(&p)[k]);
            let (x0, x1) = ((r.0 + 14.0) as usize, (r.0 + 14.0 + 110.0) as usize);
            ((r.1 + da) as usize..(r.1 + a) as usize)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let c = pixel(&foto, scala, x as f32, y as f32);
                    c.0.max(c.1).max(c.2)
                })
                .max()
                .unwrap_or(0)
        };
        let (valore, riga) = ((52.0, 76.0), (80.0, 96.0));
        let tenue_max = tenue.0.max(tenue.1).max(tenue.2);
        for k in [0, 3] {
            assert!(chiarezza(k, valore) <= tenue_max + 4, "carta {k}: il valore è tenue ({} contro {tenue_max})", chiarezza(k, valore));
            assert!(chiarezza(k, riga) <= tenue_max + 4, "carta {k}: la riga è tenue");
        }
        for k in [1, 2] {
            assert!(chiarezza(k, valore) >= 240, "carta {k}: il valore delle carte vive è bianco ({})", chiarezza(k, valore));
        }
        // Il peso: lo stesso testo («Non collegato») a 500 nella carta da configurare e a 700 nella
        // carta viva ha meno inchiostro (pixel oltre metà della propria luminosità massima).
        let inchiostro = |k: usize| -> usize {
            let r = rettangolo(&posti(&p)[k]);
            let punti: Vec<u8> = ((r.1 + valore.0) as usize..(r.1 + valore.1) as usize)
                .flat_map(|y| ((r.0 + 14.0) as usize..(r.0 + 124.0) as usize).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let c = pixel(&foto, scala, x as f32, y as f32);
                    c.0.max(c.1).max(c.2)
                })
                .collect();
            let massimo = punti.iter().copied().max().unwrap_or(0);
            punti.iter().filter(|&&v| v > massimo / 2).count()
        };
        assert!(inchiostro(0) < inchiostro(1), "il valore da configurare è più leggero (500 contro 700): {} contro {}", inchiostro(0), inchiostro(1));
        // L'azione non si vede a riposo (trasparente), nemmeno sulle carte da configurare.
        for k in [0, 3] {
            let r = rettangolo(&posti(&p)[k]);
            let (x, y) = (r.2 - 14.0 - 16.0, r.3 - 14.0 - 16.0);
            assert_ne!(pixel(&foto, scala, x, y), (255, 255, 255), "carta {k}: niente bottone bianco a riposo");
        }
    }

    #[test]
    fn bersagli_uguali_in_rust_e_slint() {
        use crate::moduli::panoramica as r;
        piattaforma_di_prova();
        let p = pannello();
        let b = p.global::<crate::Bersagli>();
        assert_eq!(
            (b.get_nega(), b.get_consenti(), b.get_altre(), b.get_scheda(), b.get_ricerca(), b.get_volume(), b.get_menu(), b.get_in_attesa()),
            (r::ID_NEGA, r::ID_CONSENTI, r::ID_ALTRE, r::ID_SCHEDA, r::ID_RICERCA, r::ID_VOLUME, r::ID_MENU, r::ID_IN_ATTESA)
        );
        assert_eq!(b.get_non_disturbare(), r::ID_NON_DISTURBARE);
        assert_eq!(b.get_posti(), r::POSTI as i32, "G0.2: i posti delle carte");
        assert_eq!(b.get_per_riga(), r::PER_RIGA as i32, "G0.2: le carte per riga");
        assert_eq!((b.get_compatto(), b.get_compatti(), b.get_tutte()), (r::ID_COMPATTO, r::COMPATTI as i32, r::ID_TUTTE), "G0.3: compatti e «Tutte le app»");
    }

    /// Con quattro moduli: l'orologio grande in alto, le carte in una riga, e nessun elemento
    /// della griglia scende nella fascia della barra (y ≥ 276).
    #[test]
    fn panoramica_griglia_con_quattro_moduli() {
        let p = pannello_panoramica(moduli_di_prova());
        let orologio = elemento(&p, "09:45");
        assert_eq!(orologio.accessible_role(), Some(AccessibleRole::Text));
        assert!(orologio.size().height > 0.0 && orologio.absolute_position().y >= 44.0);
        assert_eq!(posti(&p).len(), 4);
        for tipo in ["Posto", "CartaVista", "OrologioGrande", "VoceInAttesa", "Text", "Image"] {
            for e in ElementHandle::find_by_element_type_name(&p, tipo).filter(|e| e.size().height > 0.0) {
                let fondo = e.absolute_position().y + e.size().height;
                // Gli elementi della barra stanno sotto 276 per costruzione: qui solo quelli del corpo.
                if e.absolute_position().y < 276.0 {
                    assert!(fondo <= 276.0 + 0.01, "{tipo} scende nella barra: fondo {fondo}");
                }
            }
        }
        let fondo_carte = posti(&p).iter().map(|e| e.absolute_position().y + e.size().height).fold(0.0, f32::max);
        assert!(fondo_carte <= 276.0, "carte sopra la barra: {fondo_carte}");
    }

    /// Le quattro carte sono alla stessa y, larghe 182, alte 108, a passo 190: al primo avvio,
    /// con dati calmi e con titoli al limite.
    #[test]
    fn carte_tutte_della_stessa_misura() {
        let lunghi = std::rc::Rc::new(VecModel::from(vec![
            modulo("agenti", "Agenti", &"W".repeat(40), Some("Apri il terminale")),
            modulo("casa", "Casa", &"Mmmmmmmm ".repeat(5), Some("Spegni tutte")),
            modulo("pc", "PC", "CPU 100 %, RAM 100 %, disco pieno", None),
            modulo("collegamenti", "Collegamenti", &"Collegamento lunghissimo".repeat(3), Some("Apri")),
        ]));
        for (nome, moduli) in
            [("primo avvio", moduli_di_prova()), ("calmi", ModelRc::from(quattro_moduli())), ("al limite", ModelRc::from(lunghi))]
        {
            let p = pannello_panoramica(moduli);
            let posti = posti(&p);
            assert_eq!(posti.len(), 4, "{nome}");
            let y = posti[0].absolute_position().y;
            for (k, posto) in posti.iter().enumerate() {
                assert_eq!(posto.absolute_position().y, y, "{nome}: carta {k} alla stessa y");
                assert_eq!((posto.size().width, posto.size().height), (182.0, 108.0), "{nome}: carta {k}");
                if k > 0 {
                    assert_eq!(posto.absolute_position().x - posti[k - 1].absolute_position().x, 190.0, "{nome}: passo");
                }
            }
            // Il gruppo è centrato nel corpo (34..786).
            let (sinistra, destra) = (posti[0].absolute_position().x, posti[3].absolute_position().x + 182.0);
            assert!((sinistra - 34.0 - (786.0 - destra)).abs() < 0.5, "{nome}: centrato {sinistra}..{destra}");
        }
    }

    /// A riposo nessun bottone d'azione si vede (valore e riga larghi 154); Tab dalla carta 0
    /// porta alla sua azione (che si vede: valore e riga a 116), poi alla carta 1; la carta PC,
    /// senza azione, non ha nessun nodo d'azione per Narrator; Maiusc+Tab torna indietro.
    #[test]
    fn azione_al_passaggio_o_al_fuoco() {
        use slint::platform::Key;
        let p = pannello_panoramica(ModelRc::from(quattro_moduli()));
        for k in 0..4 {
            assert_eq!(nella_carta(&p, k, "CartaVista::riga").size().width, 154.0, "carta {k} a riposo");
        }
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Agenti, 2 al lavoro");
        assert_eq!(nella_carta(&p, 0, "CartaVista::riga").size().width, 116.0, "col fuoco sulla carta l'azione si vede");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Apri il terminale, Agenti");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Casa, 4 luci");
        assert_eq!(nella_carta(&p, 0, "CartaVista::riga").size().width, 154.0, "lasciata la carta, l'azione sparisce");
        tasto(&p, Key::Tab);
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "PC, Tutto regolare");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Collegamenti, 6", "la carta PC salta il secondo passo");
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "PC, Tutto regolare");
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Spegni tutte, Casa");
        // Narrator: nessun pulsante senza nome («Azione: » vuoto) e nessun nodo «…, PC».
        assert_eq!(pulsanti_senza_nome(&p), 0);
        let nodi_pc = i_slint_backend_testing::ElementQuery::from_root(&p)
            .match_descendants()
            .find_all()
            .into_iter()
            .filter(|e| e.accessible_label().is_some_and(|l| l.ends_with(", PC")))
            .count();
        assert_eq!(nodi_pc, 0, "la carta PC non ha azione per Narrator");
        // Il passaggio del mouse mostra solo l'azione di quella carta.
        let (x, y) = centro(&posti(&p)[1]);
        p.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
        assert_eq!(nella_carta(&p, 1, "CartaVista::riga").size().width, 116.0, "al passaggio sulla carta Casa");
        assert_eq!(nella_carta(&p, 3, "CartaVista::riga").size().width, 154.0);
    }

    /// Review Focus 1: con l'azione visibile valore e riga finiscono prima del bottone
    /// (x < 182 − 14 − 32 − 6 dalla carta), con l'ellissi; senza azione hanno tutto lo spazio.
    #[test]
    fn carta_con_testi_lunghi_ha_ellissi_e_azione_libera() {
        use slint::platform::Key;
        let p = pannello_panoramica(ModelRc::new(VecModel::from(vec![
            crate::ModuloUi { sec: "W".repeat(40).into(), ..modulo("agenti", "Agenti", &"W".repeat(40), Some("Apri il terminale")) },
            modulo("casa", "Casa", "4 luci", None),
        ])));
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), format!("Agenti, {}", "W".repeat(40)), "il nome intero per Narrator");
        let x0 = posti(&p)[0].absolute_position().x;
        let limite = x0 + 182.0 - 14.0 - 32.0 - 6.0;
        for id in ["CartaVista::valore", "CartaVista::riga"] {
            let e = nella_carta(&p, 0, id);
            let fine = e.absolute_position().x + e.size().width;
            assert!(fine <= limite + 0.01, "{id} finisce a {fine}, oltre {limite}");
        }
        let valore = nella_carta(&p, 0, "CartaVista::valore");
        assert_ne!(valore.accessible_role(), Some(AccessibleRole::Text), "il testo della carta non è un nodo per Narrator");
        // Senza azione (carta Casa) tutto lo spazio: 154.
        assert_eq!(nella_carta(&p, 1, "CartaVista::valore").size().width, 154.0);
    }

    /// Un permesso che ti aspetta, col testo intero in una riga (si concede nella voce).
    fn permesso_corto() -> VoceAttesaUi {
        VoceAttesaUi { dettaglio: "npm test".into(), ..voce_coda("p1", "Claude chiede: PowerShell npm test", LivelloUi::Bloccante, "Aspetta te · Agenti", true) }
    }

    /// La Panoramica con le carte e queste voci in attesa; restituisce i pulsanti premuti della
    /// voce che ti aspetta (`azione-voce`).
    fn panoramica_con_voci(voci: ModelRc<VoceAttesaUi>) -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        let p = pannello_panoramica(ModelRc::from(quattro_moduli()));
        let azioni = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let a = azioni.clone();
        p.on_azione_voce(move |_, id| a.borrow_mut().push(id.to_string()));
        let a = azioni.clone();
        p.on_azione(move |_, id| a.borrow_mut().push(format!("coda {id}")));
        p.set_attese(voci);
        slint::platform::update_timers_and_animations();
        (p, azioni)
    }

    /// Con una voce bloccante: l'orologio grande lascia il posto alla voce, l'ora piccola torna
    /// nella riga alta, il fuoco iniziale è su «Nega»; le carte non si spostano.
    #[test]
    fn voce_al_posto_dell_orologio() {
        let p = pannello_panoramica(ModelRc::from(quattro_moduli()));
        let prima: Vec<_> = posti(&p).iter().map(|e| (e.absolute_position(), e.size())).collect();
        assert!(!p.get_ora_riga_visibile(), "con l'orologio grande niente ora piccola");
        let voci = std::rc::Rc::new(VecModel::from(vec![permesso_corto()]));
        p.set_attese(ModelRc::from(voci.clone()));
        slint::platform::update_timers_and_animations();
        assert!(ElementHandle::find_by_accessible_label(&p, "09:45").all(|e| e.absolute_position().y < 44.0), "niente orologio grande, solo l'ora piccola");
        let voce = elemento(&p, "Ti aspetta · Agenti: Claude chiede: PowerShell npm test");
        assert_eq!(voce.accessible_role(), Some(AccessibleRole::Groupbox));
        assert_eq!(voce.accessible_description().as_deref(), Some("npm test"));
        assert_eq!((voce.size().width, voce.size().height), (752.0, 108.0));
        assert!(p.get_ora_riga_visibile(), "l'ora piccola torna nella riga alta");
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "fuoco iniziale su «Nega»");
        let dopo: Vec<_> = posti(&p).iter().map(|e| (e.absolute_position(), e.size())).collect();
        assert_eq!(prima, dopo, "le carte non si spostano");
        // Tolta la voce, torna l'orologio.
        voci.remove(0);
        slint::platform::update_timers_and_animations();
        assert!(ElementHandle::find_by_accessible_label(&p, "09:45").any(|e| e.absolute_position().y >= 44.0), "l'orologio grande torna");
        assert!(!p.get_ora_riga_visibile());
    }

    /// Posizione e misura di un elemento.
    fn misura(e: &ElementHandle) -> (f32, f32, f32, f32) {
        let (pos, lato) = (e.absolute_position(), e.size());
        (pos.x, pos.y, lato.width, lato.height)
    }

    /// L'orologio grande della Panoramica (l'`OrologioGrande` visibile), se c'è.
    fn orologio_grande(p: &Pannello) -> Option<ElementHandle> {
        ElementHandle::find_by_element_type_name(p, "OrologioGrande").find(|e| e.size().height > 0.0)
    }

    /// G0.2: con 4 moduli la Griglia è quella del Task 8 di F1: carte a x 34, 224, 414, 604 e
    /// y 160 (alte 108, il corpo 44..268), l'orologio grande sopra, largo quanto il corpo (752) e
    /// alto 116; l'ora piccola non c'è. Con la voce: niente orologio, la voce a y 44 alta 108.
    #[test]
    fn griglia_quattro_moduli_invariata() {
        let p = pannello_panoramica(ModelRc::new(VecModel::from(carte_di_prova(4, false))));
        let attese: Vec<_> = [34.0, 224.0, 414.0, 604.0].into_iter().map(|x| (x, 160.0, 182.0, 108.0)).collect();
        let carte: Vec<_> = posti(&p).iter().map(misura).collect();
        assert_eq!(carte, attese, "le carte del Task 8");
        let orologio = orologio_grande(&p).expect("l'orologio grande");
        assert_eq!(misura(&orologio), (34.0, 44.0, 752.0, 116.0), "l'orologio grande del Task 8");
        assert!(!p.get_ora_riga_visibile(), "niente ora piccola");
        assert_eq!(p.get_moduli().row_data(0).map(|m| m.parola.to_string()).as_deref(), Some(""), "nessuna carta coperta");

        p.set_attese(ModelRc::new(VecModel::from(vec![permesso_corto()])));
        slint::platform::update_timers_and_animations();
        assert!(orologio_grande(&p).is_none(), "la voce al posto dell'orologio");
        let voce = elemento(&p, "Ti aspetta · Agenti: Claude chiede: PowerShell npm test");
        assert_eq!(misura(&voce), (34.0, 44.0, 752.0, 108.0));
        assert_eq!(posti(&p).iter().map(misura).collect::<Vec<_>>(), attese, "le carte non si spostano");
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
    }

    /// G0.2: cinque moduli in Griglia: due righe, le carte 0–3 alla stessa y, la carta 4 una riga
    /// sotto (y + 116) e allineata alla carta 0; niente orologio grande, l'ora nella riga alta.
    #[test]
    fn griglia_cinque_moduli_due_righe() {
        let p = pannello_panoramica(ModelRc::new(VecModel::from(carte_di_prova(5, false))));
        let posti = posti(&p);
        assert_eq!(posti.len(), 5);
        let (x0, y0, _, _) = misura(&posti[0]);
        for (k, posto) in posti.iter().enumerate().take(4) {
            assert_eq!(misura(posto), (x0 + 190.0 * k as f32, y0, 182.0, 108.0), "carta {k}");
        }
        assert_eq!(misura(&posti[4]), (x0, y0 + 116.0, 182.0, 108.0), "carta 4 una riga sotto, sotto la carta 0");
        assert_eq!(x0, 34.0, "la prima riga piena, centrata nel corpo");
        assert_eq!(y0 + 116.0 + 108.0, 268.0, "la seconda riga finisce dove finiva la riga sola");
        let panoramica = ElementHandle::find_by_element_type_name(&p, "Panoramica").next().expect("la Panoramica");
        assert_eq!(misura(&panoramica).3, 224.0, "il corpo: 2 × 108 + 8");
        assert_eq!(p.get_moduli().row_count(), 5);
        assert!(orologio_grande(&p).is_none(), "con 5 moduli niente orologio grande");
        assert!(p.get_ora_riga_visibile(), "l'ora piccola nella riga alta");
        assert!(ElementHandle::find_by_accessible_label(&p, "09:45").all(|e| e.absolute_position().y < 44.0), "solo l'ora piccola");
        // Il nome per Narrator col totale vero.
        assert!(p.get_moduli().row_data(4).is_some_and(|m| m.narratore.ends_with("modulo 5 di 5")));
    }

    /// G0.2: sei moduli e un permesso in attesa: la voce copre la prima riga (alta 108, alla sua
    /// y), le carte 4–5 non si muovono, la carta 0 dice «Aspetta» a Narrator e Tab salta le
    /// coperte (da «Consenti» alla carta 4). Alla risposta la voce sparisce e nessuna carta si è
    /// mossa.
    #[test]
    fn voce_copre_la_prima_riga() {
        use slint::platform::Key;
        let modello = std::rc::Rc::new(VecModel::from(carte_di_prova(6, false)));
        let p = pannello_panoramica(ModelRc::from(modello.clone()));
        let prima: Vec<_> = posti(&p).iter().map(misura).collect();
        assert_eq!(prima.len(), 6);
        let voci = std::rc::Rc::new(VecModel::from(vec![permesso_corto()]));
        // Il ponte riscrive le carte coperte insieme alla voce.
        modello.set_vec(carte_di_prova(6, true));
        p.set_attese(ModelRc::from(voci.clone()));
        slint::platform::update_timers_and_animations();
        let voce = elemento(&p, "Ti aspetta · Agenti: Claude chiede: PowerShell npm test");
        assert_eq!(misura(&voce), (prima[0].0, prima[0].1, 752.0, 108.0), "la voce sulla prima riga");
        let dopo: Vec<_> = posti(&p).iter().map(misura).collect();
        assert_eq!(dopo[4..], prima[4..], "le carte 4–5 non si spostano");
        let narratore = p.get_moduli().row_data(0).map(|m| m.narratore.to_string()).unwrap_or_default();
        assert!(narratore.contains("Aspetta"), "{narratore}");
        assert!(ElementHandle::find_by_accessible_label(&p, &narratore).next().is_some(), "il nome arriva alla carta");
        assert!(p.get_ora_riga_visibile(), "l'ora resta nella riga alta");
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        tasto(&p, Key::Tab);
        assert!(etichetta_col_fuoco(&p).ends_with("modulo 5 di 6"), "Tab salta le carte coperte: {}", etichetta_col_fuoco(&p));
        // ↑ torna alla voce, ↓ scende alla prima carta non coperta; Maiusc+Tab dalla carta 4 alla voce.
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        tasto(&p, Key::DownArrow);
        assert!(etichetta_col_fuoco(&p).ends_with("modulo 5 di 6"), "↓ alla carta 4: {}", etichetta_col_fuoco(&p));
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        // Il clic su una carta coperta cade sulla voce, non sulla carta.
        let (x, y) = (prima[1].0 + 20.0, prima[1].1 + 60.0);
        p.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position: slint::LogicalPosition::new(x, y), button: slint::platform::PointerEventButton::Left });
        p.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position: slint::LogicalPosition::new(x, y), button: slint::platform::PointerEventButton::Left });
        assert_eq!(p.get_vista(), "panoramica", "nessuna carta coperta si apre");

        // La risposta: la voce sparisce, le carte tornano visibili dove erano.
        voci.remove(0);
        modello.set_vec(carte_di_prova(6, false));
        slint::platform::update_timers_and_animations();
        assert!(ElementHandle::find_by_accessible_label(&p, "Ti aspetta · Agenti: Claude chiede: PowerShell npm test").next().is_none());
        assert_eq!(posti(&p).iter().map(misura).collect::<Vec<_>>(), prima, "nessuna carta si è mossa");
        assert!(!p.get_moduli().row_data(0).is_some_and(|m| m.narratore.contains("Aspetta")));
    }

    /// La voce che ti aspetta col fuoco su «Consenti»: (Tab da «Nega»).
    fn voce_sul_consenso() -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        use slint::platform::Key;
        let (p, azioni) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![permesso_corto()])));
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti", "testo intero nella voce: «Consenti»");
        (p, azioni)
    }

    /// Le stesse 9 combinazioni della Coda: col fuoco su «Consenti» della voce solo Ctrl+Invio
    /// esatto concede.
    #[test]
    fn voce_consenti_solo_con_ctrl_invio_esatto() {
        use slint::platform::Key;
        let casi: [(&str, &[Key], Key); 9] = [
            ("Invio", &[], Key::Return),
            ("Spazio", &[], Key::Space),
            ("Alt+Invio", &[Key::Alt], Key::Return),
            ("Ctrl+Spazio", &[Key::Control], Key::Space),
            ("Maiusc+Invio", &[Key::Shift], Key::Return),
            ("Alt+Spazio", &[Key::Alt], Key::Space),
            ("Ctrl+Alt+Invio (qui arriva come Invio semplice)", &[Key::Control, Key::Alt], Key::Return),
            ("AltGr+Invio", &[Key::AltGr], Key::Return),
            ("Maiusc+Ctrl+Invio", &[Key::Shift, Key::Control], Key::Return),
        ];
        for (nome, modificatori, t) in casi {
            let (p, azioni) = voce_sul_consenso();
            con_modificatori(&p, modificatori, t);
            assert!(azioni.borrow().is_empty(), "{nome} ha concesso: {:?}", azioni.borrow());
        }
        let (p, azioni) = voce_sul_consenso();
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(*azioni.borrow(), ["consenti"], "Ctrl+Invio concede");
        // Ctrl+Invio su «Nega» non fa nulla (non concede, non nega).
        let (p, azioni) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![permesso_corto()])));
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(azioni.borrow().is_empty(), "{:?}", azioni.borrow());
    }

    /// Invio su «Consenti» della voce non concede; Invio su «Nega» nega. Un permesso col testo più
    /// lungo della voce non offre «Consenti» ma «Apri»: Invio lo apre nella Coda (testo intero,
    /// fuoco su «Nega»), senza rispondere.
    #[test]
    fn voce_invio_su_consenti_non_concede() {
        use slint::platform::Key;
        let (p, azioni) = voce_sul_consenso();
        tasto(&p, Key::Return);
        assert!(azioni.borrow().is_empty(), "Invio su «Consenti» ha concesso: {:?}", azioni.borrow());
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        tasto(&p, Key::Return);
        assert_eq!(*azioni.borrow(), ["nega"], "Invio su «Nega» nega");
        // Testo lungo (comando e sessione): «Apri», mai «Consenti».
        let (p, azioni) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![permesso_lungo(2)])));
        assert!(ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none(), "nella voce niente «Consenti»");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Apri");
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(azioni.borrow().is_empty(), "Ctrl+Invio su «Apri» non concede");
        tasto(&p, Key::Return);
        lascia_girare(&p);
        assert_eq!(p.get_vista(), "coda");
        assert!(permesso_aperto(&p), "il testo intero");
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        assert!(azioni.borrow().is_empty(), "{:?}", azioni.borrow());
    }

    /// Requisito del Task 7 (rereview-2 n1): un doppio clic su «Apri» della voce (o su «+N») non
    /// preme nulla: il secondo clic non trova «Nega» né «Consenti» del permesso aperto, né un
    /// pulsante di una riga della Coda.
    #[test]
    fn doppio_clic_sulla_voce_non_risponde() {
        let voci = || ModelRc::new(VecModel::from(vec![permesso_lungo(2), voce_coda("b", "Secondo", LivelloUi::Bloccante, "Aspetta te · Agenti", true)]));
        let (p, azioni) = panoramica_con_voci(voci());
        let (x, y) = centro(&elemento(&p, "Apri"));
        clic_in(&p, x, y);
        lascia_girare(&p);
        assert!(permesso_aperto(&p), "il primo clic apre");
        for nome in ["Nega", "Consenti"] {
            for e in ElementHandle::find_by_accessible_label(&p, nome) {
                let (pos, lato) = (e.absolute_position(), e.size());
                assert!(!(x >= pos.x && x <= pos.x + lato.width && y >= pos.y && y <= pos.y + lato.height), "«{nome}» sotto il punto di «Apri»");
            }
        }
        clic_in(&p, x, y);
        lascia_girare(&p);
        assert!(azioni.borrow().is_empty(), "il doppio clic su «Apri» ha risposto: {:?}", azioni.borrow());
        // «+N»: la Coda come elenco, nessun permesso aperto, il secondo clic non preme nulla.
        let (p, azioni) = panoramica_con_voci(voci());
        let (x, y) = centro(&elemento(&p, "Un'altra voce in attesa"));
        clic_in(&p, x, y);
        lascia_girare(&p);
        assert_eq!(p.get_vista(), "coda");
        assert!(!permesso_aperto(&p), "«+N» non apre un permesso");
        clic_in(&p, x, y);
        lascia_girare(&p);
        assert!(azioni.borrow().is_empty(), "il doppio clic su «+N» ha risposto: {:?}", azioni.borrow());
    }

    /// Ondata finale F1 (m1): «+N in attesa ›», a fine arrivo e per intero, sta ad almeno 8 px
    /// da ogni «Nega» delle righe della Coda che apre: un doppio clic sul suo bordo, con qualche
    /// pixel di deriva, non preme il «Nega» (non armato) di una riga. Nella Griglia e nell'Orologio.
    #[test]
    fn altre_in_attesa_lontano_dai_nega_della_coda() {
        let voci = || {
            ModelRc::new(VecModel::from(vec![
                permesso_corto(),
                voce_coda("b", "Secondo", LivelloUi::Bloccante, "Aspetta te · Agenti", true),
                voce_coda("c", "Terzo", LivelloUi::Bloccante, "Aspetta te · Agenti", true),
            ]))
        };
        for orologio in [false, true] {
            let p = pannello_panoramica(ModelRc::from(quattro_moduli()));
            if orologio {
                p.set_panoramica(1);
                crate::pannello::scrivi_fascia(&p, 0);
            }
            p.set_attese(voci());
            slint::platform::update_timers_and_animations();
            avanza(400);
            let altre = elemento(&p, "Altre 2 voci in attesa");
            let (a, la) = (altre.absolute_position(), altre.size());
            assert!(la.width > 0.0 && la.height > 0.0);
            p.set_vista("coda".into());
            slint::platform::update_timers_and_animations();
            avanza(400);
            let negati: Vec<ElementHandle> = ElementHandle::find_by_accessible_label(&p, "Nega").collect();
            assert!(negati.len() >= 2, "orologio={orologio}: i «Nega» delle righe della Coda");
            for nega in negati {
                let (n, ln) = (nega.absolute_position(), nega.size());
                let dx = (n.x - (a.x + la.width)).max(a.x - (n.x + ln.width)).max(0.0);
                let dy = (n.y - (a.y + la.height)).max(a.y - (n.y + ln.height)).max(0.0);
                assert!(
                    dx.max(dy) >= 8.0,
                    "orologio={orologio}: «+N» ({}, {}, {}×{}) a {dx}/{dy} px da «Nega» ({}, {}, {}×{})",
                    a.x, a.y, la.width, la.height, n.x, n.y, ln.width, ln.height
                );
            }
        }
    }

    /// Ondata finale F1 (Task 8 m3): una voce con un solo pulsante, delicato. Il posto di «Nega»
    /// (100, col fuoco iniziale) resta vuoto e il pulsante va sull'altro posto; col testo che non
    /// sta in una riga è «Apri», mai «Consenti», e nessun tasto concede; col testo intero il
    /// fuoco iniziale non è sul consenso e Invio non concede.
    #[test]
    fn voce_con_solo_un_pulsante_delicato() {
        use slint::platform::Key;
        let solo_consenti = |mut v: VoceAttesaUi| {
            v.pulsanti = ModelRc::new(VecModel::from(vec![PulsanteUi { id: "consenti".into(), testo: "Consenti".into(), delicato: true }]));
            v
        };
        // Testo lungo: «Apri».
        let (p, azioni) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![solo_consenti(permesso_lungo(2))])));
        assert!(ElementHandle::find_by_accessible_label(&p, "Consenti").next().is_none(), "nella voce niente «Consenti»");
        assert_eq!(ElementHandle::find_by_accessible_label(&p, "Apri").count(), 1, "un «Apri» solo");
        assert_ne!(etichetta_col_fuoco(&p), "Consenti");
        for _ in 0..3 {
            con_modificatori(&p, &[Key::Control], Key::Return);
            tasto(&p, Key::Tab);
        }
        assert!(azioni.borrow().iter().all(|a| a != "consenti"), "concesso senza leggere: {:?}", azioni.borrow());
        // Testo intero: «Consenti» sull'altro posto, non sul fuoco iniziale.
        let (p, azioni) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![solo_consenti(permesso_corto())])));
        assert_eq!(ElementHandle::find_by_accessible_label(&p, "Consenti").count(), 1);
        assert_ne!(etichetta_col_fuoco(&p), "Consenti", "il fuoco iniziale sul consenso");
        tasto(&p, Key::Return);
        assert!(azioni.borrow().is_empty(), "Invio ha risposto: {:?}", azioni.borrow());
    }

    /// La voce `v` con un solo pulsante, delicato («Consenti»).
    fn solo_delicato(id: &str, v: VoceAttesaUi) -> VoceAttesaUi {
        VoceAttesaUi {
            id: id.into(),
            pulsanti: ModelRc::new(VecModel::from(vec![PulsanteUi { id: "consenti".into(), testo: "Consenti".into(), delicato: true }])),
            ..v
        }
    }

    /// Una voce bloccante qualunque dopo la prima (per «+1 in attesa»).
    fn seconda_voce() -> VoceAttesaUi {
        voce_coda("b2", "Secondo", LivelloUi::Bloccante, "Aspetta te · Agenti", true)
    }

    /// Rimandato n1 di F1: col fuoco su «Nega» della voce A, il modello mette al suo posto una
    /// voce B con il solo pulsante delicato. Il posto di «Nega» resta vuoto: il fuoco non si perde
    /// ma va su «Apri» (testo lungo), su «+1 in attesa» o sulla carta 0 (testo intero: «Consenti»
    /// visibile, mai col fuoco addosso). La tastiera regge: Esc chiude, Tab va avanti.
    #[test]
    fn voce_sostituita_da_una_con_solo_pulsante_delicato_tiene_il_fuoco() {
        use slint::platform::Key;
        // B col testo lungo: il fuoco su «Apri», Esc chiude subito il pannello.
        let voci = std::rc::Rc::new(VecModel::from(vec![permesso_corto()]));
        let (p, azioni) = panoramica_con_voci(ModelRc::from(voci.clone()));
        let chiuso = std::rc::Rc::new(std::cell::Cell::new(false));
        let c = chiuso.clone();
        p.on_chiudi(move || c.set(true));
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        voci.set_row_data(0, solo_delicato("b", permesso_lungo(2)));
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Apri", "il fuoco va su «Apri», non si perde");
        tasto(&p, Key::Escape);
        assert!(chiuso.get(), "la tastiera regge: Esc chiude il pannello");
        // Lo stesso, poi Tab: la carta 0.
        let voci = std::rc::Rc::new(VecModel::from(vec![permesso_corto()]));
        let (p, _) = panoramica_con_voci(ModelRc::from(voci.clone()));
        voci.set_row_data(0, solo_delicato("b", permesso_lungo(2)));
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Apri");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Agenti, 2 al lavoro", "Tab da «Apri» alla carta 0");
        // B col testo intero («Consenti» visibile) e una seconda voce: «+1 in attesa».
        let voci = std::rc::Rc::new(VecModel::from(vec![permesso_corto(), seconda_voce()]));
        let (p, _) = panoramica_con_voci(ModelRc::from(voci.clone()));
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        voci.set_row_data(0, solo_delicato("b", permesso_corto()));
        slint::platform::update_timers_and_animations();
        assert_eq!(ElementHandle::find_by_accessible_label(&p, "Consenti").count(), 1, "«Consenti» visibile");
        assert_eq!(etichetta_col_fuoco(&p), "Un'altra voce in attesa", "il fuoco su «+1 in attesa», mai sul consenso");
        // Senza la seconda voce: la carta 0.
        let voci = std::rc::Rc::new(VecModel::from(vec![permesso_corto()]));
        let (p, _) = panoramica_con_voci(ModelRc::from(voci.clone()));
        voci.set_row_data(0, solo_delicato("b", permesso_corto()));
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Agenti, 2 al lavoro", "il fuoco sulla carta 0, mai sul consenso");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Apri il terminale, Agenti", "il Tab seguente non si perde");
        // Senza carte né altre voci nessun bersaglio: la tastiera resta al pannello, Esc chiude.
        let p = pannello_panoramica(ModelRc::new(VecModel::from(Vec::<crate::ModuloUi>::new())));
        let voci = std::rc::Rc::new(VecModel::from(vec![permesso_corto()]));
        p.set_attese(ModelRc::from(voci.clone()));
        slint::platform::update_timers_and_animations();
        let chiuso = std::rc::Rc::new(std::cell::Cell::new(false));
        let c = chiuso.clone();
        p.on_chiudi(move || c.set(true));
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        voci.set_row_data(0, solo_delicato("b", permesso_corto()));
        slint::platform::update_timers_and_animations();
        assert_ne!(etichetta_col_fuoco(&p), "Consenti");
        tasto(&p, Key::Escape);
        assert!(chiuso.get(), "senza bersaglio la tastiera regge: Esc chiude il pannello");
        // Pre-flight C20: col fuoco su «Apri» la stessa voce si aggiorna e il testo ora sta tutto
        // («Apri» diventa «Consenti»): il fuoco lascia il posto e «Consenti» si riarma.
        let voci = std::rc::Rc::new(VecModel::from(vec![solo_delicato("b", permesso_lungo(2)), seconda_voce()]));
        let (p, _) = panoramica_con_voci(ModelRc::from(voci.clone()));
        let armamenti = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let a = armamenti.clone();
        p.on_consenti_compare(move || a.set(a.get() + 1));
        assert_eq!(etichetta_col_fuoco(&p), "Apri", "la voce che compare: fuoco su «Apri»");
        voci.set_row_data(0, solo_delicato("b", permesso_corto()));
        slint::platform::update_timers_and_animations();
        assert_eq!(ElementHandle::find_by_accessible_label(&p, "Consenti").count(), 1);
        assert_eq!(etichetta_col_fuoco(&p), "Un'altra voce in attesa", "«Apri» diventato «Consenti»: il fuoco se ne va");
        assert_eq!(armamenti.get(), 1, "«Consenti» comparso: si riarma");
        assert!(azioni.borrow().is_empty(), "{:?}", azioni.borrow());
    }

    /// La voce con il solo pulsante delicato che compare su una Panoramica senza voce: stesso
    /// bersaglio di `voce_sostituita_da_una_con_solo_pulsante_delicato_tiene_il_fuoco`.
    #[test]
    fn voce_che_compare_con_solo_pulsante_delicato() {
        use slint::platform::Key;
        let casi: [(&str, Vec<VoceAttesaUi>, &str); 3] = [
            ("testo lungo", vec![solo_delicato("b", permesso_lungo(2))], "Apri"),
            ("testo intero e una seconda voce", vec![solo_delicato("b", permesso_corto()), seconda_voce()], "Un'altra voce in attesa"),
            ("testo intero", vec![solo_delicato("b", permesso_corto())], "Agenti, 2 al lavoro"),
        ];
        for (nome, nuove, atteso) in casi {
            let voci = std::rc::Rc::new(VecModel::from(Vec::<VoceAttesaUi>::new()));
            let (p, azioni) = panoramica_con_voci(ModelRc::from(voci.clone()));
            // Il fuoco sulla carta 1, poi la voce compare.
            tasto(&p, Key::Tab);
            tasto(&p, Key::Tab);
            tasto(&p, Key::Tab);
            assert_eq!(etichetta_col_fuoco(&p), "Casa, 4 luci", "{nome}");
            for v in nuove {
                voci.push(v);
            }
            slint::platform::update_timers_and_animations();
            assert_eq!(etichetta_col_fuoco(&p), atteso, "{nome}");
            tasto(&p, Key::Return);
            assert!(azioni.borrow().iter().all(|a| a != "consenti"), "{nome}: {:?}", azioni.borrow());
        }
    }

    /// Rimandato n2 di F1: con il solo «Apri» (il posto di «Nega» vuoto) titolo e riquadro del
    /// dettaglio finiscono 12 px prima di «Apri», non ci passano sotto.
    #[test]
    fn testo_della_voce_non_passa_sotto_apri() {
        let (p, _) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![solo_delicato("b", permesso_lungo(2))])));
        let apri = elemento(&p, "Apri");
        let limite = apri.absolute_position().x - 12.0;
        for id in ["VoceInAttesa::titolo", "VoceInAttesa::scatola"] {
            let e = ElementHandle::find_by_element_id(&p, id).next().unwrap_or_else(|| panic!("nessun {id}"));
            let fine = e.absolute_position().x + e.size().width;
            assert!(fine <= limite + 0.01, "{id} finisce a {fine}, oltre {limite}");
            assert!(e.size().width > 0.0, "{id} vuoto");
        }
    }

    /// F1 Task 8 m5: con due pulsanti il titolo della voce è largo 476 px (752 − 16 − 112 − 8 −
    /// 112 − 12 − 16) e ci sta «Claude chiede: » più lo strumento più lungo che la pillola mostra
    /// (`MASSIMO_STRUMENTO` caratteri, «W» il più largo).
    #[test]
    fn titolo_della_voce_con_strumento_al_massimo() {
        use crate::moduli::misura::{larghezza, Stile};
        let (p, _) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![permesso_corto()])));
        let titolo = ElementHandle::find_by_element_id(&p, "VoceInAttesa::titolo").next().expect("titolo della voce");
        assert_eq!(titolo.size().width, 476.0, "il titolo della voce con due pulsanti");
        let piu_lungo = format!("Claude chiede: {}", "W".repeat(crate::claude::MASSIMO_STRUMENTO));
        let l = larghezza(&piu_lungo, Stile::Titolo);
        assert!(l <= titolo.size().width, "«{piu_lungo}» largo {l} px non sta in {}", titolo.size().width);
    }

    /// Review Focus 2: fuoco su «Consenti», la voce tolta da Rust (permesso risolto nel
    /// terminale): il fuoco va sulla carta 0 e il Tab seguente alla sua azione.
    #[test]
    fn voce_che_sparisce_col_fuoco_addosso() {
        use slint::platform::Key;
        let voci = std::rc::Rc::new(VecModel::from(vec![permesso_corto()]));
        let (p, _) = panoramica_con_voci(ModelRc::from(voci.clone()));
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        voci.remove(0);
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Agenti, 2 al lavoro", "il fuoco va sulla prima carta");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Apri il terminale, Agenti", "il Tab seguente non si perde");
        // Una voce diversa al posto della prima, col fuoco su «Consenti»: il fuoco torna su «Nega».
        voci.push(permesso_corto());
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "la voce che compare prende il fuoco su «Nega»");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        voci.set_row_data(0, VoceAttesaUi { id: "altro".into(), ..permesso_corto() });
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "mai sul consenso di un'altra richiesta");
    }

    /// Review Focus 2: fuoco sull'azione della carta Casa e l'azione sparisce: il fuoco va sul
    /// corpo della stessa carta.
    #[test]
    fn azione_che_sparisce_col_fuoco_addosso() {
        use slint::platform::Key;
        let moduli = quattro_moduli();
        let p = pannello_panoramica(ModelRc::from(moduli.clone()));
        for _ in 0..4 {
            tasto(&p, Key::Tab);
        }
        assert_eq!(etichetta_col_fuoco(&p), "Spegni tutte, Casa");
        moduli.set_row_data(1, modulo("casa", "Casa", "Luci spente", None));
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Casa, Luci spente", "sul corpo della stessa carta");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "PC, Tutto regolare");
    }

    /// Il nome dell'elemento col fuoco è `moduli[k].narratore`; cambiato il modello sotto il
    /// fuoco, il nome lo segue.
    #[test]
    fn nomi_per_narrator_dal_modello() {
        use slint::platform::Key;
        let moduli = quattro_moduli();
        let p = pannello_panoramica(ModelRc::from(moduli.clone()));
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), moduli.row_data(0).unwrap().narratore.as_str());
        moduli.set_row_data(0, modulo("agenti", "Agenti", "Ti aspetta", Some("Apri il terminale")));
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Agenti, Ti aspetta");
    }

    /// Tre voci di attenzione (nessuna ti aspetta): «3 da guardare ›» nella riga alta (Narrator
    /// «In attesa: 3 da guardare», senza la freccia), raggiungibile con Tab subito dopo la riga alta
    /// (C11), clic → Coda. Con la voce che ti aspetta c'è lo stesso, e dice «1 ti aspetta».
    #[test]
    fn contatore_nella_riga_alta_c_e_e_conta_anche_il_permesso() {
        use slint::platform::Key;
        let voci: Vec<VoceAttesaUi> =
            (0..3).map(|i| voce_coda(&format!("a{i}"), &format!("Avviso {i}"), LivelloUi::Attenzione, "Guarda presto · Casa", false)).collect();
        let (p, _) = panoramica_con_voci(ModelRc::new(VecModel::from(voci)));
        crate::pannello::scrivi_in_attesa(&p, [3, 0, 3, 0]);
        let riga = elemento(&p, "In attesa: 3 da guardare");
        assert_eq!(riga.accessible_role(), Some(AccessibleRole::Button));
        assert!(riga.absolute_position().y < 44.0, "nella riga alta");
        assert!(elemento(&p, "09:45").size().height > 0.0, "senza voce bloccante l'orologio resta");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "In attesa: 3 da guardare", "prima delle carte");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Agenti, 2 al lavoro");
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        tasto(&p, Key::Return);
        assert_eq!(p.get_vista(), "coda", "Invio apre la Coda");
        p.set_vista("panoramica".into());
        let (x, y) = centro(&elemento(&p, "In attesa: 3 da guardare"));
        clic_in(&p, x, y);
        assert_eq!(p.get_vista(), "coda", "il clic apre la Coda");
        // Con una voce che ti aspetta al posto dell'orologio il contatore c'è lo stesso e dice il
        // livello più alto, contando anche lei (giro di correzione 1, I2).
        p.set_vista("panoramica".into());
        let mut con_permesso: Vec<VoceAttesaUi> = vec![permesso_corto()];
        con_permesso.extend((0..3).map(|i| voce_coda(&format!("a{i}"), &format!("Avviso {i}"), LivelloUi::Attenzione, "Guarda presto · Casa", false)));
        p.set_attese(ModelRc::new(VecModel::from(con_permesso)));
        crate::pannello::scrivi_in_attesa(&p, [4, 1, 3, 0]);
        slint::platform::update_timers_and_animations();
        assert!(ElementHandle::find_by_accessible_label(&p, "In attesa: 1 ti aspetta, 3 da guardare").next().is_some());
        assert_eq!(p.get_attesa_testo().as_str(), "1 ti aspetta");
    }

    /// Giro di correzione 2 (N1): nell'Orologio con la voce che ti aspetta al posto dell'orologio la
    /// fascia tace e il contatore non si vede: Tab non si ferma su un bersaglio invisibile (e Invio
    /// non apre la Coda da un posto senza nulla). Si percorre tutto il giro di Tab, avanti e indietro.
    #[test]
    fn orologio_con_un_permesso_tab_non_si_ferma_sul_vuoto() {
        use slint::platform::Key;
        let mut voci = vec![permesso_corto()];
        voci.extend((0..3).map(|i| voce_coda(&format!("a{i}"), &format!("Avviso {i}"), LivelloUi::Attenzione, "Guarda presto · Casa", false)));
        let p = pannello_orologio();
        p.set_attese(ModelRc::new(VecModel::from(voci)));
        crate::pannello::scrivi_in_attesa(&p, [4, 1, 3, 0]);
        crate::pannello::scrivi_fascia(&p, 0);
        slint::platform::update_timers_and_animations();
        avanza(400);
        assert!(p.get_voce_mostrata() && p.get_in_attesa() == 4);
        // L'ordine di Tab che Rust calcola non ha il bersaglio del contatore (che non c'è)...
        let ordine = crate::moduli::panoramica::ordine_tab(&crate::pannello::composizione(&p));
        assert!(!ordine.contains(&crate::moduli::panoramica::ID_IN_ATTESA), "bersaglio invisibile nell'ordine di Tab: {ordine:?}");
        // ...mentre nella Griglia, con la stessa voce, c'è (il contatore è nella riga alta).
        p.set_panoramica(0);
        let ordine = crate::moduli::panoramica::ordine_tab(&crate::pannello::composizione(&p));
        assert!(ordine.contains(&crate::moduli::panoramica::ID_IN_ATTESA), "nella Griglia il contatore è un bersaglio: {ordine:?}");
        p.set_panoramica(1);
        // Nessun contatore visibile (né nella riga alta né nella fascia).
        assert!(ElementHandle::find_by_accessible_label(&p, "In attesa: 1 ti aspetta, 3 da guardare").next().is_none());
        let mut visti = Vec::new();
        for _ in 0..16 {
            tasto(&p, Key::Tab);
            let nome = etichetta_col_fuoco(&p);
            assert!(!nome.is_empty() && !nome.starts_with("In attesa"), "Tab si è fermato su un posto senza elemento: «{nome}»");
            assert_eq!(p.get_vista().as_str(), "panoramica");
            visti.push(nome);
        }
        // Indietro lo stesso.
        for _ in 0..16 {
            con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
            let nome = etichetta_col_fuoco(&p);
            assert!(!nome.is_empty() && !nome.starts_with("In attesa"), "Maiusc+Tab: «{nome}»");
        }
        assert!(visti.iter().any(|n| n == "Nega") || visti.iter().any(|n| n.starts_with("Agenti")), "il giro tocca la voce e le tessere: {visti:?}");
    }

    /// Giro di correzione 2 (N3): nel fuori servizio di Agenti Tab raggiunge anche il secondo
    /// pulsante («Impostazioni di Claude»), come in Casa; Maiusc+Tab torna al primo.
    #[test]
    fn agenti_fuori_servizio_tab_raggiunge_il_secondo_pulsante() {
        use crate::moduli::pagina_agenti::{stato_con_aggiornamento, DaAggiornare};
        use crate::moduli::pagina_casa::Riprova;
        use slint::platform::Key;
        let a = DaAggiornare { da: Some(std::time::Duration::from_secs(180)), riprova: Riprova::Nessuna, esito_alle: String::new() };
        let (p, eventi) = pannello_agenti(stato_con_aggiornamento(true, 0, Some(&a)), vec![]);
        // Dal dock Tab entra nel contenuto, dal primo bottone.
        let mut nomi = Vec::new();
        for _ in 0..6 {
            tasto(&p, Key::Tab);
            nomi.push(etichetta_col_fuoco(&p));
        }
        let i1 = nomi.iter().position(|n| n == "Riprova").expect("Tab arriva a «Riprova»");
        assert_eq!(nomi.get(i1 + 1).map(String::as_str), Some("Impostazioni di Claude"), "poi il secondo: {nomi:?}");
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["agenti agenti.collega"]);
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Riprova");
    }

    /// Giro grafico, Task 11a (3A): il contatore della riga alta dice il livello più alto, la parola
    /// nel colore del livello («1 ti aspetta» ambra `caldo-1`, «2 da guardare» blu `petalo-3`,
    /// «5 avvisi» neutro `testo-tenue`), e Narrator legge tutti i livelli. Tre casi: un permesso
    /// con altre voci, due da guardare presto, solo informazioni; la parola «in attesa» è quella
    /// del nome per Narrator e della testata della Coda.
    #[test]
    fn contatore_dice_il_livello() {
        let (p, _) = panoramica_con_voci(ModelRc::new(VecModel::from(Vec::<VoceAttesaUi>::new())));
        let colore = |n: &str| {
            let c = rgb_del_token(n);
            slint::Color::from_rgb_u8(c.0, c.1, c.2)
        };
        let casi = [
            ([5, 1, 0, 4], "1 ti aspetta", "In attesa: 1 ti aspetta, 4 quando vuoi", "caldo-1"),
            ([2, 0, 2, 0], "2 da guardare", "In attesa: 2 da guardare", "petalo-3"),
            ([5, 0, 0, 5], "5 avvisi", "In attesa: 5 quando vuoi", "testo-tenue"),
        ];
        for (conteggi, testo, nome, token) in casi {
            crate::pannello::scrivi_in_attesa(&p, conteggi);
            assert_eq!((p.get_attesa_testo().as_str(), p.get_attesa_nome().as_str()), (testo, nome));
            assert_eq!(p.get_attesa_colore(), colore(token), "{testo}: colore del livello");
            let riga = elemento(&p, nome);
            assert_eq!(riga.accessible_role(), Some(AccessibleRole::Button), "{testo}: un bottone col nome per Narrator");
        }
        // «Solo informazioni» è neutro: non il blu di «guarda presto» e non l'ambra di «ti aspetta».
        assert_ne!(colore("testo-tenue"), colore("petalo-3"));
        // La Coda dice la stessa parola nella sua testata.
        let (c, _, _) = pannello_coda_completa(coda_di_cinque(), filtri_coda_di_prova(3, 1, 2, 0));
        assert!(titolo(&c, "3 in attesa"), "la testata della Coda dice «in attesa»");
    }

    /// Giro grafico, Task 11a (3A): il contatore si vede col colore del livello nel disegno vero:
    /// la parola ambra per «ti aspetta», blu per «da guardare», grigia per le sole informazioni.
    #[test]
    fn contatore_disegnato_nel_colore_del_livello() {
        super::piattaforma_che_disegna();
        let (p, _) = panoramica_con_voci(ModelRc::new(VecModel::from(Vec::<VoceAttesaUi>::new())));
        fine_arrivo();
        let casi = [
            ([2, 1, 1, 0], "In attesa: 1 ti aspetta, 1 da guardare", rgb_del_token("caldo-1")),
            ([2, 0, 2, 0], "In attesa: 2 da guardare", rgb_del_token("petalo-3")),
            ([3, 0, 0, 3], "In attesa: 3 quando vuoi", rgb_del_token("testo-tenue")),
        ];
        for (conteggi, nome, colore) in casi {
            crate::pannello::scrivi_in_attesa(&p, conteggi);
            fine_arrivo();
            let foto = p.window().take_snapshot().expect("il disegno del pannello");
            let scala = foto.width() as f32 / p.window().size().to_logical(p.window().scale_factor()).width;
            assert!(ha_il_colore(&foto, scala, rettangolo(&elemento(&p, nome)), colore), "{nome}: la parola ha il colore del livello");
        }
    }

    /// L'ora grande sta in celle ferme: con «11:11» e con «00:00» ogni cella è alla stessa x.
    #[test]
    fn orologio_a_celle_fisse() {
        let p = pannello_panoramica(ModelRc::from(quattro_moduli()));
        let celle = |p: &Pannello| -> Vec<(f32, f32)> {
            let mut v: Vec<(f32, f32)> = ElementHandle::find_by_element_id(p, "OrologioGrande::cifra")
                .map(|e| (e.absolute_position().x, e.size().width))
                .collect();
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            v
        };
        crate::pannello::scrivi_ora(&p, "11:11");
        let uno = celle(&p);
        crate::pannello::scrivi_ora(&p, "00:00");
        let zero = celle(&p);
        assert_eq!(uno.len(), 5);
        assert_eq!(uno, zero, "celle ferme");
        // Centrate nel corpo (34..786).
        let (sinistra, destra) = (uno[0].0, uno[4].0 + uno[4].1);
        assert!((sinistra - 34.0 - (786.0 - destra)).abs() < 0.5, "centrate: {sinistra}..{destra}");
    }

    // ─── Ridisegno F1, Task 9: Panoramica Orologio ───

    /// La Panoramica in modalità Orologio coi quattro moduli di prova e la fascia scritta come
    /// la scrive il ponte (nessun modulo in attesa di dati).
    fn pannello_orologio() -> Pannello {
        let p = pannello_panoramica(ModelRc::from(quattro_moduli()));
        p.set_panoramica(1);
        crate::pannello::scrivi_fascia(&p, 0);
        slint::platform::update_timers_and_animations();
        p
    }

    /// L'elemento `Fascia` (uno solo, sempre al suo posto).
    fn fascia_el(p: &Pannello) -> ElementHandle {
        let mut v: Vec<ElementHandle> = ElementHandle::find_by_element_type_name(p, "Fascia").collect();
        assert_eq!(v.len(), 1, "una fascia sola");
        v.remove(0)
    }

    /// Orologio: quattro tessere 182 × 84 alla stessa y, centrate, sopra la barra; l'azione di
    /// chi ce l'ha si vede senza passaggio né fuoco (valore e riga a 116, la carta PC a 154); la
    /// fascia alta 32 fra orologio e tessere, alla stessa y con e senza la voce che ti aspetta.
    #[test]
    fn panoramica_orologio_con_quattro_tessere() {
        let p = pannello_orologio();
        let posti = posti(&p);
        assert_eq!(posti.len(), 4);
        let y = posti[0].absolute_position().y;
        for (k, posto) in posti.iter().enumerate() {
            assert_eq!(posto.absolute_position().y, y, "tessera {k} alla stessa y");
            assert_eq!((posto.size().width, posto.size().height), (182.0, 84.0), "tessera {k}");
        }
        assert_eq!(y + 84.0, 44.0 + 224.0, "le tessere in fondo al corpo, sopra la barra");
        let (sinistra, destra) = (posti[0].absolute_position().x, posti[3].absolute_position().x + 182.0);
        assert!((sinistra - 34.0 - (786.0 - destra)).abs() < 0.5, "centrate {sinistra}..{destra}");
        for (k, largo) in [(0, 116.0), (1, 116.0), (2, 154.0), (3, 116.0)] {
            assert_eq!(nella_carta(&p, k, "CartaVista::riga").size().width, largo, "tessera {k}: azione sempre visibile");
        }
        assert_eq!(pulsanti_senza_nome(&p), 0);
        let fascia = fascia_el(&p);
        assert_eq!(fascia.size().height, 32.0);
        assert_eq!(fascia.absolute_position().y + 32.0, y, "la fascia subito sopra le tessere");
        let orologio = elemento(&p, "09:45");
        assert!(orologio.absolute_position().y + orologio.size().height <= fascia.absolute_position().y + 0.01, "l'orologio sopra la fascia");
        assert_eq!(elemento(&p, "Niente ti aspetta").accessible_role(), Some(AccessibleRole::Text));
        let prima = fascia.absolute_position().y;
        let posti_prima: Vec<_> = posti.iter().map(|e| (e.absolute_position(), e.size())).collect();
        p.set_attese(ModelRc::new(VecModel::from(vec![permesso_corto()])));
        avanza(400);
        assert_eq!(fascia_el(&p).absolute_position().y, prima, "la fascia alla stessa quota con la voce");
        let posti_dopo: Vec<_> = self::posti(&p).iter().map(|e| (e.absolute_position(), e.size())).collect();
        assert_eq!(posti_prima, posti_dopo, "le tessere non si muovono");
        assert!(ElementHandle::find_by_accessible_label(&p, "Niente ti aspetta").next().is_none(), "con la voce la fascia tace");
        // La Griglia: carte 108, nessuna fascia visibile.
        p.set_attese(ModelRc::new(VecModel::from(Vec::<VoceAttesaUi>::new())));
        p.set_panoramica(0);
        avanza(400);
        assert_eq!(self::posti(&p)[0].size().height, 108.0);
        assert!(ElementHandle::find_by_accessible_label(&p, "Niente ti aspetta").next().is_none(), "nella Griglia niente fascia");
        // (Il fuoco della voce sparita è andato sulla carta 0: si guarda la carta 1, che ha l'azione.)
        assert_eq!(nella_carta(&p, 1, "CartaVista::riga").size().width, 154.0, "nella Griglia l'azione solo al passaggio");
    }

    /// Orologio con la voce che ti aspetta: l'orologio grande sparisce (dissolvenza) e la voce
    /// prende il suo posto, alla stessa posizione della Griglia (gli stessi punti dei pulsanti: le
    /// regole sul doppio clic valgono uguali); le tessere restano ferme; il fuoco su «Nega»;
    /// Invio su «Consenti» non concede, Ctrl+Invio esatto sì; col movimento ridotto tutto subito.
    #[test]
    fn orologio_voce_al_posto_dell_ora() {
        use slint::platform::Key;
        let posizioni = |p: &Pannello| -> Vec<(String, f32, f32)> {
            ["Nega", "Consenti"]
                .iter()
                .map(|n| {
                    let e = elemento(p, n);
                    (n.to_string(), e.absolute_position().x, e.absolute_position().y)
                })
                .collect()
        };
        let (g, _) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![permesso_corto()])));
        let nella_griglia = posizioni(&g);

        let p = pannello_orologio();
        let azioni = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let a = azioni.clone();
        p.on_azione_voce(move |_, id| a.borrow_mut().push(id.to_string()));
        let prima: Vec<_> = posti(&p).iter().map(|e| (e.absolute_position(), e.size())).collect();
        assert!(!p.get_ora_riga_visibile());
        assert!(prima.iter().all(|(_, lato)| lato.height == 84.0), "tessere dell'Orologio");
        p.set_attese(ModelRc::new(VecModel::from(vec![permesso_corto()])));
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "fuoco iniziale su «Nega»");
        avanza(60);
        assert!(
            ElementHandle::find_by_accessible_label(&p, "09:45").any(|e| e.absolute_position().y >= 44.0),
            "a metà dei 160 ms l'orologio si sta ancora dissolvendo"
        );
        avanza(400);
        assert!(ElementHandle::find_by_accessible_label(&p, "09:45").all(|e| e.absolute_position().y < 44.0), "niente orologio grande, solo l'ora piccola");
        assert!(p.get_ora_riga_visibile(), "l'ora va nella riga alta");
        let voce = elemento(&p, "Ti aspetta · Agenti: Claude chiede: PowerShell npm test");
        assert_eq!((voce.size().width, voce.size().height), (752.0, 108.0));
        assert_eq!(posizioni(&p), nella_griglia, "pulsanti agli stessi punti della Griglia");
        let dopo: Vec<_> = posti(&p).iter().map(|e| (e.absolute_position(), e.size())).collect();
        assert_eq!(prima, dopo, "le tessere non si muovono");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        tasto(&p, Key::Return);
        assert!(azioni.borrow().is_empty(), "Invio su «Consenti» ha concesso: {:?}", azioni.borrow());
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(*azioni.borrow(), ["consenti"], "Ctrl+Invio esatto concede");

        // Movimento ridotto: la voce entra senza scala né dissolvenza, l'orologio sparisce subito.
        let p = pannello_orologio();
        p.global::<crate::Movimento>().set_ridotto(true);
        p.set_attese(ModelRc::new(VecModel::from(vec![permesso_corto()])));
        slint::platform::update_timers_and_animations();
        assert!(ElementHandle::find_by_accessible_label(&p, "09:45").all(|e| e.absolute_position().y < 44.0), "col movimento ridotto subito");
    }

    /// Orologio: il contatore («2 da guardare ›») nella fascia (non nella riga alta) è un bersaglio:
    /// Tab ci arriva prima delle tessere (C11), Narrator lo legge senza freccia, Invio e clic
    /// aprono la Coda.
    #[test]
    fn orologio_avvisi_nella_fascia() {
        use slint::platform::Key;
        let p = pannello_orologio();
        let voci: Vec<VoceAttesaUi> =
            (0..2).map(|i| voce_coda(&format!("a{i}"), &format!("Avviso {i}"), LivelloUi::Attenzione, "Guarda presto · Casa", false)).collect();
        p.set_attese(ModelRc::new(VecModel::from(voci)));
        crate::pannello::scrivi_in_attesa(&p, [2, 0, 2, 0]);
        crate::pannello::scrivi_fascia(&p, 0);
        slint::platform::update_timers_and_animations();
        let avvisi = elemento(&p, "In attesa: 2 da guardare");
        assert_eq!(avvisi.accessible_role(), Some(AccessibleRole::Button));
        let fascia = fascia_el(&p);
        assert!(avvisi.absolute_position().y >= fascia.absolute_position().y, "nella fascia");
        assert!(ElementHandle::find_by_accessible_label(&p, "In attesa: 2 da guardare").count() == 1, "nell'Orologio solo nella fascia, non anche nella riga alta");
        assert_eq!(elemento(&p, "Niente ti aspetta").accessible_role(), Some(AccessibleRole::Text));
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "In attesa: 2 da guardare", "prima delle tessere");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Agenti, 2 al lavoro");
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        tasto(&p, Key::Return);
        assert_eq!(p.get_vista(), "coda", "Invio apre la Coda");
        p.set_vista("panoramica".into());
        lascia_girare(&p);
        let (x, y) = centro(&elemento(&p, "In attesa: 2 da guardare"));
        clic_in(&p, x, y);
        assert_eq!(p.get_vista(), "coda", "il clic apre la Coda");
        // Gli avvisi risolti col fuoco addosso: il fuoco va alle tessere.
        p.set_vista("panoramica".into());
        lascia_girare(&p);
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "In attesa: 2 da guardare");
        crate::pannello::scrivi_in_attesa(&p, [0; 4]);
        crate::pannello::scrivi_fascia(&p, 0);
        slint::platform::update_timers_and_animations();
        assert!(ElementHandle::find_by_accessible_label(&p, "In attesa: 2 da guardare").next().is_none());
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Apri il terminale, Agenti", "il fuoco non si perde");
    }

    // ─── G0.3: l'Orologio oltre 4 moduli ───

    /// Il pannello aperto dal ponte di prova col registro dato e la Panoramica salvata in Orologio,
    /// come lo apre l'isola (tessere, compatti e «Tutte le app» li scrive il ponte), con l'ora
    /// «09:45» e la tastiera pronta.
    fn orologio_dal_ponte(ponte: &crate::ponte::Ponte, registro: Option<crate::moduli::registro::Registro>) -> Pannello {
        if let Some(r) = registro {
            ponte.usa_registro(r);
        }
        ponte.casa().aggiorna_config(|c| c.panoramica = "orologio".into());
        let p = pannello();
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        crate::pannello::scrivi_ora(&p, "09:45");
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        slint::platform::update_timers_and_animations();
        p
    }

    /// `n` moduli di prova («prova1»…), coi fissati dati (gli altri fissati).
    fn registro_prove(n: usize, fissati: &[bool]) -> crate::moduli::registro::Registro {
        let moduli = crate::moduli::prove(n);
        let config: Vec<casa_core::config::ConfigModulo> = moduli
            .iter()
            .enumerate()
            .map(|(k, m)| casa_core::config::ConfigModulo { id: m.id.into(), fissato: fissati.get(k).copied().unwrap_or(true), attivo: true, extra: casa_core::config::Extra::new() })
            .collect();
        crate::moduli::registro::Registro::con_moduli(&config, &moduli)
    }

    /// G0.3, D2: l'Orologio con 5 moduli ha «Tutte le app»: mostra la Panoramica in Griglia a due
    /// righe (la scelta salvata resta l'Orologio); scegliendo la scheda Panoramica torna
    /// l'Orologio, e così un pannello riaperto.
    #[test]
    fn tutte_le_app_mostra_la_griglia() {
        let (_spegni, ponte, _pillola, _cartella) = crate::ponte::test::ponte_di_prova();
        let p = orologio_dal_ponte(&ponte, Some(registro_prove(5, &[])));
        let tessere = |p: &Pannello| {
            let v = posti(p);
            v.len() == 4 && v.iter().all(|e| e.size().height == 84.0)
        };
        assert_eq!(p.get_panoramica_mostrata(), 1);
        assert!(tessere(&p), "quattro tessere");
        let tutte = elemento(&p, "Tutte le app");
        assert_eq!(tutte.accessible_role(), Some(AccessibleRole::Button));
        tutte.invoke_accessible_default_action();
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_panoramica_mostrata(), 0, "la Griglia");
        let carte = posti(&p);
        assert_eq!(carte.len(), 5);
        assert!(carte.iter().all(|e| e.size().height == 108.0), "carte della Griglia");
        assert_eq!(misura(&carte[4]).1, misura(&carte[0]).1 + 116.0, "due righe");
        assert!(p.get_ora_riga_visibile(), "l'ora piccola nella riga alta");
        assert!(ElementHandle::find_by_accessible_label(&p, "Tutte le app").next().is_none(), "nella Griglia non c'è");
        assert_eq!(ponte.casa().config().panoramica, "orologio", "la scelta salvata non cambia");

        // La scheda Panoramica riporta l'Orologio.
        elemento(&p, "Panoramica, scheda 1 di 6").invoke_accessible_default_action();
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_panoramica_mostrata(), 1);
        assert!(tessere(&p), "di nuovo le tessere");

        // Di nuovo la Griglia, poi il pannello si chiude e si riapre: l'Orologio.
        elemento(&p, "Tutte le app").invoke_accessible_default_action();
        assert_eq!(p.get_panoramica_mostrata(), 0);
        ponte.pannello_chiuso();
        let p = orologio_dal_ponte(&ponte, None);
        assert_eq!(p.get_panoramica_mostrata(), 1, "riaperto: l'Orologio");
        assert!(tessere(&p));
    }

    /// G0.3: con 4 moduli l'Orologio è quello del Task 9: tessere ai posti di sempre, niente
    /// compatti, niente «+N», niente «Tutte le app», la fascia centrata come prima, e Tab non ha
    /// bersagli nuovi.
    #[test]
    fn orologio_quattro_moduli_invariato() {
        let (_spegni, ponte, _pillola, _cartella) = crate::ponte::test::ponte_di_prova();
        // I quattro di F1 (su Windows il registro vero ha anche la Musica, G1).
        let f1 = crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::di_f1());
        let p = orologio_dal_ponte(&ponte, Some(f1));
        assert_eq!(p.get_tessere().iter().collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!((p.get_compatti().row_count(), p.get_tutte_le_app(), p.get_compatti_altri().as_str()), (0, false, ""));
        let carte: Vec<_> = posti(&p).iter().map(misura).collect();
        let attese: Vec<_> = [34.0, 224.0, 414.0, 604.0].into_iter().map(|x| (x, 184.0, 182.0, 84.0)).collect();
        assert_eq!(carte, attese, "le tessere del Task 9");
        assert!(ElementHandle::find_by_accessible_label(&p, "Tutte le app").next().is_none());
        let testo = elemento(&p, "Niente ti aspetta");
        let (x, _, w, _) = misura(&testo);
        assert!((x + w / 2.0 - 410.0).abs() < 1.0, "il testo della fascia al centro del corpo: {x} + {w}");
        let ordine = crate::moduli::panoramica::ordine_tab(&crate::pannello::composizione(&p));
        assert!(!ordine.iter().any(|id| (350..=360).contains(id)), "nessun bersaglio nuovo: {ordine:?}");
    }

    /// G0.3: Orologio con 8 moduli, i 4 senza tessera tutti al lavoro, due avvisi. Nella fascia
    /// tre compatti (nome breve + parola del tono, bottoni alti 32 col nome per Narrator), «+1»,
    /// gli avvisi e «Tutte le app», tutti dentro il corpo e in fila (la frase cede il posto; con
    /// due compatti torna, prima di loro). Tab: avvisi
    /// → tessere → compatti → «Tutte le app» → schede. Invio su un compatto apre il suo modulo; un
    /// compatto senza scheda (l'ottavo modulo: la barra ha otto posti) mostra la Griglia.
    #[test]
    fn orologio_compatti_nella_fascia() {
        use crate::moduli::Tono;
        use slint::platform::Key;
        let (_spegni, ponte, _pillola, _cartella) = crate::ponte::test::ponte_di_prova();
        let p = orologio_dal_ponte(&ponte, Some(registro_prove(8, &[])));
        // Tutti hanno dato il primo riassunto (niente «Avvio in corso»): le tessere calme.
        for id in ["prova1", "prova2", "prova3", "prova4"] {
            ponte.tono_di_prova(id, Tono::Calmo);
        }
        for id in ["prova5", "prova6", "prova7", "prova8"] {
            ponte.tono_di_prova(id, Tono::Attivo);
        }
        let voci: Vec<VoceAttesaUi> =
            (0..2).map(|i| voce_coda(&format!("a{i}"), &format!("Avviso {i}"), LivelloUi::Attenzione, "Guarda presto · Casa", false)).collect();
        p.set_attese(ModelRc::new(VecModel::from(voci)));
        crate::pannello::scrivi_in_attesa(&p, [2, 0, 2, 0]);
        crate::pannello::scrivi_fascia(&p, 0);
        slint::platform::update_timers_and_animations();

        let nomi = ["Prova 5, al lavoro, modulo 5 di 8", "Prova 6, al lavoro, modulo 6 di 8", "Prova 7, al lavoro, modulo 7 di 8"];
        let compatti: Vec<ElementHandle> = nomi.iter().map(|n| elemento(&p, n)).collect();
        let altri = elemento(&p, "Un altro modulo ha qualcosa da dire");
        assert_eq!(altri.accessible_role(), Some(AccessibleRole::Text));
        let avvisi = elemento(&p, "In attesa: 2 da guardare");
        let tutte = elemento(&p, "Tutte le app");
        // Tutto insieme (7–8 moduli) la fila non starebbe nel corpo: la frase cede il posto.
        assert!(ElementHandle::find_by_accessible_label(&p, "Niente ti aspetta").next().is_none(), "la frase cede il posto");
        let fila: Vec<&ElementHandle> = compatti.iter().chain([&altri, &avvisi, &tutte]).collect();
        in_fila_nella_fascia(&p, &fila);
        for c in &compatti {
            assert_eq!(c.accessible_role(), Some(AccessibleRole::Button));
            assert_eq!(c.size().height, 32.0, "bersaglio alto 32");
        }
        assert!(ElementHandle::find_by_accessible_label(&p, "Al lavoro").next().is_none(), "il valore non si legge da solo");

        // Tab: avvisi, le quattro tessere (senza azione), i tre compatti, «Tutte le app», le schede.
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "In attesa: 2 da guardare");
        for k in 1..=4 {
            tasto(&p, Key::Tab);
            assert!(etichetta_col_fuoco(&p).starts_with(&format!("Prova {k},")), "tessera {k}: {}", etichetta_col_fuoco(&p));
        }
        for n in nomi {
            tasto(&p, Key::Tab);
            assert_eq!(etichetta_col_fuoco(&p), n);
        }
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Tutte le app");
        tasto(&p, Key::Tab);
        assert!(etichetta_col_fuoco(&p).starts_with("Panoramica, scheda 1"), "{}", etichetta_col_fuoco(&p));
        // Indietro da «Tutte le app» al terzo compatto, poi Invio: la pagina del modulo.
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), nomi[2]);
        tasto(&p, Key::Return);
        assert_eq!(p.get_vista(), "prova7", "Invio apre il modulo del compatto");

        // Il quinto e il sesto tornano calmi: i compatti sono il 7° e l'8° (senza scheda), niente
        // «+N», e la frase c'è di nuovo, prima dei compatti.
        p.set_vista("panoramica".into());
        ponte.tono_di_prova("prova5", Tono::Calmo);
        ponte.tono_di_prova("prova6", Tono::Calmo);
        slint::platform::update_timers_and_animations();
        assert!(ElementHandle::find_by_accessible_label(&p, "Un altro modulo ha qualcosa da dire").next().is_none());
        let testo = elemento(&p, "Niente ti aspetta");
        let ottavo = elemento(&p, "Prova 8, al lavoro, modulo 8 di 8");
        let settimo = elemento(&p, "Prova 7, al lavoro, modulo 7 di 8");
        let avvisi = elemento(&p, "In attesa: 2 da guardare");
        let tutte = elemento(&p, "Tutte le app");
        in_fila_nella_fascia(&p, &[&testo, &settimo, &ottavo, &avvisi, &tutte]);
        ottavo.invoke_accessible_default_action();
        slint::platform::update_timers_and_animations();
        assert_eq!((p.get_vista().as_str(), p.get_panoramica_mostrata()), ("panoramica", 0), "senza scheda: la Griglia");
    }

    /// Gli elementi `fila` stanno nella fascia, dentro il corpo (34..786), da sinistra a destra
    /// senza sovrapporsi.
    fn in_fila_nella_fascia(p: &Pannello, fila: &[&ElementHandle]) {
        let fascia = misura(&fascia_el(p));
        for (i, e) in fila.iter().enumerate() {
            let (x, y, w, h) = misura(e);
            assert!(x >= 34.0 && x + w <= 786.0, "elemento {i} dentro il corpo: {x}..{}", x + w);
            assert!(y >= fascia.1 && y + h <= fascia.1 + 32.0 + 0.01, "elemento {i} nella fascia");
            if i > 0 {
                let (x0, _, w0, _) = misura(fila[i - 1]);
                assert!(x >= x0 + w0, "elemento {i} dopo il precedente, senza sovrapporsi");
            }
        }
    }

    /// G0.3: le tessere sono i primi quattro moduli **fissati**: col secondo non fissato le
    /// tessere sono 1°, 3°, 4° e 5°, ai posti di sempre; Tab e il clic seguono il modulo vero.
    #[test]
    fn tessere_seguono_i_fissati() {
        use slint::platform::Key;
        let (_spegni, ponte, _pillola, _cartella) = crate::ponte::test::ponte_di_prova();
        let p = orologio_dal_ponte(&ponte, Some(registro_prove(6, &[true, false])));
        assert_eq!(p.get_tessere().iter().collect::<Vec<_>>(), [0, 2, 3, 4]);
        let carte: Vec<_> = posti(&p).iter().map(misura).collect();
        let attese: Vec<_> = [34.0, 224.0, 414.0, 604.0].into_iter().map(|x| (x, 184.0, 182.0, 84.0)).collect();
        assert_eq!(carte, attese, "gli stessi posti");
        let narratore = |k: usize| p.get_moduli().row_data(k).map(|m| m.narratore.to_string()).unwrap_or_default();
        for (posto, k) in [0, 2, 3, 4].into_iter().enumerate() {
            tasto(&p, Key::Tab);
            assert_eq!(etichetta_col_fuoco(&p), narratore(k), "posto {posto}: il modulo {k}");
        }
        assert!(ElementHandle::find_by_accessible_label(&p, &narratore(1)).next().is_none(), "il non fissato non ha tessera");
        let (x, y) = centro(&posti(&p)[1]);
        clic_in(&p, x, y);
        assert_eq!(p.get_vista(), "prova3", "il clic sul secondo posto apre il terzo modulo");
    }

    /// Impostazioni › Isola: la riga «Panoramica» («Griglia» / «Orologio») c'è, nessuna riga dei
    /// quadranti; scegliere «Orologio» chiama `scegli-panoramica(1)`.
    #[test]
    fn impostazioni_scelta_della_panoramica() {
        let (f, _) = scheda_isola();
        let scelte = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let s = scelte.clone();
        f.on_scegli_panoramica(move |i| s.borrow_mut().push(i));
        assert!(ElementHandle::find_by_accessible_label(&f, "Quadrante 1").next().is_none());
        let riga = selettore(&f, "Panoramica");
        assert_eq!(riga.accessible_value().as_deref(), Some("Griglia"), "di serie la Griglia");
        riga.invoke_accessible_default_action();
        ElementHandle::find_by_accessible_label(&f, "Orologio")
            .find(|e| e.accessible_role() == Some(AccessibleRole::ListItem))
            .expect("voce «Orologio»")
            .invoke_accessible_default_action();
        assert_eq!(*scelte.borrow(), [1]);
        f.set_panoramica_scelta(1);
        assert_eq!(selettore(&f, "Panoramica").accessible_value().as_deref(), Some("Orologio"));
    }

    /// `n` voci «In attesa» di prova: «Titolo 0», «Titolo 1»… con livello «Quando vuoi».
    fn voci_attesa(n: usize) -> ModelRc<VoceAttesaUi> {
        ModelRc::new(VecModel::from(
            (0..n)
                .map(|i| VoceAttesaUi {
                    id: format!("v{i}").into(),
                    livello: LivelloUi::Informazione,
                    titolo: format!("Titolo {i}").into(),
                    sotto: "Quando vuoi · prova".into(),
                    modulo: "Prova".into(),
                    dettaglio: "Il testo completo".into(),
                    icona: Default::default(),
                    pulsanti: ModelRc::new(VecModel::from(Vec::<PulsanteUi>::new())),
                    permesso: Default::default(),
                })
                .collect::<Vec<_>>(),
        ))
    }

    #[test]
    fn pillola_e_un_pulsante_col_nome_giusto() {
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        assert_eq!(elemento(&p, "ItsyHome").accessible_role(), Some(AccessibleRole::Button));
        p.set_aspetto(AspettoPillolaUi::Puntino);
        assert_eq!(elemento(&p, "ItsyHome, una voce in attesa").accessible_role(), Some(AccessibleRole::Button));
        p.set_aspetto(AspettoPillolaUi::Allargata);
        p.set_messaggio("La casa chiede di te".into());
        assert_eq!(elemento(&p, "La casa chiede di te").accessible_role(), Some(AccessibleRole::Button));
    }

    /// 16/11 (Paolo): il clic destro sulla pillola non fa nulla (il menu sta nel «⋯» del
    /// pannello); il clic sinistro apre il pannello come prima.
    #[test]
    fn clic_destro_sulla_pillola_non_fa_nulla() {
        use slint::platform::{PointerEventButton, WindowEvent};
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        let eventi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<&str>::new()));
        let e = eventi.clone();
        p.on_cliccata(move || e.borrow_mut().push("cliccata"));
        let pillola = elemento(&p, "ItsyHome");
        let (pos, lato) = (pillola.absolute_position(), pillola.size());
        let centro = slint::LogicalPosition::new(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
        let clic = |button| {
            p.window().dispatch_event(WindowEvent::PointerMoved { position: centro });
            p.window().dispatch_event(WindowEvent::PointerPressed { position: centro, button });
            p.window().dispatch_event(WindowEvent::PointerReleased { position: centro, button });
        };
        clic(PointerEventButton::Right);
        assert!(eventi.borrow().is_empty(), "il clic destro non apre il pannello");
        clic(PointerEventButton::Left);
        assert_eq!(*eventi.borrow(), ["cliccata"]);
    }

    /// Task 14d: «Mostra l'icona nell'area di notifica» in Impostazioni › Sistema, spenta di serie; il
    /// commutatore la accende (e lo dice a Rust); fuori da Windows non si mostra.
    #[test]
    fn interruttore_dell_icona_nella_barra() {
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(5);
        f.show().expect("impostazioni mostrate nel backend di prova");
        let chiesti = std::rc::Rc::new(std::cell::RefCell::new(Vec::<bool>::new()));
        let c = chiesti.clone();
        f.on_cambia_icona_barra(move |si| c.borrow_mut().push(si));
        // Lo stesso nome ha anche il titolo (un testo): si prende il commutatore.
        let interruttore = ElementHandle::find_by_accessible_label(&f, "Mostra l'icona nell'area di notifica")
            .find(|e| e.accessible_role() == Some(AccessibleRole::Switch))
            .expect("commutatore «Mostra l'icona nell'area di notifica»");
        assert_eq!(interruttore.accessible_checked(), Some(false), "spenta di serie");
        interruttore.invoke_accessible_default_action();
        assert_eq!(*chiesti.borrow(), [true]);
        assert_eq!(interruttore.accessible_checked(), Some(true));
        f.set_icona_barra_disponibile(false);
        assert!(ElementHandle::find_by_accessible_label(&f, "Mostra l'icona nell'area di notifica").next().is_none());
        assert!(ElementHandle::find_by_accessible_label(&f, "Avvia con il sistema").next().is_some());
    }

    /// Fuori da Windows (nessun menu né icona nella barra) Impostazioni › Sistema ha «Esci
    /// dall'assistente» con il pulsante «Esci»: si vede solo con il flag acceso, ha ruolo e nome per
    /// Narrator, si raggiunge con Tab e si preme con Invio, e chiama il callback che chiude l'app.
    #[test]
    fn esci_nelle_impostazioni_fuori_da_windows() {
        use slint::platform::{Key, WindowEvent};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(5);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        let chiamate = std::rc::Rc::new(std::cell::Cell::new(0));
        let c = chiamate.clone();
        f.on_esci(move || c.set(c.get() + 1));
        let ce = |nome: &str| ElementHandle::find_by_accessible_label(&f, nome).next().is_some();
        // Spento (di serie, e su Windows): né riga né pulsante.
        assert!(!ce("Esci dall'assistente") && !ce("Esci"));
        f.set_fuori_da_windows(true);
        assert!(ce("Esci dall'assistente"), "la riga si vede");
        let esci = ElementHandle::find_by_accessible_label(&f, "Esci")
            .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .expect("pulsante «Esci»");
        // Come lo aziona Narrator.
        esci.invoke_accessible_default_action();
        assert_eq!(chiamate.get(), 1, "il pulsante chiama il callback");
        // Da tastiera: Tab fino al pulsante (al più 20 passi), poi Invio.
        let tasto = |t: Key| {
            f.window().dispatch_event(WindowEvent::KeyPressed { text: t.into() });
            f.window().dispatch_event(WindowEvent::KeyReleased { text: t.into() });
        };
        for _ in 0..20 {
            if chiamate.get() == 2 {
                break;
            }
            tasto(Key::Tab);
            tasto(Key::Return);
            // Invio su una voce del menu laterale cambia sezione: si torna a Sistema, il fuoco resta.
            f.set_sezione(5);
        }
        assert_eq!(chiamate.get(), 2, "Tab raggiunge il pulsante e Invio lo preme");
        f.set_fuori_da_windows(false);
        assert!(!ce("Esci dall'assistente") && !ce("Esci"), "spento di nuovo: sparito");
    }

    #[test]
    fn sezioni_delle_impostazioni_selezionate() {
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        let ha = elemento(&f, "Casa");
        assert_eq!(ha.accessible_role(), Some(AccessibleRole::Tab));
        assert_eq!((ha.accessible_item_selected(), ha.accessible_item_count()), (Some(true), Some(8)));
        // Giro grafico, Task 11b: l'indice è il posto mostrato (Isola, Avvisi, Agenti, Casa,
        // Dispositivi, Collegamenti…; Avvisi dal Task 5 di H2).
        assert_eq!(elemento(&f, "Collegamenti").accessible_item_index(), Some(5));
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_INFORMAZIONI);
        assert_eq!(elemento(&f, "Informazioni").accessible_item_selected(), Some(true));
        assert_eq!(elemento(&f, "Casa").accessible_item_selected(), Some(false));
    }

    /// Task 14e: Impostazioni › Dispositivi. Ogni pulsante ha il suo nome per Narrator e porta a
    /// Rust l'azione con la riga, la chiave e la stanza; le frecce ai bordi sono spente; la scelta
    /// dell'icona si apre, sceglie e si chiude.
    #[test]
    fn scheda_dispositivi_pulsanti_e_scelta_icona() {
        use crate::{GenereUi, RigaDispositivoUi, TipoRigaUi};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(1);
        f.show().expect("impostazioni mostrate nel backend di prova");
        let riga = |id: &str, tipo, chiave: &str, area: &str, nome: &str, su, giu| RigaDispositivoUi {
            id: id.into(),
            tipo,
            chiave: chiave.into(),
            area: area.into(),
            nome: nome.into(),
            sotto: "".into(),
            icona: 6,
            genere: GenereUi::Luce,
            su,
            giu,
            puo_icona: tipo == TipoRigaUi::TestataStanza,
            ..Default::default()
        };
        f.set_righe_dispositivi(ModelRc::new(VecModel::from(vec![
            riga("h:", TipoRigaUi::TestataPreferiti, "__preferiti__", "", "Preferiti", false, false),
            riga("s:cucina", TipoRigaUi::TestataStanza, "cucina", "cucina", "Cucina", false, true),
            riga("d:light.a", TipoRigaUi::Dispositivo, "light.a", "cucina", "Luce A", false, true),
            riga("d:light.b", TipoRigaUi::Dispositivo, "light.b", "cucina", "Luce B", true, false),
            riga("s:sala", TipoRigaUi::TestataStanza, "sala", "sala", "Sala", true, false),
        ])));
        f.set_nomi_icone(ModelRc::new(VecModel::from(
            crate::stanze::ICONE.iter().map(|(_, n)| slint::SharedString::from(*n)).collect::<Vec<_>>(),
        )));
        let azioni = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let (a1, a2) = (azioni.clone(), azioni.clone());
        f.on_azione_dispositivo(move |azione, id, chiave, area| a1.borrow_mut().push(format!("{azione} {id} {chiave} {area}")));
        f.on_scegli_icona(move |area, i| a2.borrow_mut().push(format!("icona {area} {i}")));

        assert_eq!(elemento(&f, "Sposta su «Luce A»").accessible_enabled(), Some(false), "già in cima");
        // I comandi stanno a destra della riga, larga quanto la colonna del contenuto (prima le
        // righe nascevano strette e i pulsanti finivano sopra i nomi).
        let occhio = elemento(&f, "Nascondi «Luce B»");
        let larghezza = f.window().size().to_logical(f.window().scale_factor()).width;
        assert!(occhio.absolute_position().x > larghezza - 80.0, "occhio a x {} su {larghezza}", occhio.absolute_position().x);
        elemento(&f, "Sposta su «Luce B»").invoke_accessible_default_action();
        elemento(&f, "Aggiungi «Luce A» ai preferiti").invoke_accessible_default_action();
        elemento(&f, "Nascondi «Luce B»").invoke_accessible_default_action();
        elemento(&f, "Nascondi la stanza «Sala»").invoke_accessible_default_action();
        elemento(&f, "Sposta su «Sala»").invoke_accessible_default_action();
        elemento(&f, "Comprimi «Cucina»").invoke_accessible_default_action();
        assert_eq!(
            *azioni.borrow(),
            [
                "su d:light.b light.b cucina",
                "preferito d:light.a light.a cucina",
                "nascondi d:light.b light.b cucina",
                "nascondi s:sala sala sala",
                "su s:sala sala sala",
                "comprimi s:cucina cucina cucina",
            ]
        );
        // La scelta dell'icona: si apre col nome della stanza, la scelta va a Rust e si chiude.
        elemento(&f, "Cambia icona di «Cucina»").invoke_accessible_default_action();
        let scelta = elemento(&f, "ICONA DI «Cucina»");
        assert_eq!(scelta.accessible_role(), Some(AccessibleRole::Groupbox));
        let pentola = elemento(&f, "Pentola");
        assert_eq!(pentola.accessible_item_selected(), Some(true), "l'icona di adesso è evidenziata");
        elemento(&f, "Videogiochi").invoke_accessible_default_action();
        assert_eq!(azioni.borrow().last().map(String::as_str), Some("icona cucina 36"));
        assert!(ElementHandle::find_by_accessible_label(&f, "ICONA DI «Cucina»").next().is_none(), "chiusa");
    }

    /// 18/11: le istruzioni di «Dispositivi» (ordine, stella, occhio) non compaiono con l'elenco vuoto.
    #[test]
    fn dispositivi_senza_righe_niente_istruzioni() {
        use crate::{RigaDispositivoUi, TipoRigaUi};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(1);
        f.show().expect("impostazioni mostrate nel backend di prova");
        let istruzioni = "Ordine con le frecce, preferiti con la stella, nascosti con l'occhio.";
        assert!(ElementHandle::find_by_accessible_label(&f, "Nessun dispositivo da gestire").next().is_some());
        assert!(ElementHandle::find_by_accessible_label(&f, istruzioni).next().is_none(), "istruzioni senza elenco");
        f.set_righe_dispositivi(ModelRc::new(VecModel::from(vec![RigaDispositivoUi {
            id: "s:cucina".into(),
            tipo: TipoRigaUi::TestataStanza,
            chiave: "cucina".into(),
            nome: "Cucina".into(),
            ..Default::default()
        }])));
        assert!(ElementHandle::find_by_accessible_label(&f, istruzioni).next().is_some(), "istruzioni con l'elenco");
    }

    /// Task 14e: la scelta dell'icona da tastiera (frecce, Invio) ed Esc che la chiude senza
    /// chiudere la finestra.
    #[test]
    fn scelta_icona_da_tastiera() {
        use crate::{RigaDispositivoUi, TipoRigaUi};
        use slint::platform::{Key, WindowEvent};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(1);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        f.set_righe_dispositivi(ModelRc::new(VecModel::from(vec![RigaDispositivoUi {
            id: "s:cucina".into(),
            tipo: TipoRigaUi::TestataStanza,
            chiave: "cucina".into(),
            area: "cucina".into(),
            nome: "Cucina".into(),
            icona: 6,
            puo_icona: true,
            ..Default::default()
        }])));
        f.set_nomi_icone(ModelRc::new(VecModel::from(
            crate::stanze::ICONE.iter().map(|(_, n)| slint::SharedString::from(*n)).collect::<Vec<_>>(),
        )));
        let eventi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let (e1, e2) = (eventi.clone(), eventi.clone());
        f.on_scegli_icona(move |area, i| e1.borrow_mut().push(format!("icona {area} {i}")));
        f.on_chiudi(move || e2.borrow_mut().push("chiudi finestra".into()));
        let tasto = |t: Key| {
            f.window().dispatch_event(WindowEvent::KeyPressed { text: t.into() });
            f.window().dispatch_event(WindowEvent::KeyReleased { text: t.into() });
        };
        elemento(&f, "Cambia icona di «Cucina»").invoke_accessible_default_action();
        // Esc chiude la scelta, non la finestra.
        tasto(Key::Escape);
        assert!(ElementHandle::find_by_accessible_label(&f, "ICONA DI «Cucina»").next().is_none());
        assert!(eventi.borrow().is_empty(), "{:?}", eventi.borrow());
        // Di nuovo: dalla 6 (Pentola) → giù di una riga (16) e a destra (17), Invio.
        elemento(&f, "Cambia icona di «Cucina»").invoke_accessible_default_action();
        tasto(Key::DownArrow);
        tasto(Key::RightArrow);
        tasto(Key::Return);
        assert_eq!(*eventi.borrow(), ["icona cucina 17"]);
    }

    /// Task 14f, N1 del 14e: un clic dentro il riquadro della scelta dell'icona ma fuori da
    /// un'icona (titolo, margini) non la chiude; un clic fuori sì.
    #[test]
    fn scelta_icona_trattiene_i_clic_dentro_il_riquadro() {
        use crate::{RigaDispositivoUi, TipoRigaUi};
        use slint::platform::{PointerEventButton, WindowEvent};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(1);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.set_righe_dispositivi(ModelRc::new(VecModel::from(vec![RigaDispositivoUi {
            id: "s:cucina".into(),
            tipo: TipoRigaUi::TestataStanza,
            chiave: "cucina".into(),
            area: "cucina".into(),
            nome: "Cucina".into(),
            icona: 6,
            puo_icona: true,
            ..Default::default()
        }])));
        f.set_nomi_icone(ModelRc::new(VecModel::from(
            crate::stanze::ICONE.iter().map(|(_, n)| slint::SharedString::from(*n)).collect::<Vec<_>>(),
        )));
        // Due volte: il primo clic su elementi appena nati da un `if` il backend di prova non lo
        // consegna sempre; col secondo il controllo vale (senza il rimedio il titolo la chiudeva).
        let clic = |x: f32, y: f32| {
            let posizione = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            for _ in 0..2 {
                f.window().dispatch_event(WindowEvent::PointerMoved { position: posizione });
                f.window().dispatch_event(WindowEvent::PointerPressed { position: posizione, button });
                f.window().dispatch_event(WindowEvent::PointerReleased { position: posizione, button });
            }
        };
        let aperta = || ElementHandle::find_by_accessible_label(&f, "ICONA DI «Cucina»").next().is_some();
        elemento(&f, "Cambia icona di «Cucina»").invoke_accessible_default_action();
        let riquadro = elemento(&f, "ICONA DI «Cucina»");
        let (pos, lato) = (riquadro.absolute_position(), riquadro.size());
        // Sul titolo e nell'angolo in basso a destra (sotto l'ultima riga, a destra dell'ultima colonna).
        clic(pos.x + 24.0, pos.y + 24.0);
        assert!(aperta(), "un clic sul titolo l'ha chiusa");
        clic(pos.x + lato.width - 6.0, pos.y + lato.height - 6.0);
        assert!(aperta(), "un clic nel margine l'ha chiusa");
        // Sotto il riquadro, ancora nell'elenco: la chiude come Esc.
        clic(pos.x + 24.0, pos.y + lato.height + 20.0);
        assert!(!aperta(), "un clic fuori dal riquadro la chiude");
    }

    #[test]
    fn la_tastiera_regge_col_fuoco_sugli_elementi() {
        // FE13: `tasti` avvolge il pannello e intercetta i tasti prima degli elementi che hanno il
        // fuoco vero; Tab, frecce, Invio ed Esc fanno quello che facevano.
        use slint::platform::Key;
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        // Apertura finita (nel backend di prova il timer non gira): il fuoco vero va sugli elementi.
        p.global::<crate::Fuochi>().set_pronti(true);
        let chiuso = std::rc::Rc::new(std::cell::Cell::new(false));
        let c = chiuso.clone();
        p.on_chiudi(move || c.set(true));
        // Contenuto (puntini) → Tab al dock → → su «Agenti» (il primo modulo, ridisegno F1) → Invio:
        // si apre la vista Agenti.
        tasto(&p, Key::Tab);
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::Return);
        assert_eq!(p.get_vista(), "agenti");
        // Backspace torna alla Panoramica; Esc chiude.
        tasto(&p, Key::Backspace);
        assert_eq!(p.get_vista(), "panoramica");
        tasto(&p, Key::Escape);
        assert!(chiuso.get(), "Esc chiude il pannello");
    }

    /// Task 14i: in alto a destra il pulsante «⋯» («Altre opzioni»), che chiede il menu dell'isola
    /// col mouse, con Narrator e da tastiera; nel dock (le app vere del registro) niente Impostazioni.
    #[test]
    fn altre_opzioni_nella_riga_alta() {
        use slint::platform::{PointerEventButton, WindowEvent};
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        let menu = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let m = menu.clone();
        p.on_menu(move || m.set(m.get() + 1));
        let piu = elemento(&p, "Altre opzioni");
        assert_eq!(piu.accessible_role(), Some(AccessibleRole::Button));
        let (pos, lato) = (piu.absolute_position(), piu.size());
        assert!(lato.width >= 28.0 && lato.height >= 28.0, "bersaglio di almeno 28 × 28: {lato:?}");
        assert!(pos.x > 700.0 && pos.y < 10.0, "in alto a destra: {pos:?}");
        assert!(ElementHandle::find_by_accessible_label(&p, "Collegamenti, scheda 5 di 5").next().is_some(), "le schede vere sono caricate");
        assert!(
            !i_slint_backend_testing::ElementQuery::from_root(&p)
                .match_descendants()
                .find_all()
                .iter()
                .any(|e| e.accessible_role() == Some(AccessibleRole::Tab) && e.accessible_label().is_some_and(|l| l.starts_with("Impostazioni"))),
            "niente Impostazioni fra le schede"
        );

        piu.invoke_accessible_default_action();
        assert_eq!(menu.get(), 1, "Narrator lo preme: Rust è chiesto delle voci");
        // Dove, come e con quale tastiera si apre il menu lo provano i test del menu scuro
        // (`il_menu_sta_dentro_il_pannello_sotto_il_pulsante` e gli altri): qui Rust non dà voci.

        let centro = slint::LogicalPosition::new(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
        let clic = || {
            p.window().dispatch_event(WindowEvent::PointerMoved { position: centro });
            p.window().dispatch_event(WindowEvent::PointerPressed { position: centro, button: PointerEventButton::Left });
            p.window().dispatch_event(WindowEvent::PointerReleased { position: centro, button: PointerEventButton::Left });
        };
        clic();
        assert_eq!(menu.get(), 2, "il clic lo chiede di nuovo");
    }

    /// Task 14i: Tab dal dock arriva a «⋯» (e Maiusc+Tab dalla Panoramica senza voci in attesa);
    /// Invio e Spazio lì aprono il menu; Esc chiude il pannello come prima.
    #[test]
    fn tab_arriva_ad_altre_opzioni() {
        use slint::platform::Key;
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        let eventi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<&str>::new()));
        let (e1, e2) = (eventi.clone(), eventi.clone());
        p.on_menu(move || e1.borrow_mut().push("menu"));
        p.on_chiudi(move || e2.borrow_mut().push("chiudi"));
        // Panoramica senza carte: Tab → scheda Panoramica → Tab: ricerca → Tab: «⋯» (senza volume).
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Panoramica, scheda 1 di 5");
        tasto(&p, Key::Tab);
        tasto(&p, Key::Tab);
        tasto(&p, Key::Tab);
        tasto(&p, Key::Tab);
        tasto(&p, Key::Tab);
        tasto(&p, Key::Tab);
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["menu"]);
        assert!(col_fuoco_pannello(&p).ends_with("::fuoco-menu"), "fuoco su «{}»", col_fuoco_pannello(&p));
        tasto(&p, Key::Space);
        assert_eq!(*eventi.borrow(), ["menu", "menu"]);
        // Tab da «⋯» torna in cima (la prima scheda); Maiusc+Tab torna a «⋯», Invio apre il menu.
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Panoramica, scheda 1 di 5");
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["menu", "menu", "menu"]);
        tasto(&p, Key::Escape);
        assert_eq!(*eventi.borrow(), ["menu", "menu", "menu", "chiudi"]);
    }

    /// L'id dell'elemento col fuoco vero nel pannello («Pannello::fuoco-menu»).
    fn col_fuoco_pannello(p: &Pannello) -> String {
        let fuoco = i_slint_core::window::WindowInner::from_pub(p.window()).focus_item.borrow().upgrade();
        fuoco
            .as_ref()
            .and_then(|i| i.element_type_names_and_ids(0))
            .and_then(|v| v.first().map(|(_, id)| id.to_string()))
            .unwrap_or_default()
    }

    // ─── Comandi (pagina Casa, ridisegno F3, Task 4b) ───

    /// I filtri di prova: «Preferiti», «Luci accese» col numero, «Tutta la casa», il filo, due
    /// stanze col numero dei dispositivi.
    fn filtri_di_prova() -> Vec<crate::FiltroUi> {
        use crate::moduli::pagina_casa::{FILTRO_LUCI, FILTRO_PREFERITI, FILTRO_TUTTA};
        let stanza = |id: &str, nome: &str, n: usize, filo: bool| crate::FiltroUi {
            numero: n.to_string().into(),
            filo,
            narratore: format!("{nome}, {n} dispositivi").into(),
            icona: 0,
            ..super::filtro(id, nome)
        };
        vec![
            crate::FiltroUi { icona: -3, ..super::filtro(FILTRO_PREFERITI, "Preferiti") },
            crate::FiltroUi { icona: -4, numero: "2".into(), narratore: "Luci accese, 2".into(), ..super::filtro(FILTRO_LUCI, "Luci accese") },
            super::filtro(FILTRO_TUTTA, "Tutta la casa"),
            stanza("a0", "Soggiorno", 6, true),
            stanza("a1", "Cucina", 4, false),
        ]
    }

    /// Le card di prova, tre per riga: Divano accesa all'80 %, Tavolo spenta, Lampada non
    /// disponibile (tenue, non toccabile); Presa TV, la temperatura (lettura col valore) e la porta
    /// (sola lettura).
    fn card_di_prova() -> Vec<crate::CardUi> {
        use super::card_casa;
        use crate::TipoCardUi::{Interruttore, Lettura};
        vec![
            crate::CardUi {
                acceso: true,
                stato: "Accesa".into(),
                valore: "80 %".into(),
                narratore: "Divano, Accesa, 80 %".into(),
                ..card_casa("light.divano", "Divano", Interruttore)
            },
            card_casa("light.tavolo", "Tavolo", Interruttore),
            crate::CardUi {
                stato: "Non disponibile".into(),
                tenue: true,
                toccabile: false,
                narratore: "Lampada, Non disponibile".into(),
                ..card_casa("light.lampada", "Lampada", Interruttore)
            },
            card_casa("switch.tv", "Presa TV", Interruttore),
            crate::CardUi {
                genere: crate::GenereUi::Termo,
                stato: "Temperatura".into(),
                valore: "21,5°".into(),
                narratore: "Temperatura, 21,5°, sola lettura".into(),
                ..card_casa("sensor.t", "Temperatura", Lettura)
            },
            card_casa("lock.porta", "Porta", Lettura),
        ]
    }

    fn scene_di_prova() -> Vec<crate::CardUi> {
        use crate::TipoCardUi::Scena;
        vec![super::card_casa("scene.sera", "Sera", Scena), super::card_casa("scene.cinema", "Cinema", Scena)]
    }

    /// La pagina Casa di prova sui Comandi (filtri, card, scene).
    fn pannello_casa() -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        super::pannello_comandi("casa", filtri_di_prova(), card_di_prova(), scene_di_prova())
    }

    /// Le card accese di prova: una luce regolabile al 59 %, una presa, uno scaldasalviette (una
    /// presa col nome suo), e una luce spenta; con la foto e la scala.
    fn casa_accesa_fotografata() -> (Pannello, slint::SharedPixelBuffer<slint::Rgba8Pixel>, f32) {
        use super::card_casa;
        use crate::TipoCardUi::Interruttore;
        super::piattaforma_che_disegna();
        let accesa = |c: crate::CardUi, narratore: &str| crate::CardUi { acceso: true, stato: "Accesa".into(), narratore: narratore.into(), ..c };
        let card = vec![
            crate::CardUi { luminosita: 59, valore: "59 %".into(), ..accesa(card_casa("light.abatjour", "Abat-jour", Interruttore), "Abat-jour, Accesa, 59 %") },
            accesa(card_casa("switch.tv", "Presa TV", Interruttore), "Presa TV, Acceso"),
            accesa(card_casa("switch.scaldasalviette", "Scaldasalviette", Interruttore), "Scaldasalviette, Acceso"),
            card_casa("light.tavolo", "Tavolo", Interruttore),
        ];
        let (p, _) = super::pannello_comandi("casa", filtri_di_prova(), card, vec![]);
        fine_arrivo();
        let foto = p.window().take_snapshot().expect("il disegno del pannello");
        let scala = foto.width() as f32 / p.window().size().to_logical(p.window().scale_factor()).width;
        (p, foto, scala)
    }

    /// Giro grafico, Task 11a (5A, tavola 5): ogni dispositivo acceso ha lo stesso segno, il
    /// riquadro bianco con l'icona nera, e la card ha il fondo `g2`, senza gradiente: luce, presa e
    /// scaldasalviette uguali; la luce spenta resta sul fondo `g1`. Niente giallo, niente verde acqua.
    #[test]
    fn acceso_bianco_per_tutti() {
        let (p, foto, scala) = casa_accesa_fotografata();
        let (bianco, g1, g2) = (rgb_del_token("primario"), rgb_del_token("g1"), rgb_del_token("g2"));
        let tinte = [(0xfc, 0xd3, 0x4d), (0x5e, 0xea, 0xd4)];
        for nome in ["Abat-jour, Accesa, 59 %", "Presa TV, Acceso", "Scaldasalviette, Acceso"] {
            let (x0, y0, x1, y1) = rettangolo(&elemento(&p, nome));
            // Il riquadro dell'icona: 32 × 32 a 12 dal bordo, bianco al centro.
            let centro = (y0 + y1) / 2.0;
            assert_eq!(pixel(&foto, scala, x0 + 14.0, centro), bianco, "{nome}: riquadro bianco");
            // Il fondo: lo stesso g2 in due punti lontani della card (nessun gradiente).
            let (in_alto, in_basso) = (pixel(&foto, scala, x1 - 8.0, y0 + 6.0), pixel(&foto, scala, x1 - 8.0, y1 - 6.0));
            assert_eq!((in_alto, in_basso), (g2, g2), "{nome}: fondo g2 uniforme");
            for t in tinte {
                assert!(!ha_il_colore(&foto, scala, (x0, y0, x1, y1), t), "{nome}: né giallo né verde acqua");
            }
        }
        let (x0, y0, x1, y1) = rettangolo(&elemento(&p, "Tavolo, Spenta"));
        assert_eq!(pixel(&foto, scala, x1 - 8.0, (y0 + y1) / 2.0), g1, "la luce spenta resta sul fondo g1");
        assert_ne!(pixel(&foto, scala, x0 + 14.0, (y0 + y1) / 2.0), bianco, "e il suo riquadro non è bianco");
    }

    /// Giro grafico, Task 11a (5A): la luminosità di una luce regolabile è una barretta di 2 px
    /// sotto il testo, lunga quanto la percentuale della colonna del testo; la presa e la luce
    /// senza luminosità non l'hanno.
    #[test]
    fn luminosita_come_filo() {
        let (p, foto, scala) = casa_accesa_fotografata();
        let chiaro = |c: (u8, u8, u8)| c.0 > 200 && c.1 > 200 && c.2 > 200;
        // Le righe della card in cui un punto della colonna del testo è chiaro, sotto il testo.
        let barra = |nome: &str| {
            let (x0, y0, x1, y1) = rettangolo(&elemento(&p, nome));
            let colonna = (x0 + 56.0, x1 - 12.0);
            let mut righe = Vec::new();
            let mut y = y0 + 50.0;
            while y < y1 {
                let chiari = ((colonna.0 as usize)..(colonna.1 as usize)).filter(|&x| chiaro(pixel(&foto, scala, x as f32, y))).count();
                if chiari > 0 {
                    righe.push((y, chiari as f32 / (colonna.1 - colonna.0)));
                }
                y += 1.0;
            }
            righe
        };
        let righe = barra("Abat-jour, Accesa, 59 %");
        assert_eq!(righe.len(), 2, "la barretta è alta 2 px: {righe:?}");
        assert!(righe.iter().all(|(_, f)| (f - 0.59).abs() < 0.04), "lunga il 59 % della colonna: {righe:?}");
        assert!(barra("Presa TV, Acceso").is_empty(), "la presa non ha luminosità");
        assert!(barra("Tavolo, Spenta").is_empty(), "la luce spenta neppure");
    }

    /// I filtri (le schede dell'elenco «Filtri») per nome, senza le schede della barra.
    fn filtro_tab(p: &Pannello, nome: &str) -> ElementHandle {
        ElementHandle::find_by_accessible_label(p, nome)
            .find(|e| e.accessible_role() == Some(AccessibleRole::Tab))
            .unwrap_or_else(|| panic!("nessun filtro «{nome}»"))
    }

    fn titolo(p: &Pannello, testo: &str) -> bool {
        ElementHandle::find_by_accessible_label(p, testo).any(|e| e.accessible_role() == Some(AccessibleRole::Text))
    }

    fn eventi_di(eventi: &std::rc::Rc<std::cell::RefCell<Vec<String>>>) -> Vec<String> {
        eventi.borrow().clone()
    }

    /// Ridisegno F3, Task 4b (da `stanze_della_casa_accessibili`, `preferiti_prima_voce_delle_stanze`):
    /// i filtri sono le schede dell'elenco «Filtri», una sola selezionata, con indice e totale; il
    /// clic ne sceglie un altro (`filtro-pagina casa a0`) e la selezione lo segue; nessun
    /// «Indietro».
    #[test]
    fn comandi_filtri_accessibili() {
        let (p, eventi) = pannello_casa();
        let elenco = elemento(&p, "Filtri");
        assert_eq!(elenco.accessible_role(), Some(AccessibleRole::TabList));
        let nomi = ["Preferiti", "Luci accese, 2", "Tutta la casa", "Soggiorno, 6 dispositivi", "Cucina, 4 dispositivi"];
        let scelti = || nomi.iter().filter(|n| filtro_tab(&p, n).accessible_item_selected() == Some(true)).count();
        assert_eq!(scelti(), 1, "un solo filtro selezionato");
        let preferiti = filtro_tab(&p, "Preferiti");
        assert_eq!(preferiti.accessible_item_selected(), Some(true), "il filtro scelto: il primo");
        assert_eq!((preferiti.accessible_item_index(), preferiti.accessible_item_count()), (Some(0), Some(5)));
        let soggiorno = filtro_tab(&p, "Soggiorno, 6 dispositivi");
        assert_eq!((soggiorno.accessible_item_index(), soggiorno.accessible_item_count()), (Some(3), Some(5)));
        soggiorno.invoke_accessible_default_action();
        assert_eq!(eventi_di(&eventi), ["filtro-pagina casa a0"]);
        assert_eq!(filtro_tab(&p, "Soggiorno, 6 dispositivi").accessible_item_selected(), Some(true));
        assert_eq!(scelti(), 1);
        // Lo stesso filtro di nuovo: nulla verso Rust.
        filtro_tab(&p, "Soggiorno, 6 dispositivi").invoke_accessible_default_action();
        assert_eq!(eventi_di(&eventi).len(), 1);
        assert!(ElementHandle::find_by_accessible_label(&p, "Indietro").next().is_none(), "niente «Indietro»");
    }

    /// Ridisegno F3, Task 4b (spec §5.6): la card è l'interruttore. Ruolo `Switch` con lo stato,
    /// nome per Narrator col valore; clic e Invio la toccano. La card di sola lettura non ha
    /// pulsanti né interruttori (ruolo `Text`, C18: il fondo assente si vede nella foto) e Invio
    /// non manda nulla; una non disponibile (tenue) non si tocca.
    #[test]
    fn comandi_card_interruttore() {
        use slint::platform::Key;
        let (p, eventi) = pannello_casa();
        let divano = elemento(&p, "Divano, Accesa, 80 %");
        assert_eq!((divano.accessible_role(), divano.accessible_checked()), (Some(AccessibleRole::Switch), Some(true)));
        assert_eq!(elemento(&p, "Tavolo, Spenta").accessible_checked(), Some(false));
        divano.invoke_accessible_default_action();
        assert_eq!(eventi_di(&eventi), ["tocca-card casa light.divano"]);
        // Da tastiera: il fuoco parte dalla prima card.
        tasto(&p, Key::Return);
        assert_eq!(etichetta_col_fuoco(&p), "Divano, Accesa, 80 %");
        assert_eq!(eventi_di(&eventi).len(), 2);
        // La non disponibile: tenue, spenta per Narrator, nessun tocco.
        let lampada = elemento(&p, "Lampada, Non disponibile");
        assert_eq!(lampada.accessible_enabled(), Some(false));
        lampada.invoke_accessible_default_action();
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Lampada, Non disponibile");
        tasto(&p, Key::Return);
        // La sola lettura: ruolo Text, nessun interruttore né pulsante dentro la card, Invio nulla.
        let porta = elemento(&p, "Porta, Chiusa, sola lettura");
        assert_eq!(porta.accessible_role(), Some(AccessibleRole::Text));
        let card_porta = ElementHandle::find_by_element_type_name(&p, "CardComando")
            .find(|c| c.query_descendants().find_all().iter().any(|e| e.accessible_label().is_some_and(|l| l == "Porta, Chiusa, sola lettura")))
            .expect("la card della porta");
        assert!(
            card_porta.query_descendants().find_all().iter().all(|e| !matches!(e.accessible_role(), Some(AccessibleRole::Switch | AccessibleRole::Button))),
            "nessun comando nella card di sola lettura"
        );
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Porta, Chiusa, sola lettura");
        tasto(&p, Key::Return);
        tasto(&p, Key::Space);
        assert_eq!(eventi_di(&eventi), ["tocca-card casa light.divano", "tocca-card casa light.divano"], "né la tenue né la sola lettura");
        // La temperatura: il valore è il testo principale, il nome per Narrator una volta.
        assert_eq!(elemento(&p, "Temperatura, 21,5°, sola lettura").accessible_role(), Some(AccessibleRole::Text));
    }

    /// Ridisegno F3, Task 4b (da `stanza_da_tastiera_ed_esc_a_livelli`, `preferiti_da_tastiera`,
    /// `tab_fra_stanze_card_e_dock`, `casa_filtrata_da_tastiera_senza_perdere_il_fuoco`): il giro
    /// delle frecce fra filtri, card, testata e scene; Tab filtri → card → schede (Maiusc+Tab
    /// all'indietro); Esc e Backspace a livelli (prima il filtro iniziale, poi il pannello o la
    /// Panoramica); il fuoco mai perso.
    #[test]
    fn comandi_da_tastiera() {
        use slint::platform::Key;
        let (p, eventi) = pannello_casa();
        p.set_comandi_sintesi(crate::SintesiUi {
            titolo: "2 luci accese".into(),
            azione_id: "casa.spegni".into(),
            azione_testo: "Spegni tutte".into(),
            azione_primaria: true,
            azione_icona: crate::pannello::icona("spegni"),
            ..Default::default()
        });
        // Dalla prima colonna ← al filtro scelto; ↓ muove senza scegliere; Invio sceglie e porta
        // alle card.
        tasto(&p, Key::LeftArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Preferiti");
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Tutta la casa");
        assert!(eventi_di(&eventi).is_empty(), "le frecce non scelgono");
        tasto(&p, Key::Return);
        assert_eq!(eventi_di(&eventi), ["filtro-pagina casa casa.tutta"]);
        assert_eq!(etichetta_col_fuoco(&p), "Divano, Accesa, 80 %", "Invio porta alle card, dalla prima");
        tasto(&p, Key::LeftArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Tutta la casa", "← torna sul filtro scelto");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Divano, Accesa, 80 %");
        // Le frecce in griglia; ↑ dalla prima riga all'azione della testata, ↓ torna.
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Temperatura, 21,5°, sola lettura");
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Tavolo, Spenta");
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Spegni tutte");
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Tavolo, Spenta");
        // ↓ dall'ultima riga alle scene; ←/→ fra le scene; ↑ di nuovo alle card.
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Sera, Scena");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Cinema, Scena");
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Temperatura, 21,5°, sola lettura");
        // Tab: dalle card alle schede; Maiusc+Tab di nuovo alle card, poi ai filtri; Tab alle card.
        tasto(&p, Key::Tab);
        assert!(etichetta_col_fuoco(&p).contains("scheda"), "Tab porta alle schede: {}", etichetta_col_fuoco(&p));
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Temperatura, 21,5°, sola lettura", "di nuovo sulla card da cui si era usciti");
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Tutta la casa", "Maiusc+Tab dalle card ai filtri, sul filtro scelto");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Temperatura, 21,5°, sola lettura");
        // Revisione finale di F3, m1 (la regola della pagina PC): Maiusc+Tab dal primo bersaglio
        // (i filtri) all'azione della testata; Tab da lì torna ai filtri, poi alle card; Maiusc+Tab
        // dalla testata lascia il contenuto.
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Tutta la casa");
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Spegni tutte", "Maiusc+Tab dai filtri all'azione della testata");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Tutta la casa", "Tab dalla testata ai filtri");
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        let fuori = etichetta_col_fuoco(&p);
        assert!(!fuori.is_empty() && fuori != "Spegni tutte" && fuori != "Tutta la casa", "Maiusc+Tab dalla testata lascia il contenuto: {fuori}");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Tutta la casa", "rientrando con Tab: dai filtri");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Temperatura, 21,5°, sola lettura");
        // Esc a livelli: prima il filtro iniziale (il fuoco sui filtri), poi chiude il pannello.
        tasto(&p, Key::Escape);
        assert_eq!(eventi_di(&eventi).last().map(String::as_str), Some("filtro-pagina casa casa.preferiti"));
        assert_eq!(etichetta_col_fuoco(&p), "Preferiti");
        assert_eq!(filtro_tab(&p, "Preferiti").accessible_item_selected(), Some(true));
        tasto(&p, Key::Escape);
        assert_eq!(eventi_di(&eventi).last().map(String::as_str), Some("chiudi pannello"));
        // Backspace a livelli: una stanza scelta, poi il filtro iniziale, poi la Panoramica.
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::Return);
        assert_eq!(eventi_di(&eventi).last().map(String::as_str), Some("filtro-pagina casa a0"));
        tasto(&p, Key::Backspace);
        assert_eq!((p.get_vista().as_str(), eventi_di(&eventi).last().cloned()), ("casa", Some("filtro-pagina casa casa.preferiti".into())));
        tasto(&p, Key::Backspace);
        assert_eq!(p.get_vista(), "panoramica");
        // Il pannello ha ancora la tastiera: Tab porta il fuoco su un elemento vero.
        tasto(&p, Key::Tab);
        let col_fuoco = etichetta_col_fuoco(&p);
        assert!(!col_fuoco.is_empty() && col_fuoco != "Pannello di ItsyHome", "fuoco su «{col_fuoco}»");
    }

    /// Ridisegno F3, Task 4b (Paolo, Domanda 2): la fila «SCENE» sta sotto l'ultima riga di card,
    /// con l'etichetta che non è un nome per Narrator; ↓ dall'ultima riga va sulla prima scena e
    /// Invio la tocca. In «Luci accese» (Rust non dà scene) la fila non c'è, e il fuoco che era
    /// su una scena torna alle card.
    #[test]
    fn comandi_scene_in_fondo() {
        use slint::platform::Key;
        let (p, eventi) = pannello_casa();
        let porta = elemento(&p, "Porta, Chiusa, sola lettura");
        let sera = elemento(&p, "Sera, Scena");
        assert_eq!(sera.accessible_role(), Some(AccessibleRole::Button));
        assert!(sera.absolute_position().y >= porta.absolute_position().y + porta.size().height + 8.0 - 0.5, "sotto l'ultima riga");
        let etichetta = ElementHandle::find_by_element_type_name(&p, "EtichettaMono")
            .find(|e| e.absolute_position().y == sera.absolute_position().y)
            .expect("l'etichetta «SCENE» accanto ai chip");
        assert!(etichetta.absolute_position().x < sera.absolute_position().x, "l'etichetta prima dei chip");
        assert!(ElementHandle::find_by_accessible_label(&p, "SCENE").next().is_none(), "«SCENE» non è un nome per Narrator");
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Sera, Scena");
        tasto(&p, Key::Return);
        assert_eq!(eventi_di(&eventi), ["tocca-card casa scene.sera"]);
        // «Luci accese»: nessuna fila; il fuoco della scena va alle card.
        p.set_comandi_scene(ModelRc::new(VecModel::from(Vec::<crate::CardUi>::new())));
        slint::platform::update_timers_and_animations();
        assert!(ElementHandle::find_by_accessible_label(&p, "Sera, Scena").next().is_none());
        assert_eq!(etichetta_col_fuoco(&p), "Presa TV, Spento", "di nuovo sulla card dell'ultima riga da cui si era scesi");
        tasto(&p, Key::Tab);
        assert!(etichetta_col_fuoco(&p).contains("scheda"), "Tab non si perde: {}", etichetta_col_fuoco(&p));
    }

    /// Review Focus 1: il fuoco sulla card 3 di 4 (la quarta) e il modello che cala a 3: il fuoco
    /// va sulla card 2 (la più vicina), col nome nuovo per Narrator, e il Tab seguente non si perde.
    #[test]
    fn comandi_card_tolta_col_fuoco_addosso() {
        use crate::TipoCardUi::Interruttore;
        use slint::platform::Key;
        let card = |n: usize| (0..n).map(|i| super::card_casa(&format!("light.{i}"), &format!("Luce {i}"), Interruttore)).collect::<Vec<_>>();
        let (p, _) = super::pannello_comandi("casa", filtri_di_prova(), card(4), vec![]);
        for _ in 0..3 {
            tasto(&p, Key::RightArrow);
        }
        assert_eq!(etichetta_col_fuoco(&p), "Luce 3, Spenta");
        // Come il ponte: la luce col fuoco esce («Luci accese») e il modello si riscrive.
        p.set_comandi_card(ModelRc::new(VecModel::from(card(3))));
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Luce 2, Spenta", "sulla più vicina");
        tasto(&p, Key::Tab);
        let col_fuoco = etichetta_col_fuoco(&p);
        assert!(col_fuoco.contains("scheda"), "Tab non si perde: «{col_fuoco}»");
    }

    /// Review Focus 2: 40 card con nomi di 80 caratteri e 30 filtri. La card col fuoco e il
    /// filtro col fuoco restano in vista (la griglia e la colonna scorrono), nessun testo esce
    /// dalla sua card, il nome intero resta per Narrator.
    #[test]
    fn comandi_molte_card_e_nomi_lunghi() {
        use crate::TipoCardUi::Interruttore;
        use slint::platform::Key;
        let lungo = |i: usize| format!("{i:02} {}", "Lampada da terra del soggiorno grande ".repeat(3))[..80].to_owned();
        let card: Vec<_> = (0..40).map(|i| super::card_casa(&format!("light.{i}"), &lungo(i), Interruttore)).collect();
        let filtri: Vec<_> = (0..30).map(|i| super::filtro(&format!("a{i}"), &format!("Stanza {i} {}", "molto lunga ".repeat(4)))).collect();
        let (p, _) = super::pannello_comandi("casa", filtri, card, vec![]);
        let in_vista = |e: &ElementHandle| {
            let (a, l) = (e.absolute_position(), e.size());
            a.y >= 44.0 + 48.0 - 0.5 && a.y + l.height <= 44.0 + 224.0 + 0.5
        };
        for _ in 0..13 {
            tasto(&p, Key::DownArrow);
            slint::platform::update_timers_and_animations();
        }
        // Il nome intero (80 caratteri) per Narrator.
        let nome = format!("{}, Spenta", lungo(39));
        assert_eq!(etichetta_col_fuoco(&p), nome);
        assert!(in_vista(&elemento(&p, &nome)), "la card col fuoco in vista");
        // Nessun testo oltre la sua card.
        let mut testi = 0;
        for c in ElementHandle::find_by_element_type_name(&p, "CardComando") {
            let (cp, cs) = (c.absolute_position(), c.size());
            for e in c.query_descendants().match_type_name("Text").find_all() {
                let (a, l) = (e.absolute_position(), e.size());
                assert!(a.x >= cp.x - 0.5 && a.x + l.width <= cp.x + cs.width + 0.5, "un testo esce dalla card: {a:?} {l:?}");
                testi += 1;
            }
        }
        // La ricerca vede solo le card in vista (le altre sono ritagliate dallo scorrimento): almeno
        // due righe, tre testi per card.
        assert!(testi >= 6 * 3, "i testi delle card controllati: {testi}");
        // I filtri: dall'ultima riga della prima colonna ← al filtro scelto, poi giù fino all'ultimo.
        tasto(&p, Key::LeftArrow);
        for _ in 0..29 {
            tasto(&p, Key::DownArrow);
            slint::platform::update_timers_and_animations();
        }
        let ultimo = format!("Stanza 29 {}", "molto lunga ".repeat(4));
        assert_eq!(etichetta_col_fuoco(&p), ultimo);
        assert!(in_vista(&filtro_tab(&p, &ultimo)), "il filtro col fuoco in vista");
        for f in ElementHandle::find_by_element_type_name(&p, "Filtro") {
            assert_eq!(f.size().width, 172.0);
            let fine = f.absolute_position().x + f.size().width;
            for e in f.query_descendants().match_type_name("Text").find_all() {
                assert!(e.absolute_position().x + e.size().width <= fine + 0.5, "un testo esce dal filtro: {:?} {:?}", e.absolute_position(), e.size());
            }
        }
    }

    /// Ridisegno F3, Task 4b: la testata da y 0 a 40, i filtri da x 0 a 172, le card 64 alte e
    /// larghe 182 ± 1 in tre colonne da x 188, il riquadro dell'icona 32 a 12 dal bordo (ritmo 4/8,
    /// da `card_casa_ritmo_4_8`); tutto dentro 752 × 224.
    #[test]
    fn comandi_geometria() {
        let (p, _) = pannello_casa();
        fine_arrivo();
        let testata = ElementHandle::find_by_element_type_name(&p, "TestataPagina").next().expect("testata");
        assert_eq!((testata.absolute_position().y, testata.size().height), (44.0, 40.0));
        for f in ElementHandle::find_by_element_type_name(&p, "Filtro") {
            let (a, l) = (f.absolute_position(), f.size());
            assert_eq!((a.x, l.width, l.height), (34.0, 172.0, 32.0), "un filtro");
            assert!(a.y >= 44.0 + 48.0);
        }
        let card: Vec<ElementHandle> = ElementHandle::find_by_element_type_name(&p, "CardComando").collect();
        assert_eq!(card.len(), 6);
        let mut colonne: Vec<f32> = card.iter().map(|c| c.absolute_position().x).collect();
        colonne.sort_by(f32::total_cmp);
        colonne.dedup();
        assert_eq!(colonne.len(), 3, "tre colonne: {colonne:?}");
        assert_eq!(colonne[0], 34.0 + 188.0);
        for c in &card {
            let (a, l) = (c.absolute_position(), c.size());
            assert_eq!(l.height, 64.0);
            assert!((l.width - 182.0).abs() <= 1.0, "larga {}", l.width);
            assert!(a.x + l.width <= 34.0 + 752.0 + 0.5 && a.y + l.height <= 44.0 + 224.0 + 0.5, "dentro il corpo: {a:?} {l:?}");
            // Il riquadro dell'icona: 32 × 32, a 12 dal bordo, centrato in altezza.
            let riquadro = c
                .query_descendants()
                .find_all()
                .into_iter()
                .find(|e| e.size().width == 32.0 && e.size().height == 32.0)
                .expect("il riquadro dell'icona");
            assert_eq!((riquadro.absolute_position().x - a.x, riquadro.absolute_position().y - a.y), (12.0, 16.0));
        }
        for s in ["Sera, Scena", "Cinema, Scena"] {
            let e = elemento(&p, s);
            assert!(e.absolute_position().y + e.size().height <= 44.0 + 224.0 + 0.5, "la scena «{s}» nel corpo");
        }
    }

    /// Review Focus 3 (pre-flight C4): «Spegni tutte» primaria bianca con l'icona. Tolta dal modello
    /// (la sintesi senza azione, come la scrive Rust dopo il tocco) nel suo rettangolo non c'è nessun
    /// elemento cliccabile; col fuoco addosso, Invio la preme e il fuoco passa alla prima card, e il
    /// Tab seguente non si perde.
    #[test]
    fn spegni_tutte_non_lascia_bersagli_sotto_il_clic() {
        use slint::platform::Key;
        let (p, eventi) = pannello_casa();
        let con_azione = crate::SintesiUi {
            titolo: "2 luci accese".into(),
            azione_id: "casa.spegni".into(),
            azione_testo: "Spegni tutte".into(),
            azione_primaria: true,
            azione_icona: crate::pannello::icona("spegni"),
            ..Default::default()
        };
        let senza = crate::SintesiUi { titolo: "Luci spente".into(), azione_icona: crate::pannello::icona("nessuna"), ..Default::default() };
        p.set_comandi_sintesi(con_azione.clone());
        fine_scorrimento();
        let pulsante = elemento(&p, "Spegni tutte");
        assert_eq!(pulsante.accessible_role(), Some(AccessibleRole::Button));
        let icone = pulsante.query_descendants().find_all().into_iter().filter(|e| e.size().width == 16.0 && e.size().height == 16.0).count();
        assert_eq!(icone, 1, "primaria con l'icona");
        let dove = rettangolo(&pulsante);
        pulsante.invoke_accessible_default_action();
        assert_eq!(eventi_di(&eventi), ["azione-pagina casa casa.spegni"]);
        p.set_comandi_sintesi(senza.clone());
        slint::platform::update_timers_and_animations();
        let sotto: Vec<_> = i_slint_backend_testing::ElementQuery::from_root(&p)
            .match_descendants()
            .match_predicate(|e| matches!(e.accessible_role(), Some(AccessibleRole::Button | AccessibleRole::Switch | AccessibleRole::Tab)))
            .find_all()
            .into_iter()
            .filter(|e| !staccati(rettangolo(e), dove, 0.0))
            .map(|e| e.accessible_label().unwrap_or_default().to_string())
            .collect();
        assert!(sotto.is_empty(), "nel posto di «Spegni tutte» non nasce nulla di cliccabile: {sotto:?}");
        // Da tastiera: ↑ dalla prima riga, Invio; tolta, il fuoco sulla prima card.
        let con_azione_di_nuovo = con_azione.clone();
        p.set_comandi_sintesi(con_azione);
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Spegni tutte");
        tasto(&p, Key::Return);
        assert_eq!(eventi_di(&eventi).last().map(String::as_str), Some("azione-pagina casa casa.spegni"));
        p.set_comandi_sintesi(senza);
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Divano, Accesa, 80 %", "sulla prima card");
        // L'azione che torna (una luce riaccesa altrove) non si riprende il fuoco da sola.
        p.set_comandi_sintesi(con_azione_di_nuovo);
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Divano, Accesa, 80 %", "il fuoco resta sulla card");
        tasto(&p, Key::Tab);
        assert!(etichetta_col_fuoco(&p).contains("scheda"), "Tab non si perde: {}", etichetta_col_fuoco(&p));
    }

    /// Ridisegno F3, Task 4b (da `la_carta_casa_con_luci_accese_apre_la_casa_filtrata`, dec. 14):
    /// la carta Casa con l'azione «Spegni tutte» (`casa.spegni`: ci sono luci accese) apre la
    /// pagina Casa e chiede il filtro «Luci accese»; senza azione la apre e basta. Clic, Narrator
    /// e Invio.
    #[test]
    fn la_carta_casa_con_luci_accese_apre_luci_accese() {
        use slint::platform::Key;
        let (p, eventi) = pannello_casa();
        let moduli = quattro_moduli();
        let mut casa = moduli.row_data(1).expect("la carta Casa");
        casa.azione_id = crate::moduli::casa::SPEGNI.into();
        moduli.set_row_data(1, casa.clone());
        p.set_moduli(moduli.clone().into());
        p.set_vista("panoramica".into());
        elemento(&p, &casa.narratore).invoke_accessible_default_action();
        assert_eq!(p.get_vista(), "casa");
        assert_eq!(eventi_di(&eventi), ["filtro-pagina casa casa.luci"]);
        // Senza luci accese (nessuna azione): la pagina, senza filtro chiesto.
        p.set_vista("panoramica".into());
        moduli.set_row_data(1, crate::ModuloUi { con_azione: false, azione_id: Default::default(), azione_testo: Default::default(), ..casa.clone() });
        elemento(&p, &casa.narratore).invoke_accessible_default_action();
        assert_eq!((p.get_vista().as_str(), eventi_di(&eventi).len()), ("casa", 1));
        // Da tastiera: Tab fino alla carta Casa, Invio.
        moduli.set_row_data(1, casa.clone());
        tasto(&p, Key::Backspace);
        assert_eq!(p.get_vista(), "panoramica");
        for _ in 0..8 {
            if etichetta_col_fuoco(&p) == casa.narratore.as_str() {
                break;
            }
            tasto(&p, Key::Tab);
        }
        assert_eq!(etichetta_col_fuoco(&p), casa.narratore.as_str());
        tasto(&p, Key::Return);
        assert_eq!((p.get_vista().as_str(), eventi_di(&eventi).last().map(String::as_str)), ("casa", Some("filtro-pagina casa casa.luci")));
    }

    /// Ridisegno F3, Task 4b (da `casa_filtrata_senza_connessione_dice_lo_stato`,
    /// `casa_filtrata_senza_luci_accese_ha_lo_stato_vuoto`; spec §5.6): senza la pagina piena lo
    /// stato al posto dell'impianto. Vuoto con «Collega» (Invio lo preme), primo avvio senza
    /// pulsanti, fuori servizio con «Riprova».
    #[test]
    fn stati_della_pagina_casa() {
        use crate::{StatoPaginaUi, TipoStatoPaginaUi};
        use slint::platform::Key;
        let (p, eventi) = pannello_casa();
        let stato = |tipo, frase: &str, azione: (&str, &str)| StatoPaginaUi {
            tipo,
            frase: frase.into(),
            sotto: "Sotto".into(),
            azione_id: azione.0.into(),
            azione_testo: azione.1.into(),
            ..Default::default()
        };
        p.set_comandi_stato(stato(TipoStatoPaginaUi::Vuoto, "Collega la casa", ("casa.collega", "Collega")));
        slint::platform::update_timers_and_animations();
        assert!(ElementHandle::find_by_element_type_name(&p, "ImpiantoComandi").next().is_none(), "nessun impianto");
        assert!(titolo(&p, "Collega la casa"));
        assert_eq!(elemento(&p, "Collega").accessible_role(), Some(AccessibleRole::Button));
        tasto(&p, Key::Return);
        assert_eq!(etichetta_col_fuoco(&p), "Collega");
        assert_eq!(eventi_di(&eventi), ["azione-pagina casa casa.collega"]);
        // Primo avvio: la frase, nessun pulsante nella pagina.
        p.set_comandi_stato(stato(TipoStatoPaginaUi::PrimoAvvio, "Mi collego alla casa", ("", "")));
        slint::platform::update_timers_and_animations();
        assert!(titolo(&p, "Mi collego alla casa"));
        let pulsanti = i_slint_backend_testing::ElementQuery::from_root(&p)
            .match_descendants()
            .match_predicate(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .find_all()
            .into_iter()
            .filter(|e| e.absolute_position().y >= 44.0 && e.absolute_position().y < 44.0 + 224.0)
            .count();
        assert_eq!(pulsanti, 0, "nessun pulsante nella pagina");
        tasto(&p, Key::Return);
        assert_eq!(eventi_di(&eventi).len(), 1);
        // Fuori servizio con «Riprova».
        p.set_comandi_stato(stato(TipoStatoPaginaUi::FuoriServizio, "Casa non raggiungibile", ("casa.riprova", "Riprova")));
        slint::platform::update_timers_and_animations();
        assert!(titolo(&p, "Casa non raggiungibile"));
        tasto(&p, Key::Return);
        assert_eq!(eventi_di(&eventi).last().map(String::as_str), Some("azione-pagina casa casa.riprova"));
        // Di nuovo piena: l'impianto torna.
        p.set_comandi_stato(StatoPaginaUi { tipo: TipoStatoPaginaUi::Pieno, ..Default::default() });
        slint::platform::update_timers_and_animations();
        assert!(ElementHandle::find_by_element_type_name(&p, "ImpiantoComandi").next().is_some());
        // «Luci accese» senza luci (da `casa_filtrata_senza_luci_accese_ha_lo_stato_vuoto`): nessuna
        // card, la nota lo dice e il fuoco sta sui filtri.
        let nota = "Nessuna luce accesa: le luci spente non compaiono in questo filtro.";
        p.set_comandi_card(ModelRc::new(VecModel::from(Vec::<crate::CardUi>::new())));
        p.set_comandi_scene(ModelRc::new(VecModel::from(Vec::<crate::CardUi>::new())));
        p.set_comandi_nota(nota.into());
        slint::platform::update_timers_and_animations();
        assert!(titolo(&p, nota));
        tasto(&p, slint::platform::Key::DownArrow);
        assert!(!etichetta_col_fuoco(&p).is_empty() && filtro_tab(&p, &etichetta_col_fuoco(&p)).accessible_role() == Some(AccessibleRole::Tab), "il fuoco sui filtri");
    }

    /// Task 14g: «‹ Indietro» non c'è in nessuna vista (si torna alla Panoramica dal dock, con
    /// Backspace o Alt+←).
    #[test]
    fn nessun_indietro_nelle_viste() {
        let (p, _) = pannello_casa();
        for vista in ["casa", "agenti", "pc", "collegamenti", "panoramica"] {
            p.set_vista(vista.into());
            assert!(ElementHandle::find_by_accessible_label(&p, "Indietro").next().is_none(), "«Indietro» in {vista}");
        }
    }

    /// Fa passare `ms` millisecondi di tempo finto (timer e animazioni del backend di prova).
    fn avanza(ms: u64) {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    }

    /// Il timer da 16 ms fa partire l'arrivo, poi i 280 ms dell'animazione: in due passi, perché
    /// l'animazione parte dall'istante in cui scatta il timer.
    fn fine_scorrimento() {
        avanza(20);
        avanza(300);
    }

    /// Giro grafico, Task 5 (G A6, UX A8): la riga alta è ferma. La data in mono maiuscolo e il
    /// meteo con la nuvola stanno nello stesso posto in ogni vista, non solo nella Panoramica;
    /// nelle app resta vuota la sola parte che non c'è (niente «Indietro»).
    #[test]
    fn riga_alta_data_e_meteo_in_ogni_vista() {
        let (p, _) = pannello_casa();
        p.set_riga_sinistra("SAB 5 DIC".into());
        p.set_riga_meteo("9°".into());
        p.set_riga_sinistra_nome("sabato 5 dicembre, 9 gradi, nuvoloso".into());
        let nome = "sabato 5 dicembre, 9 gradi, nuvoloso";
        let posizioni = |p: &Pannello, vista: &str| {
            let data = ElementHandle::find_by_accessible_label(p, nome)
                .find(|e| e.accessible_role() == Some(AccessibleRole::Text))
                .unwrap_or_else(|| panic!("{vista}: nessuna data nella riga alta"));
            let nuvola = ElementHandle::find_by_element_id(p, "RigaAlta::nuvola").next().unwrap_or_else(|| panic!("{vista}: nessuna nuvola del meteo"));
            let meteo = ElementHandle::find_by_element_id(p, "RigaAlta::meteo-el").next().unwrap_or_else(|| panic!("{vista}: nessun meteo"));
            let (d, n, m) = (rettangolo(&data), rettangolo(&nuvola), rettangolo(&meteo));
            assert!(d.1 >= 0.0 && d.3 <= 44.0 && n.1 >= 0.0 && n.3 <= 44.0, "{vista}: dentro la riga alta (44)");
            assert!(d.2 <= n.0 && n.2 <= m.0 && m.2 > m.0, "{vista}: data, nuvola e gradi in fila: {d:?} {n:?} {m:?}");
            (d, n, m)
        };
        p.set_vista("panoramica".into());
        fine_scorrimento();
        let panoramica = posizioni(&p, "panoramica");
        for vista in ["agenti", "casa", "pc", "collegamenti", "hiris", "coda", "panoramica"] {
            p.set_vista(vista.into());
            fine_scorrimento();
            assert_eq!(posizioni(&p, vista), panoramica, "{vista}: la riga alta non si muove");
        }
        assert!(ElementHandle::find_by_accessible_label(&p, "Indietro").next().is_none());
        // Senza meteo la nuvola non c'è e la data resta dov'è.
        p.set_riga_meteo("".into());
        assert!(ElementHandle::find_by_element_id(&p, "RigaAlta::nuvola").next().is_none(), "senza gradi niente nuvola");
        assert!(titolo(&p, nome));
    }

    /// Giro grafico, Task 5 (G A7, B3): gli occhi della riga alta prendono il colore del tono più
    /// alto, come la pillola; a riposo restano bianchi. Il colore segue il tono (nessuna
    /// animazione); si controlla anche nel disegno vero.
    #[test]
    fn occhi_riga_alta_col_tono() {
        use crate::TonoModuloUi as T;
        super::piattaforma_che_disegna();
        let (p, _) = pannello_casa();
        p.set_vista("panoramica".into());
        avanza(500);
        slint::platform::update_timers_and_animations();
        avanza(300);
        slint::platform::update_timers_and_animations();
        let (lavora, chiede, guarda, bianco) = (rgb_del_token("occhio-lavora"), rgb_del_token("occhio-chiede"), rgb_del_token("occhio-guarda"), rgb_del_token("occhio"));
        // Gli occhi al centro della riga alta: 24 × 10 attorno a (410, 22).
        let occhi = (398.0, 14.0, 422.0, 30.0);
        let colori = |p: &Pannello| {
            let foto = p.window().take_snapshot().expect("il disegno del pannello");
            let scala = foto.width() as f32 / p.window().size().to_logical(p.window().scale_factor()).width;
            [lavora, chiede, guarda, bianco].map(|c| ha_il_colore(&foto, scala, occhi, c))
        };
        let da_colore = |c: (u8, u8, u8)| slint::Color::from_rgb_u8(c.0, c.1, c.2);
        // 3 agenti al lavoro: il tono più alto è «al lavoro» (arancio).
        p.set_tono_isola(T::Attivo);
        assert_eq!(p.get_occhi_tono(), T::Attivo);
        assert_eq!(p.get_occhi_colore(), da_colore(lavora), "al lavoro");
        assert_eq!(colori(&p), [true, false, false, false], "disegnati arancio");
        // Un'attesa: «ti aspetta» (ambra).
        p.set_tono_isola(T::Aspetta);
        assert_eq!(p.get_occhi_colore(), da_colore(chiede), "ti aspetta");
        assert_eq!(colori(&p), [false, true, false, false], "disegnati ambra");
        p.set_tono_isola(T::Guarda);
        assert_eq!(p.get_occhi_colore(), da_colore(guarda), "guarda presto");
        // A riposo: bianchi.
        for riposo in [T::Calmo, T::Vuoto, T::Fermo] {
            p.set_tono_isola(riposo);
            assert_eq!(p.get_occhi_colore(), da_colore(bianco), "{riposo:?}: bianchi");
        }
        assert_eq!(colori(&p), [false, false, false, true], "disegnati bianchi");
    }

    /// Giro grafico, Task 5 (UX A3, tavola 11A): con «Non disturbare» acceso la riga alta mostra
    /// la capsula «Non disturbare ×», in ogni vista; un clic, Narrator o Invio la spengono (la
    /// scelta è quella del menu «⋯»: Rust la ritraduce). Se lo ha acceso Windows (o lo schermo
    /// intero) non c'è la croce e non si preme.
    #[test]
    fn capsula_non_disturbare_nella_riga_alta() {
        use slint::platform::Key;
        let (p, scelte, _) = pannello_con_menu(false, &[]);
        let nome = "Non disturbare attivo, spegni";
        assert!(ElementHandle::find_by_accessible_label(&p, nome).next().is_none(), "spento: nessuna capsula");
        p.set_non_disturbare(true);
        p.set_non_disturbare_spegnibile(true);
        for vista in ["panoramica", "agenti", "casa", "pc", "coda"] {
            p.set_vista(vista.into());
            fine_scorrimento();
            let capsula = elemento(&p, nome);
            assert_eq!(capsula.accessible_role(), Some(AccessibleRole::Button), "{vista}");
            let r = rettangolo(&capsula);
            assert!(r.1 >= 0.0 && r.3 <= 44.0, "{vista}: nella riga alta {r:?}");
            assert_eq!(capsula.size().height, 28.0, "{vista}");
        }
        // Narrator.
        elemento(&p, nome).invoke_accessible_default_action();
        assert_eq!(*scelte.borrow(), ["non_disturbare"], "Narrator la spegne");
        // Il clic nel mezzo, e dal bordo del bersaglio (alto 32, oltre i 28 che si vedono).
        let (x, y) = centro(&elemento(&p, nome));
        clic_deciso(&p, x, y);
        assert_eq!(scelte.borrow().len(), 2, "il clic la spegne");
        let r = rettangolo(&elemento(&p, nome));
        clic_deciso(&p, x, r.3 + 1.5);
        assert_eq!(scelte.borrow().len(), 3, "il bersaglio è alto 32");
        // Invio: con Tab il fuoco ci arriva da ogni vista.
        scelte.borrow_mut().clear();
        for vista in ["panoramica", "agenti"] {
            p.set_vista(vista.into());
            fine_scorrimento();
            let mut giri = 0;
            while etichetta_col_fuoco(&p) != nome {
                tasto(&p, Key::Tab);
                giri += 1;
                assert!(giri < 16, "{vista}: Tab non arriva alla capsula");
            }
            tasto(&p, Key::Return);
            assert_eq!(scelte.borrow().len(), 1, "{vista}: Invio la spegne");
            scelte.borrow_mut().clear();
        }
        // Con il contatore accanto (Panoramica; il più largo: «12 ti aspettano ›» con il suo segno)
        // la capsula si fa compatta: nessuno dei due arriva agli occhi (398 a 422).
        p.set_vista("panoramica".into());
        fine_scorrimento();
        crate::pannello::scrivi_in_attesa(&p, [12, 12, 0, 0]);
        let (capsula, attesa) = (rettangolo(&elemento(&p, nome)), rettangolo(&elemento(&p, "In attesa: 12 ti aspettano")));
        assert!(capsula.2 <= attesa.0, "la capsula prima del contatore: {capsula:?} {attesa:?}");
        assert!(attesa.2 <= 398.0 - 4.0, "il contatore non tocca gli occhi: {attesa:?}");
        crate::pannello::scrivi_in_attesa(&p, [0; 4]);
        let larga = elemento(&p, nome).size().width;
        assert!(larga > 100.0, "senza «in attesa» la capsula ha le parole: {larga}");
        // Acceso da Windows: solo il segno, senza croce, senza pulsante.
        p.set_non_disturbare_spegnibile(false);
        assert!(ElementHandle::find_by_accessible_label(&p, nome).next().is_none(), "niente pulsante");
        assert!(titolo(&p, "Non disturbare attivo"), "resta il segno");
        // Spento: sparisce.
        p.set_non_disturbare(false);
        assert!(!titolo(&p, "Non disturbare attivo"));
    }

    /// Giro grafico, Task 5 (FE M7, Review Focus 2): il pannello si apre in 420 ms con la curva
    /// «molla» (supera appena il traguardo) e il fuoco iniziale arriva su «Nega» solo a discesa
    /// finita: `Fuochi.pronti` scatta a 420 + 20 ms, non più a 220.
    #[test]
    fn apertura_420_fuoco_su_nega() {
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.set_moduli(ModelRc::from(quattro_moduli()));
        crate::pannello::scrivi_ora(&p, "09:45");
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.set_attese(ModelRc::new(VecModel::from(vec![permesso_corto()])));
        slint::platform::update_timers_and_animations();
        // Chiuso, poi riaperto da capo (il pannello di prova nasce già aperto, senza discesa).
        p.set_aperto(false);
        avanza(400);
        slint::platform::update_timers_and_animations();
        let corpo = || ElementHandle::find_by_element_id(&p, "Pannello::corpo").next().expect("il corpo").size().height;
        // (L'animazione parte dal primo calcolo dopo il cambio: il disegno vero lo fa a ogni fotogramma.)
        let _ = corpo();
        p.global::<crate::Fuochi>().set_pronti(false);
        p.set_aperto(true);
        slint::platform::update_timers_and_animations();
        let _ = corpo();
        assert!(corpo() < 100.0, "parte dalla riga degli occhi: {}", corpo());
        avanza(250);
        slint::platform::update_timers_and_animations();
        assert!(corpo() != 340.0, "a 250 ms la discesa (420 ms, con la molla) non è finita: {}", corpo());
        assert!(!p.global::<crate::Fuochi>().get_pronti() && etichetta_col_fuoco(&p) != "Nega", "a 250 ms niente fuoco");
        avanza(180);
        slint::platform::update_timers_and_animations();
        assert!(!p.global::<crate::Fuochi>().get_pronti(), "a 430 ms ancora il margine di 20 ms");
        avanza(20);
        slint::platform::update_timers_and_animations();
        assert!(p.global::<crate::Fuochi>().get_pronti(), "a 450 ms i fuochi sono pronti");
        assert_eq!(corpo(), 340.0, "a discesa finita il corpo è intero");
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "il fuoco iniziale su «Nega»");
    }

    /// Review Task 5, I1: la chiusura sulla perdita del fuoco si arma dopo la discesa, non a metà:
    /// `ARMA_DOPO` sta fra `Moto.apri` più il margine del fuoco e `Moto.apri` + 200 ms.
    #[test]
    fn chiusura_armata_dopo_la_discesa() {
        piattaforma_di_prova();
        let p = pannello();
        let apri = p.global::<crate::Moto>().get_apri() as u64;
        let arma = crate::pannello::ARMA_DOPO.as_millis() as u64;
        assert_eq!(apri, 420, "la discesa");
        assert!(arma >= apri + 20 && arma <= apri + 200, "ARMA_DOPO {arma} ms contro l'apertura di {apri} ms");
    }

    /// Giro grafico, Task 5: col movimento ridotto l'apertura è istantanea (solo una dissolvenza da
    /// 120 ms) e il fuoco arriva come prima, a 220 ms.
    #[test]
    fn apertura_ridotta_istantanea() {
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.set_moduli(ModelRc::from(quattro_moduli()));
        crate::pannello::scrivi_ora(&p, "09:45");
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.set_attese(ModelRc::new(VecModel::from(vec![permesso_corto()])));
        p.global::<crate::Movimento>().set_ridotto(true);
        slint::platform::update_timers_and_animations();
        p.set_aperto(false);
        avanza(400);
        slint::platform::update_timers_and_animations();
        p.global::<crate::Fuochi>().set_pronti(false);
        p.set_aperto(true);
        slint::platform::update_timers_and_animations();
        let corpo = ElementHandle::find_by_element_id(&p, "Pannello::corpo").next().expect("il corpo");
        assert_eq!(corpo.size().height, 340.0, "nessuna discesa: il corpo è subito intero");
        avanza(200);
        slint::platform::update_timers_and_animations();
        assert!(!p.global::<crate::Fuochi>().get_pronti(), "a 200 ms non ancora");
        avanza(30);
        slint::platform::update_timers_and_animations();
        assert!(p.global::<crate::Fuochi>().get_pronti(), "a 230 ms sì, come prima");
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
    }

    /// Giro grafico, Task 5 (G A20, UX A24): tutte le voci del menu «⋯» hanno il testo sulla stessa
    /// colonna; la spunta di «Non disturbare» ha il suo posto a sinistra e non fa rientrare la voce.
    #[test]
    fn menu_colonna_spunta_comune() {
        for acceso in [false, true] {
            let (p, _, _) = pannello_con_menu_nd(false, &due_schermi_di_prova(), acceso);
            apri_menu(&p);
            let x: Vec<f32> = ElementHandle::find_by_element_id(&p, "RigaMenu::testo-riga").map(|e| e.absolute_position().x).collect();
            assert!(x.len() >= 5, "le voci del menu: {x:?}");
            assert!(x.windows(2).all(|w| (w[0] - w[1]).abs() < 0.5), "il testo di tutte le voci sulla stessa x (spunta {acceso}): {x:?}");
        }
    }

    /// Giro grafico, Task 5 (FE M7): il menu cresce da scala 0,6 a 1 in 220 ms, dal suo angolo in
    /// alto a destra; col movimento ridotto compare già grande. Fermo, niente si muove.
    #[test]
    fn menu_cresce_da_0_6_in_220_ms() {
        let x_di = |p: &Pannello| riga_menu(p, "Esci").expect("Esci").absolute_position().x;
        let (p, _, _) = pannello_con_menu(false, &[]);
        elemento(&p, "Altre opzioni").invoke_accessible_default_action();
        let piccolo = x_di(&p);
        // Il timer da 16 ms scatta, poi l'animazione parte dal primo calcolo (il disegno lo fa a
        // ogni fotogramma).
        for _ in 0..3 {
            avanza(20);
            slint::platform::update_timers_and_animations();
        }
        let _ = x_di(&p);
        avanza(110);
        slint::platform::update_timers_and_animations();
        let a_meta = x_di(&p);
        crescita_del_menu();
        let grande = x_di(&p);
        assert!(piccolo > a_meta + 1.0 && a_meta > grande + 1.0, "la riga scivola a sinistra mentre cresce: {piccolo} {a_meta} {grande}");
        // Il menu è largo 200 e la riga parte a 6 dal bordo sinistro: a scala 0,6 dall'angolo in alto
        // a destra la riga sta 0,4 × 194 px più a destra.
        assert!((piccolo - grande - 0.4 * 194.0).abs() < 2.0, "a scala 0,6: {piccolo} contro {grande}");
        avanza(500);
        slint::platform::update_timers_and_animations();
        assert_eq!(x_di(&p), grande, "fermo, fermo");
        // Movimento ridotto: già grande, subito.
        let (p, _, _) = pannello_con_menu(false, &[]);
        p.global::<crate::Movimento>().set_ridotto(true);
        elemento(&p, "Altre opzioni").invoke_accessible_default_action();
        assert_eq!(x_di(&p), grande);
    }

    /// Giro grafico, Task 5 (FE A6, tavola 12A): sulla carta la parola della capsula è Inter 700 12
    /// (non più 11) e senza occhietti: «AGENTI» e «Al lavoro» stanno insieme nei 154 px.
    #[test]
    fn capsula_sopra_il_minimo() {
        use crate::moduli::misura::{larghezza, Stile, MARGINI_CAPSULA, SPAZIO_PIENO};
        let al_lavoro = crate::ModuloUi {
            tono: crate::TonoModuloUi::Attivo,
            parola: "Al lavoro".into(),
            nome_breve: "Agenti".into(),
            ..modulo("agenti", "Agenti", "2 al lavoro", Some("Apri il terminale"))
        };
        let p = pannello_panoramica(ModelRc::new(VecModel::from(vec![al_lavoro])));
        fine_arrivo();
        let posto = &posti(&p)[0];
        let capsula = ElementHandle::find_by_element_type_name(&p, "Capsula")
            .find(|c| c.size().width > 0.0 && c.absolute_position().x >= posto.absolute_position().x)
            .expect("la capsula della carta");
        // 12 px e nessun occhietto: parola + 8 + 8 (a 11 px sarebbe larga 4 px di meno).
        let attesa = larghezza("Al lavoro", Stile::Capsula) + MARGINI_CAPSULA;
        assert!((capsula.size().width - attesa).abs() <= 1.5, "capsula larga {} invece di {attesa}", capsula.size().width);
        assert!(
            ElementHandle::find_by_element_type_name(&p, "Occhietti").all(|o| {
                let (c, q) = (rettangolo(&capsula), rettangolo(&o));
                !(q.0 >= c.0 && q.2 <= c.2 && q.1 >= c.1 && q.3 <= c.3)
            }),
            "niente occhietti nella capsula della carta"
        );
        // «AGENTI» sta intero accanto alla capsula, nei 154 px (spazio pieno della carta).
        let nome = ElementHandle::find_by_element_id(&p, "CartaVista::nome").next().expect("il nome sulla carta");
        let intero = larghezza("AGENTI", Stile::Etichetta);
        assert!(nome.size().width >= intero - 1.0, "«AGENTI» non è accorciato: {} su {intero}", nome.size().width);
        let r = (rettangolo(&nome), rettangolo(&capsula));
        assert!(r.0 .0 + intero <= r.1 .0, "il nome finisce prima della capsula: {r:?}");
        assert!(r.1 .2 <= posto.absolute_position().x + 182.0 - 14.0 + 0.5, "dentro il margine della carta");
        assert!(SPAZIO_PIENO >= 22.0 + intero + 6.0 + capsula.size().width, "tutto nei 154 px");
    }

    /// M2 Task 3: il contenuto scorre dal lato della scheda scelta (280 ms) e la riga alta e il
    /// dock restano fermi. Il ritorno alla Panoramica (dal dock, Backspace, Alt+←) va verso l'indice 0.
    #[test]
    fn scorrimento_dal_lato_della_scheda() {
        let (p, _) = pannello_casa();
        p.set_vista("panoramica".into());
        avanza(400);
        assert_eq!(p.get_scarto_contenuto(), 0.0);
        p.set_vista("pc".into());
        avanza(0);
        assert_eq!(p.get_scarto_contenuto(), 26.0, "da destra, subito");
        fine_scorrimento();
        assert_eq!(p.get_scarto_contenuto(), 0.0, "arrivato");
        p.set_vista("panoramica".into());
        avanza(0);
        assert_eq!(p.get_scarto_contenuto(), -26.0, "verso la Panoramica: da sinistra");
        fine_scorrimento();
        assert_eq!(p.get_scarto_contenuto(), 0.0);
        // Fra due app: casa (1) → pc (2) da destra; pc → casa da sinistra.
        p.set_vista("casa".into());
        fine_scorrimento();
        p.set_vista("pc".into());
        avanza(0);
        assert_eq!(p.get_scarto_contenuto(), 26.0);
        fine_scorrimento();
        p.set_vista("casa".into());
        avanza(0);
        assert_eq!(p.get_scarto_contenuto(), -26.0);
        fine_scorrimento();
        // Backspace dalla vista: verso la Panoramica.
        tasto(&p, slint::platform::Key::Backspace);
        avanza(0);
        assert_eq!(p.get_vista(), "panoramica");
        assert_eq!(p.get_scarto_contenuto(), -26.0);
        fine_scorrimento();
        assert_eq!(p.get_scarto_contenuto(), 0.0);
    }

    /// M2 Task 3: con «Effetti di animazione» spento nessuno scarto, solo la dissolvenza.
    #[test]
    fn scorrimento_spento_col_movimento_ridotto() {
        let (p, _) = pannello_casa();
        p.global::<crate::Movimento>().set_ridotto(true);
        p.set_vista("pc".into());
        avanza(0);
        assert_eq!(p.get_scarto_contenuto(), 0.0);
        fine_scorrimento();
        assert_eq!(p.get_scarto_contenuto(), 0.0);
    }

    /// Invio sulla card col fuoco nel filtro «Luci accese»: la luce spenta esce (il ponte riscrive
    /// il modello, con `set_vec`) e il fuoco passa alla card che prende il suo posto, o alla
    /// precedente se era l'ultima; mai perso (da `casa_filtrata_da_tastiera_senza_perdere_il_fuoco`).
    #[test]
    fn comandi_luce_spenta_esce_senza_perdere_il_fuoco() {
        use crate::TipoCardUi::Interruttore;
        use slint::platform::Key;
        let accese = |ids: &[&str]| -> Vec<crate::CardUi> {
            ids.iter()
                .map(|id| crate::CardUi { acceso: true, stato: "Accesa".into(), narratore: format!("Nome {id}, Accesa").into(), ..super::card_casa(id, &format!("Nome {id}"), Interruttore) })
                .collect()
        };
        let (p, eventi) = super::pannello_comandi("casa", filtri_di_prova(), accese(&["light.a", "light.b", "light.c"]), vec![]);
        let modello = std::rc::Rc::new(VecModel::from(accese(&["light.a", "light.b", "light.c"])));
        p.set_comandi_card(modello.clone().into());
        let (e1, m1) = (eventi.clone(), modello.clone());
        p.on_tocca_card(move |m, id| {
            e1.borrow_mut().push(format!("tocca-card {m} {id}"));
            let resto: Vec<_> = m1.iter().filter(|c| c.id != id).collect();
            m1.set_vec(resto);
        });
        tasto(&p, Key::Return);
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Nome light.b, Accesa", "spenta la prima, il fuoco è sulla card al suo posto");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Nome light.c, Accesa");
        tasto(&p, Key::Return);
        slint::platform::update_timers_and_animations();
        assert_eq!(eventi_di(&eventi), ["tocca-card casa light.a", "tocca-card casa light.c"]);
        assert_eq!(etichetta_col_fuoco(&p), "Nome light.b, Accesa", "spenta l'ultima, il fuoco va alla più vicina");
    }

    /// Gli elementi accessibili con ruolo di pulsante e senza nome.
    fn pulsanti_senza_nome(p: &Pannello) -> usize {
        i_slint_backend_testing::ElementQuery::from_root(p)
            .match_descendants()
            .find_all()
            .iter()
            .filter(|e| e.accessible_role() == Some(AccessibleRole::Button) && e.accessible_label().is_none_or(|l| l.is_empty()))
            .count()
    }

    fn con_modificatori_pannello(p: &Pannello, modificatori: &[slint::platform::Key], t: slint::platform::Key) {
        use slint::platform::WindowEvent;
        for m in modificatori {
            p.window().dispatch_event(WindowEvent::KeyPressed { text: (*m).into() });
        }
        tasto(p, t);
        for m in modificatori.iter().rev() {
            p.window().dispatch_event(WindowEvent::KeyReleased { text: (*m).into() });
        }
    }

    #[test]
    fn invio_non_consente_anche_col_fuoco_sul_pulsante() {
        // Il pulsante «Consenti» ha il fuoco vero (e sa premersi con Invio da solo), ma `tasti`
        // intercetta prima: Invio da solo non concede, Ctrl+Invio sì (UX3/FE15).
        // Ridisegno F1, Task 7: sul permesso aperto nella Coda.
        use slint::platform::Key;
        let (p, azioni) = coda_sul_consenso();
        tasto(&p, Key::Return);
        assert!(azioni.borrow().is_empty(), "Invio da solo ha consentito: {:?}", azioni.borrow());
        // Ctrl+Invio sì.
        use slint::platform::WindowEvent;
        p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
        tasto(&p, Key::Return);
        p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        assert_eq!(*azioni.borrow(), ["consenti"]);
    }

    /// Un pannello sulla Coda col permesso «Permesso» (Nega / Consenti, testo corto) aperto e il
    /// fuoco vero su «Consenti» (→ «Nega», → «Apri», Invio apre, → «Consenti»); restituisce le
    /// azioni arrivate.
    fn coda_sul_consenso() -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        use slint::platform::Key;
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![voce_coda(
            "v",
            "Permesso",
            LivelloUi::Bloccante,
            "Ti aspetta · prova",
            true,
        )])));
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Apri", "nella riga il consenso è «Apri»");
        tasto(&p, Key::Return);
        lascia_girare(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "aperto, il fuoco è su «Nega»");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti", "il fuoco vero è su «Consenti»");
        assert!(azioni.borrow().is_empty());
        (p, azioni)
    }

    /// Il ruolo del primo elemento con un nome, dall'elemento col fuoco in su (vedi
    /// `etichetta_col_fuoco`): distingue la riga dal permesso aperto, che hanno lo stesso nome.
    fn ruolo_col_fuoco(p: &Pannello) -> i_slint_core::items::AccessibleRole {
        use i_slint_core::accessibility::AccessibleStringProperty;
        use i_slint_core::item_tree::ParentItemTraversalMode;
        let mut corrente = i_slint_core::window::WindowInner::from_pub(p.window()).focus_item.borrow().upgrade();
        while let Some(item) = corrente {
            if item.accessible_string_property(AccessibleStringProperty::Label).is_some_and(|e| !e.is_empty()) {
                return item.accessible_role();
            }
            corrente = item.parent_item(ParentItemTraversalMode::StopAtPopups);
        }
        i_slint_core::items::AccessibleRole::None
    }

    /// Dopo l'apertura di un permesso: lascia girare i `changed` del permesso (dice al pannello se
    /// il fondo del testo si è visto).
    fn lascia_girare(p: &Pannello) {
        let _ = ElementHandle::find_by_element_id(p, "Permesso::riquadro").count();
        slint::platform::update_timers_and_animations();
        let _ = ElementHandle::find_by_element_id(p, "Permesso::riquadro").count();
        slint::platform::update_timers_and_animations();
    }

    /// `tasto` con i modificatori premuti prima e rilasciati dopo.
    fn con_modificatori(p: &Pannello, modificatori: &[slint::platform::Key], t: slint::platform::Key) {
        use slint::platform::WindowEvent;
        for m in modificatori {
            p.window().dispatch_event(WindowEvent::KeyPressed { text: (*m).into() });
        }
        tasto(p, t);
        for m in modificatori.iter().rev() {
            p.window().dispatch_event(WindowEvent::KeyReleased { text: (*m).into() });
        }
    }

    #[test]
    fn coda_consenti_solo_con_ctrl_invio_esatto() {
        // Giro di correzioni 1, rilievo 1 (bloccante): col fuoco vero su «Consenti» nessuna
        // combinazione diversa da Ctrl+Invio deve concedere (UX3/FE15). Ridisegno F1, Task 7: la
        // regola rinasce sulla riga della Coda (la voce espansa non c'è più).
        // Ctrl+Alt+Invio: su Windows Slint legge Ctrl+Alt come AltGr e, se non nasce un carattere
        // alfanumerico, toglie tutti e due; nel backend di prova arriva quindi come Invio semplice.
        // Il caso resta (un AltGr non deve concedere), ma NON esercita il `!evento.modifiers.alt`
        // della clausola Ctrl+Invio in pannello.slint: quel ramo è coperto solo dalla prova dal
        // vivo con winit (giro di correzioni 1: Ctrl+Alt+Invio non ha concesso). Alt+Invio prova
        // l'altro ramo, quello che prende e ignora Invio con un modificatore.
        use slint::platform::Key;
        let casi: [(&str, &[Key], Key); 9] = [
            ("Invio", &[], Key::Return),
            ("Spazio", &[], Key::Space),
            ("Alt+Invio", &[Key::Alt], Key::Return),
            ("Ctrl+Spazio", &[Key::Control], Key::Space),
            ("Maiusc+Invio", &[Key::Shift], Key::Return),
            ("Alt+Spazio", &[Key::Alt], Key::Space),
            ("Ctrl+Alt+Invio (qui arriva come Invio semplice)", &[Key::Control, Key::Alt], Key::Return),
            ("AltGr+Invio", &[Key::AltGr], Key::Return),
            ("Maiusc+Ctrl+Invio", &[Key::Shift, Key::Control], Key::Return),
        ];
        for (nome, modificatori, t) in casi {
            let (p, azioni) = coda_sul_consenso();
            con_modificatori(&p, modificatori, t);
            assert!(azioni.borrow().is_empty(), "{nome} ha concesso: {:?}", azioni.borrow());
        }
        let (p, azioni) = coda_sul_consenso();
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(*azioni.borrow(), ["consenti"], "Ctrl+Invio concede");
    }

    #[test]
    fn invio_da_solo_non_consente() {
        // La voce vera di un permesso nella Coda: → entra su «Nega» (Invio = nega), il consenso solo
        // con Ctrl+Invio.
        use slint::platform::Key;
        let e = claude_hook::evento::EventoHook {
            sessione: "a".into(),
            tipo: claude_hook::evento::TipoEvento::PermissionRequest,
            cartella: "progetto".into(),
            strumento: Some("PowerShell".into()),
            notifica: None,
            errore: None,
            riassunto: Some("ls".into()),
        };
        let voce = crate::claude::voce_permesso(1, &e, "", std::time::Instant::now(), 0);
        let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![VoceAttesaUi {
            id: voce.id.as_str().into(),
            livello: LivelloUi::Bloccante,
            titolo: voce.titolo.as_str().into(),
            sotto: "Ti aspetta · Agenti".into(),
            modulo: "Agenti".into(),
            dettaglio: voce.dettaglio.as_str().into(),
            icona: Default::default(),
            pulsanti: crate::pillola::pulsanti_ui(&voce.pulsanti),
            permesso: Default::default(),
        }])));
        // Invio sulla riga apre il permesso col testo intero, il fuoco su «Nega»: non risponde.
        tasto(&p, Key::Return);
        lascia_girare(&p);
        assert!(azioni.borrow().is_empty(), "Invio sulla riga ha risposto: {:?}", azioni.borrow());
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        tasto(&p, Key::Return);
        assert_eq!(*azioni.borrow(), ["nega"], "Invio da solo nega, non consente");
        azioni.borrow_mut().clear();
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti", "testo corto: «Consenti» c'è");
        tasto(&p, Key::Return);
        assert!(azioni.borrow().is_empty(), "Invio su «Consenti» non concede: {:?}", azioni.borrow());
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(*azioni.borrow(), ["consenti"], "Ctrl+Invio concede");
    }

    #[test]
    fn pillola_mostra_piu_due() {
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        p.set_aspetto(AspettoPillolaUi::Allargata);
        p.set_messaggio("Claude chiede: Comando ls".into());
        assert_eq!(p.get_larghezza_altri(), 0.0);
        assert!(elemento(&p, "Claude chiede: Comando ls").accessible_role().is_some());
        p.set_altri(" +2".into());
        assert!(p.get_larghezza_altri() > 0.0, "« +2» ha il suo spazio");
        assert!(elemento(&p, "Claude chiede: Comando ls +2").accessible_role().is_some(), "Narrator lo legge");
        // Il testo tagliato non lo copre: un titolo lunghissimo si taglia, « +2» resta.
        p.set_messaggio("x".repeat(400).into());
        assert!(p.get_testo_tagliato());
        assert!(p.get_larghezza_altri() > 0.0);
    }

    #[test]
    fn la_pillola_non_concede_da_tastiera() {
        // Giro di correzioni 1, rilievo 2: anche con la finestra della pillola a fuoco, Invio o
        // Spazio non premono nulla (il permesso nella pillola si dà col clic o, col testo intero,
        // dal pannello). Che Tab non porti ai pulsanti lo prova `la_pillola_non_da_il_fuoco_ai_pulsanti`.
        use slint::platform::{Key, WindowEvent};
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        p.set_aspetto(AspettoPillolaUi::Allargata);
        p.set_messaggio("Posso?".into());
        p.set_pulsanti(ModelRc::new(VecModel::from(vec![
            PulsanteUi { id: "nega".into(), testo: "Nega".into(), delicato: false },
            PulsanteUi { id: "consenti".into(), testo: "Consenti".into(), delicato: true },
        ])));
        p.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        let azioni = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let a = azioni.clone();
        p.on_azione(move |_, id| a.borrow_mut().push(id.to_string()));
        for _ in 0..3 {
            for t in [Key::Tab, Key::Return, Key::Space] {
                p.window().dispatch_event(WindowEvent::KeyPressed { text: t.into() });
                p.window().dispatch_event(WindowEvent::KeyReleased { text: t.into() });
            }
        }
        assert!(azioni.borrow().is_empty(), "la tastiera ha premuto: {:?}", azioni.borrow());
    }

    #[test]
    fn la_pillola_non_da_il_fuoco_ai_pulsanti() {
        // Giro di correzioni 2, N1: Tab e Maiusc+Tab (ripetuti, nei due ordini dei pulsanti) non
        // portano il fuoco su un pulsante della pillola, quindi lì niente anello del fuoco. La
        // pillola non ha altro che possa prendere il fuoco: qualunque elemento col fuoco sarebbe
        // un suo pulsante.
        use slint::platform::{Key, WindowEvent};
        piattaforma_di_prova();
        for consenti_primo in [false, true] {
            let p = Pillola::new().expect("pillola");
            p.show().expect("pillola mostrata nel backend di prova");
            p.set_aspetto(AspettoPillolaUi::Allargata);
            let nega = PulsanteUi { id: "nega".into(), testo: "Nega".into(), delicato: false };
            let consenti = PulsanteUi { id: "consenti".into(), testo: "Consenti".into(), delicato: true };
            p.set_pulsanti(ModelRc::new(VecModel::from(if consenti_primo { vec![consenti, nega] } else { vec![nega, consenti] })));
            p.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
            for _ in 0..4 {
                for t in [Key::Tab, Key::Backtab] {
                    p.window().dispatch_event(WindowEvent::KeyPressed { text: t.into() });
                    p.window().dispatch_event(WindowEvent::KeyReleased { text: t.into() });
                    // Il fuoco (se c'è) sta sulla tastiera della pillola, mai su un pulsante né su
                    // qualcosa dentro un pulsante (da cui i tasti risalirebbero al pulsante).
                    let col_fuoco = i_slint_core::window::WindowInner::from_pub(p.window()).focus_item.borrow().upgrade();
                    let dove = col_fuoco
                        .as_ref()
                        .and_then(|f| f.element_type_names_and_ids(0))
                        .and_then(|v| v.first().map(|(_, id)| id.to_string()))
                        .unwrap_or_default();
                    assert!(
                        col_fuoco.is_none() || dove == "Pillola::tastiera",
                        "consenti_primo={consenti_primo}: dopo {t:?} il fuoco è su «{dove}»"
                    );
                }
            }
        }
    }

    // ─── Task 14f: collegamenti ─────────────────────────────────────────────

    fn collegamento(id: &str, nome: &str, url: &str) -> crate::CollegamentoUi {
        crate::CollegamentoUi {
            id: id.into(),
            nome: nome.into(),
            url: url.into(),
            corto: crate::collegamenti::indirizzo_corto(url).into(),
            iniziale: crate::collegamenti::iniziale(nome).into(),
            tono: crate::collegamenti::tono(nome),
        }
    }

    fn quattro_collegamenti() -> ModelRc<crate::CollegamentoUi> {
        ModelRc::new(VecModel::from(vec![
            collegamento("proxmox", "Proxmox", "https://esempio.lan:8006"),
            collegamento("nas", "NAS", "http://nas.esempio.lan/admin?x=1"),
            collegamento("router", "Router", "https://router.esempio.lan"),
            collegamento("stampante", "Stampante", "http://192.0.2.20"),
        ]))
    }

    /// I sei collegamenti di prova (ridisegno F3, Task 5), nell'ordine dell'utente: quattro nella
    /// prima riga della griglia (quattro colonne), due nella seconda.
    fn sei_collegamenti() -> Vec<casa_core::config::Collegamento> {
        let col = |id: &str, nome: &str, url: &str| casa_core::config::Collegamento {
            id: id.into(),
            nome: nome.into(),
            url: url.into(),
            ..Default::default()
        };
        vec![
            col("proxmox", "Proxmox", "https://esempio.lan:8006"),
            col("nas", "NAS", "http://nas.esempio.lan/admin?x=1"),
            col("router", "Router", "https://router.esempio.lan"),
            col("stampante", "Stampante", "http://192.0.2.20"),
            col("nvr", "Telecamere", "https://nvr.esempio.lan"),
            col("switch", "Switch", "http://switch.esempio.lan"),
        ]
    }

    /// Le card dei collegamenti come le scrive Rust (`pagina_collegamenti::card`).
    fn card_dei_collegamenti(c: &[casa_core::config::Collegamento]) -> Vec<crate::CardUi> {
        c.iter().map(crate::moduli::pagina_collegamenti::card).collect()
    }

    /// Un pannello sulla pagina Collegamenti dell'impianto Comandi, con questi collegamenti, la sua
    /// sintesi e il suo stato come li scrive Rust; restituisce gli eventi verso Rust («tocca-card
    /// collegamenti {id}», «azione-pagina collegamenti {azione}», «chiudi pannello»).
    fn pannello_collegamenti(c: &[casa_core::config::Collegamento]) -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        use crate::moduli::{collegamenti::riassunto, pagina_collegamenti};
        let (p, eventi) = super::pannello_comandi("collegamenti", vec![], card_dei_collegamenti(c), vec![]);
        p.set_comandi_sintesi(pagina_collegamenti::sintesi(c, &riassunto(c).r1, None));
        p.set_comandi_stato(pagina_collegamenti::stato(c.len()));
        (p, eventi)
    }

    /// Ridisegno F3, Task 5 (da `vista_collegamenti_card_accessibili`): la barra ha «Collegamenti»
    /// (ultima scheda); la pagina mostra le card (nome, indirizzo accorciato e «si apre nel browser»
    /// per Narrator) nell'ordine dato, quattro per riga su tutta la larghezza; un tocco manda il
    /// collegamento a Rust e «Modifica» è un'azione della testata.
    #[test]
    fn collegamenti_card_accessibili() {
        let (p, eventi) = pannello_collegamenti(&sei_collegamenti());
        let scheda = elemento(&p, "Collegamenti, scheda 5 di 5");
        assert_eq!(scheda.accessible_role(), Some(AccessibleRole::Tab));
        assert_eq!(scheda.accessible_item_selected(), Some(true), "la scheda della pagina aperta");
        let nome = |n: &str, corto: &str| format!("{n}, {corto}, si apre nel browser");
        let proxmox = elemento(&p, &nome("Proxmox", "esempio.lan:8006"));
        assert_eq!(proxmox.accessible_role(), Some(AccessibleRole::Button));
        assert_eq!(proxmox.accessible_enabled(), Some(true));
        assert!(ElementHandle::find_by_accessible_label(&p, &nome("NAS", "nas.esempio.lan/admin")).next().is_some(), "senza query");
        // Ordine: quattro nella prima riga (quattro colonne, nessun filtro), le altre due sotto.
        let x = |n: &str, corto: &str| elemento(&p, &nome(n, corto)).absolute_position();
        let (a, b, c, d, e) =
            (x("Proxmox", "esempio.lan:8006"), x("NAS", "nas.esempio.lan/admin"), x("Router", "router.esempio.lan"), x("Stampante", "192.0.2.20"), x("Telecamere", "nvr.esempio.lan"));
        assert!(a.x < b.x && b.x < c.x && c.x < d.x && a.y == d.y && e.y > a.y && e.x == a.x, "{a:?} {b:?} {c:?} {d:?} {e:?}");
        assert_eq!(a.x, 34.0, "senza filtri la griglia parte dal bordo del contenuto");
        assert_eq!(proxmox.size().width, (752.0 - 3.0 * 8.0) / 4.0, "quattro colonne su tutta la larghezza");
        assert!(ElementHandle::find_by_accessible_label(&p, "Filtri").next().is_none(), "nessun filtro");
        // L'iniziale nel cerchio è decorativa: Narrator legge solo il nome della card.
        assert!(ElementHandle::find_by_accessible_label(&p, "P").next().is_none(), "iniziale di Proxmox esposta");
        elemento(&p, &nome("NAS", "nas.esempio.lan/admin")).invoke_accessible_default_action();
        elemento(&p, "Modifica").invoke_accessible_default_action();
        assert_eq!(*eventi.borrow(), ["tocca-card collegamenti nas", "azione-pagina collegamenti collegamenti.modifica"]);
        // La scheda porta alla pagina: da un'altra vista, Narrator la apre.
        p.set_vista("panoramica".into());
        elemento(&p, "Collegamenti, scheda 5 di 5").invoke_accessible_default_action();
        assert_eq!(p.get_vista(), "collegamenti");
    }

    /// Ridisegno F3, Task 5 (da `vista_collegamenti_da_tastiera`): da tastiera le frecce vanno in
    /// griglia (quattro colonne, ai bordi si resta), Invio o Spazio apre il collegamento; ← dalla
    /// prima colonna non va da nessuna parte (nessun filtro); ↑ dalla prima riga porta a «Modifica»,
    /// Invio lì apre le Impostazioni, ↓ torna alle card; Tab porta alle schede e Maiusc+Tab torna
    /// alla card; Esc chiude il pannello (un solo livello), Backspace porta alla Panoramica.
    #[test]
    fn collegamenti_da_tastiera() {
        use slint::platform::Key;
        let (p, eventi) = pannello_collegamenti(&sei_collegamenti());
        let nome = |n: &str, corto: &str| format!("{n}, {corto}, si apre nel browser");
        // Il fuoco parte dalla prima card; ← non va da nessuna parte (nessun filtro).
        tasto(&p, Key::LeftArrow);
        assert_eq!(etichetta_col_fuoco(&p), nome("Proxmox", "esempio.lan:8006"));
        // ↓ porta alla quinta (sotto la prima), Invio apre.
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), nome("Telecamere", "nvr.esempio.lan"));
        tasto(&p, Key::Return);
        // → alla sesta; → dall'ultima resta lì; ↑ torna alla seconda card, Spazio apre.
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), nome("Switch", "switch.esempio.lan"));
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), nome("NAS", "nas.esempio.lan/admin"));
        tasto(&p, Key::Space);
        // ↑ dalla prima riga: «Modifica», Invio apre le Impostazioni; ↓ torna alle card, dalla
        // prima (come in Casa: l'azione della testata può sparire dopo il tocco).
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Modifica");
        tasto(&p, Key::Return);
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), nome("Proxmox", "esempio.lan:8006"));
        assert_eq!(
            *eventi.borrow(),
            ["tocca-card collegamenti nvr", "tocca-card collegamenti nas", "azione-pagina collegamenti collegamenti.modifica"]
        );
        // Tab: dalle card alle schede; Maiusc+Tab di nuovo alla card da cui si era usciti.
        tasto(&p, Key::Tab);
        assert!(etichetta_col_fuoco(&p).contains("scheda"), "Tab porta alle schede: {}", etichetta_col_fuoco(&p));
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), nome("Proxmox", "esempio.lan:8006"));
        // Revisione finale di F3, m1 (la regola della pagina PC): senza filtri il primo bersaglio
        // sono le card, e Maiusc+Tab da lì va a «Modifica»; Tab torna alle card.
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Modifica", "Maiusc+Tab dalle card all'azione della testata");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), nome("Proxmox", "esempio.lan:8006"), "Tab dalla testata alle card");
        // Esc: un solo livello, chiude il pannello; Backspace porta alla Panoramica.
        tasto(&p, Key::Escape);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("chiudi pannello"));
        tasto(&p, Key::Backspace);
        assert_eq!(p.get_vista(), "panoramica");
        // Il pannello ha ancora la tastiera: Tab porta il fuoco su un elemento vero.
        tasto(&p, Key::Tab);
        let col_fuoco = etichetta_col_fuoco(&p);
        assert!(!col_fuoco.is_empty() && col_fuoco != "Pannello di ItsyHome", "fuoco su «{col_fuoco}»");
    }

    /// Senza collegamenti: lo stato vuoto con «Aggiungi un collegamento», che apre le
    /// Impostazioni (col mouse, con Narrator e con Invio); niente «Modifica».
    #[test]
    fn collegamenti_vuota() {
        use slint::platform::Key;
        let (p, eventi) = pannello_collegamenti(&[]);
        assert!(ElementHandle::find_by_accessible_label(&p, "Nessun collegamento").any(|e| e.accessible_role() == Some(AccessibleRole::Text)), "il titolo a parole");
        assert!(ElementHandle::find_by_accessible_label(&p, "Modifica").next().is_none(), "niente da modificare");
        assert!(ElementHandle::find_by_element_type_name(&p, "ImpiantoComandi").next().is_none(), "nessuna griglia");
        let aggiungi = elemento(&p, "Aggiungi un collegamento");
        assert_eq!(aggiungi.accessible_role(), Some(AccessibleRole::Button));
        aggiungi.invoke_accessible_default_action();
        tasto(&p, Key::Return);
        assert_eq!(etichetta_col_fuoco(&p), "Aggiungi un collegamento", "il fuoco sul pulsante");
        assert_eq!(*eventi.borrow(), ["azione-pagina collegamenti collegamenti.aggiungi", "azione-pagina collegamenti collegamenti.aggiungi"]);
        // Tab non si perde: porta alle schede.
        tasto(&p, Key::Tab);
        assert!(etichetta_col_fuoco(&p).contains("scheda"), "Tab porta alle schede: {}", etichetta_col_fuoco(&p));
    }

    /// Un lancio non riuscito compare nel sotto della testata; la testata non ripete
    /// «COLLEGAMENTI» né «Si aprono nel browser» (il suggerimento sta sulla card, per Narrator).
    #[test]
    fn collegamenti_dice_se_non_si_e_aperto() {
        use crate::moduli::{collegamenti::riassunto, pagina_collegamenti};
        let c = sei_collegamenti();
        let (p, _) = pannello_collegamenti(&c);
        assert!(titolo(&p, "6 collegamenti"), "il titolo è quello della carta");
        assert!(titolo(&p, "Più usato: Proxmox"), "senza errori il sotto è il più usato");
        assert!(ElementHandle::find_by_accessible_label(&p, "Si aprono nel browser").next().is_none());
        assert!(ElementHandle::find_by_accessible_label(&p, "COLLEGAMENTI").next().is_none());
        let errore = "Non si è aperto: dettagli in Impostazioni, scheda Informazioni · «NAS»";
        p.set_comandi_sintesi(pagina_collegamenti::sintesi(&c, &riassunto(&c).r1, Some(errore)));
        assert!(titolo(&p, errore), "l'errore nel sotto della testata");
        assert!(!titolo(&p, "Più usato: Proxmox"), "al posto del più usato");
        assert!(titolo(&p, "6 collegamenti"), "il titolo resta");
        // Il lancio seguente riuscito toglie la frase.
        p.set_comandi_sintesi(pagina_collegamenti::sintesi(&c, &riassunto(&c).r1, None));
        assert!(!titolo(&p, errore));
    }

    /// Review Focus 1: il fuoco sull'ultima card (la sesta) e un collegamento tolto dalle
    /// Impostazioni (il modello cala): il fuoco va sul nuovo ultimo, col nome nuovo per Narrator, e
    /// il Tab seguente non si perde.
    #[test]
    fn collegamenti_tolto_col_fuoco_addosso() {
        use slint::platform::Key;
        let mut c = sei_collegamenti();
        let (p, _) = pannello_collegamenti(&c);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Switch, switch.esempio.lan, si apre nel browser");
        // Come il ponte: l'ultimo collegamento esce e il modello si riscrive.
        c.pop();
        p.set_comandi_card(ModelRc::new(VecModel::from(card_dei_collegamenti(&c))));
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Telecamere, nvr.esempio.lan, si apre nel browser", "sul nuovo ultimo");
        tasto(&p, Key::Tab);
        let col_fuoco = etichetta_col_fuoco(&p);
        assert!(col_fuoco.contains("scheda"), "Tab non si perde: «{col_fuoco}»");
        // Tolti tutti: lo stato vuoto prende il posto della griglia e il fuoco non resta nel vuoto.
        p.set_comandi_card(ModelRc::new(VecModel::from(Vec::<crate::CardUi>::new())));
        p.set_comandi_stato(crate::moduli::pagina_collegamenti::stato(0));
        slint::platform::update_timers_and_animations();
        tasto(&p, Key::Tab);
        assert!(!etichetta_col_fuoco(&p).is_empty(), "il fuoco su un elemento vero");
    }

    /// C8 (ridisegno F3, Task 5): Casa e Collegamenti condividono l'impianto Comandi e i suoi
    /// modelli. Passando da una pagina all'altra, finché Rust non ha riscritto i dati della pagina
    /// nuova, nessuna card dell'altra compare (né i suoi filtri né le sue scene); poi compaiono
    /// solo quelle della nuova. Il controllo di pagina è `comandi-qui` (`comandi-modulo == vista`).
    #[test]
    fn comandi_cambio_pagina_senza_card_dell_altra() {
        let (p, _) = pannello_casa();
        let card_casa = ["Divano, Accesa, 80 %", "Tavolo, Spenta", "Porta, Chiusa, sola lettura", "Sera, Scena"];
        let visibili = |p: &Pannello, nomi: &[&str]| nomi.iter().filter(|n| ElementHandle::find_by_accessible_label(p, n).next().is_some()).count();
        assert_eq!(visibili(&p, &card_casa), 4, "Casa mostra le sue card");
        assert!(ElementHandle::find_by_accessible_label(&p, "Filtri").next().is_some());

        // Collegamenti si apre, Rust non ha ancora scritto: i dati sono ancora quelli di Casa.
        p.set_vista("collegamenti".into());
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_comandi_modulo(), "casa", "i dati sono ancora quelli di Casa");
        assert_eq!(visibili(&p, &card_casa), 0, "nessuna card di Casa in Collegamenti");
        assert!(ElementHandle::find_by_accessible_label(&p, "Filtri").next().is_none(), "né i suoi filtri");
        assert!(ElementHandle::find_by_element_type_name(&p, "CardComando").next().is_none(), "nessuna card");

        // Rust scrive i collegamenti: compaiono solo quelli.
        let c = sei_collegamenti();
        p.set_comandi_modulo("collegamenti".into());
        p.set_comandi_filtri(ModelRc::new(VecModel::from(Vec::<crate::FiltroUi>::new())));
        p.set_comandi_card(ModelRc::new(VecModel::from(card_dei_collegamenti(&c))));
        p.set_comandi_scene(ModelRc::new(VecModel::from(Vec::<crate::CardUi>::new())));
        p.set_comandi_stato(crate::moduli::pagina_collegamenti::stato(c.len()));
        slint::platform::update_timers_and_animations();
        let lanci = ["Proxmox, esempio.lan:8006, si apre nel browser", "Switch, switch.esempio.lan, si apre nel browser"];
        assert_eq!(visibili(&p, &lanci), 2, "Collegamenti mostra i suoi");
        assert_eq!(visibili(&p, &card_casa), 0);

        // Si torna a Casa senza che Rust abbia riscritto: nessun collegamento in Casa.
        p.set_vista("casa".into());
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_comandi_modulo(), "collegamenti");
        assert_eq!(visibili(&p, &lanci), 0, "nessun collegamento in Casa");
        assert!(ElementHandle::find_by_element_type_name(&p, "CardComando").next().is_none(), "nessuna card");
    }

    // ─── Ridisegno F2, Task 6: la pagina Agenti sull'impianto Elenco + dettaglio ───

    /// Una riga della pagina Agenti come la scrive `pagina_agenti::riga` (una sessione senza
    /// permesso): il nome per Narrator è «{nome}, Claude».
    fn riga_agenti(id: &str, nome: &str, tono: crate::TonoModuloUi) -> crate::RigaModuloUi {
        use crate::TonoModuloUi as T;
        let parola = match tono {
            T::Attivo => "Al lavoro",
            T::Aspetta => "Aspetta",
            T::Guarda => "Guarda",
            T::Fatto => "Fatto",
            T::Errore => "Errore",
            _ => "",
        };
        let campo = |e: &str, v: &str| crate::CampoDettaglioUi { etichetta: e.into(), valore: v.into(), caldo: false };
        crate::RigaModuloUi {
            id: id.into(),
            tono,
            parola: parola.into(),
            nome: nome.into(),
            chi: "Claude".into(),
            cosa: "Modifica".into(),
            valore: if tono == T::Attivo { "3:12" } else { "" }.into(),
            narratore: format!("{nome}, Claude").into(),
            sotto: Default::default(),
            d1: campo("Strumento", "Modifica"),
            d2: campo("Da", "3:12"),
            d3: campo("Contesto", "42 %"),
            azione_id: crate::moduli::agenti::TERMINALE.into(),
            azione_testo: "Apri il terminale".into(),
            voce: Default::default(),
            attesa: -1,
        }
    }

    fn tre_righe_agenti() -> Vec<crate::RigaModuloUi> {
        vec![
            riga_agenti("aaaa", "uno", crate::TonoModuloUi::Guarda),
            riga_agenti("bbbb", "due", crate::TonoModuloUi::Fatto),
            riga_agenti("cccc", "tre", crate::TonoModuloUi::Attivo),
        ]
    }

    fn pagina_piena() -> crate::StatoPaginaUi {
        crate::StatoPaginaUi { tipo: crate::TipoStatoPaginaUi::Pieno, ..Default::default() }
    }

    /// Un pannello sulla pagina Agenti, a fine arrivo; restituisce le azioni della pagina
    /// («agenti agenti.terminale aaaa», «agenti agenti.collega»).
    fn pannello_agenti(
        stato: crate::StatoPaginaUi,
        righe: Vec<crate::RigaModuloUi>,
    ) -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        p.set_elenco_stato(stato);
        p.set_elenco_righe(ModelRc::new(VecModel::from(righe)));
        let eventi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let e = eventi.clone();
        p.on_azione_pagina(move |modulo, azione, riga| e.borrow_mut().push(format!("{modulo} {azione} {riga}").trim_end().to_owned()));
        p.set_vista("agenti".into());
        fine_arrivo();
        (p, eventi)
    }

    /// Ce n'è almeno uno col nome per Narrator `nome`.
    fn c_e(p: &Pannello, nome: &str) -> bool {
        ElementHandle::find_by_accessible_label(p, nome).next().is_some()
    }

    /// Il testo `nome` si vede nella colonna del dettaglio (x da 34 + 346 a 34 + 752).
    fn nel_dettaglio(p: &Pannello, nome: &str) -> bool {
        ElementHandle::find_by_accessible_label(p, nome).any(|e| {
            let (x0, _, x1, _) = rettangolo(&e);
            x0 >= 34.0 + 346.0 - 0.5 && x1 <= 34.0 + 752.0 + 0.5 && x1 > x0
        })
    }

    // ─── La pagina Focus (G2.5, D10) ───

    /// Il 15/12/2026 alle 14:52 locali, un'ora a est del tempo universale.
    fn adesso_focus() -> crate::moduli::focus::Adesso {
        fn scarto(_: chrono::NaiveDateTime) -> i32 {
            60
        }
        let locale = chrono::NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(14, 52, 0).unwrap();
        crate::moduli::focus::Adesso { unix_ms: locale.and_utc().timestamp_millis() - 3_600_000, locale, scarto }
    }

    /// Il dettaglio per Slint, come lo scrive il ponte (`Ponte::dettaglio_ui`).
    fn dettaglio_ui(d: &crate::moduli::focus::DettaglioFocus) -> crate::DettaglioValoreUi {
        let pulsanti: Vec<crate::PulsanteDettaglioUi> = d
            .pulsanti
            .iter()
            .map(|(id, testo, primario)| crate::PulsanteDettaglioUi { id: (*id).into(), testo: testo.into(), primario: *primario })
            .collect();
        let interruttori: Vec<crate::InterruttoreDettaglioUi> = d
            .interruttori
            .iter()
            .map(|(id, icona, testo, acceso, attivo)| crate::InterruttoreDettaglioUi {
                id: (*id).into(),
                icona: crate::pannello::icona(icona),
                testo: testo.into(),
                acceso: *acceso,
                attivo: *attivo,
            })
            .collect();
        crate::DettaglioValoreUi {
            valore: d.valore.as_str().into(),
            narratore_valore: d.narratore_valore.as_str().into(),
            sotto: d.sotto.as_str().into(),
            ruotabile: d.ruotabile,
            pulsanti: ModelRc::new(VecModel::from(pulsanti)),
            interruttori: ModelRc::new(VecModel::from(interruttori)),
            nota: d.nota.as_str().into(),
            piede: d.piede.as_str().into(),
        }
    }

    /// I nomi dei siti di `focus::SITI`.
    fn siti() -> Vec<&'static str> {
        crate::moduli::focus::SITI.iter().map(|s| s.nome).collect()
    }

    /// Un pannello sulla pagina Focus con le righe e il dettaglio di `scelta` e `corsa` (su
    /// Windows), a fine arrivo; restituisce le azioni della pagina e la rotella («focus
    /// focus.scegli studio», «ruota focus 1»).
    fn pannello_focus(
        scelta: crate::moduli::focus::Modalita,
        corsa: Option<&crate::moduli::focus::Corsa>,
    ) -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        pannello_focus_con(scelta, corsa, "")
    }

    /// Come `pannello_focus`, col piede `piede` (G3.3: la riga dei conteggi).
    fn pannello_focus_con(
        scelta: crate::moduli::focus::Modalita,
        corsa: Option<&crate::moduli::focus::Corsa>,
        piede: &str,
    ) -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        use crate::moduli::focus;
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        let mut d = focus::dettaglio(scelta, &focus::predefinite(scelta), corsa, adesso_focus(), true, &siti(), None);
        d.piede = piede.to_owned();
        p.set_elenco_modulo("focus".into());
        p.set_nome_elenco("Modalità".into());
        p.set_elenco_righe(ModelRc::new(VecModel::from(focus::righe_pagina(corsa))));
        let posto = focus::Modalita::TUTTE.iter().position(|m| *m == corsa.map_or(scelta, |c| c.modalita)).unwrap_or(0);
        p.set_elenco_fuoco(posto as i32);
        p.set_focus_ordine(ModelRc::new(VecModel::from(focus::ordine_dettaglio(&d))));
        p.set_focus_dettaglio(dettaglio_ui(&d));
        let eventi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let e = eventi.clone();
        p.on_azione_pagina(move |modulo, azione, riga| e.borrow_mut().push(format!("{modulo} {azione} {riga}").trim_end().to_owned()));
        let e = eventi.clone();
        p.on_ruota_valore(move |modulo, scatti| e.borrow_mut().push(format!("ruota {modulo} {scatti}")));
        p.set_vista("focus".into());
        fine_arrivo();
        (p, eventi)
    }

    /// G2.5 (D10): la vista «focus» ha quattro righe (Lavoro scelta), il valore in mono che per
    /// Narrator è uno spinbox col suo nome, «Avvia» e tre righe-interruttore (ruolo `switch`,
    /// accese); tutto nella colonna del dettaglio, e ogni gesto va a Rust con l'id giusto.
    #[test]
    fn pagina_focus_elenco_e_dettaglio() {
        use crate::moduli::focus::Modalita;
        let (p, eventi) = pannello_focus(Modalita::Lavoro, None);
        let elenco = elemento(&p, "Modalità");
        assert_eq!(elenco.accessible_role(), Some(AccessibleRole::List));
        for (i, nome) in ["Lavoro", "Studio", "Sonno", "Gioco"].iter().enumerate() {
            let riga = elemento(&p, nome);
            assert_eq!(riga.accessible_role(), Some(AccessibleRole::ListItem), "{nome}");
            assert_eq!((riga.accessible_item_index(), riga.accessible_item_count()), (Some(i), Some(4)));
            assert_eq!(riga.accessible_item_selected(), Some(i == 0), "{nome}");
        }
        let valore = elemento(&p, "Lavoro, 50 minuti, usa su e giù per cambiare");
        assert_eq!(valore.accessible_role(), Some(AccessibleRole::Spinbox));
        assert_eq!(valore.accessible_value().map(|v| v.to_string()), Some("50:00".into()));
        assert!(nel_dettaglio(&p, "Lavoro, 50 minuti, usa su e giù per cambiare"));
        // Il valore è largo quanto il suo testo in mono al corpo grande (40): «50:00» ben oltre i
        // 26 del valore mono delle carte.
        assert!(valore.size().width >= 5.0 * 40.0 * 0.5, "{:?}", valore.size());
        assert_eq!(elemento(&p, "Avvia").accessible_role(), Some(AccessibleRole::Button));
        assert!(nel_dettaglio(&p, "Avvia"));
        for nome in ["Blocca YouTube, TikTok +7", "Solo Claude ti disturba", "La musica resta accesa"] {
            let r = ElementHandle::find_by_accessible_label(&p, nome)
                .find(|e| e.accessible_role() == Some(AccessibleRole::Switch))
                .unwrap_or_else(|| panic!("riga-interruttore «{nome}»"));
            assert_eq!(r.accessible_checked(), Some(true), "{nome}");
            assert!(nel_dettaglio(&p, nome), "{nome}");
        }
        // In corsa non ci sono: né «Pausa» né «Ferma» da fermo.
        assert!(!c_e(&p, "Pausa") && !c_e(&p, "Ferma"));
        // I gesti di Narrator: Avvia, un interruttore, il valore (su e giù).
        elemento(&p, "Avvia").invoke_accessible_default_action();
        ElementHandle::find_by_accessible_label(&p, "Solo Claude ti disturba")
            .find(|e| e.accessible_role() == Some(AccessibleRole::Switch))
            .unwrap()
            .invoke_accessible_default_action();
        valore.invoke_accessible_increment_action();
        valore.invoke_accessible_decrement_action();
        assert_eq!(
            *eventi.borrow(),
            ["focus focus.avvia", "focus focus.interruttore solo_claude", "ruota focus 1", "ruota focus -1"]
        );
    }

    /// G2.5 e revisione (4): in ogni caso il dettaglio (valore, tre pulsanti, tre righe, la nota e
    /// il piede di G3.3 con i conteggi) sta tutto nella colonna e nei 224 della pagina (y da 44 a
    /// 268). Il caso peggiore: il Gioco in pausa con «10:00:00», «Riprendi», la nota e il piede.
    /// Gli interruttori in corsa si vedono ma non si azionano.
    #[test]
    fn dettaglio_valore_sta_nella_pagina() {
        use crate::moduli::focus::{self, Modalita};
        let a = adesso_focus();
        let lungo = focus::Regole { durata: focus::Durata::Minuti(600), ..focus::predefinite(Modalita::Gioco) };
        let peggiore = focus::pausa(focus::avvia(Modalita::Gioco, lungo, a), a.unix_ms);
        let gioco = focus::pausa(focus::avvia(Modalita::Gioco, focus::predefinite(Modalita::Gioco), a), a.unix_ms);
        let lavoro = focus::avvia(Modalita::Lavoro, focus::predefinite(Modalita::Lavoro), a);
        let piede = "Oggi: 12 fermate · 3 volte indietro";
        for (corsa, valore) in [(Some(&peggiore), "10:00:00"), (Some(&gioco), "2:00:00"), (Some(&lavoro), "50:00"), (None, "50:00")] {
            let (p, _) = pannello_focus_con(Modalita::Lavoro, corsa, piede);
            assert_eq!(p.get_focus_dettaglio().valore, valore);
            let mut nomi = vec![p.get_focus_dettaglio().narratore_valore.to_string(), piede.to_owned()];
            nomi.extend(p.get_focus_dettaglio().pulsanti.iter().map(|b| b.testo.to_string()));
            nomi.extend(p.get_focus_dettaglio().interruttori.iter().map(|r| r.testo.to_string()));
            if corsa.is_some_and(|c| c.modalita == Modalita::Gioco) {
                nomi.push("La pillola si ritira finché dura".into());
                assert!(c_e(&p, "Riprendi"));
            }
            let mut rettangoli = Vec::new();
            for nome in &nomi {
                let e = ElementHandle::find_by_accessible_label(&p, nome).next().unwrap_or_else(|| panic!("«{nome}»"));
                let (x0, y0, x1, y1) = rettangolo(&e);
                assert!(x0 >= 34.0 + 346.0 - 0.5 && x1 <= 34.0 + 752.0 + 0.5, "«{nome}» fuori dalla colonna: {x0}–{x1}");
                assert!(y0 >= 44.0 - 0.5 && y1 <= 44.0 + 224.0 + 0.5, "«{nome}» fuori dalla pagina: {y0}–{y1}");
                rettangoli.push((nome, (x0, y0, x1, y1)));
            }
            // Nessuno sopra un altro (il valore, i pulsanti, le righe, la nota, il piede).
            for (i, (a, ra)) in rettangoli.iter().enumerate() {
                for (b, rb) in &rettangoli[i + 1..] {
                    assert!(staccati(*ra, *rb, 0.0), "«{a}» e «{b}» si sovrappongono ({valore})");
                }
            }
            if corsa.is_some() {
                let r = ElementHandle::find_by_accessible_label(&p, "Solo Claude ti disturba")
                    .find(|e| e.accessible_role() == Some(AccessibleRole::Switch))
                    .unwrap();
                assert_eq!(r.accessible_enabled(), Some(false), "in corsa non si aziona");
            }
        }
    }

    /// G2.5 (ridisegno §5.9): Tab dalla riga scelta va al valore, a «Avvia», poi ai tre
    /// interruttori (l'ordine di `focus::ordine_dettaglio`); ↑ sul valore lo cambia di uno
    /// scatto; Maiusc+Tab torna indietro; Invio su un interruttore lo commuta; il clic su una riga
    /// sceglie la sua modalità.
    #[test]
    fn tab_nella_pagina_focus() {
        use crate::moduli::focus::Modalita;
        use slint::platform::Key;
        let (p, eventi) = pannello_focus(Modalita::Lavoro, None);
        let mut nomi = Vec::new();
        for _ in 0..16 {
            tasto(&p, Key::Tab);
            // I `changed` girano al giro seguente del ciclo d'eventi.
            slint::platform::update_timers_and_animations();
            nomi.push(etichetta_col_fuoco(&p));
        }
        let i = nomi.iter().position(|n| n == "Lavoro").unwrap_or_else(|| panic!("Tab arriva alla riga scelta: {nomi:?}"));
        assert_eq!(
            nomi[i + 1..i + 6],
            [
                "Lavoro, 50 minuti, usa su e giù per cambiare",
                "Avvia",
                "Blocca YouTube, TikTok +7",
                "Solo Claude ti disturba",
                "La musica resta accesa"
            ],
            "{nomi:?}"
        );
        // Di nuovo alla riga, poi al valore: ↑ e ↓ lo cambiano.
        while etichetta_col_fuoco(&p) != "Lavoro, 50 minuti, usa su e giù per cambiare" {
            tasto(&p, Key::Tab);
        }
        eventi.borrow_mut().clear();
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::DownArrow);
        assert_eq!(*eventi.borrow(), ["ruota focus 1", "ruota focus -1"]);
        // Maiusc+Tab dal valore torna alla riga; ↓ sceglie la modalità dopo.
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Lavoro");
        eventi.borrow_mut().clear();
        tasto(&p, Key::DownArrow);
        assert_eq!(*eventi.borrow(), ["focus focus.scegli studio"]);
        // → nel dettaglio (sul valore), Tab a «Avvia», poi ↓ passa ai bersagli seguenti fino a
        // «Solo Claude»; Invio lo commuta.
        tasto(&p, Key::RightArrow);
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Lavoro, 50 minuti, usa su e giù per cambiare");
        tasto(&p, Key::Tab);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Solo Claude ti disturba");
        eventi.borrow_mut().clear();
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["focus focus.interruttore solo_claude"]);
        // Il clic su una riga (o l'azione di Narrator) sceglie la sua modalità.
        eventi.borrow_mut().clear();
        elemento(&p, "Sonno").invoke_accessible_default_action();
        assert_eq!(*eventi.borrow(), ["focus focus.scegli sonno"]);
        assert_eq!(p.get_elenco_fuoco(), 2);
    }

    /// Revisione finale G2, M4: da tastiera, «Ferma» (il terzo pulsante) sparisce con la corsa;
    /// il fuoco non deve cadere su «Avvia», o un secondo Invio (o la ripetizione del tasto) farebbe
    /// ripartire subito una corsa. Va sul valore, dove Invio non fa nulla.
    #[test]
    fn dopo_ferma_il_fuoco_non_va_su_avvia() {
        use crate::moduli::focus::{self, Modalita};
        use slint::platform::Key;
        let a = adesso_focus();
        let corsa = focus::avvia(Modalita::Lavoro, focus::predefinite(Modalita::Lavoro), a);
        let (p, eventi) = pannello_focus(Modalita::Lavoro, Some(&corsa));
        // → nel dettaglio (su «Pausa»), ↓ ↓ su «Ferma», Invio.
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Ferma");
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["focus focus.ferma"]);
        // Rust risponde: la corsa non c'è più, il dettaglio torna da fermo.
        let d = focus::dettaglio(Modalita::Lavoro, &focus::predefinite(Modalita::Lavoro), None, a, true, &siti(), None);
        p.set_elenco_righe(ModelRc::new(VecModel::from(focus::righe_pagina(None))));
        p.set_focus_ordine(ModelRc::new(VecModel::from(focus::ordine_dettaglio(&d))));
        p.set_focus_dettaglio(dettaglio_ui(&d));
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "Lavoro, 50 minuti, usa su e giù per cambiare");
        // Un secondo Invio non avvia nulla.
        eventi.borrow_mut().clear();
        tasto(&p, Key::Return);
        slint::platform::update_timers_and_animations();
        assert!(eventi.borrow().is_empty(), "{:?}", eventi.borrow());
    }

    /// Revisione di G2.5 (3): i bersagli del dettaglio con un valore sono un pool fisso: dentro
    /// `DettaglioValore` nessun elemento sta in un `if` o in un `for`, tranne l'anello del valore
    /// (un disegno, non un bersaglio). Lo spinbox e il testo del valore sono due elementi fissi.
    #[test]
    fn dettaglio_valore_pool_fisso() {
        let testo = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/impianti/elenco_dettaglio.slint"))
            .expect("elenco_dettaglio.slint");
        let inizio = testo.find("export component DettaglioValore").expect("DettaglioValore");
        let corpo = &testo[inizio..];
        let corpo = &corpo[..corpo.find("\n}").expect("fine del componente")];
        let condizionali: Vec<&str> = corpo
            .lines()
            .map(super::senza_commento)
            .map(str::trim)
            // Gli elementi condizionali e ripetuti (non le istruzioni `if (…)` dei gestori).
            .filter(|r| (r.starts_with("if ") && !r.starts_with("if (")) || r.starts_with("for "))
            .collect();
        assert_eq!(condizionali, ["if root.bersaglio == 0: Anello {"]);
        // Da fermo lo spinbox, in corsa il testo: mai tutti e due esposti.
        use crate::moduli::focus::{self, Modalita};
        let (p, _) = pannello_focus(Modalita::Lavoro, None);
        let spinbox = |p: &Pannello| ElementHandle::find_by_accessible_label(p, &p.get_focus_dettaglio().narratore_valore).filter(|e| e.accessible_role() == Some(AccessibleRole::Spinbox)).count();
        assert_eq!(spinbox(&p), 1);
        let a = adesso_focus();
        let (c, _) = pannello_focus(Modalita::Lavoro, Some(&focus::avvia(Modalita::Lavoro, focus::predefinite(Modalita::Lavoro), a)));
        assert_eq!(spinbox(&c), 0);
        assert_eq!(ElementHandle::find_by_accessible_label(&c, "Lavoro, fino alle 15:42").count(), 1, "in corsa il testo");
    }

    /// C10 di D10: le righe sono di chi le ha scritte (`elenco-modulo`). Con quelle del Focus e la
    /// vista Agenti nessuna riga del Focus si vede (né un elenco di Agenti); con quelle di Agenti e
    /// la vista Focus nessuna sessione.
    #[test]
    fn agenti_e_focus_non_si_mescolano() {
        use crate::moduli::focus::Modalita;
        let (p, _) = pannello_focus(Modalita::Lavoro, None);
        p.set_elenco_stato(pagina_piena());
        // La testata del Focus (revisione di G2.5, 7): nella vista Agenti non si vede.
        p.set_elenco_sintesi(crate::SintesiUi { titolo: "Focus pronto".into(), ..Default::default() });
        fine_arrivo();
        assert!(c_e(&p, "Lavoro"), "nella vista Focus le sue righe");
        assert!(c_e(&p, "Focus pronto"), "e la sua testata");
        p.set_vista("agenti".into());
        fine_arrivo();
        for nome in ["Lavoro", "Studio", "Sonno", "Gioco", "Modalità", "Avvia", "Focus pronto"] {
            assert!(!c_e(&p, nome), "«{nome}» nella vista Agenti");
        }
        // Le righe di Agenti nella vista Focus: nessuna sessione.
        let (a, _) = pannello_agenti(pagina_piena(), tre_righe_agenti());
        assert!(c_e(&a, "tre, Claude"));
        a.set_vista("focus".into());
        fine_arrivo();
        assert!(!c_e(&a, "tre, Claude") && !c_e(&a, "Sessioni"), "nessuna sessione nella vista Focus");
    }

    /// Scollegato: la frase, il sotto e «Collega» (col mouse, con Narrator e con Invio, verso
    /// `azione-pagina`); collegato ma senza sessioni: «Nessuna sessione aperta», senza pulsanti
    /// (pre-flight C19: non c'è un'azione vera).
    #[test]
    fn agenti_stati_vuoti() {
        use slint::platform::Key;
        let stato = |collegato, righe| crate::moduli::pagina_agenti::stato_con_aggiornamento(collegato, righe, None);
        let (p, eventi) = pannello_agenti(stato(false, 0), vec![]);
        assert!(c_e(&p, "Collega Claude Code") && c_e(&p, "Qui vedrai sessioni, limiti e spesa."));
        assert!(!c_e(&p, "Nessuna sessione aperta"));
        let collega = elemento(&p, "Collega");
        assert_eq!(collega.accessible_role(), Some(AccessibleRole::Button));
        collega.invoke_accessible_default_action();
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["agenti agenti.collega", "agenti agenti.collega"]);

        p.set_elenco_stato(stato(true, 0));
        assert!(c_e(&p, "Nessuna sessione aperta"));
        assert!(c_e(&p, "Le sessioni di Claude Code compaiono qui mentre lavorano."));
        assert!(!c_e(&p, "Collega Claude Code"));
        assert!(!c_e(&p, "Collega"), "niente pulsante");
        // Invio senza righe né azioni non fa nulla.
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().len(), 2);
        assert!(ElementHandle::find_by_element_type_name(&p, "ImpiantoElencoDettaglio").next().is_none(), "nessun elenco vuoto");
    }

    /// Giro di correzione 1 (I4): lo stato fuori servizio di Casa, di Agenti («Claude Code da
    /// aggiornare») e di HIRIS è disegnato dallo stesso componente `StatoPagina`; in Agenti le due
    /// azioni ci sono (bianca «Riprova», grigia «Impostazioni di Claude»), si raggiungono con → e
    /// con Invio, e il clic va a Rust con gli id giusti; «Provo…» non si preme.
    #[test]
    fn fuori_servizio_stesso_componente_e_azioni_in_agenti() {
        use crate::moduli::pagina_agenti::{stato_con_aggiornamento, DaAggiornare};
        use crate::moduli::pagina_casa::Riprova;
        use slint::platform::Key;
        let aggiorna = |riprova| DaAggiornare { da: Some(std::time::Duration::from_secs(180)), riprova, esito_alle: "09:23".into() };
        let (p, eventi) = pannello_agenti(stato_con_aggiornamento(true, 0, Some(&aggiorna(Riprova::Nessuna))), vec![]);
        assert_eq!(ElementHandle::find_by_element_type_name(&p, "StatoPagina").count(), 1, "Agenti: il componente comune");
        assert!(c_e(&p, "Claude Code da aggiornare da 3 min") && c_e(&p, "Riprova") && c_e(&p, "Impostazioni di Claude"));
        // Clic sul primo e sul secondo: gli id di Rust.
        elemento(&p, "Riprova").invoke_accessible_default_action();
        elemento(&p, "Impostazioni di Claude").invoke_accessible_default_action();
        assert_eq!(*eventi.borrow(), ["agenti agenti.riprova", "agenti agenti.collega"]);
        eventi.borrow_mut().clear();
        // Da tastiera: Invio sul primo, → poi Invio sul secondo, ← torna al primo.
        tasto(&p, Key::Return);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Impostazioni di Claude");
        tasto(&p, Key::Return);
        tasto(&p, Key::LeftArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Riprova");
        assert_eq!(*eventi.borrow(), ["agenti agenti.riprova", "agenti agenti.collega"]);
        // «Provo…»: il pulsante c'è ma Invio non ne fa partire un altro.
        eventi.borrow_mut().clear();
        p.set_elenco_stato(stato_con_aggiornamento(true, 0, Some(&aggiorna(Riprova::InCorso))));
        fine_arrivo();
        assert!(c_e(&p, "Provo…"));
        tasto(&p, Key::LeftArrow);
        tasto(&p, Key::Return);
        assert!(eventi.borrow().is_empty(), "«Provo…» non si preme: {:?}", eventi.borrow());
        // Casa e HIRIS: lo stesso componente.
        let (c, _) = super::pannello_comandi("casa", vec![], vec![], vec![]);
        c.set_comandi_stato(crate::moduli::pagina_casa::stato_completo(
            &casa_core::eventi::StatoConnessione::Errore("timeout".into()),
            None,
            Some(std::time::Duration::from_secs(360)),
            Riprova::Nessuna,
            None,
            "",
        ));
        fine_arrivo();
        assert_eq!(ElementHandle::find_by_element_type_name(&c, "StatoPagina").count(), 1, "Casa: il componente comune");
        let (h, _) = super::pannello_comandi("casa", vec![], vec![], vec![]);
        h.set_vista("hiris".into());
        fine_arrivo();
        assert_eq!(ElementHandle::find_by_element_type_name(&h, "StatoPagina").count(), 1, "HIRIS: il componente comune");
    }

    /// Il fuoco è un indice che Rust tiene sulla sessione giusta (l'ordine è fermo): le frecce lo
    /// muovono e Invio apre il terminale della riga che lo ha, sempre dentro le righe che ci sono.
    #[test]
    fn agenti_il_fuoco_e_un_indice_sempre_valido() {
        use slint::platform::Key;
        let (p, eventi) = pannello_agenti(pagina_piena(), tre_righe_agenti());
        tasto(&p, Key::DownArrow);
        assert_eq!(p.get_elenco_fuoco(), 1);
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["agenti agenti.terminale bbbb"]);
        // Rust sposta il fuoco (la sua sessione è scesa): Invio apre quella riga.
        p.set_elenco_fuoco(2);
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.terminale cccc"));
        // Restano meno righe e l'indice non è ancora stato rimesso: Invio non va fuori dalle righe.
        p.set_elenco_righe(ModelRc::new(VecModel::from(vec![riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo)])));
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.terminale aaaa"));
        tasto(&p, Key::DownArrow);
        assert_eq!(p.get_elenco_fuoco(), 0, "dall'ultima riga ↓ resta lì");
    }

    /// ↓ due volte e Invio: il terminale della terza riga; ↑ risale, e i bordi tengono. La riga è
    /// una voce d'elenco col nome per Narrator: la sua azione sceglie (il dettaglio), non apre.
    #[test]
    fn agenti_righe_da_tastiera() {
        use slint::platform::Key;
        let (p, eventi) = pannello_agenti(pagina_piena(), tre_righe_agenti());
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["agenti agenti.terminale cccc"]);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.terminale cccc"), "in fondo resta lì");
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.terminale bbbb"));
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.terminale aaaa"));
        // Narrator: la riga è una voce d'elenco col suo posto; l'azione la sceglie e basta.
        let riga = elemento(&p, "tre, Claude");
        assert_eq!(riga.accessible_role(), Some(AccessibleRole::ListItem));
        assert_eq!((riga.accessible_item_index(), riga.accessible_item_count()), (Some(2), Some(3)));
        let n = eventi.borrow().len();
        riga.invoke_accessible_default_action();
        assert_eq!(eventi.borrow().len(), n, "scegliere non apre il terminale");
        assert_eq!(p.get_elenco_fuoco(), 2);
        assert_eq!(riga.accessible_item_selected(), Some(true));
        // Esc chiude il pannello come altrove.
        let chiuso = std::rc::Rc::new(std::cell::Cell::new(false));
        let c = chiuso.clone();
        p.on_chiudi(move || c.set(true));
        tasto(&p, Key::Escape);
        assert!(chiuso.get());
    }

    /// Righe di sessioni che lavorano, «s0», «s1»…
    fn righe_agenti_al_lavoro(n: usize) -> Vec<crate::RigaModuloUi> {
        (0..n).map(|i| riga_agenti(&format!("id{i}"), &format!("s{i}"), crate::TonoModuloUi::Attivo)).collect()
    }

    /// La riga col nome per Narrator `nome` sta tutta nella colonna visibile (y da 44 + 48 a
    /// 44 + 224); una riga fuori vista non è nemmeno esposta.
    fn riga_in_vista(p: &Pannello, nome: &str) -> bool {
        ElementHandle::find_by_accessible_label(p, nome).next().is_some_and(|e| {
            let (_, a, _, b) = rettangolo(&e);
            a >= 44.0 + 48.0 - 0.5 && b <= 44.0 + 224.0 + 0.5
        })
    }

    /// RC-52: con dieci sessioni la colonna scorre: tutte raggiungibili con le frecce, la riga col
    /// fuoco resta sempre dentro la colonna (in basso e, tornando su, in alto).
    #[test]
    fn agenti_la_colonna_scorre_e_tiene_in_vista_il_fuoco() {
        use slint::platform::Key;
        let (p, eventi) = pannello_agenti(pagina_piena(), righe_agenti_al_lavoro(10));
        assert!(riga_in_vista(&p, "s0, Claude") && !riga_in_vista(&p, "s9, Claude"), "all'inizio l'ultima è fuori vista");
        for _ in 0..9 {
            tasto(&p, Key::DownArrow);
        }
        assert_eq!(p.get_elenco_fuoco(), 9);
        assert!(riga_in_vista(&p, "s9, Claude"), "il fuoco ha fatto scorrere la colonna");
        assert!(!riga_in_vista(&p, "s0, Claude"));
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.terminale id9"));
        for _ in 0..9 {
            tasto(&p, Key::UpArrow);
        }
        assert!(riga_in_vista(&p, "s0, Claude"), "tornando su la colonna risale");
        assert!(!riga_in_vista(&p, "s9, Claude"));
    }

    /// RC-52: tre sessioni stanno ferme, la prima in cima alla colonna (y 48 nel corpo).
    #[test]
    fn agenti_con_poche_sessioni_niente_scorrimento() {
        let (p, _) = pannello_agenti(pagina_piena(), righe_agenti_al_lavoro(3));
        for i in 0..3 {
            assert!(riga_in_vista(&p, &format!("s{i}, Claude")), "s{i}");
        }
        assert!((rettangolo(&elemento(&p, "s0, Claude")).1 - (44.0 + 48.0)).abs() < 0.5, "la prima è in cima");
    }

    /// Decisione di Paolo: la riga scelta mostra il suo dettaglio. ↓ porta il dettaglio sulla
    /// seconda riga; il clic sulla terza la sceglie (dettaglio, nessun evento verso Rust).
    #[test]
    fn agenti_dettaglio_segue_il_fuoco() {
        use slint::platform::{Key, PointerEventButton, WindowEvent};
        let (p, eventi) = pannello_agenti(pagina_piena(), tre_righe_agenti());
        assert!(nel_dettaglio(&p, "uno") && !nel_dettaglio(&p, "due"));
        tasto(&p, Key::DownArrow);
        assert!(nel_dettaglio(&p, "due") && !nel_dettaglio(&p, "uno"));
        // Un clic vero sulla terza riga.
        let (x0, y0, _, y1) = rettangolo(&elemento(&p, "tre, Claude"));
        let posizione = slint::LogicalPosition::new(x0 + 60.0, (y0 + y1) / 2.0);
        p.window().dispatch_event(WindowEvent::PointerMoved { position: posizione });
        p.window().dispatch_event(WindowEvent::PointerPressed { position: posizione, button: PointerEventButton::Left });
        p.window().dispatch_event(WindowEvent::PointerReleased { position: posizione, button: PointerEventButton::Left });
        assert_eq!(p.get_elenco_fuoco(), 2);
        assert!(nel_dettaglio(&p, "tre") && !nel_dettaglio(&p, "due"));
        assert!(eventi.borrow().is_empty(), "scegliere non manda nulla a Rust");
    }

    /// Decisione di Paolo: il terminale si apre dal pulsante del dettaglio o con Invio sulla riga;
    /// il clic sulla riga sceglie soltanto.
    #[test]
    fn agenti_terminale_dalla_riga_e_dal_dettaglio() {
        use slint::platform::Key;
        let (p, eventi) = pannello_agenti(pagina_piena(), tre_righe_agenti());
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["agenti agenti.terminale aaaa"]);
        let pulsante = elemento(&p, "Apri il terminale");
        assert_eq!(pulsante.accessible_role(), Some(AccessibleRole::Button));
        pulsante.invoke_accessible_default_action();
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.terminale aaaa"));
        // La seconda riga scelta col mouse (o con Narrator): nessun terminale; il pulsante è suo.
        elemento(&p, "due, Claude").invoke_accessible_default_action();
        assert_eq!(eventi.borrow().len(), 2, "il clic sulla riga non apre il terminale");
        elemento(&p, "Apri il terminale").invoke_accessible_default_action();
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.terminale bbbb"));
        // → porta al pulsante del dettaglio, Invio lì apre; ← torna alla riga.
        tasto(&p, Key::RightArrow);
        assert_eq!(p.get_elenco_lato(), 1);
        assert_eq!(etichetta_col_fuoco(&p), "Apri il terminale");
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.terminale bbbb"));
        tasto(&p, Key::LeftArrow);
        assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (0, "due, Claude"));
        // Backspace dal dettaglio torna all'elenco, dall'elenco alla Panoramica.
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::Backspace);
        assert_eq!((p.get_elenco_lato(), p.get_vista().as_str()), (0, "agenti"));
        tasto(&p, Key::Backspace);
        assert_eq!(p.get_vista().as_str(), "panoramica");
    }

    /// L'id della voce del permesso nelle prove della pagina Agenti.
    const VOCE_P: &str = "claude.permesso.1";

    /// Una riga di Agenti col permesso in attesa, come la scrive `pagina_agenti::riga` dal Task 7:
    /// nessun campo e nessuna azione (il dettaglio è il permesso), la voce `voce` al posto
    /// `attesa` fra le attese.
    fn riga_col_permesso(id: &str, nome: &str, voce: &str, attesa: i32) -> crate::RigaModuloUi {
        crate::RigaModuloUi {
            cosa: "Chiede: Comando".into(),
            d1: Default::default(),
            d2: Default::default(),
            d3: Default::default(),
            azione_id: Default::default(),
            azione_testo: Default::default(),
            voce: voce.into(),
            attesa,
            ..riga_agenti(id, nome, crate::TonoModuloUi::Aspetta)
        }
    }

    type Registro = std::rc::Rc<std::cell::RefCell<Vec<String>>>;
    type Riarmi = std::rc::Rc<std::cell::Cell<u32>>;

    /// Un pannello sulla pagina Agenti con queste righe e queste voci in attesa, a fine arrivo e
    /// passati 700 ms (nessuna inerzia in corso). Registra in ordine le decisioni (`azione-voce`,
    /// «{voce} {pulsante}»), le azioni dirette («azione …») e quelle della pagina («pagina …»);
    /// conta i `consenti-compare`, che qui come in Rust spostano la guardia (`armamenti` + 1).
    fn agenti_col_permesso(righe: Vec<crate::RigaModuloUi>, attese: Vec<VoceAttesaUi>) -> (Pannello, Registro, Riarmi) {
        let (p, eventi, riarmi) = agenti_all_arrivo(righe, attese);
        fine_arrivo();
        avanza(700);
        slint::platform::update_timers_and_animations();
        (p, eventi, riarmi)
    }

    /// Come `agenti_col_permesso`, ma nell'istante in cui la pagina è chiesta: l'arrivo e i suoi
    /// tempi li fa girare chi chiama.
    fn agenti_all_arrivo(righe: Vec<crate::RigaModuloUi>, attese: Vec<VoceAttesaUi>) -> (Pannello, Registro, Riarmi) {
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        let eventi: Registro = Default::default();
        let e = eventi.clone();
        p.on_azione_voce(move |voce, id| e.borrow_mut().push(format!("{voce} {id}")));
        let e = eventi.clone();
        p.on_azione(move |_, id| e.borrow_mut().push(format!("azione {id}")));
        let e = eventi.clone();
        p.on_azione_pagina(move |modulo, azione, riga| e.borrow_mut().push(format!("pagina {modulo} {azione} {riga}").trim_end().to_owned()));
        let riarmi: Riarmi = Default::default();
        let r = riarmi.clone();
        let debole = p.as_weak();
        p.on_consenti_compare(move || {
            r.set(r.get() + 1);
            if let Some(p) = debole.upgrade() {
                p.set_armamenti(p.get_armamenti() + 1);
            }
        });
        p.set_attese(ModelRc::new(VecModel::from(attese)));
        p.set_elenco_stato(pagina_piena());
        p.set_elenco_righe(ModelRc::new(VecModel::from(righe)));
        p.set_vista("agenti".into());
        (p, eventi, riarmi)
    }

    /// La pagina con «my-shop» che chiede «npm test -- checkout --watch=false» (corto: «Consenti»
    /// c'è subito), scelta, e «uno» al lavoro.
    fn agenti_permesso_corto() -> (Pannello, Registro, Riarmi) {
        agenti_col_permesso(
            vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0), riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo)],
            vec![permesso_con_dati(VOCE_P, "npm test -- checkout --watch=false")],
        )
    }

    /// Il rettangolo della colonna del dettaglio, in coordinate della finestra.
    const COLONNA_DETTAGLIO: (f32, f32, f32, f32) = (34.0 + 346.0, 44.0 + 48.0, 34.0 + 752.0, 44.0 + 224.0);

    fn dentro_il_dettaglio(e: &ElementHandle) -> bool {
        let (q, c) = (rettangolo(e), COLONNA_DETTAGLIO);
        q.0 >= c.0 - 0.5 && q.2 <= c.2 + 0.5 && q.1 >= c.1 - 0.5 && q.3 <= c.3 + 0.5 && q.2 > q.0
    }

    /// Ridisegno F2, Task 7: la riga col permesso scelta mostra nel dettaglio il permesso intero,
    /// col componente del guscio: capsula «Chiede il permesso», «TERMINALE», «$» e il comando, la
    /// sessione, «Nega» e (testo corto) «Consenti». Nessun «Apri il permesso», nessun campo della
    /// riga. Testo lungo: «Consenti» solo dopo il fondo. Senza dati divisi: titolo e dettaglio,
    /// nessun campo vuoto (Review Focus 5).
    #[test]
    fn agenti_permesso_nel_dettaglio() {
        let (p, eventi, _) = agenti_permesso_corto();
        for nome in ["chiesto alle 14:32", "TERMINALE", "Nega", "Consenti"] {
            assert!(nel_dettaglio(&p, nome), "«{nome}» nel dettaglio");
        }
        // La capsula «Chiede il permesso» (decorativa: per Narrator lo dice il nome del gruppo).
        assert!(dentro_il_dettaglio(&parte(&p, "capsula")), "la capsula nel dettaglio");
        let gruppo = elemento(&p, "Ti aspetta · Agenti: my-shop chiede: Comando");
        assert_eq!(gruppo.accessible_description().as_deref(), Some("npm test -- checkout --watch=false\nmy-shop"));
        assert_eq!(rettangolo(&gruppo), COLONNA_DETTAGLIO, "il permesso occupa la colonna del dettaglio");
        for id in ["dollaro", "comando", "sessione"] {
            let e = parte(&p, id);
            assert!(dentro_il_dettaglio(&e), "«{id}» nel dettaglio: {:?}", rettangolo(&e));
        }
        assert!(ElementHandle::find_by_element_type_name(&p, "DettaglioRiga").next().is_none(), "il dettaglio è il permesso");
        assert!(!c_e(&p, "Apri il permesso") && !c_e(&p, "Apri il terminale"));
        assert!(eventi.borrow().is_empty());

        // Testo lungo: «Consenti» non c'è finché il fondo non si vede.
        let (p, _, _) = agenti_col_permesso(
            vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0)],
            vec![permesso_con_dati(VOCE_P, &"alfa ".repeat(400))],
        );
        assert!(nel_dettaglio(&p, "Nega") && !c_e(&p, "Consenti"));
        assert!(nel_dettaglio(&p, "Leggi fino in fondo per consentire"));
        // Il perché sta tutto prima di «Nega» (sulla stessa riga), mai sotto.
        let (leggi, nega) = (rettangolo(&elemento(&p, "Leggi fino in fondo per consentire")), rettangolo(&elemento(&p, "Nega")));
        assert!(leggi.2 + 12.0 <= nega.0 + 0.5, "«Leggi fino in fondo» {leggi:?} sotto «Nega» {nega:?}");

        // Senza dati divisi (una voce di prova): il titolo e il dettaglio interi, nessuna etichetta.
        let (p, _, _) = agenti_col_permesso(
            vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0)],
            vec![voce_coda(VOCE_P, "Claude chiede: Comando npm test", LivelloUi::Bloccante, "Ti aspetta · Agenti", true)],
        );
        assert!(nel_dettaglio(&p, "Nega"));
        assert!(!c_e(&p, "TERMINALE") && ElementHandle::find_by_element_id(&p, "Permesso::capsula").next().is_none());
        assert!(dentro_il_dettaglio(&parte(&p, "titolo")) && dentro_il_dettaglio(&parte(&p, "dettaglio")));
    }

    /// Ridisegno F2, Task 7 (pre-flight C6): → o Invio sulla riga col permesso portano il fuoco
    /// vero su «Nega», qualunque sia l'ordine dei pulsanti, mai una decisione; ← da «Nega» torna
    /// alla riga. Invio su «Nega» nega (passando dalla guardia, `azione-voce`).
    #[test]
    fn agenti_entra_su_nega() {
        use slint::platform::Key;
        for consenti_primo in [false, true] {
            let mut voce = permesso_con_dati(VOCE_P, "npm test");
            if consenti_primo {
                let v: Vec<PulsanteUi> = voce.pulsanti.iter().collect();
                voce.pulsanti = ModelRc::new(VecModel::from(vec![v[1].clone(), v[0].clone()]));
            }
            let (p, eventi, _) = agenti_col_permesso(
                vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0), riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo)],
                vec![voce],
            );
            tasto(&p, Key::RightArrow);
            assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (1, "Nega"), "consenti_primo={consenti_primo}: →");
            tasto(&p, Key::LeftArrow);
            assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (0, "my-shop, Claude"), "← alla riga");
            tasto(&p, Key::Return);
            assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (1, "Nega"), "consenti_primo={consenti_primo}: Invio");
            assert!(eventi.borrow().is_empty(), "Invio sulla riga non decide: {:?}", eventi.borrow());
            tasto(&p, Key::Return);
            assert_eq!(*eventi.borrow(), [format!("{VOCE_P} nega")], "Invio su «Nega» nega");
        }
    }

    /// Quanti `Anello` visibili sono disegnati attorno al pulsante `nome` (il centro dell'anello
    /// sta nel pulsante: l'anello gli gira intorno, 2 px fuori).
    fn anelli_su(p: &Pannello, nome: &str) -> usize {
        // «Consenti» compare solo col testo intero letto: se non c'è, non ha anello.
        let Some(pulsante) = ElementHandle::find_by_accessible_label(p, nome).next() else { return 0 };
        let (x0, y0, x1, y1) = rettangolo(&pulsante);
        ElementHandle::find_by_element_type_name(p, "Anello")
            .filter(|a| a.size().width > 0.0 && a.size().height > 0.0)
            .filter(|a| {
                let (cx, cy) = centro(a);
                cx >= x0 - 4.0 && cx <= x1 + 4.0 && cy >= y0 - 4.0 && cy <= y1 + 4.0
            })
            .count()
    }

    /// Giro grafico, 11c fix round 3: quando il permesso si apre da tastiera (la Coda con ↓ →, Agenti
    /// con →) l'anello è disegnato su «Nega» e non su «Consenti». Il fuoco vero su «Nega» lo
    /// provano già `coda_entra_su_nega` e `agenti_entra_su_nega`: qui la resa. (Aperto col clic o
    /// con Narrator l'anello non c'è, per scelta: `da-tastiera` è falso.)
    #[test]
    fn anello_su_nega_con_il_permesso_da_tastiera() {
        use slint::platform::Key;
        // Coda.
        let voce = voce_coda("p", "Permesso", LivelloUi::Bloccante, "Ti aspetta · Agenti", true);
        let (p, _) = pannello_in_coda(ModelRc::new(VecModel::from(vec![voce])));
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::RightArrow);
        lascia_girare(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "Coda: il fuoco vero");
        assert_eq!(anelli_su(&p, "Nega"), 1, "Coda: l'anello su «Nega»");
        assert_eq!(anelli_su(&p, "Consenti"), 0, "Coda: nessun anello su «Consenti»");
        // Agenti.
        let voce = permesso_con_dati(VOCE_P, "npm test");
        let (p, _, _) = agenti_col_permesso(
            vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0), riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo)],
            vec![voce],
        );
        tasto(&p, Key::RightArrow);
        lascia_girare(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "Agenti: il fuoco vero");
        assert_eq!(anelli_su(&p, "Nega"), 1, "Agenti: l'anello su «Nega»");
        assert_eq!(anelli_su(&p, "Consenti"), 0, "Agenti: nessun anello su «Consenti»");
    }

    /// La pagina col permesso corto e il fuoco vero su «Consenti» (→ «Nega», → «Consenti»).
    fn agenti_sul_consenso() -> (Pannello, Registro, Riarmi) {
        use slint::platform::Key;
        let (p, eventi, riarmi) = agenti_permesso_corto();
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti", "il fuoco vero è su «Consenti»");
        assert!(eventi.borrow().is_empty());
        (p, eventi, riarmi)
    }

    /// Ridisegno F2, Task 7: le nove combinazioni di `coda_consenti_solo_con_ctrl_invio_esatto`
    /// col fuoco su «Consenti» nel dettaglio di Agenti: nessuna concede; solo Ctrl+Invio esatto, e
    /// passando dalla guardia (`azione-voce`).
    #[test]
    fn agenti_consenti_solo_con_ctrl_invio_esatto() {
        use slint::platform::Key;
        let casi: [(&str, &[Key], Key); 9] = [
            ("Invio", &[], Key::Return),
            ("Spazio", &[], Key::Space),
            ("Alt+Invio", &[Key::Alt], Key::Return),
            ("Ctrl+Spazio", &[Key::Control], Key::Space),
            ("Maiusc+Invio", &[Key::Shift], Key::Return),
            ("Alt+Spazio", &[Key::Alt], Key::Space),
            ("Ctrl+Alt+Invio (qui arriva come Invio semplice)", &[Key::Control, Key::Alt], Key::Return),
            ("AltGr+Invio", &[Key::AltGr], Key::Return),
            ("Maiusc+Ctrl+Invio", &[Key::Shift, Key::Control], Key::Return),
        ];
        for (nome, modificatori, t) in casi {
            let (p, eventi, _) = agenti_sul_consenso();
            con_modificatori(&p, modificatori, t);
            assert!(eventi.borrow().is_empty(), "{nome} ha concesso: {:?}", eventi.borrow());
        }
        let (p, eventi, _) = agenti_sul_consenso();
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(*eventi.borrow(), [format!("{VOCE_P} consenti")], "Ctrl+Invio concede");
    }

    /// Ridisegno F2, Task 7: Invio e Spazio su «Consenti» non fanno nulla (il fuoco resta lì);
    /// Ctrl+Invio sulla riga col permesso nemmeno. Invio concede solo un pulsante non delicato.
    #[test]
    fn agenti_invio_su_consenti_non_concede() {
        use slint::platform::Key;
        let (p, eventi, _) = agenti_sul_consenso();
        tasto(&p, Key::Return);
        tasto(&p, Key::Space);
        assert!(eventi.borrow().is_empty(), "{:?}", eventi.borrow());
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        tasto(&p, Key::LeftArrow);
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), [format!("{VOCE_P} nega")]);
        // Sulla riga Ctrl+Invio non concede e non entra.
        let (p, eventi, _) = agenti_permesso_corto();
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(eventi.borrow().is_empty());
        assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (0, "my-shop, Claude"));
    }

    /// Review Focus 4: la scelta arriva su un permesso senza un gesto sul permesso. ↓ su una riga
    /// col permesso, e la riga col fuoco (sul suo «Apri il terminale») tolta che lascia il posto a
    /// una col permesso: un `consenti-compare` per ciascuno, «Nega» e «Consenti» inerti, il fuoco
    /// sulla riga (mai su «Consenti»), Invio non concede. Il testo è lungo, così il fondo non si
    /// vede all'arrivo e il riarmo contato è solo quello della scelta (un testo corto ne aggiunge
    /// un secondo, `visto-fondo`: lo prova `agenti_fondo_del_testo_riarma`).
    #[test]
    fn agenti_dettaglio_che_diventa_permesso_riarma() {
        use slint::platform::Key;
        let (p, eventi, riarmi) = agenti_col_permesso(
            vec![
                riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo),
                riga_col_permesso("pppp", "my-shop", VOCE_P, 0),
                riga_agenti("bbbb", "due", crate::TonoModuloUi::Fatto),
            ],
            vec![permesso_con_dati(VOCE_P, &"alfa ".repeat(400))],
        );
        assert_eq!(riarmi.get(), 0, "la riga scelta non è un permesso");
        tasto(&p, Key::DownArrow);
        slint::platform::update_timers_and_animations();
        assert_eq!(riarmi.get(), 1, "↓ sul permesso riarma");
        assert!(inerte(&p, "Permesso::nega"), "e si vede");
        assert!(!c_e(&p, "Consenti"), "il fondo non si è visto");
        assert_eq!(etichetta_col_fuoco(&p), "my-shop, Claude");
        tasto(&p, Key::Return);
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        assert!(eventi.borrow().is_empty());
        // Il fuoco su «Apri il terminale» di «uno»; la sua riga sparisce e il permesso prende il
        // suo posto.
        tasto(&p, Key::LeftArrow);
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::RightArrow);
        assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (1, "Apri il terminale"));
        avanza(700);
        slint::platform::update_timers_and_animations();
        let n = riarmi.get();
        p.set_elenco_righe(ModelRc::new(VecModel::from(vec![
            riga_col_permesso("pppp", "my-shop", VOCE_P, 0),
            riga_agenti("bbbb", "due", crate::TonoModuloUi::Fatto),
        ])));
        slint::platform::update_timers_and_animations();
        assert_eq!(riarmi.get(), n + 1, "il permesso al posto della riga riarma");
        assert!(inerte(&p, "Permesso::nega"));
        assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (0, "my-shop, Claude"), "il fuoco sulla riga");
        tasto(&p, Key::Return);
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        assert!(eventi.borrow().is_empty(), "{:?}", eventi.borrow());
    }

    /// Pre-flight C8: nel dettaglio di Agenti «Consenti» che compare in fondo al testo riarma
    /// (`visto-fondo` → `consenti-compare`), e nasce inerte; entrare nel permesso no (è lo stesso).
    #[test]
    fn agenti_fondo_del_testo_riarma() {
        use slint::platform::Key;
        let (p, eventi, riarmi) = agenti_col_permesso(
            vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0)],
            vec![permesso_con_dati(VOCE_P, &"alfa ".repeat(400))],
        );
        let n = riarmi.get();
        assert_eq!(n, 1, "la pagina che si apre sul permesso riarma");
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::UpArrow);
        assert_eq!(riarmi.get(), n, "entrare non riarma");
        for _ in 0..200 {
            if c_e(&p, "Consenti") {
                break;
            }
            tasto(&p, Key::DownArrow);
            lascia_girare(&p);
        }
        assert!(c_e(&p, "Consenti"), "letto il fondo, «Consenti» c'è");
        assert_eq!(riarmi.get(), n + 1, "«Consenti» comparso: riarmo");
        assert!(inerte(&p, "Permesso::altro"), "e nasce inerte");
        assert!(eventi.borrow().is_empty());
    }

    /// Fix 1 del Task 3 sulla superficie nuova (Review Focus 1): il clic che sceglie la riga col
    /// permesso, e il secondo clic di un doppio clic, non trovano «Nega» o «Consenti» sotto: i loro
    /// rettangoli interi stanno a 2 px da ogni bersaglio di prima (righe, comprese quella cliccata,
    /// e «Apri il terminale»). «Apri il permesso» non c'è più. Tornando a una riga senza permesso il
    /// suo «Apri il terminale» non nasce dove erano «Nega» e «Consenti».
    #[test]
    fn agenti_nessun_pulsante_nasce_sotto_il_clic() {
        let mut righe = vec![riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo), riga_col_permesso("pppp", "my-shop", VOCE_P, 0)];
        righe.extend((0..14).map(|i| riga_agenti(&format!("id{i}"), &format!("s{i}"), crate::TonoModuloUi::Attivo)));
        let (p, eventi, _) = agenti_col_permesso(righe, vec![permesso_con_dati(VOCE_P, "npm test")]);
        let prima = bersagli_nel_corpo(&p);
        assert!(prima.iter().any(|(n, _)| n == "Apri il terminale") && prima.iter().any(|(n, _)| n == "my-shop, Claude"), "{prima:?}");
        let (x, y) = centro(&elemento(&p, "my-shop, Claude"));
        clic_in(&p, x, y);
        lascia_girare(&p);
        clic_in(&p, x, y);
        lascia_girare(&p);
        fine_arrivo();
        let dopo = bersagli_nel_corpo(&p);
        let pulsanti: Vec<_> = dopo.iter().filter(|(n, _)| n == "Nega" || n == "Consenti").cloned().collect();
        assert_eq!(pulsanti.len(), 2, "«Nega» e «Consenti» nel dettaglio: {pulsanti:?}");
        for (n, r) in &pulsanti {
            for (m, q) in prima.iter().chain(dopo.iter().filter(|(m, _)| m != "Nega" && m != "Consenti")) {
                assert!(staccati(*r, *q, 2.0), "«{n}» {r:?} nasce sotto «{m}» {q:?}");
            }
        }
        assert!(eventi.borrow().is_empty(), "il doppio clic sulla riga ha deciso: {:?}", eventi.borrow());
        assert!(dopo.iter().chain(prima.iter()).all(|(n, _)| n != "Apri il permesso"));
        // Di nuovo una riga senza permesso: il suo pulsante non nasce sotto i pulsanti di prima.
        let (x, y) = centro(&elemento(&p, "uno, Claude"));
        clic_in(&p, x, y);
        fine_arrivo();
        let terminale = rettangolo(&elemento(&p, "Apri il terminale"));
        for (n, r) in &pulsanti {
            assert!(staccati(terminale, *r, 2.0), "«Apri il terminale» {terminale:?} nasce sotto «{n}» {r:?}");
        }
    }

    /// Dalla pillola (ridisegno F2, Task 8): la pagina Agenti chiesta, e nello stesso istante, come
    /// fa Rust alla prima scrittura della pagina, la riga del permesso scelta (`elenco-fuoco`, qui
    /// la seconda) e `entra-nel-permesso()`. Restituisce il pannello prima dell'arrivo.
    fn agenti_dalla_pillola(comando: &str) -> (Pannello, Registro, Riarmi) {
        let (p, eventi, riarmi) = agenti_all_arrivo(
            vec![riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo), riga_col_permesso("pppp", "my-shop", VOCE_P, 0)],
            vec![permesso_con_dati(VOCE_P, comando)],
        );
        p.set_elenco_fuoco(1);
        p.invoke_entra_nel_permesso(VOCE_P.into());
        (p, eventi, riarmi)
    }

    /// Ridisegno F2, Task 8 (decisione di Paolo 5): dalla pillola il permesso si apre nella pagina
    /// Agenti, sulla riga della sua sessione (anche se non è la prima), col fuoco nel dettaglio.
    /// All'arrivo un riarmo con «Nega» inerte; il fuoco vero (al primo tasto) su «Nega»; testo
    /// intero e sessione nel dettaglio; col testo lungo «Consenti» non c'è prima del fondo (né →
    /// né Ctrl+Invio lo raggiungono); dopo il fondo Invio e Spazio su «Consenti» non concedono,
    /// Ctrl+Invio esatto sì. Il clic col puntatore fermo dall'arrivo non decide (regola del Task 7).
    #[test]
    fn dalla_pillola_il_permesso_nella_pagina_agenti() {
        use slint::platform::Key;
        let (p, eventi, riarmi) = agenti_dalla_pillola(&"alfa ".repeat(400));
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_vista().as_str(), "agenti");
        assert_eq!((p.get_elenco_fuoco(), p.get_elenco_lato()), (1, 1), "la riga del permesso, il fuoco nel dettaglio");
        assert_eq!(riarmi.get(), 1, "l'arrivo sul permesso riarma");
        assert!(inerte(&p, "Permesso::nega"), "e si vede");
        fine_arrivo();
        // Il testo intero e la sessione si leggono nel dettaglio.
        let gruppo = elemento(&p, "Ti aspetta · Agenti: my-shop chiede: Comando");
        assert_eq!(
            gruppo.accessible_description().as_deref(),
            Some(format!("{}\nmy-shop", "alfa ".repeat(400)).as_str()),
            "il comando intero e la sessione per Narrator"
        );
        assert!(dentro_il_dettaglio(&parte(&p, "sessione")), "la sessione nel dettaglio");
        assert!(dentro_il_dettaglio(&gruppo), "il permesso nel dettaglio");
        // Il primo tasto accende il fuoco vero: è su «Nega» (↓ su un pulsante non fa nulla).
        tasto(&p, Key::DownArrow);
        assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (1, "Nega"));
        // Prima del fondo «Consenti» non c'è e non si raggiunge.
        assert!(!c_e(&p, "Consenti"));
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "il consenso nascosto non si raggiunge");
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(eventi.borrow().is_empty(), "concesso senza aver letto: {:?}", eventi.borrow());
        // ↑ al testo, ↓ fino al fondo: «Consenti» compare (e riarma).
        tasto(&p, Key::UpArrow);
        for _ in 0..200 {
            if c_e(&p, "Consenti") {
                break;
            }
            tasto(&p, Key::DownArrow);
            lascia_girare(&p);
        }
        assert!(c_e(&p, "Consenti"), "letto il fondo, «Consenti» c'è");
        assert_eq!(riarmi.get(), 2, "«Consenti» comparso: riarmo");
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        tasto(&p, Key::Return);
        tasto(&p, Key::Space);
        assert!(eventi.borrow().is_empty(), "Invio non concede: {:?}", eventi.borrow());
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(*eventi.borrow(), [format!("{VOCE_P} consenti")], "solo Ctrl+Invio esatto, dopo il fondo");

        // Testo corto («Consenti» subito): passati i 600 ms, un clic col puntatore fermo dall'arrivo
        // su «Nega» o su «Consenti» non decide; col puntatore mosso sopra «Nega» sì.
        let (p, eventi, _) = agenti_dalla_pillola("npm test");
        fine_arrivo();
        avanza(700);
        slint::platform::update_timers_and_animations();
        assert!(!inerte(&p, "Permesso::nega") && c_e(&p, "Consenti"));
        for nome in ["Nega", "Consenti"] {
            let (x, y) = centro(&elemento(&p, nome));
            clic_fermo(&p, x, y);
        }
        assert!(eventi.borrow().is_empty(), "un clic senza movimento ha deciso: {:?}", eventi.borrow());
        let (x, y) = centro(&elemento(&p, "Nega"));
        clic_deciso(&p, x, y);
        assert_eq!(*eventi.borrow(), [format!("{VOCE_P} nega")]);
    }

    /// Task 8, giro di correzioni 1 (I1): la guardia dell'arrivo dalla pillola (`permesso-chiesto`)
    /// vale per il primo `changed` e basta. Arrivati sul permesso di «my-shop», il fuoco va al
    /// dettaglio di «uno» («Apri il terminale»); poi la riga di «uno» sparisce e quella col fuoco
    /// diventa il permesso di «my-shop», che lì non si è scelto: il fuoco torna sulla riga (regola
    /// del Task 7, Review Focus 1 e 4), mai nel dettaglio del permesso.
    #[test]
    fn dalla_pillola_la_guardia_vale_una_volta() {
        use slint::platform::Key;
        let (p, eventi, _) = agenti_dalla_pillola("npm test");
        fine_arrivo();
        avanza(700);
        slint::platform::update_timers_and_animations();
        assert_eq!((p.get_elenco_fuoco(), p.get_elenco_lato()), (1, 1), "arrivati nel permesso");
        tasto(&p, Key::LeftArrow);
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::RightArrow);
        assert_eq!((p.get_elenco_fuoco(), p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (0, 1, "Apri il terminale"));
        p.set_elenco_righe(ModelRc::new(VecModel::from(vec![
            riga_col_permesso("pppp", "my-shop", VOCE_P, 0),
            riga_agenti("bbbb", "due", crate::TonoModuloUi::Fatto),
        ])));
        slint::platform::update_timers_and_animations();
        lascia_girare(&p);
        assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (0, "my-shop, Claude"), "il fuoco sulla riga");
        assert!(eventi.borrow().is_empty(), "{:?}", eventi.borrow());

        // Rust chiede una voce che il dettaglio non mostra (attese non allineate): nessun
        // ingresso, il fuoco resta sulla riga (revisione del Task 8, m5).
        for voce in ["claude.permesso.9", ""] {
            let (p, _, _) = agenti_all_arrivo(
                vec![riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo), riga_col_permesso("pppp", "my-shop", VOCE_P, 0)],
                vec![permesso_con_dati(VOCE_P, "npm test")],
            );
            p.set_elenco_fuoco(1);
            p.invoke_entra_nel_permesso(voce.into());
            assert_eq!((p.get_elenco_fuoco(), p.get_elenco_lato()), (1, 0), "voce «{voce}»: nessun ingresso");
            slint::platform::update_timers_and_animations();
            assert_eq!((p.get_elenco_fuoco(), p.get_elenco_lato()), (1, 0), "voce «{voce}»: dopo il `changed`");
        }
    }

    /// Ridisegno F2, Task 8 (regola M3: nessun pulsante nasce sotto il punto di un clic di prima):
    /// il clic sulla pillola cade nella sua finestra, che nel pannello aperto sta al centro della
    /// riga alta (stessa ascissa centrale, stesso bordo alto). «Nega» e «Consenti» del dettaglio,
    /// in ogni istante dell'arrivo, stanno interi sotto y = 44 + 48 (fuori dalla riga alta e dalla
    /// testata) e lontani dal rettangolo della finestra della pillola.
    #[test]
    fn dalla_pillola_nessun_pulsante_sotto_il_clic() {
        use crate::finestre::{ALTEZZA_FINESTRA_PILLOLA, LARGHEZZA_FINESTRA_PANNELLO, LARGHEZZA_FINESTRA_PILLOLA, MARGINE_AURA};
        // La finestra della pillola in coordinate del pannello: centrata, col bordo alto `MARGINE_AURA`
        // sopra quello del pannello (`posizione_pillola` contro `posizione_pannello`).
        let x0 = (LARGHEZZA_FINESTRA_PANNELLO - LARGHEZZA_FINESTRA_PILLOLA) / 2.0;
        let pillola = (x0, -MARGINE_AURA, x0 + LARGHEZZA_FINESTRA_PILLOLA, -MARGINE_AURA + ALTEZZA_FINESTRA_PILLOLA);
        let (p, _, _) = agenti_dalla_pillola("npm test");
        let mut visti = 0;
        for passo in [0, 16, 40, 80, 140, 200, 280, 420, 700] {
            avanza(passo);
            slint::platform::update_timers_and_animations();
            for nome in ["Nega", "Consenti"] {
                for e in ElementHandle::find_by_accessible_label(&p, nome) {
                    let r = rettangolo(&e);
                    assert!(r.1 >= 44.0 + 48.0 - 0.5, "«{nome}» {r:?} nella riga alta o nella testata ({passo} ms)");
                    assert!(staccati(r, pillola, 2.0), "«{nome}» {r:?} sotto la pillola {pillola:?} ({passo} ms)");
                    visti += 1;
                }
            }
        }
        assert!(c_e(&p, "Nega") && c_e(&p, "Consenti"), "i due pulsanti alla fine dell'arrivo");
        assert!(visti >= 2 * 9 - 1, "i pulsanti in ogni istante: {visti}");
    }

    /// Review Focus 1: col fuoco su «Consenti» nel dettaglio, il permesso si risolve nel terminale
    /// (la voce sparisce, la riga della sessione torna al lavoro): il fuoco torna sulla riga della
    /// stessa sessione nell'elenco, il Tab seguente non si perde, e «Apri il terminale» non nasce
    /// dov'erano «Nega» e «Consenti».
    #[test]
    fn permesso_risolto_col_fuoco_sul_dettaglio() {
        use slint::platform::Key;
        let (p, eventi, _) = agenti_sul_consenso();
        let (nega, consenti) = (rettangolo(&elemento(&p, "Nega")), rettangolo(&elemento(&p, "Consenti")));
        p.set_attese(ModelRc::new(VecModel::from(Vec::<VoceAttesaUi>::new())));
        p.set_elenco_righe(ModelRc::new(VecModel::from(vec![
            riga_agenti("pppp", "my-shop", crate::TonoModuloUi::Attivo),
            riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo),
        ])));
        slint::platform::update_timers_and_animations();
        assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (0, "my-shop, Claude"), "il fuoco sulla riga");
        let terminale = rettangolo(&elemento(&p, "Apri il terminale"));
        assert!(staccati(terminale, nega, 2.0) && staccati(terminale, consenti, 2.0), "{terminale:?} {nega:?} {consenti:?}");
        tasto(&p, Key::Tab);
        let dopo = etichetta_col_fuoco(&p);
        assert!(dopo.contains("scheda"), "il Tab seguente va alle schede: {dopo:?}");
        assert!(eventi.borrow().is_empty(), "{:?}", eventi.borrow());
    }

    /// Ridisegno F2, Task 7: la validità del permesso nel dettaglio la decide l'id. Una riga che
    /// punta a un posto delle attese dove sta un'altra voce (o fuori dalle attese) mostra il suo
    /// dettaglio, senza «Nega»; né →, né Invio, né Ctrl+Invio fanno nulla, e nessun riarmo.
    #[test]
    fn agenti_permesso_di_un_altro_non_si_mostra() {
        use slint::platform::Key;
        let (p, eventi, riarmi) = agenti_col_permesso(
            vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0), riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo)],
            vec![permesso_con_dati("claude.permesso.2", "npm test")],
        );
        let prova = |p: &Pannello| {
            assert!(!c_e(p, "Nega") && !c_e(p, "Consenti"));
            assert!(ElementHandle::find_by_element_type_name(p, "DettaglioRiga").next().is_some(), "il dettaglio della riga");
            assert!(nel_dettaglio(p, "my-shop"));
            tasto(p, Key::RightArrow);
            tasto(p, Key::Return);
            con_modificatori(p, &[Key::Control], Key::Return);
            assert_eq!(p.get_elenco_lato(), 0);
        };
        prova(&p);
        // Un posto fuori dalle attese.
        p.set_elenco_righe(ModelRc::new(VecModel::from(vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 5)])));
        slint::platform::update_timers_and_animations();
        prova(&p);
        assert!(eventi.borrow().is_empty(), "{:?}", eventi.borrow());
        assert_eq!(riarmi.get(), 0);
    }

    /// Mutazioni O e P del Task 3 sulla superficie nuova: prima del fondo «Nega» sta già al suo
    /// posto e il posto di «Consenti» (all'estremità, 8 dopo «Nega») è vuoto: un clic lì non decide.
    /// Visto il fondo «Consenti» nasce in quel posto, «Nega» non si è mosso e il clic dove era
    /// «Nega» nega.
    #[test]
    fn agenti_nega_fermo_e_posto_di_consenti_vuoto() {
        use slint::platform::Key;
        let (p, eventi, _) = agenti_col_permesso(
            vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0)],
            vec![permesso_con_dati(VOCE_P, &"alfa ".repeat(400))],
        );
        let nega = rettangolo(&elemento(&p, "Nega"));
        let posto = (nega.2 + 8.0, nega.1, nega.2 + 8.0 + (nega.2 - nega.0), nega.3);
        assert!((posto.2 - COLONNA_DETTAGLIO.2).abs() < 0.5, "il posto di «Consenti» all'estremità: {posto:?}");
        assert!(!c_e(&p, "Consenti"));
        let (cx, cy) = ((posto.0 + posto.2) / 2.0, (posto.1 + posto.3) / 2.0);
        clic_in(&p, cx, cy);
        clic_in(&p, cx, cy);
        assert!(eventi.borrow().is_empty(), "il posto vuoto di «Consenti» ha deciso: {:?}", eventi.borrow());
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::UpArrow);
        for _ in 0..200 {
            if c_e(&p, "Consenti") {
                break;
            }
            tasto(&p, Key::DownArrow);
            lascia_girare(&p);
        }
        let consenti = rettangolo(&elemento(&p, "Consenti"));
        assert_eq!(rettangolo(&elemento(&p, "Nega")), nega, "«Nega» non si è mosso");
        assert!((consenti.0 - posto.0).abs() < 0.5 && (consenti.2 - posto.2).abs() < 0.5, "«Consenti» nel suo posto: {consenti:?} {posto:?}");
        avanza(700);
        slint::platform::update_timers_and_animations();
        clic_deciso(&p, (nega.0 + nega.2) / 2.0, (nega.1 + nega.3) / 2.0);
        assert_eq!(*eventi.borrow(), [format!("{VOCE_P} nega")]);
    }

    /// I rettangoli interi (finestra) di «Nega» e «Consenti».
    fn rettangoli_dei_pulsanti(p: &Pannello) -> [(f32, f32, f32, f32); 2] {
        [rettangolo(&elemento(p, "Nega")), rettangolo(&elemento(p, "Consenti"))]
    }

    /// Scorre il testo del permesso col fuoco sul testo (↓) finché «Consenti» compare.
    fn scorri_fino_a_consenti(p: &Pannello) {
        use slint::platform::Key;
        for _ in 0..200 {
            if c_e(p, "Consenti") {
                break;
            }
            tasto(p, Key::DownArrow);
            lascia_girare(p);
        }
        assert!(c_e(p, "Consenti"), "il fondo del testo non si è raggiunto");
    }

    /// Il comando più alto del riquadro che lo contiene (il testo scorre).
    fn comando_piu_alto_del_riquadro(p: &Pannello) -> bool {
        parte(p, "comando").size().height > parte(p, "testo").size().height
    }

    /// Revisione finale F2, I1 (mutazione S26): «Consenti» non cambia posto dentro la vista, qualunque
    /// sia il testo. Il riarmo scatta solo quando «Consenti» compare (`visto-fondo`), non quando si
    /// sposta: l'unica difesa è che non si sposti mai, e lo sorveglia questo test, per tutte e due le
    /// istanze del permesso (`coda-permesso`, pulsanti in alto; `agenti-permesso`, in basso a destra).
    /// Il rettangolo intero (x, y, larghezza, altezza) di «Nega» e «Consenti» è lo stesso con un
    /// testo corto, con uno più alto del riquadro e con la stessa voce (stesso id) aggiornata sul
    /// posto con un testo più lungo.
    #[test]
    fn consenti_a_posto_fisso_col_testo_che_cambia() {
        use slint::platform::Key;
        let lungo = "alfa ".repeat(400);

        // La Coda.
        let coda = |comando: &str| {
            let (p, _) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_con_dati(VOCE_P, comando)])));
            tasto(&p, Key::Return);
            lascia_girare(&p);
            fine_arrivo();
            assert!(permesso_aperto(&p), "il permesso è aperto");
            p
        };
        let p = coda("npm test");
        assert!(!comando_piu_alto_del_riquadro(&p));
        let corto = rettangoli_dei_pulsanti(&p);
        let q = coda(&lungo);
        assert!(comando_piu_alto_del_riquadro(&q), "il testo lungo è più alto del riquadro");
        tasto(&q, Key::UpArrow);
        scorri_fino_a_consenti(&q);
        assert_eq!(rettangoli_dei_pulsanti(&q), corto, "Coda: testo lungo, «Consenti» e «Nega» al posto di prima");
        // La stessa voce, aggiornata sul posto con un testo più lungo.
        p.get_attese().set_row_data(0, permesso_con_dati(VOCE_P, &lungo));
        lascia_girare(&p);
        assert!(c_e(&p, "Consenti"), "stessa voce: «Consenti» resta (il fondo era già visto)");
        assert!(comando_piu_alto_del_riquadro(&p), "la voce aggiornata ha il testo più alto del riquadro");
        assert_eq!(rettangoli_dei_pulsanti(&p), corto, "Coda: stessa voce, testo più lungo");

        // Il dettaglio di Agenti.
        let agenti = |comando: &str| {
            agenti_col_permesso(
                vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0)],
                vec![permesso_con_dati(VOCE_P, comando)],
            )
            .0
        };
        let p = agenti("npm test");
        assert!(!comando_piu_alto_del_riquadro(&p));
        let corto = rettangoli_dei_pulsanti(&p);
        let q = agenti(&lungo);
        assert!(comando_piu_alto_del_riquadro(&q), "il testo lungo è più alto del riquadro");
        tasto(&q, Key::RightArrow);
        tasto(&q, Key::UpArrow);
        scorri_fino_a_consenti(&q);
        assert_eq!(rettangoli_dei_pulsanti(&q), corto, "Agenti: testo lungo, «Consenti» e «Nega» al posto di prima");
        p.get_attese().set_row_data(0, permesso_con_dati(VOCE_P, &lungo));
        lascia_girare(&p);
        assert!(c_e(&p, "Consenti"), "stessa voce: «Consenti» resta (il fondo era già visto)");
        assert!(comando_piu_alto_del_riquadro(&p), "la voce aggiornata ha il testo più alto del riquadro");
        assert_eq!(rettangoli_dei_pulsanti(&p), corto, "Agenti: stessa voce, testo più lungo");
    }

    /// Revisione finale F2, m1: in una riga col permesso la cosa («Chiede: Comando») conta più del
    /// nome: con un nome lungo si accorcia il nome e la cosa resta intera (prima il nome prendeva
    /// almeno metà dello spazio e la cosa diventava «Chiede: Coma…»). La misura è quella di
    /// `misura.rs` (Inter 500 a 12 px) portata al corpo 13 della cosa, con lo stesso margine.
    #[test]
    fn riga_col_permesso_non_taglia_la_cosa() {
        use crate::moduli::misura::{larghezza, Stile, MARGINE};
        let nome = "un-progetto-con-un-nome-davvero-lunghissimo";
        let (p, _, _) = agenti_col_permesso(
            vec![riga_col_permesso("pppp", nome, VOCE_P, 0)],
            vec![permesso_con_dati(VOCE_P, "npm test")],
        );
        let cosa = ElementHandle::find_by_element_id(&p, "RigaModulo::cosa-testo").next().expect("la cosa della riga");
        let serve = larghezza("Chiede: Comando", Stile::Riga) * 13.0 / 12.0 - MARGINE;
        assert!(cosa.size().width >= serve, "la cosa è tagliata: larga {} su {serve}", cosa.size().width);
        // Il nome si è accorciato: non sta intero.
        let nome_el = ElementHandle::find_by_element_id(&p, "RigaModulo::nome-testo").next().expect("il nome della riga");
        assert!(nome_el.size().width < larghezza(nome, Stile::Riga) * 13.0 / 12.0, "il nome doveva accorciarsi");
    }

    /// Revisione del Task 7, I1 (ruling: il clic vale solo col puntatore mosso). La carta Agenti al
    /// 4° posto della Panoramica: il clic sulla carta apre la pagina, e «Nega» o «Consenti» del
    /// permesso scelto nascono sotto lo stesso punto. Ripetuto lì dopo i 600 ms (fermo, o con un
    /// movimento allo stesso punto) non decide; spostato di un pixel sì. Narrator non è un
    /// puntatore: la sua azione resta com'era.
    #[test]
    fn carta_agenti_al_quarto_posto_niente_clic_ripetuto() {
        for nome in ["Consenti", "Nega"] {
            let p = pannello_panoramica(ModelRc::new(VecModel::from(vec![
                modulo("casa", "Casa", "4 luci", None),
                modulo("pc", "PC", "Tutto regolare", None),
                modulo("collegamenti", "Collegamenti", "6 link", None),
                modulo("agenti", "Agenti", "1 ti aspetta", None),
            ])));
            let eventi: Registro = Default::default();
            let e = eventi.clone();
            p.on_azione_voce(move |voce, id| e.borrow_mut().push(format!("{voce} {id}")));
            p.set_attese(ModelRc::new(VecModel::from(vec![VoceAttesaUi {
                livello: LivelloUi::Attenzione,
                ..permesso_con_dati(VOCE_P, "npm test")
            }])));
            p.set_elenco_stato(pagina_piena());
            p.set_elenco_righe(ModelRc::new(VecModel::from(vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0)])));
            fine_arrivo();
            // Dove nasceranno «Nega» e «Consenti» nel dettaglio (finestra): dentro la 4ª carta.
            let (x, y) = if nome == "Consenti" { (730.0, 248.0) } else { (610.0, 248.0) };
            let carta = rettangolo(&posti(&p)[3]);
            assert!(x > carta.0 && x < carta.2 && y > carta.1 && y < carta.3, "il punto sta nella 4ª carta: {carta:?}");
            clic_in(&p, x, y);
            assert_eq!(p.get_vista().as_str(), "agenti", "il clic sulla carta apre la pagina");
            fine_arrivo();
            avanza(700);
            slint::platform::update_timers_and_animations();
            let pulsante = elemento(&p, nome);
            let r = rettangolo(&pulsante);
            assert!(x > r.0 && x < r.2 && y > r.1 && y < r.3, "«{nome}» {r:?} è nato sotto il clic");
            clic_fermo(&p, x, y);
            clic_in(&p, x, y);
            assert!(eventi.borrow().is_empty(), "il clic ripetuto senza muovere ha deciso: {:?}", eventi.borrow());
            clic_deciso(&p, x + 2.0, y);
            let atteso = if nome == "Consenti" { "consenti" } else { "nega" };
            assert_eq!(*eventi.borrow(), [format!("{VOCE_P} {atteso}")], "mosso sopra «{nome}», il clic decide");
            // Narrator (non un puntatore) com'era.
            pulsante.invoke_accessible_default_action();
            assert_eq!(eventi.borrow().len(), 2, "l'azione di Narrator");
        }
    }

    /// Lo stesso ruling nella Coda e sulla voce della Panoramica: «Consenti» e «Nega» che compaiono
    /// sotto un puntatore fermo non prendono il clic in quel punto; dopo un movimento sì.
    #[test]
    fn coda_e_voce_niente_clic_col_puntatore_fermo() {
        use slint::platform::{Key, WindowEvent};
        let fermo_poi_mosso = |p: &Pannello, azioni: &Registro, nome: &str, atteso: &str, mostra: &dyn Fn()| {
            let (x, y) = centro(&elemento(p, nome));
            // Si nasconde, il puntatore va lì, ricompare sotto di lui.
            p.set_attese(ModelRc::new(VecModel::from(Vec::<VoceAttesaUi>::new())));
            righe_coda_da_voci(p, p.get_attese());
            slint::platform::update_timers_and_animations();
            p.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
            mostra();
            avanza(700);
            slint::platform::update_timers_and_animations();
            assert!(c_e(p, nome));
            clic_fermo(p, x, y);
            clic_in(p, x, y);
            assert!(azioni.borrow().is_empty(), "«{nome}» col puntatore fermo: {:?}", azioni.borrow());
            clic_deciso(p, x + 2.0, y);
            assert_eq!(*azioni.borrow(), [atteso], "«{nome}» dopo un movimento");
        };
        for (nome, atteso) in [("Consenti", "consenti"), ("Nega", "nega")] {
            // Coda: il permesso aperto (Invio), richiuso col puntatore fermo dove sta il pulsante.
            let (p, azioni) = pannello_in_coda(ModelRc::new(VecModel::from(vec![permesso_con_dati(VOCE_P, "npm test")])));
            tasto(&p, Key::Return);
            lascia_girare(&p);
            let pp = p.clone_strong();
            fermo_poi_mosso(&p, &azioni, nome, atteso, &|| {
                pp.set_attese(ModelRc::new(VecModel::from(vec![permesso_con_dati(VOCE_P, "npm test")])));
                righe_coda_da_voci(&pp, pp.get_attese());
                slint::platform::update_timers_and_animations();
                tasto(&pp, Key::Return);
                lascia_girare(&pp);
            });
            // La voce della Panoramica (testo intero: «Consenti» c'è nella voce).
            let (p, azioni) = panoramica_con_voci(ModelRc::new(VecModel::from(vec![permesso_corto()])));
            let pp = p.clone_strong();
            fermo_poi_mosso(&p, &azioni, nome, atteso, &|| {
                pp.set_attese(ModelRc::new(VecModel::from(vec![permesso_corto()])));
                slint::platform::update_timers_and_animations();
            });
        }
    }

    /// La Panoramica con la carta Agenti al 4° posto, aperta col clic sulla carta nel punto dove
    /// nasce `nome` («Nega» o «Consenti») del permesso scelto, passati 700 ms. Restituisce il punto.
    fn carta_agenti_aperta_su(nome: &str) -> (Pannello, Registro, f32, f32) {
        let p = pannello_panoramica(ModelRc::new(VecModel::from(vec![
            modulo("casa", "Casa", "4 luci", None),
            modulo("pc", "PC", "Tutto regolare", None),
            modulo("collegamenti", "Collegamenti", "6 link", None),
            modulo("agenti", "Agenti", "1 ti aspetta", None),
        ])));
        let eventi: Registro = Default::default();
        let e = eventi.clone();
        p.on_azione_voce(move |voce, id| e.borrow_mut().push(format!("{voce} {id}")));
        p.set_attese(ModelRc::new(VecModel::from(vec![VoceAttesaUi { livello: LivelloUi::Attenzione, ..permesso_con_dati(VOCE_P, "npm test") }])));
        p.set_elenco_stato(pagina_piena());
        p.set_elenco_righe(ModelRc::new(VecModel::from(vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0)])));
        fine_arrivo();
        let (x, y) = if nome == "Consenti" { (730.0, 248.0) } else { (610.0, 248.0) };
        clic_in(&p, x, y);
        assert_eq!(p.get_vista().as_str(), "agenti");
        fine_arrivo();
        avanza(700);
        slint::platform::update_timers_and_animations();
        let r = rettangolo(&elemento(&p, nome));
        assert!(x > r.0 && x < r.2 && y > r.1 && y < r.3, "«{nome}» {r:?} è nato sotto il clic");
        (p, eventi, x, y)
    }

    /// Ri-revisione 2 del Task 7, I1-bis: Slint manda un movimento finto (a pulsante alzato) nel
    /// punto di ogni rilascio. Nello scenario della carta al 4° posto: un clic che trema (premuto
    /// fermo, +1 px a pulsante premuto, rilasciato) e poi un clic fermo non decidono; nemmeno due
    /// tocchi in punti appena diversi e un terzo. Un passaggio vero a pulsante alzato sì.
    #[test]
    fn carta_agenti_clic_che_trema_non_decide() {
        use slint::platform::{PointerEventButton, WindowEvent};
        for (nome, atteso) in [("Consenti", "consenti"), ("Nega", "nega")] {
            let (p, eventi, x, y) = carta_agenti_aperta_su(nome);
            let punto = |x: f32| slint::LogicalPosition::new(x, y);
            p.window().dispatch_event(WindowEvent::PointerPressed { position: punto(x), button: PointerEventButton::Left });
            p.window().dispatch_event(WindowEvent::PointerMoved { position: punto(x + 1.0) });
            p.window().dispatch_event(WindowEvent::PointerReleased { position: punto(x + 1.0), button: PointerEventButton::Left });
            clic_fermo(&p, x + 1.0, y);
            assert!(eventi.borrow().is_empty(), "«{nome}»: clic che trema poi fermo ha deciso: {:?}", eventi.borrow());
            // Tre tocchi (pressione e rilascio, nessun movimento a pulsante alzato) in punti appena diversi.
            clic_fermo(&p, x + 2.0, y);
            clic_fermo(&p, x + 3.0, y);
            clic_fermo(&p, x + 3.0, y);
            assert!(eventi.borrow().is_empty(), "«{nome}»: tocchi in punti diversi hanno deciso: {:?}", eventi.borrow());
            // Un passaggio vero sopra il pulsante, poi il clic.
            p.window().dispatch_event(WindowEvent::PointerMoved { position: punto(x + 6.0) });
            clic_in(&p, x + 8.0, y);
            assert_eq!(*eventi.borrow(), [format!("{VOCE_P} {atteso}")], "«{nome}» dopo un passaggio vero");
        }
    }

    /// Ruling del Task 7, I1-bis: conta solo un movimento a pulsante del mouse alzato. Premuto sul
    /// punto fermo, trascinato di 1 px e rilasciato (un secondo clic un po' tremolante) non decide,
    /// né su «Consenti» né su «Nega»; un passaggio sopra il pulsante e poi il clic sì.
    #[test]
    fn pressione_trascinata_non_e_un_gesto() {
        use slint::platform::{PointerEventButton, WindowEvent};
        for (nome, atteso) in [("Consenti", "consenti"), ("Nega", "nega")] {
            let (p, eventi, _) = agenti_permesso_corto();
            let (x, y) = centro(&elemento(&p, nome));
            let punto = |x: f32| slint::LogicalPosition::new(x, y);
            p.window().dispatch_event(WindowEvent::PointerPressed { position: punto(x), button: PointerEventButton::Left });
            p.window().dispatch_event(WindowEvent::PointerMoved { position: punto(x + 1.0) });
            p.window().dispatch_event(WindowEvent::PointerMoved { position: punto(x + 2.0) });
            p.window().dispatch_event(WindowEvent::PointerReleased { position: punto(x + 2.0), button: PointerEventButton::Left });
            clic_fermo(&p, x + 2.0, y);
            assert!(eventi.borrow().is_empty(), "«{nome}» trascinato a pulsante premuto: {:?}", eventi.borrow());
            clic_deciso(&p, x + 4.0, y);
            assert_eq!(*eventi.borrow(), [format!("{VOCE_P} {atteso}")], "«{nome}» dopo un passaggio a pulsante alzato");
        }
    }

    /// Ruling del Task 7, I1: il movimento vale per la voce sulla quale è stato fatto. Deciso A
    /// col clic, B prende il suo posto sotto il puntatore fermo: il clic ripetuto non decide B.
    #[test]
    fn voce_nuova_sotto_il_puntatore_fermo_riparte() {
        let b = || VoceAttesaUi { id: "p2".into(), ..permesso_corto() };
        let voci = std::rc::Rc::new(VecModel::from(vec![permesso_corto(), b()]));
        let (p, azioni) = panoramica_con_voci(ModelRc::from(voci.clone()));
        avanza(700);
        slint::platform::update_timers_and_animations();
        let (x, y) = centro(&elemento(&p, "Consenti"));
        clic_deciso(&p, x, y);
        assert_eq!(*azioni.borrow(), ["consenti"]);
        voci.remove(0);
        slint::platform::update_timers_and_animations();
        avanza(700);
        slint::platform::update_timers_and_animations();
        assert!(c_e(&p, "Consenti"), "B al posto di A");
        clic_fermo(&p, x, y);
        clic_in(&p, x, y);
        assert_eq!(azioni.borrow().len(), 1, "B deciso col puntatore fermo: {:?}", azioni.borrow());
        clic_deciso(&p, x + 2.0, y);
        assert_eq!(azioni.borrow().len(), 2);
    }

    /// Revisione del Task 7, m1: un permesso che ne sostituisce un altro col fuoco su «Nega» nel
    /// dettaglio: riarmo, il fuoco torna sulla riga (mai sul «Nega» della richiesta nuova senza
    /// averla scelta), Invio porta su «Nega» del nuovo e solo il secondo Invio nega.
    #[test]
    fn agenti_permesso_sostituito_col_fuoco_su_nega() {
        use slint::platform::Key;
        let (p, eventi, riarmi) = agenti_col_permesso(
            vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0)],
            vec![permesso_con_dati(VOCE_P, &"alfa ".repeat(400))],
        );
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        let n = riarmi.get();
        let altro = "claude.permesso.2";
        p.set_attese(ModelRc::new(VecModel::from(vec![permesso_con_dati(altro, &"beta ".repeat(400))])));
        p.set_elenco_righe(ModelRc::new(VecModel::from(vec![riga_col_permesso("pppp", "my-shop", altro, 0)])));
        slint::platform::update_timers_and_animations();
        assert_eq!(riarmi.get(), n + 1, "il permesso nuovo riarma");
        assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (0, "my-shop, Claude"), "il fuoco sulla riga");
        tasto(&p, Key::Return);
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        assert!(eventi.borrow().is_empty());
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), [format!("{altro} nega")]);
    }

    /// Revisione del Task 4, m3: «Nega» è inerte nell'istante stesso dell'incremento, senza un giro
    /// del ciclo d'eventi in mezzo (nessun `dispatch_event`, nessun `update_timers_and_animations`):
    /// non aspetta il `changed` dell'`Inerzia`.
    #[test]
    fn inerte_nell_istante_dell_incremento() {
        let (p, _, _) = agenti_permesso_corto();
        let nega = ElementHandle::find_by_element_id(&p, "Permesso::nega").next().expect("«Nega»");
        assert_eq!(nega.accessible_enabled(), Some(true));
        assert!(!p.get_inerte());
        p.set_armamenti(p.get_armamenti() + 1);
        assert!(p.get_inerte(), "il pannello inerte subito");
        assert_eq!(nega.accessible_enabled(), Some(false), "«Nega» inerte subito");
    }

    /// RC-57, riscritto dal Giro grafico (Task 7, A18): il dettaglio non ha nessuna nota sotto il
    /// pulsante «Apri l'ultimo terminale»: la riga che la portasse (non più prodotta da Rust) non la
    /// mostra comunque, perché il testo è vuoto.
    #[test]
    fn agenti_ultimo_terminale_senza_nota() {
        let (p, _) = pannello_agenti(pagina_piena(), vec![riga_agenti("a", "uno", crate::TonoModuloUi::Fatto)]);
        assert!(!c_e(&p, "Apre l'ultimo terminale usato"));
        assert!(!c_e(&p, "Apre la finestra del terminale, non la scheda"));
    }

    /// Due sessioni nella stessa cartella («bin») si distinguono dal titolo della scheda: il
    /// dettaglio porta il titolo come nome e la cartella sotto; le righe hanno ognuna il suo nome
    /// per Narrator.
    #[test]
    fn agenti_titolo_e_cartella() {
        let con_titolo = |id: &str, titolo: &str| crate::RigaModuloUi {
            sotto: "bin".into(),
            narratore: format!("{titolo}, Claude, Fatto").into(),
            ..riga_agenti(id, titolo, crate::TonoModuloUi::Fatto)
        };
        let righe = vec![con_titolo("a", "Sistemare il restyle"), con_titolo("b", "Aggiornare i test"), riga_agenti("c", "bin", crate::TonoModuloUi::Fatto)];
        let (p, _) = pannello_agenti(pagina_piena(), righe);
        assert!(nel_dettaglio(&p, "Sistemare il restyle") && nel_dettaglio(&p, "bin"));
        elemento(&p, "Aggiornare i test, Claude, Fatto").invoke_accessible_default_action();
        assert!(nel_dettaglio(&p, "Aggiornare i test") && nel_dettaglio(&p, "bin"));
        elemento(&p, "bin, Claude").invoke_accessible_default_action();
        assert!(nel_dettaglio(&p, "bin"));
        assert_eq!(ElementHandle::find_by_accessible_label(&p, "bin").count(), 1, "senza titolo la cartella non si ripete sotto");
    }

    /// Un limite a barra come lo scrive `pagina_agenti::sintesi`.
    fn limite_agenti(fornitore: &str, nome: &str, percento: u32, caldo: bool, azzera: &str) -> crate::LimiteUi {
        crate::LimiteUi {
            presente: true,
            fornitore: fornitore.into(),
            nome: nome.into(),
            frazione: percento as f32 / 100.0,
            testo: format!("{percento} %").into(),
            caldo,
            vecchio: false,
            narratore: format!("Claude, limite {nome}, {percento} %, {azzera}").into(),
        }
    }

    fn sintesi_agenti(con_chiave: bool) -> crate::SintesiUi {
        crate::SintesiUi {
            tono: crate::TonoModuloUi::Attivo,
            titolo: "1 al lavoro".into(),
            sotto: "3 sessioni".into(),
            l1: limite_agenti("Claude", "5 ore", 34, false, "si azzera alle 14:30"),
            l2: limite_agenti("", "7 giorni", 61, true, "si azzera mercoledì alle 14:30"),
            spesa: if con_chiave { "412,80 $" } else { "" }.into(),
            spesa_nota: if con_chiave { "aggiornato alle 16:02" } else { "" }.into(),
            // Senza chiave, con Claude collegato, il collegamento breve al posto della nota grigia.
            azione_id: if con_chiave { crate::moduli::pagina_agenti::DETTAGLI } else { crate::moduli::pagina_agenti::CHIAVE }.into(),
            azione_testo: if con_chiave { "Dettagli" } else { "Spesa: aggiungi la chiave ›" }.into(),
            azione_nome: if con_chiave { "" } else { "Spesa: aggiungi la chiave" }.into(),
            azione_primaria: false,
            azione_icona: Default::default(),
            azione2_id: "".into(),
            azione2_testo: "".into(),
        }
    }

    /// Paolo: limiti e spesa nella sintesi, come barre col numero; spesa e «Dettagli» lì. Due
    /// limiti col nome per Narrator; nessun limite = nessun elemento (mai «0 %» né barre vuote);
    /// senza la chiave né spesa né «Dettagli».
    #[test]
    fn agenti_sintesi_limiti_e_spesa() {
        let (p, _) = pannello_agenti(pagina_piena(), tre_righe_agenti());
        p.set_elenco_sintesi(sintesi_agenti(true));
        assert!(c_e(&p, "1 al lavoro") && c_e(&p, "3 sessioni"));
        for nome in ["Claude, limite 5 ore, 34 %, si azzera alle 14:30", "Claude, limite 7 giorni, 61 %, si azzera mercoledì alle 14:30"] {
            let l = elemento(&p, nome);
            assert_eq!(l.accessible_role(), Some(AccessibleRole::Text), "{nome}");
            let (_, a, _, b) = rettangolo(&l);
            assert!(a >= 44.0 - 0.5 && b <= 44.0 + 40.0 + 0.5, "{nome} nella testata: {a} {b}");
        }
        let spesa = elemento(&p, "Spesa API del mese");
        assert_eq!(spesa.accessible_value().as_deref(), Some("412,80 $"));
        assert_eq!(spesa.accessible_description().as_deref(), Some("aggiornato alle 16:02"));
        assert_eq!(elemento(&p, "Dettagli").accessible_role(), Some(AccessibleRole::Button));

        // Nessun limite: nessun elemento di limite, nessuno «0 %».
        p.set_elenco_sintesi(crate::SintesiUi { l1: Default::default(), l2: Default::default(), ..sintesi_agenti(true) });
        let limiti = i_slint_backend_testing::ElementQuery::from_root(&p)
            .match_descendants()
            .match_predicate(|e| e.accessible_label().is_some_and(|l| l.contains("limite")) || e.accessible_label().is_some_and(|l| l.contains("0 %")))
            .find_all();
        assert!(limiti.is_empty(), "{:?}", limiti.iter().map(|e| e.accessible_label()).collect::<Vec<_>>());
        assert!(ElementHandle::find_by_element_type_name(&p, "LimiteBarra").next().is_none());
        // Senza la chiave (A14 del Giro grafico): niente «Dettagli» e niente nota grigia al posto
        // dell'importo, ma il collegamento breve «Spesa: aggiungi la chiave ›». Con la chiave ma senza
        // dati: «nessun dato», tenue, che Narrator legge come valore, nella testata a destra dei
        // limiti, senza sovrapporsi, accanto a «Dettagli».
        p.set_elenco_sintesi(sintesi_agenti(false));
        assert!(!c_e(&p, "Dettagli"));
        assert!(c_e(&p, "Spesa: aggiungi la chiave"), "il nome per Narrator");
        assert!(!c_e(&p, "Spesa: aggiungi la chiave ›"), "senza la freccia");
        assert!(!c_e(&p, "Spesa API del mese"), "nessuna nota grigia senza chiave");
        let nota_al_posto = |p: &Pannello, nota: &str| {
            let spesa = elemento(p, "Spesa API del mese");
            assert_eq!(spesa.accessible_value().as_deref(), Some(nota));
            let s = rettangolo(&spesa);
            assert!(s.0 >= 34.0 - 0.5 && s.2 <= 34.0 + 752.0 + 0.5 && s.1 >= 44.0 - 0.5 && s.3 <= 44.0 + 40.0 + 0.5, "nella testata: {s:?}");
            for e in spesa.query_descendants().find_all() {
                let t = rettangolo(&e);
                assert!(t.0 >= s.0 - 0.5 && t.2 <= s.2 + 0.5 && t.1 >= s.1 - 0.5 && t.3 <= s.3 + 0.5, "il testo della nota esce: {t:?} {s:?}");
            }
            let limite = rettangolo(&elemento(p, "Claude, limite 7 giorni, 61 %, si azzera mercoledì alle 14:30"));
            assert!(limite.2 <= s.0 + 0.5, "dopo i limiti, senza sovrapporsi: {limite:?} {s:?}");
            let titolo = rettangolo(&elemento(p, "1 al lavoro"));
            assert!(titolo.2 <= rettangolo(&elemento(p, "Claude, limite 5 ore, 34 %, si azzera alle 14:30")).0 + 0.5);
        };
        p.set_elenco_sintesi(crate::SintesiUi { spesa: "".into(), spesa_nota: "nessun dato".into(), ..sintesi_agenti(true) });
        nota_al_posto(&p, "nessun dato");
        assert!(c_e(&p, "Dettagli"));
    }

    /// Ridisegno F3, Task 4a: l'azione primaria della testata è bianca e porta la sua icona, ma solo
    /// se c'è un'azione primaria (testo non vuoto e `azione-primaria`), mai in base all'immagine: le
    /// azioni di Agenti e le secondarie portano l'icona «nessuna» (un SVG che non disegna nulla) e
    /// non cambiano né larghezza né posto; senza azione il titolo sta dove stava.
    #[test]
    fn testata_azione_primaria_con_icona_solo_se_c_e_l_azione() {
        let (p, _) = pannello_agenti(pagina_piena(), tre_righe_agenti());
        let icona = crate::pannello::icona;
        let immagini_nel = |r: (f32, f32, f32, f32)| {
            ElementHandle::find_by_element_type_name(&p, "Image")
                .filter(|i| {
                    let q = rettangolo(i);
                    q.0 >= r.0 - 0.5 && q.2 <= r.2 + 0.5 && q.1 >= r.1 - 0.5 && q.3 <= r.3 + 0.5
                })
                .count()
        };
        let nuda = |testo: &str, primaria: bool, immagine: &str| crate::SintesiUi {
            l1: Default::default(),
            l2: Default::default(),
            spesa: "".into(),
            spesa_nota: "".into(),
            azione_testo: testo.into(),
            azione_primaria: primaria,
            azione_icona: icona(immagine),
            ..sintesi_agenti(true)
        };
        // Senza azione: nessun pulsante, il titolo al suo posto (x 34 + occhietti 24).
        p.set_elenco_sintesi(nuda("", false, "nessuna"));
        let titolo_senza = rettangolo(&elemento(&p, "1 al lavoro"));
        assert_eq!(titolo_senza.0, 34.0 + 24.0, "il titolo dopo gli occhietti");
        // Una primaria senza testo non è un'azione: né pulsante né icona, titolo fermo.
        for immagine in ["luce", "nessuna"] {
            p.set_elenco_sintesi(nuda("", true, immagine));
            assert!(!c_e(&p, "Spegni tutte"));
            assert_eq!(rettangolo(&elemento(&p, "1 al lavoro")), titolo_senza, "primaria senza testo ({immagine}): il titolo non si sposta");
        }
        // Un'azione secondaria (come «Dettagli»): la stessa larghezza con l'icona vera e con
        // «nessuna», nessuna immagine nel pulsante.
        p.set_elenco_sintesi(nuda("Spegni tutte", false, "nessuna"));
        let secondaria = rettangolo(&elemento(&p, "Spegni tutte"));
        assert_eq!(immagini_nel(secondaria), 0, "una secondaria non ha icona");
        p.set_elenco_sintesi(nuda("Spegni tutte", false, "luce"));
        assert_eq!(rettangolo(&elemento(&p, "Spegni tutte")), secondaria, "l'immagine non decide: stessa misura");
        assert_eq!(immagini_nel(secondaria), 0, "una secondaria non ha icona nemmeno se l'immagine c'è");
        // La primaria: l'icona dentro il pulsante, più largo dello spazio dell'icona, sempre a
        // destra del corpo e con l'icona che non esce dal pulsante.
        p.set_elenco_sintesi(nuda("Spegni tutte", true, "luce"));
        let primaria = rettangolo(&elemento(&p, "Spegni tutte"));
        assert_eq!(immagini_nel(primaria), 1, "la primaria porta la sua icona");
        assert!((primaria.2 - primaria.0) - (secondaria.2 - secondaria.0) >= 20.0, "il pulsante fa posto all'icona: {primaria:?} contro {secondaria:?}");
        assert!((primaria.2 - (34.0 + 752.0)).abs() < 0.5, "il pulsante resta a destra del corpo: {primaria:?}");
        assert_eq!(rettangolo(&elemento(&p, "1 al lavoro")).0, titolo_senza.0, "il titolo non si sposta con l'azione");
        // Il testo non è coperto dall'icona: il pulsante si legge come prima.
        assert_eq!(elemento(&p, "Spegni tutte").accessible_role(), Some(AccessibleRole::Button));
        // Tolta l'azione, il titolo e le immagini della testata tornano com'erano.
        p.set_elenco_sintesi(nuda("", true, "luce"));
        assert_eq!(rettangolo(&elemento(&p, "1 al lavoro")), titolo_senza);
        assert_eq!(immagini_nel((34.0, 44.0, 34.0 + 752.0, 44.0 + 40.0)), 0, "nessuna immagine nella testata senza azione");
    }

    /// Ridisegno F3, Task 4a (spazio del titolo): alla larghezza vera della pagina (752) un titolo
    /// lungo ha almeno `SPAZIO_R1` px di spazio anche col gruppo di destra più largo che le pagine
    /// possono avere: se non ci sta si stringe il gruppo (prima le barre dei limiti, poi l'importo),
    /// non lo spazio che il registro garantisce ai `fatto`. I casi sono quelli veri: Agenti con due
    /// limiti, la spesa e «Dettagli» (nessuna icona), e un'azione primaria con l'icona accanto ai
    /// due limiti. Il caso con anche la spesa non esiste (Agenti non ha un'azione primaria, Casa
    /// non ha limiti né spesa) e non ci starebbe: due limiti senza barre, la spesa e «Spegni tutte»
    /// con l'icona fanno 410 px, il gruppo ne può avere 392.
    #[test]
    fn testata_lascia_spazio_al_titolo_col_gruppo_piu_largo() {
        use crate::moduli::misura::SPAZIO_R1;
        let (p, _) = pannello_agenti(pagina_piena(), tre_righe_agenti());
        let lungo = "W".repeat(60);
        let corpo_a_destra = 34.0 + 752.0;
        for (azione, primaria, icona, spesa) in [
            ("Dettagli", false, "nessuna", "412,80 $"),
            ("Dettagli", false, "nessuna", "12.345,67 $"),
            ("Spegni tutte", true, "luce", ""),
        ] {
            p.set_elenco_sintesi(crate::SintesiUi {
                titolo: lungo.as_str().into(),
                sotto: "".into(),
                spesa: spesa.into(),
                spesa_nota: "".into(),
                azione_testo: azione.into(),
                azione_primaria: primaria,
                azione_icona: crate::pannello::icona(icona),
                ..sintesi_agenti(true)
            });
            let titolo = rettangolo(&elemento(&p, lungo.as_str()));
            let spazio = titolo.2 - titolo.0;
            assert!(spazio >= SPAZIO_R1, "«{azione}», spesa «{spesa}»: il titolo ha {spazio} px, ne servono {SPAZIO_R1}");
            // E il gruppo di destra sta ancora tutto dentro il corpo, senza sovrapporsi al titolo.
            let a = rettangolo(&elemento(&p, azione));
            let primo_limite = rettangolo(&elemento(&p, "Claude, limite 5 ore, 34 %, si azzera alle 14:30"));
            assert!(a.2 <= corpo_a_destra + 0.5, "«{azione}», spesa «{spesa}»: il pulsante esce dal corpo: {a:?}");
            assert!(titolo.2 <= primo_limite.0 + 0.5, "«{azione}», spesa «{spesa}»: titolo e limiti si sovrappongono: {titolo:?} {primo_limite:?}");
            // Il gruppo si stringe sulle barre, non sull'importo: «412,80 $» resta intero (8 cifre
            // mono da 7,2 px: 57,6).
            if spesa == "412,80 $" {
                let importo = rettangolo(&elemento(&p, "Spesa API del mese"));
                assert!(importo.2 - importo.0 >= 57.0, "l'importo non si accorcia per le barre: {importo:?}");
            }
        }
        // Con poco da dire il gruppo resta intero: un titolo breve non toglie nulla alle barre.
        p.set_elenco_sintesi(sintesi_agenti(true));
        let barra = |nome: &str| rettangolo(&elemento(&p, nome));
        let (l1, l2) = (barra("Claude, limite 5 ore, 34 %, si azzera alle 14:30"), barra("Claude, limite 7 giorni, 61 %, si azzera mercoledì alle 14:30"));
        assert!(l1.2 - l1.0 > 150.0 && l2.2 - l2.0 > 120.0, "barre intere col titolo corto: {l1:?} {l2:?}");
    }

    /// «Dettagli» sta nella testata: ↑ dalla prima riga ci arriva, Invio apre le schede delle API,
    /// ↓ torna alla riga; con Narrator e col clic fa lo stesso. Senza la chiave non c'è e ↑ resta.
    #[test]
    fn dettagli_da_tastiera_e_da_narrator() {
        use slint::platform::Key;
        let (p, eventi) = pannello_agenti(pagina_piena(), tre_righe_agenti());
        // Claude non collegato: nessuna azione nella testata, ↑ resta sulla riga.
        let senza_azione = || crate::SintesiUi { azione_id: "".into(), azione_testo: "".into(), ..sintesi_agenti(false) };
        p.set_elenco_sintesi(senza_azione());
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["agenti agenti.terminale aaaa"], "senza azione ↑ resta sulla riga");
        // Collegato ma senza chiave: ↑ porta al collegamento breve, che apre le Impostazioni.
        p.set_elenco_sintesi(sintesi_agenti(false));
        tasto(&p, Key::UpArrow);
        assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (-1, "Spesa: aggiungi la chiave"));
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.chiave"));
        tasto(&p, Key::DownArrow);
        eventi.borrow_mut().truncate(1);
        p.set_elenco_sintesi(sintesi_agenti(true));
        tasto(&p, Key::UpArrow);
        assert_eq!((p.get_elenco_lato(), etichetta_col_fuoco(&p).as_str()), (-1, "Dettagli"));
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.dettagli"));
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.terminale aaaa"));
        elemento(&p, "Dettagli").invoke_accessible_default_action();
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.dettagli"));
        // La chiave tolta col fuoco su «Dettagli»: il fuoco torna sulla riga, non si perde.
        tasto(&p, Key::UpArrow);
        p.set_elenco_sintesi(senza_azione());
        // I `changed` girano al giro seguente del ciclo d'eventi.
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), "uno, Claude");
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "due, Claude", "il tasto seguente non si perde");
    }

    /// Scollegato ma con la chiave: «Collega» nel corpo e «Dettagli» nella testata; ↑ e ↓ passano
    /// dall'uno all'altro.
    #[test]
    fn dettagli_anche_da_scollegato() {
        use slint::platform::Key;
        let (p, eventi) = pannello_agenti(crate::moduli::pagina_agenti::stato_con_aggiornamento(false, 0, None), vec![]);
        p.set_elenco_sintesi(sintesi_agenti(true));
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["agenti agenti.collega"]);
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.dettagli"));
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("agenti agenti.collega"));
    }

    /// Il colore che domina (più punti) in un rettangolo della foto, fra quelli lontani dal nero
    /// e dai grigi: il segno colorato.
    fn ha_il_colore(foto: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, scala: f32, r: (f32, f32, f32, f32), colore: (u8, u8, u8)) -> bool {
        let (x0, y0, x1, y1) = ((r.0 * scala) as usize, (r.1 * scala) as usize, (r.2 * scala) as usize, (r.3 * scala) as usize);
        (y0..y1).any(|y| {
            (x0..x1).any(|x| {
                let px = foto.as_slice()[y * foto.width() as usize + x];
                px.r.abs_diff(colore.0) <= 12 && px.g.abs_diff(colore.1) <= 12 && px.b.abs_diff(colore.2) <= 12
            })
        })
    }

    fn rgb_del_token(nome: &str) -> (u8, u8, u8) {
        let c = super::colore_del_token(&super::tema_slint(), nome);
        (u8::from_str_radix(&c[1..3], 16).unwrap(), u8::from_str_radix(&c[3..5], 16).unwrap(), u8::from_str_radix(&c[5..7], 16).unwrap())
    }

    /// F1 Task 10: la riga in errore è rosa (`Tema.errore`), non blu (`guarda`): occhietti nella
    /// riga e capsula nel dettaglio, nel disegno vero.
    #[test]
    fn agenti_riga_in_errore_e_rosa() {
        super::piattaforma_che_disegna();
        let errore = crate::RigaModuloUi { cosa: "Limite raggiunto".into(), ..riga_agenti("e", "in-errore", crate::TonoModuloUi::Errore) };
        let (p, _) = pannello_agenti(pagina_piena(), vec![errore]);
        let foto = p.window().take_snapshot().expect("il disegno del pannello");
        let scala = foto.width() as f32 / p.window().size().to_logical(p.window().scale_factor()).width;
        let (rosa, blu) = (rgb_del_token("caldo-3"), rgb_del_token("petalo-3"));
        let (x0, y0, _, y1) = rettangolo(&elemento(&p, "in-errore, Claude"));
        let occhi = (x0 + 8.0, y0 + 8.0, x0 + 32.0, y1 - 8.0);
        assert!(ha_il_colore(&foto, scala, occhi, rosa), "occhietti della riga rosa");
        assert!(!ha_il_colore(&foto, scala, occhi, blu), "non blu");
        // La capsula in alto nel dettaglio (occhietti e parola).
        let capsula = (34.0 + 346.0, 44.0 + 48.0, 34.0 + 346.0 + 120.0, 44.0 + 48.0 + 32.0);
        assert!(ha_il_colore(&foto, scala, capsula, rosa), "capsula del dettaglio rosa");
        assert!(!ha_il_colore(&foto, scala, capsula, blu));
    }

    /// Review Focus 2: 16 sessioni con nomi di 80 caratteri, sintesi lunga e spesa larga. Nessun
    /// testo esce dalla sua colonna; nella testata il sotto si accorcia per primo, poi il titolo,
    /// mai il gruppo di destra (nessuna sovrapposizione); il nome intero resta per Narrator.
    #[test]
    fn agenti_testi_lunghi_con_ellissi() {
        let lungo = |i: usize| -> String { format!("{i:02} Riscrivere il modulo dei pagamenti con la nuova API e i test di ").chars().cycle().take(80).collect() };
        let righe: Vec<_> = (0..16)
            .map(|i| crate::RigaModuloUi {
                cosa: "Chiede: un comando con un nome davvero molto lungo".into(),
                valore: "12:34:56".into(),
                sotto: "una-cartella-dal-nome-davvero-molto-lungo-che-non-finisce".into(),
                ..riga_agenti(&format!("id{i}"), &lungo(i), crate::TonoModuloUi::Attivo)
            })
            .collect();
        let (p, _) = pannello_agenti(pagina_piena(), righe);
        p.set_elenco_sintesi(crate::SintesiUi {
            titolo: "16 al lavoro, e un titolo che non ci sta mai per intero nella testata".into(),
            sotto: "16 sessioni e un sotto-testo lungo che deve accorciarsi per primo".into(),
            spesa: "12.345.678,90 $".into(),
            ..sintesi_agenti(true)
        });
        let dentro = |e: &ElementHandle, r: (f32, f32, f32, f32)| {
            let q = rettangolo(e);
            q.0 >= r.0 - 0.5 && q.2 <= r.2 + 0.5 && q.1 >= r.1 - 0.5 && q.3 <= r.3 + 0.5
        };
        let pieni = |radice: &ElementHandle| -> Vec<ElementHandle> {
            radice.query_descendants().find_all().into_iter().filter(|e| e.size().width > 0.0 && e.size().height > 0.0).collect()
        };
        // Ogni riga: tutto dentro la riga, e la riga dentro la colonna (x 34..364).
        for riga in ElementHandle::find_by_element_type_name(&p, "RigaModulo") {
            let r = rettangolo(&riga);
            assert!(r.0 >= 34.0 - 0.5 && r.2 <= 34.0 + 330.0 + 0.5, "riga fuori dalla colonna: {r:?}");
            for e in pieni(&riga) {
                assert!(dentro(&e, r), "«{:?}» esce dalla riga: {:?} {r:?}", e.type_name(), rettangolo(&e));
            }
        }
        // Il dettaglio: tutto fra x 380 e 786, dentro il corpo.
        let dettaglio = ElementHandle::find_by_element_type_name(&p, "DettaglioRiga").next().expect("dettaglio");
        let colonna = (34.0 + 346.0, 44.0 + 48.0, 34.0 + 752.0, 44.0 + 224.0);
        assert!(dentro(&dettaglio, colonna), "{:?}", rettangolo(&dettaglio));
        for e in pieni(&dettaglio) {
            if e.type_name().as_deref() == Some("Anello") {
                continue;
            }
            assert!(dentro(&e, colonna), "«{:?}» {:?} esce dal dettaglio", e.accessible_label(), rettangolo(&e));
        }
        // Il nome intero per Narrator: nella riga (il suo nome) e nel dettaglio (il testo).
        assert!(c_e(&p, &format!("{}, Claude", lungo(0))));
        assert!(nel_dettaglio(&p, &lungo(0)));
        // La testata: titolo e sotto finiscono prima del gruppo di destra (limiti, spesa,
        // «Dettagli»), che resta tutto dentro il corpo e senza sovrapposizioni.
        let destra: Vec<(f32, f32, f32, f32)> = [
            "Claude, limite 5 ore, 34 %, si azzera alle 14:30",
            "Claude, limite 7 giorni, 61 %, si azzera mercoledì alle 14:30",
            "Spesa API del mese",
            "Dettagli",
        ]
        .iter()
        .map(|n| rettangolo(&elemento(&p, n)))
        .collect();
        for w in destra.windows(2) {
            assert!(w[0].2 <= w[1].0 + 0.5, "gruppo di destra sovrapposto: {w:?}");
        }
        assert!(destra.last().unwrap().2 <= 34.0 + 752.0 + 0.5, "«Dettagli» dentro il corpo");
        let titolo = rettangolo(&elemento(&p, "16 al lavoro, e un titolo che non ci sta mai per intero nella testata"));
        assert!(titolo.2 <= destra[0].0 + 0.5 && titolo.2 > titolo.0 + 40.0, "titolo accorciato prima dei limiti: {titolo:?} {:?}", destra[0]);
        let sotto = ElementHandle::find_by_accessible_label(&p, "16 sessioni e un sotto-testo lungo che deve accorciarsi per primo").next();
        if let Some(sotto) = sotto {
            let s = rettangolo(&sotto);
            assert!(s.2 <= destra[0].0 + 0.5 && s.0 >= titolo.2 - 0.5, "sotto fra titolo e limiti: {s:?}");
        }
    }

    /// Lo scheletro della pagina: testata y 0–40, elenco x 0–330 (da y 48), dettaglio x 346–752,
    /// tutto nel corpo 752 × 224 a (34, 44).
    #[test]
    fn agenti_geometria() {
        let (p, _) = pannello_agenti(pagina_piena(), tre_righe_agenti());
        p.set_elenco_sintesi(sintesi_agenti(true));
        let testata = ElementHandle::find_by_element_type_name(&p, "TestataPagina").next().expect("testata");
        assert_eq!(rettangolo(&testata), (34.0, 44.0, 34.0 + 752.0, 44.0 + 40.0));
        let elenco = ElementHandle::find_by_element_type_name(&p, "ImpiantoElencoDettaglio").next().expect("impianto");
        assert_eq!(rettangolo(&elenco), (34.0, 44.0, 34.0 + 752.0, 44.0 + 224.0));
        let lista = ElementHandle::find_by_accessible_label(&p, "Sessioni").next().expect("la lista");
        assert_eq!(lista.accessible_role(), Some(AccessibleRole::List));
        assert_eq!(rettangolo(&lista), (34.0, 44.0 + 48.0, 34.0 + 330.0, 44.0 + 224.0));
        let dettaglio = ElementHandle::find_by_element_type_name(&p, "DettaglioRiga").next().expect("dettaglio");
        assert_eq!(rettangolo(&dettaglio), (34.0 + 346.0, 44.0 + 48.0, 34.0 + 752.0, 44.0 + 224.0));
        // Il pulsante del dettaglio in alto a destra, 32 di altezza.
        let (x0, y0, x1, y1) = rettangolo(&elemento(&p, "Apri il terminale"));
        assert!((x1 - (34.0 + 752.0)).abs() < 0.5 && (y0 - (44.0 + 48.0)).abs() < 0.5 && (y1 - y0 - 32.0).abs() < 0.5, "{x0} {y0} {x1} {y1}");
    }

    // ─── H1, Task 6: la casella per rispondere a Claude ───

    /// Il nome per Narrator della casella di «my-shop».
    const CASELLA: &str = "Rispondi a Claude, my-shop";

    /// La casella dell'attesa 7 della sessione `impronta`, come la scrive Rust.
    fn risposta_di_prova(impronta: &str) -> crate::RispostaUi {
        let c = crate::ponte::con_claude::StatoCasella { id: Some(7), domanda: false, fino: "15:42".into(), esito: None, non_ripreso: false };
        crate::moduli::pagina_agenti::risposta(&c, impronta, "my-shop")
    }

    /// La pagina Agenti con «my-shop» (ha finito, la casella della sua attesa) scelta e «uno» al
    /// lavoro; registra le azioni della pagina e i `rispondi` («rispondi impronta id testo»).
    fn agenti_con_casella() -> (Pannello, Registro) {
        let righe = vec![riga_agenti("ssss", "my-shop", crate::TonoModuloUi::Fatto), riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo)];
        let (p, eventi) = pannello_agenti(pagina_piena(), righe);
        p.set_agenti_risposta(risposta_di_prova("ssss"));
        let e = eventi.clone();
        p.on_rispondi(move |impronta, id, testo| e.borrow_mut().push(format!("rispondi {impronta} {id} {testo}")));
        slint::platform::update_timers_and_animations();
        (p, eventi)
    }

    /// Spec §2.4 (D14): Invio nella casella chiama `rispondi(impronta, id, testo)`; Maiusc+Invio va
    /// a capo senza callback. Caratteri, Spazio, Backspace e frecce restano alla casella (non aprono
    /// la ricerca, non tornano indietro); Ctrl+Invio non invia; vuota, Invio non chiama nulla.
    #[test]
    fn casella_invio_e_a_capo() {
        use slint::platform::Key;
        let (p, eventi) = agenti_con_casella();
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), CASELLA, "Tab dalla riga entra nella casella");
        for c in ["c", "i", "a", "o"] {
            tasto(&p, c);
        }
        assert_eq!(p.get_risposta_testo(), "ciao", "i caratteri vanno nella casella");
        assert!(!p.get_ricerca_aperta(), "nessuna ricerca");
        con_modificatori_pannello(&p, &[Key::Shift], Key::Return);
        tasto(&p, "x");
        assert_eq!(p.get_risposta_testo(), "ciao\nx", "Maiusc+Invio va a capo");
        assert!(eventi.borrow().is_empty(), "nessun callback: {:?}", eventi.borrow());
        tasto(&p, Key::Backspace);
        tasto(&p, Key::Space);
        tasto(&p, "y");
        tasto(&p, Key::LeftArrow);
        tasto(&p, Key::UpArrow);
        assert_eq!((p.get_risposta_testo().as_str(), p.get_vista().as_str()), ("ciao\n y", "agenti"));
        assert_eq!(etichetta_col_fuoco(&p), CASELLA, "le frecce non escono dalla casella");
        con_modificatori_pannello(&p, &[Key::Control], Key::Return);
        assert!(eventi.borrow().is_empty(), "Ctrl+Invio non invia: {:?}", eventi.borrow());
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["rispondi ssss 7 ciao\n y"]);
        p.set_risposta_testo("".into());
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().len(), 1, "vuota: nessun invio");
    }

    /// Spec §2.4 (D15): il contatore e l'errore li calcola Slint. Fino a 4499 caratteri nessun
    /// contatore; da 4500 «4.812 / 5.000» (le migliaia col punto); oltre 5000 l'errore si vede
    /// (anche come descrizione della casella) e Invio non chiama `rispondi`.
    #[test]
    fn contatore_e_troppo_lungo() {
        use slint::platform::Key;
        let (p, eventi) = agenti_con_casella();
        tasto(&p, Key::Tab);
        let contatori = |p: &Pannello| ElementHandle::find_by_element_id(p, "Pannello::contatore-risposta").count();
        let errore = |p: &Pannello| ElementHandle::find_by_element_id(p, "Pannello::errore-risposta").count();
        p.set_risposta_testo("a".repeat(4499).into());
        slint::platform::update_timers_and_animations();
        assert_eq!((contatori(&p), errore(&p)), (0, 0), "sotto 4500 nessun contatore");
        p.set_risposta_testo("a".repeat(4812).into());
        assert!(c_e(&p, "4.812 / 5.000"), "il contatore da 4500");
        assert_eq!(errore(&p), 0);
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().len(), 1, "4812 caratteri partono");
        p.set_risposta_testo("a".repeat(5001).into());
        assert!(c_e(&p, "5.001 / 5.000"));
        assert_eq!(errore(&p), 1, "l'errore si vede");
        assert!(c_e(&p, "Troppo lungo: al massimo 5.000 caratteri."));
        assert_eq!(elemento(&p, CASELLA).accessible_description().as_deref(), Some("Troppo lungo: al massimo 5.000 caratteri."));
        tasto(&p, Key::Return);
        assert_eq!(eventi.borrow().len(), 1, "oltre 5000 Invio non chiama rispondi");
        p.set_risposta_testo("a".repeat(1050).into());
        assert_eq!((contatori(&p), errore(&p)), (0, 0));
        assert_eq!(
            elemento(&p, CASELLA).accessible_description().as_deref(),
            Some("Invio invia, Maiusc+Invio va a capo, fino alle 15:42"),
            "senza errore la descrizione"
        );
    }

    /// D15: la riga con un permesso mostra il permesso nel dettaglio; la casella della stessa
    /// sessione non si vede (nemmeno «fino alle…»). Senza permesso sì.
    #[test]
    fn casella_solo_senza_permesso() {
        let (p, _, _) = agenti_col_permesso(vec![riga_col_permesso("pppp", "my-shop", VOCE_P, 0)], vec![permesso_con_dati(VOCE_P, "npm test")]);
        p.set_agenti_risposta(risposta_di_prova("pppp"));
        slint::platform::update_timers_and_animations();
        assert!(nel_dettaglio(&p, "Nega"), "il permesso nel dettaglio");
        assert!(!c_e(&p, CASELLA) && !c_e(&p, "Puoi rispondere fino alle 15:42") && !c_e(&p, "Invio invia · Maiusc+Invio va a capo"));
        // La stessa sessione senza permesso: la casella c'è, nel dettaglio.
        let (p, _) = agenti_con_casella();
        assert!(nel_dettaglio(&p, CASELLA) && nel_dettaglio(&p, "Puoi rispondere fino alle 15:42"));
        assert!(nel_dettaglio(&p, "Invio invia · Maiusc+Invio va a capo"));
        assert!(!c_e(&p, "Nega"));
        // La casella di un'altra sessione non si vede su questa riga.
        p.set_agenti_risposta(risposta_di_prova("aaaa"));
        assert!(!c_e(&p, CASELLA));
    }

    /// Ruolo e nome della casella per Narrator, e l'ordine di Tab: riga → casella → «Apri il
    /// terminale» (il pulsante del dettaglio) → fuori dal contenuto; Maiusc+Tab al contrario.
    #[test]
    fn tab_nella_casella() {
        use slint::platform::Key;
        let (p, _) = agenti_con_casella();
        let casella = elemento(&p, CASELLA);
        // Il pulsante del terminale resta al suo posto in alto a destra (come senza casella:
        // `agenti_geometria`), la casella sotto di lui, dentro il dettaglio.
        let (_, y0, x1, y1) = rettangolo(&elemento(&p, "Apri il terminale"));
        assert!((x1 - (34.0 + 752.0)).abs() < 0.5 && (y0 - (44.0 + 48.0)).abs() < 0.5 && (y1 - y0 - 32.0).abs() < 0.5, "{y0} {x1} {y1}");
        let r = rettangolo(&casella);
        assert!(r.1 >= y1 + 4.0 && r.0 >= 34.0 + 346.0 - 0.5 && r.2 <= 34.0 + 752.0 + 0.5 && r.3 <= 44.0 + 224.0, "{r:?}");
        assert_eq!(casella.accessible_role(), Some(AccessibleRole::TextInput));
        assert_eq!(casella.accessible_description().as_deref(), Some("Invio invia, Maiusc+Invio va a capo, fino alle 15:42"));
        assert_eq!(casella.accessible_placeholder_text().as_deref(), Some("Rispondi a Claude…"));
        tasto(&p, Key::Tab);
        assert_eq!((etichetta_col_fuoco(&p), ruolo_col_fuoco(&p)), (CASELLA.to_owned(), AccessibleRole::TextInput));
        tasto(&p, Key::Tab);
        assert_eq!((etichetta_col_fuoco(&p).as_str(), p.get_elenco_lato()), ("Apri il terminale", 1));
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), CASELLA);
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!((etichetta_col_fuoco(&p).as_str(), p.get_elenco_lato()), ("my-shop, Claude", 0));
        // → dalla riga entra anche lui nella casella; Tab e ancora Tab escono dal contenuto.
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), CASELLA);
        tasto(&p, Key::Tab);
        tasto(&p, Key::Tab);
        assert!(![CASELLA, "Apri il terminale", "my-shop, Claude"].contains(&etichetta_col_fuoco(&p).as_str()), "fuori dal contenuto");
        // Il clic nella casella la sceglie (il fuoco vero è lì, i tasti vanno a lei).
        let (p, _) = agenti_con_casella();
        elemento(&p, CASELLA).mock_single_click(slint::platform::PointerEventButton::Left);
        tasto(&p, "z");
        assert_eq!((p.get_risposta_testo().as_str(), p.get_ricerca_aperta()), ("z", false));
    }

    /// Il pannello di un ponte di prova, aperto sulla pagina Agenti (Claude collegato).
    fn agenti_dal_ponte(ponte: &std::rc::Rc<crate::ponte::Ponte>) -> Pannello {
        ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        let p = pannello();
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        let (pt, debole) = (ponte.clone(), p.as_weak());
        p.on_vista_cambiata(move || {
            if let Some(x) = debole.upgrade() {
                pt.vista_cambiata(&x);
            }
        });
        p.set_vista("agenti".into());
        fine_arrivo();
        p
    }

    /// Spec §1.6, D16 (Review Focus 3): «bozza» scritta nella casella; arriva il permesso di
    /// un'altra sessione. Il pannello sceglie la sua riga col fuoco su «Nega», la casella sparisce
    /// e un Ctrl+Invio su «Consenti» nei primi 600 ms non consente. Passati, consente; risolto
    /// l'ultimo permesso torna la riga della casella, col testo intatto e il fuoco nella casella.
    #[test]
    fn permesso_sospende_e_rende_la_casella() {
        use slint::platform::Key;
        let (_s, ponte, _pl, _d) = crate::ponte::test::ponte_di_prova();
        let p = agenti_dal_ponte(&ponte);
        let attesa = ponte.attesa_di_prova("s1", 7, 1);
        slint::platform::update_timers_and_animations();
        let casella = "Rispondi a Claude, progetto-a";
        let impronta = crate::claude::id_sessione("s1");
        let riga_scelta = |p: &Pannello| p.get_elenco_righe().row_data(p.get_elenco_fuoco() as usize).map(|r| r.id.to_string());
        assert_eq!(riga_scelta(&p), Some(impronta.clone()));
        // L'inerzia dell'arrivo del pannello è passata.
        avanza(700);
        slint::platform::update_timers_and_animations();
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), casella);
        for c in ["b", "o", "z", "z", "a"] {
            tasto(&p, c);
        }
        assert_eq!(p.get_risposta_testo(), "bozza");
        // I pulsanti del dettaglio prima del permesso: «Nega» e «Consenti» non nascono sotto di loro.
        let nel_dettaglio_prima: Vec<(f32, f32, f32, f32)> = ElementHandle::find_by_accessible_label(&p, "Apri il terminale")
            .chain(ElementHandle::find_by_accessible_label(&p, "Apri l'ultimo terminale"))
            .map(|e| rettangolo(&e))
            .filter(|r| r.0 >= 34.0 + 346.0 - 0.5)
            .collect();
        assert!(!nel_dettaglio_prima.is_empty(), "il pulsante del terminale nel dettaglio");
        let rx = ponte.permesso_di_prova(1, "s2", 10);
        lascia_girare(&p);
        fine_arrivo();
        for nome in ["Nega", "Consenti"] {
            let r = rettangolo(&elemento(&p, nome));
            assert!(nel_dettaglio_prima.iter().all(|b| staccati(r, *b, 2.0)), "«{nome}» {r:?} sotto {nel_dettaglio_prima:?}");
        }
        assert_ne!(riga_scelta(&p), Some(impronta.clone()), "la riga del permesso");
        assert!(nel_dettaglio(&p, "Nega"));
        assert_eq!(etichetta_col_fuoco(&p), "Nega", "il fuoco su «Nega»");
        assert!(!c_e(&p, casella), "la casella sospesa non si vede");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty), "nei 600 ms Ctrl+Invio non consente");
        avanza(700);
        slint::platform::update_timers_and_animations();
        ponte.arma_di_prova();
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(rx.try_recv(), Ok(claude_hook::Decisione::Consenti), "passati, consente (la prova può fallire)");
        lascia_girare(&p);
        assert_eq!(riga_scelta(&p), Some(impronta), "di nuovo la riga della casella");
        assert_eq!(p.get_risposta_testo(), "bozza", "il testo intatto");
        assert_eq!(etichetta_col_fuoco(&p), casella, "il fuoco nella casella");
        // Giro 1 (I1): il fuoco l'ha dato Rust. Un Invio di troppo subito dopo il permesso non manda
        // la bozza; passati i 600 ms (tempo finto) l'Invio parte.
        tasto(&p, Key::Return);
        assert_eq!(attesa.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty), "nei 600 ms la bozza non parte");
        assert_eq!(p.get_risposta_testo(), "bozza");
        avanza(700);
        slint::platform::update_timers_and_animations();
        tasto(&p, Key::Return);
        assert_eq!(attesa.try_recv(), Ok(claude_hook::RispostaUtente::Testo("bozza".into())), "passati, parte");
    }

    /// Giro 1 (I2): durante la sospensione l'utente sceglie la riga di un'altra sessione con la sua
    /// casella e scrive; il permesso si risolve altrove. La sospensione è dimenticata: la riga resta
    /// la sua, il testo resta e il fuoco resta nella sua casella (nessun salto sotto le dita).
    #[test]
    fn scegliere_un_altra_riga_dimentica_la_sospensione() {
        use slint::platform::Key;
        let (_s, ponte, _pl, _d) = crate::ponte::test::ponte_di_prova();
        let p = agenti_dal_ponte(&ponte);
        let _a1 = ponte.attesa_di_prova("s1", 7, 1);
        let _a3 = ponte.attesa_di_prova("s3", 9, 3);
        slint::platform::update_timers_and_animations();
        let (uno, tre) = (crate::claude::id_sessione("s1"), crate::claude::id_sessione("s3"));
        let indice = |id: &str| p.get_elenco_righe().iter().position(|r| r.id == id).expect("la riga") as i32;
        let riga_scelta = |p: &Pannello| p.get_elenco_righe().row_data(p.get_elenco_fuoco() as usize).map(|r| r.id.to_string());
        avanza(700);
        slint::platform::update_timers_and_animations();
        // La casella di s1 scelta, col fuoco dentro.
        // ↑/↓ fino alla riga della sessione (al più 4 passi: le righe sono tre).
        let vai = |p: &Pannello, id: &str| {
            for _ in 0..4 {
                let (dove, dove_va) = (p.get_elenco_fuoco(), indice(id));
                if dove > dove_va {
                    tasto(p, Key::UpArrow);
                } else if dove < dove_va {
                    tasto(p, Key::DownArrow);
                }
            }
        };
        vai(&p, &uno);
        tasto(&p, Key::Tab);
        tasto(&p, "a");
        assert_eq!((riga_scelta(&p), p.get_risposta_testo().to_string()), (Some(uno.clone()), "a".to_owned()));
        // Il permesso di s2 sospende la casella di s1.
        let _rx = ponte.permesso_di_prova(1, "s2", 20);
        lascia_girare(&p);
        fine_arrivo();
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        // L'utente torna alla riga (←) e sceglie quella di s3, entra nella sua casella e scrive.
        tasto(&p, Key::LeftArrow);
        assert_eq!(p.get_elenco_lato(), 0);
        vai(&p, &tre);
        lascia_girare(&p);
        assert_eq!(riga_scelta(&p), Some(tre.clone()));
        tasto(&p, Key::Tab);
        for c in ["p", "e", "r", " ", "b"] {
            tasto(&p, c);
        }
        assert_eq!(p.get_risposta_testo(), "per b");
        // Il permesso risolto nel terminale: nessun salto alla casella di s1.
        ponte.permesso_finito_di_prova(1);
        lascia_girare(&p);
        fine_arrivo();
        assert_eq!(riga_scelta(&p), Some(tre.clone()), "la riga resta quella scelta");
        assert_eq!(p.get_risposta_testo(), "per b", "il testo resta");
        assert_eq!((p.get_elenco_lato(), p.get_agenti_risposta().impronta.to_string()), (2, tre), "il fuoco resta nella sua casella");
        assert_eq!(etichetta_col_fuoco(&p), "Rispondi a Claude, progetto-a");
    }

    /// D19 + spec §2.4: dalla pillola (pannello che si apre) e da «Rispondi» della Coda (pannello
    /// già aperto) la riga della sessione è scelta e il fuoco vero è nella sua casella.
    #[test]
    fn dalla_pillola_e_dalla_coda_il_fuoco_vero_nella_casella() {
        let impronta = crate::claude::id_sessione("s1");
        let riga_scelta = |p: &Pannello| p.get_elenco_righe().row_data(p.get_elenco_fuoco() as usize).map(|r| r.id.to_string());
        // Dalla pillola: il pannello si apre sulla pagina Agenti.
        let (_s, ponte, _pl, _d) = crate::ponte::test::ponte_di_prova();
        ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        let _a0 = ponte.attesa_di_prova("s0", 3, 1);
        let _a1 = ponte.attesa_di_prova("s1", 7, 5);
        ponte.chiedi_risposta(&impronta);
        let p = pannello();
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        fine_arrivo();
        assert_eq!(riga_scelta(&p), Some(impronta.clone()));
        assert_eq!((etichetta_col_fuoco(&p).as_str(), p.get_elenco_lato()), ("Rispondi a Claude, progetto-a", 2));
        drop(p);
        ponte.pannello_chiuso();
        // Dalla Coda: pannello già aperto (sulla Panoramica), «Rispondi».
        let (_s, ponte, _pl, _d) = crate::ponte::test::ponte_di_prova();
        ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        let _a0 = ponte.attesa_di_prova("s0", 3, 1);
        let _a1 = ponte.attesa_di_prova("s1", 7, 5);
        let p = pannello();
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        fine_arrivo();
        ponte.apri_risposta_di_prova(&impronta);
        fine_arrivo();
        assert_eq!(p.get_vista(), "agenti");
        assert_eq!(riga_scelta(&p), Some(impronta));
        assert_eq!((etichetta_col_fuoco(&p).as_str(), p.get_elenco_lato()), ("Rispondi a Claude, progetto-a", 2));
    }

    /// Impostazioni › Agenti (spec §2.4, §2.5, D18): «Rispondi a Claude dall'isola» acceso di serie
    /// col testo esatto; spento, `claude.rispondi` è falso nella configurazione e il `settings.json`
    /// di prova resta identico byte per byte (l'interruttore non lo riscrive).
    #[test]
    fn riga_rispondi_in_agenti() {
        let (_s, ponte, _pl, _d) = crate::ponte::test::ponte_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
        // Alta: la riga sta in fondo alla sezione e si vede senza scorrere.
        f.window().set_size(slint::LogicalSize::new(760.0, 1400.0));
        f.show().expect("impostazioni mostrate nel backend di prova");
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("claude").join("settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let prima = b"{\n  \"hooks\" : { \"Stop\": [] },\r\n  \"x\": 1 }\n".to_vec();
        std::fs::write(&file, &prima).unwrap();
        let (f2, exe) = (file.clone(), d.path().join("assistente.exe"));
        ponte.collega_rispondi(&f, move || crate::ponte::con_claude::Contesto { file: f2.clone(), exe: exe.clone(), corto: |_| None, tubo: None });
        let interruttore = ElementHandle::find_by_accessible_label(&f, "Rispondi a Claude dall'isola")
            .find(|e| e.accessible_role() == Some(AccessibleRole::Switch))
            .expect("l'interruttore");
        assert_eq!(interruttore.accessible_checked(), Some(true), "acceso di serie");
        assert!(ElementHandle::find_by_accessible_label(&f, "Dopo che Claude si ferma puoi scrivergli dalla pillola per 30 minuti.").next().is_some());
        interruttore.invoke_accessible_default_action();
        assert_eq!(interruttore.accessible_checked(), Some(false));
        assert!(!ponte.casa().config().claude.rispondi, "salvato spento");
        assert_eq!(std::fs::read(&file).unwrap(), prima, "settings.json identico byte per byte");
        interruttore.invoke_accessible_default_action();
        assert!(ponte.casa().config().claude.rispondi, "riacceso");
        assert_eq!(std::fs::read(&file).unwrap(), prima);
        // Fuori da Windows la riga non c'è (pilotata dalla proprietà, su ogni sistema).
        f.set_claude_disponibile(false);
        assert!(ElementHandle::find_by_accessible_label(&f, "Rispondi a Claude dall'isola").next().is_none());
    }

    /// Uno storico di prova scritto in `cartella` (H1, Task 8): `(richiesta, giorni fa, file)`, dal
    /// più vecchio al più nuovo; lo stesso formato che scrive il ponte.
    fn storico_di_prova(cartella: &std::path::Path, lavori: &[(&str, i64, &[&str])]) {
        use crate::storico::{aggiungi, Esito, Lavori, Storico};
        let (mut s, mut in_corso) = (Storico::default(), Lavori::default());
        let t0 = std::time::Instant::now();
        for (i, (richiesta, giorni, file)) in lavori.iter().enumerate() {
            let sessione = format!("s{i}");
            in_corso.inizia(&sessione, richiesta, t0);
            for f in file.iter() {
                in_corso.file(&sessione, f);
            }
            let fine = chrono::Local::now().fixed_offset() - chrono::Duration::days(*giorni) + chrono::Duration::seconds(i as i64);
            let l = in_corso.finisci(&sessione, Esito::Fatto, "my-shop", t0 + std::time::Duration::from_secs(252), fine).unwrap();
            aggiungi(&mut s, l);
        }
        std::fs::write(cartella.join("storico-claude.json"), serde_json::to_vec(&s).unwrap()).unwrap();
    }

    fn pulsante(p: &Pannello, nome: &str) -> ElementHandle {
        ElementHandle::find_by_accessible_label(p, nome)
            .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .unwrap_or_else(|| panic!("nessun pulsante «{nome}»"))
    }

    /// Spec §2.6, D23: «Storico» nella testata apre lo storico (sintesi «N lavori finiti · …»), con
    /// il campo Cerca e la sua etichetta visibile; ↑/↓ saltano le intestazioni dei giorni; il
    /// dettaglio dice richiesta e file; la ricerca filtra; «Sessioni» torna indietro. Poi lo stato
    /// vuoto e quello spento con «Accendilo».
    #[test]
    fn vista_storico() {
        use slint::platform::Key;
        let (_s, ponte, _pl, _d) = crate::ponte::test::ponte_di_prova();
        let cartella = tempfile::tempdir().unwrap();
        storico_di_prova(cartella.path(), &[("ieri due", 1, &[]), ("ieri tre", 1, &["c.rs"]), ("oggi uno", 0, &["a.rs", "b.rs"])]);
        ponte.con_storico(cartella.path().to_path_buf(), Box::new(crate::sistema::appunti::finti::AppuntiFinti::default()));
        let p = agenti_dal_ponte(&ponte);
        avanza(700);
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_agenti_modo(), "sessioni");
        // R1: fuori da Windows lo storico non c'è (brief: niente vista né azione «Storico»).
        if !cfg!(windows) {
            assert!(
                ElementHandle::find_by_accessible_label(&p, "Storico").all(|e| e.accessible_role() != Some(AccessibleRole::Button)),
                "fuori da Windows nessun «Storico»"
            );
            assert_eq!(p.get_elenco_sintesi().azione2_testo, "");
            return;
        }
        pulsante(&p, "Storico").invoke_accessible_default_action();
        lascia_girare(&p);
        assert_eq!(p.get_agenti_modo(), "storico");
        assert_eq!(p.get_elenco_sintesi().titolo, "3 lavori finiti · 1 oggi · 2 giorni di fila");
        assert!(c_e(&p, "3 lavori finiti · 1 oggi · 2 giorni di fila"), "la sintesi nella testata");
        // Il campo Cerca con l'etichetta visibile «Cerca» (un testo, non solo il nome per Narrator).
        let campo = ElementHandle::find_by_accessible_label(&p, "Cerca")
            .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
            .expect("il campo Cerca");
        assert!(ElementHandle::find_by_accessible_label(&p, "Cerca").any(|e| e.accessible_role() == Some(AccessibleRole::Text)), "l'etichetta visibile");
        let parole: Vec<String> = p.get_elenco_righe().iter().map(|r| r.parola.to_string()).collect();
        assert_eq!(parole.iter().filter(|w| *w == "giorno").count(), 2, "{parole:?}");
        assert_eq!(parole[0], "giorno");
        assert_eq!(p.get_elenco_fuoco(), 1, "la prima riga scelta è un lavoro");
        assert!(nel_dettaglio(&p, "«oggi uno»"), "la richiesta nel dettaglio");
        assert!(nel_dettaglio(&p, "a.rs · b.rs"), "i file nel dettaglio");
        assert!(nel_dettaglio(&p, "Copia richiesta"));
        // ↓ salta l'intestazione di ieri, ↑ la risalta.
        tasto(&p, Key::DownArrow);
        assert_eq!(p.get_elenco_fuoco(), 3, "dopo il primo lavoro, oltre «IERI»");
        assert_eq!(p.get_elenco_righe().row_data(2).unwrap().parola, "giorno");
        tasto(&p, Key::DownArrow);
        assert_eq!(p.get_elenco_fuoco(), 4);
        tasto(&p, Key::DownArrow);
        assert_eq!(p.get_elenco_fuoco(), 4, "all'ultimo si resta");
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::UpArrow);
        assert_eq!(p.get_elenco_fuoco(), 1, "↑ salta «IERI»");
        // ↑ dal primo lavoro: il campo Cerca, che prende i caratteri.
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Cerca");
        for c in ["t", "r", "e"] {
            tasto(&p, c);
        }
        assert_eq!(campo.accessible_value().as_deref(), Some("tre"));
        let rimaste: Vec<String> = p.get_elenco_righe().iter().filter(|r| r.parola != "giorno").map(|r| r.sotto.to_string()).collect();
        assert_eq!(rimaste, ["«ieri tre»"], "la ricerca filtra in Rust");
        // Nessun risultato: la nota, il campo resta.
        tasto(&p, "z");
        assert!(p.get_elenco_righe().row_count() == 0);
        // La nota si vede sotto il campo e Narrator la legge come descrizione del campo.
        assert_eq!(p.get_storico_cerca_nota(), "Nessun lavoro con queste parole.");
        assert_eq!(campo.accessible_description().as_deref(), Some("Nessun lavoro con queste parole."));
        assert!(ElementHandle::find_by_accessible_label(&p, "Cerca").any(|e| e.accessible_role() == Some(AccessibleRole::TextInput)));
        tasto(&p, Key::Backspace);
        assert_eq!(campo.accessible_value().as_deref(), Some("tre"), "Backspace resta al campo");
        // ↓ alle righe, ↑ ↑ alla testata: «Sessioni», che torna alle sessioni.
        tasto(&p, Key::DownArrow);
        assert_eq!(p.get_elenco_righe().row_data(p.get_elenco_fuoco() as usize).unwrap().sotto, "«ieri tre»");
        assert!(etichetta_col_fuoco(&p).starts_with("my-shop, fatto"), "il fuoco sulla riga: {}", etichetta_col_fuoco(&p));
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Sessioni");
        tasto(&p, Key::Return);
        lascia_girare(&p);
        assert_eq!(p.get_agenti_modo(), "sessioni");
        assert!(p.get_elenco_righe().iter().all(|r| r.parola != "giorno"), "nessuna riga dello storico");
        // Lo stato vuoto.
        ponte.storico_cancella();
        pulsante(&p, "Storico").invoke_accessible_default_action();
        lascia_girare(&p);
        assert!(c_e(&p, "Nessun lavoro finito, per ora."));
        // Lo stato spento, con «Accendilo» che porta alle Impostazioni sullo storico.
        ponte.su_apri_impostazioni(|| {});
        ponte.storico_acceso(false);
        lascia_girare(&p);
        assert!(c_e(&p, "Lo storico è spento."));
        pulsante(&p, "Accendilo").invoke_accessible_default_action();
        assert_eq!(crate::finestra_impostazioni::punto_in_attesa(), Some(crate::finestra_impostazioni::PUNTO_STORICO));
    }

    /// Spec §2.6, H1-10: in Impostazioni › Claude la riga «Storico delle attività», accesa di
    /// serie, col testo esatto; «Cancella lo storico» chiede conferma prima di togliere il file.
    #[test]
    fn riga_storico_in_impostazioni() {
        let (_s, ponte, _pl, _d) = crate::ponte::test::ponte_di_prova();
        let cartella = tempfile::tempdir().unwrap();
        storico_di_prova(cartella.path(), &[("uno", 0, &[])]);
        let file = cartella.path().join("storico-claude.json");
        ponte.con_storico(cartella.path().to_path_buf(), Box::new(crate::sistema::appunti::finti::AppuntiFinti::default()));
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
        f.window().set_size(slint::LogicalSize::new(760.0, 1800.0));
        f.show().expect("impostazioni mostrate nel backend di prova");
        ponte.collega_storico(&f);
        let interruttore = ElementHandle::find_by_accessible_label(&f, "Storico delle attività")
            .find(|e| e.accessible_role() == Some(AccessibleRole::Switch))
            .expect("l'interruttore");
        assert_eq!(interruttore.accessible_checked(), Some(true), "acceso di serie");
        let testo = "Salvato su questo PC senza cifratura: progetto, esito, durata, file toccati e l'inizio della richiesta. Le chiavi riconoscibili sono nascoste.";
        assert!(ElementHandle::find_by_accessible_label(&f, testo).next().is_some());
        interruttore.invoke_accessible_default_action();
        assert_eq!(interruttore.accessible_checked(), Some(false));
        assert!(!ponte.casa().config().claude.storico, "salvato spento");
        interruttore.invoke_accessible_default_action();
        assert!(ponte.casa().config().claude.storico, "riacceso");
        let bottone = |nome: &str| {
            ElementHandle::find_by_accessible_label(&f, nome)
                .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
                .unwrap_or_else(|| panic!("nessun pulsante «{nome}»"))
        };
        // Prima chiede conferma: il file c'è ancora; «Annulla» non tocca nulla.
        bottone("Cancella lo storico").invoke_accessible_default_action();
        assert!(ElementHandle::find_by_accessible_label(&f, "Cancellare lo storico?").next().is_some());
        assert!(file.exists(), "nulla prima della conferma");
        bottone("Annulla").invoke_accessible_default_action();
        assert!(ElementHandle::find_by_accessible_label(&f, "Cancellare lo storico?").next().is_none());
        assert!(file.exists());
        // Confermato: il file non c'è più.
        bottone("Cancella lo storico").invoke_accessible_default_action();
        bottone("Cancella lo storico").invoke_accessible_default_action();
        assert!(!file.exists(), "file tolto");
        let errore = "Lo storico non si è potuto cancellare. Riprova.";
        assert!(ElementHandle::find_by_accessible_label(&f, errore).next().is_none());
        // SG2: il file non si toglie (qui è una cartella): le Impostazioni lo dicono.
        std::fs::create_dir(&file).unwrap();
        std::fs::write(file.join("dentro"), b"x").unwrap();
        bottone("Cancella lo storico").invoke_accessible_default_action();
        bottone("Cancella lo storico").invoke_accessible_default_action();
        assert!(ElementHandle::find_by_accessible_label(&f, errore).next().is_some(), "il messaggio d'errore");
        std::fs::remove_dir_all(&file).unwrap();
        bottone("Cancella lo storico").invoke_accessible_default_action();
        bottone("Cancella lo storico").invoke_accessible_default_action();
        assert!(ElementHandle::find_by_accessible_label(&f, errore).next().is_none(), "riuscita: il messaggio se ne va");
        // Fuori da Windows la riga non c'è (pilotata dalla proprietà, su ogni sistema).
        f.set_claude_disponibile(false);
        assert!(ElementHandle::find_by_accessible_label(&f, "Storico delle attività").next().is_none());
    }

    /// Impostazioni › Claude (M3, Task 7 e 7B): l'anteprima si apre col fuoco su «Annulla» (Invio per
    /// sbaglio non scrive), «Scrivi in settings.json» è raggiungibile con Tab, Esc annulla; lo
    /// scollegamento chiede conferma; i pulsanti hanno il loro nome per Narrator.
    #[test]
    fn sezione_claude_anteprima_conferma_e_annulla() {
        use slint::platform::{Key, WindowEvent};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        let eventi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<&'static str>::new()));
        let debole = f.as_weak();
        let e = eventi.clone();
        f.on_claude_prepara(move || {
            e.borrow_mut().push("prepara");
            let f = debole.upgrade().unwrap();
            f.set_claude_anteprima("{\n  \"hooks\": {}\n}".into());
            f.set_claude_avvisi("La barra di stato è già usata: i limiti dell'abbonamento non saranno disponibili.".into());
            f.set_claude_file("settings-finto.json".into());
            f.set_claude_passo(1);
        });
        let e = eventi.clone();
        f.on_claude_conferma(move || e.borrow_mut().push("conferma"));
        let e = eventi.clone();
        f.on_claude_annulla(move || e.borrow_mut().push("annulla"));
        let e = eventi.clone();
        f.on_claude_scollega(move || e.borrow_mut().push("scollega"));
        let tasto = |k: Key| {
            f.window().dispatch_event(WindowEvent::KeyPressed { text: k.into() });
            f.window().dispatch_event(WindowEvent::KeyReleased { text: k.into() });
        };
        let ce = |nome: &str| ElementHandle::find_by_accessible_label(&f, nome).next().is_some();

        // A riposo, non collegato: solo «Collega Claude Code», e la nota sui permessi nel terminale
        // (nessun «Rigenera il codice», nessuna nota sul terminale da riaprire: il codice non c'è più).
        assert!(ce("Collega Claude Code"));
        assert!(!ce("Scrivi in settings.json") && !ce("Rigenera il codice") && !ce("Scollega"));
        assert!(ce("Con isola chiusa Claude Code prosegue da solo: i permessi li decidi nel terminale."));
        assert!(!ce("Codice segreto") && !ce("Copia il codice"));
        assert!(ce("Non collegato"));

        // Anteprima: avviso, riquadro leggibile, i due pulsanti.
        elemento(&f, "Collega Claude Code").invoke_accessible_default_action();
        assert_eq!(*eventi.borrow(), ["prepara"]);
        assert!(ce("Scrivi in settings.json") && ce("Annulla"));
        assert!(ce("Voci di isola come resteranno in settings.json"));
        assert!(ce("La barra di stato è già usata: i limiti dell'abbonamento non saranno disponibili."));
        assert!(ce("Il resto di settings.json resta com'è (la prima volta ne tengo una copia accanto). Le sessioni di Claude Code avviate dopo il collegamento lo useranno."));
        assert!(!ce("I terminali aperti prima vanno chiusi e riaperti."));
        assert!(!ce("Collega Claude Code"), "durante l'anteprima il pulsante non c'è");

        // Il fuoco parte da «Annulla»: Invio annulla (non scrive).
        tasto(Key::Return);
        assert_eq!(*eventi.borrow(), ["prepara", "annulla"]);
        assert!(!ce("Scrivi in settings.json"));
        assert_eq!(f.get_claude_passo(), 0);

        // Di nuovo: Tab porta a «Scrivi in settings.json» e Invio conferma.
        elemento(&f, "Collega Claude Code").invoke_accessible_default_action();
        tasto(Key::Tab);
        tasto(Key::Return);
        assert_eq!(eventi.borrow().last(), Some(&"conferma"), "{:?}", eventi.borrow());
        // Esc dall'anteprima annulla.
        tasto(Key::Escape);
        assert_eq!(eventi.borrow().last(), Some(&"annulla"));
        assert_eq!(f.get_claude_passo(), 0);

        // Collegato: solo Scollega (niente «Rigenera il codice»); chiede conferma, col fuoco su «Annulla».
        eventi.borrow_mut().clear();
        f.set_claude_collegato(true);
        f.set_claude_stato("Collegato".into());
        assert!(ce("Collegato") && !ce("Rigenera il codice"));
        elemento(&f, "Scollega").invoke_accessible_default_action();
        assert_eq!(f.get_claude_passo(), 2);
        assert!(ce("Togliere il collegamento con Claude Code?"));
        assert!(
            ce("Da settings.json escono solo le voci di isola (hook e barra di stato); il resto resta com'è."),
            "la conferma dice ciò che succede davvero"
        );
        assert!(!ce("Da settings.json escono solo le voci di isola, il resto resta com'è; il codice segreto viene cancellato."));
        tasto(Key::Return);
        assert_eq!(eventi.borrow().last(), Some(&"annulla"));
        assert_eq!(f.get_claude_passo(), 0);
        elemento(&f, "Scollega").invoke_accessible_default_action();
        tasto(Key::Tab);
        tasto(Key::Return);
        assert_eq!(eventi.borrow().last(), Some(&"scollega"), "{:?}", eventi.borrow());

        // Fuori da Windows: «Disponibile solo su Windows», nessun pulsante per collegare.
        f.set_claude_passo(0);
        f.set_claude_collegato(false);
        assert!(ce("Collega Claude Code"));
        f.set_claude_disponibile(false);
        f.set_claude_stato("Disponibile solo su Windows".into());
        assert!(ce("Disponibile solo su Windows") && !ce("Collega Claude Code"));
    }

    /// RC-31: aperta l'anteprima nella finestra della misura di serie, i due pulsanti stanno interi
    /// nella parte visibile (prima «Scrivi in settings.json» finiva mezzo sotto il bordo).
    #[test]
    fn anteprima_claude_coi_pulsanti_in_vista() {
        super::piattaforma_che_disegna();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().set_size(slint::LogicalSize::new(720.0, 520.0));
        f.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        let debole = f.as_weak();
        f.on_claude_prepara(move || {
            let f = debole.upgrade().unwrap();
            f.set_claude_anteprima((0..30).map(|i| format!("  \"voce{i}\": {i},\n")).collect::<String>().into());
            f.set_claude_avvisi("La barra di stato è già usata: i limiti dell'abbonamento non saranno disponibili.".into());
            f.set_claude_file(r"C:\Users\prova\.claude\settings.json".into());
            f.set_claude_passo(1);
        });
        elemento(&f, "Collega Claude Code").invoke_accessible_default_action();
        // Task 11b: con la testata la sezione è più alta e lo scorrimento in vista (parte da un
        // `changed`, che gira a ogni fotogramma) lavora davvero: si lascia disegnare un fotogramma.
        let _ = f.window().take_snapshot().expect("il disegno");
        let alto = f.window().size().to_logical(f.window().scale_factor()).height;
        for nome in ["Annulla", "Scrivi in settings.json"] {
            let p = ElementHandle::find_by_accessible_label(&f, nome)
                .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
                .unwrap_or_else(|| panic!("pulsante «{nome}»"));
            let (y, h) = (p.absolute_position().y, p.size().height);
            // Il contenuto finisce 24 sopra il bordo della finestra e comincia sotto il filo.
            assert!(y >= 18.0 && y + h <= alto - 24.0 + 0.5, "«{nome}» fuori vista: y {y} + {h} su {alto}");
        }
        assert!(col_fuoco(&f).ends_with("annulla-claude"), "fuoco su «{}»", col_fuoco(&f));
    }

    /// Posizione (nella finestra) e misura dell'elemento col fuoco vero.
    fn dove_il_fuoco(f: &FinestraImpostazioni) -> Option<(f32, f32, f32, f32)> {
        let fuoco = i_slint_core::window::WindowInner::from_pub(f.window()).focus_item.borrow().upgrade()?;
        // `map_to_window` parte dall'origine del genitore: la posizione dell'elemento va aggiunta.
        let g = fuoco.geometry();
        let p = fuoco.map_to_window(g.origin);
        Some((p.x, p.y, g.size.width, g.size.height))
    }

    /// Il fuoco vero è su questo elemento (stessa posizione nella finestra).
    fn ha_il_fuoco(f: &FinestraImpostazioni, e: &ElementHandle) -> bool {
        let p = e.absolute_position();
        dove_il_fuoco(f).is_some_and(|(x, y, _, _)| (x - p.x).abs() < 0.5 && (y - p.y).abs() < 0.5)
    }

    /// Fix 1, I-1 e M-1: da tastiera, dopo «Salva» il fuoco va su «Togli» della card della chiave
    /// (non al primo campo degli Avvisi); annullata la conferma torna su «Togli»; tolta la chiave va
    /// al campo «Chiave» che ricompare.
    #[test]
    fn il_fuoco_segue_la_chiave_salvata_e_tolta() {
        use slint::platform::{Key, WindowEvent};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().set_size(slint::LogicalSize::new(760.0, 1400.0));
        f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        let debole = f.as_weak();
        f.on_api_salva(move |_| {
            let f = debole.upgrade().unwrap();
            f.set_api_campo("".into());
            f.set_api_ultime("0000".into());
            f.set_api_presente(true);
        });
        let debole = f.as_weak();
        f.on_api_togli(move || debole.upgrade().unwrap().set_api_presente(false));
        let chiave = || campo(&f, "Chiave da amministratore");
        // Tab fino al campo della chiave, si scrive, Invio.
        for _ in 0..30 {
            if ha_il_fuoco(&f, &chiave()) {
                break;
            }
            tasto_finestra(&f, Key::Tab);
        }
        assert!(
            ha_il_fuoco(&f, &chiave()),
            "Tab arriva al campo della chiave: fuoco «{}» {:?}, campo {:?}",
            col_fuoco(&f),
            dove_il_fuoco(&f),
            chiave().absolute_position()
        );
        scrivi(&f, "sk-ant-admin01-finta");
        // Task 11b: Invio salva solo dopo una prova riuscita (qui la dà Rust, finta).
        f.set_api_prova_riuscita(true);
        tasto_finestra(&f, Key::Return);
        assert!(f.get_api_presente());
        assert!(col_fuoco(&f).ends_with("togli-chiave"), "dopo «Salva» il fuoco è su «{}»", col_fuoco(&f));
        // Invio su «Togli» apre la conferma; Invio su «Annulla» la chiude e il fuoco torna su «Togli».
        tasto_finestra(&f, Key::Return);
        assert!(col_fuoco(&f).ends_with("annulla-togli"), "«{}»", col_fuoco(&f));
        tasto_finestra(&f, Key::Return);
        assert!(col_fuoco(&f).ends_with("togli-chiave"), "dopo «Annulla» il fuoco è su «{}»", col_fuoco(&f));
        // Di nuovo, e questa volta «Togli» rosso: il fuoco va al campo che ricompare.
        tasto_finestra(&f, Key::Return);
        tasto_finestra(&f, Key::Tab);
        tasto_finestra(&f, Key::Return);
        assert!(!f.get_api_presente());
        assert!(ha_il_fuoco(&f, &chiave()), "tolta la chiave il fuoco è sul campo, non su «{}»", col_fuoco(&f));
    }

    /// T6 m-1 (revisione finale): una chiave rifiutata da Rust non lascia acceso il segnale del
    /// fuoco su «Togli»: se poi la chiave compare per altra via, «Togli» non ruba il fuoco.
    #[test]
    fn chiave_rifiutata_non_lascia_il_fuoco_su_togli() {
        use slint::platform::{Key, WindowEvent};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().set_size(slint::LogicalSize::new(760.0, 1400.0));
        f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        // Rust rifiuta: la chiave non si salva.
        f.on_api_salva(|_| {});
        let chiave = || campo(&f, "Chiave da amministratore");
        for _ in 0..30 {
            if ha_il_fuoco(&f, &chiave()) {
                break;
            }
            tasto_finestra(&f, Key::Tab);
        }
        assert!(ha_il_fuoco(&f, &chiave()), "Tab arriva al campo della chiave");
        scrivi(&f, "sbagliata");
        // Task 11b: la prova è riuscita (finta), Rust poi rifiuta il salvataggio.
        f.set_api_prova_riuscita(true);
        tasto_finestra(&f, Key::Return);
        assert!(!f.get_api_presente());
        f.set_api_presente(true);
        // «Togli» nasce (la ricerca fa nascere gli elementi creati con `if`).
        assert!(ElementHandle::find_by_accessible_label(&f, "Togli").next().is_some());
        assert!(!col_fuoco(&f).ends_with("togli-chiave"), "«Togli» ha preso il fuoco da un salvataggio rifiutato");
    }

    /// T6 m-2 (revisione finale): a 720×520, con un errore sotto la soglia di spesa, Tab fino alla
    /// casella porta in vista anche la riga dell'errore.
    #[test]
    fn tab_porta_in_vista_l_errore_della_soglia_di_spesa() {
        use slint::platform::{Key, WindowEvent};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
        f.on_soglia_spesa_scritta(|_| "Scrivi un numero di dollari, per esempio 250.".into());
        f.show().expect("impostazioni mostrate nel backend di prova");
        // Prima a finestra alta (niente scorrimento): si scrive un valore sbagliato e Invio, e
        // compare l'errore. Poi la misura di serie: la sezione è in cima e l'errore sotto il bordo.
        f.window().set_size(slint::LogicalSize::new(720.0, 1400.0));
        f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        let spesa = || campo(&f, "Soglia di spesa mensile ($)");
        for _ in 0..30 {
            if ha_il_fuoco(&f, &spesa()) {
                break;
            }
            tasto_finestra(&f, Key::Tab);
        }
        scrivi(&f, "tanti");
        tasto_finestra(&f, Key::Return);
        let errore = || {
            ElementHandle::find_by_element_id(&f, "FinestraImpostazioni::errore-spesa-testo")
                .next()
                .expect("la riga d'errore c'è ed è visibile")
        };
        errore();
        f.window().set_size(slint::LogicalSize::new(720.0, 520.0));
        assert!(
            ElementHandle::find_by_element_id(&f, "FinestraImpostazioni::errore-spesa-testo")
                .next()
                .is_none_or(|e| e.absolute_position().y + e.size().height > 520.0),
            "all'apertura l'errore è sotto il bordo (altrimenti il test non prova nulla)"
        );
        // Si esce dalla casella e ci si torna con Tab (il giro ricomincia dall'alto). Con la testata
        // (Task 11b) la casella parte sotto il bordo della finestra minima e la ricerca del backend
        // di prova non la trova finché non è in vista: il fuoco si legge dal nome dell'elemento che
        // lo ha.
        let col_nome = || {
            use i_slint_core::accessibility::AccessibleStringProperty;
            i_slint_core::window::WindowInner::from_pub(f.window())
                .focus_item
                .borrow()
                .upgrade()
                .and_then(|i| i.accessible_string_property(AccessibleStringProperty::Label))
                .map(|e| e.to_string())
                .unwrap_or_default()
        };
        tasto_finestra(&f, Key::Tab);
        for _ in 0..40 {
            if col_nome() == "Soglia di spesa mensile ($)" {
                break;
            }
            tasto_finestra(&f, Key::Tab);
        }
        assert_eq!(col_nome(), "Soglia di spesa mensile ($)", "Tab arriva alla soglia di spesa");
        let (y, h) = (errore().absolute_position().y, errore().size().height);
        assert!(y >= 18.0 && y + h <= 520.0 + 0.5, "la riga d'errore è fuori vista: y {y} + {h}");
    }

    /// Fix 1, I-2: alla misura di serie (720×520) Tab fino a «Soglia di spesa mensile» la porta
    /// intera nell'area visibile (ogni controllo della sezione Claude scorre in vista).
    #[test]
    fn tab_porta_in_vista_la_soglia_di_spesa() {
        use slint::platform::{Key, WindowEvent};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().set_size(slint::LogicalSize::new(720.0, 520.0));
        f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        // Una casella oltre il bordo della finestra la ricerca non la vede (fuori dal ritaglio):
        // con Inter, più largo di Inter Tight, le righe vanno a capo prima e la casella parte
        // sotto i 520 px; «non trovata» vale quindi «sotto il bordo».
        let spesa = || {
            ElementHandle::find_by_accessible_label(&f, "Soglia di spesa mensile ($)")
                .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        };
        assert!(
            spesa().is_none_or(|c| c.absolute_position().y + c.size().height > 520.0 - 24.0),
            "all'apertura la casella è sotto il bordo (altrimenti il test non prova nulla)"
        );
        for _ in 0..30 {
            if spesa().is_some_and(|c| ha_il_fuoco(&f, &c)) {
                break;
            }
            tasto_finestra(&f, Key::Tab);
        }
        let spesa = || campo(&f, "Soglia di spesa mensile ($)");
        assert!(ha_il_fuoco(&f, &spesa()), "Tab arriva alla soglia di spesa");
        let (_, y, _, h) = dove_il_fuoco(&f).unwrap();
        assert!(y >= 18.0 && y + h <= 520.0 - 24.0 + 0.5, "la casella col fuoco è fuori vista: y {y} + {h}");
    }

    /// Fix 1, M-2 e M-3: a finestra minima (600 px) le caselle della sezione Claude restano larghe
    /// abbastanza e, collegato e da aggiornare, i due pulsanti vanno sotto il testo della card.
    #[test]
    fn sezione_claude_a_finestra_minima() {
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
        f.set_claude_collegato(true);
        f.set_claude_da_aggiornare(true);
        f.set_claude_stato("Da aggiornare".into());
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().set_size(slint::LogicalSize::new(600.0, 1400.0));
        for nome in ["Chiave da amministratore", "Avvisa quando un limite supera (%)", "Soglia di spesa mensile ($)"] {
            let l = campo(&f, nome).size().width;
            assert!(l >= 120.0, "«{nome}» largo solo {l}");
        }
        let titolo = elemento(&f, "Da aggiornare");
        let sotto = titolo.absolute_position().y + titolo.size().height;
        for nome in ["Scollega", "Aggiorna il collegamento"] {
            let p = elemento(&f, nome);
            assert!(p.absolute_position().y > sotto, "«{nome}» accanto al testo invece che sotto");
        }
        // Task 10: coi caratteri nuovi nessun pulsante esce dalla finestra né si accorcia.
        let tagliati = pulsanti_tagliati(&f, 600.0);
        assert!(tagliati.is_empty(), "{}", tagliati.join("\n"));
        // Alla misura di serie un pulsante solo (non collegato) resta accanto al testo.
        f.set_claude_collegato(false);
        f.set_claude_da_aggiornare(false);
        f.set_claude_stato("Non collegato".into());
        f.window().set_size(slint::LogicalSize::new(720.0, 1400.0));
        let titolo = elemento(&f, "Non collegato");
        let collega = elemento(&f, "Collega Claude Code");
        assert!(collega.absolute_position().y < titolo.absolute_position().y + 40.0, "«Collega» accanto al testo");
    }

    /// RC-33: «Togli» la chiave chiede conferma come «Scollega»: domanda, fuoco su «Annulla»
    /// (Invio lì non toglie nulla), Esc annulla, «Togli» rosso toglie davvero.
    #[test]
    fn togli_la_chiave_chiede_conferma() {
        use slint::platform::{Key, WindowEvent};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
        f.set_api_presente(true);
        f.set_api_ultime("1a2b".into());
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().set_size(slint::LogicalSize::new(760.0, 1400.0));
        f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        let tolte = std::rc::Rc::new(std::cell::Cell::new(0));
        let t = tolte.clone();
        f.on_api_togli(move || t.set(t.get() + 1));
        let chiusa = std::rc::Rc::new(std::cell::Cell::new(false));
        let c = chiusa.clone();
        f.on_chiudi(move || c.set(true));
        let domanda = "Togliere la chiave da amministratore?";
        let ce = |nome: &str| ElementHandle::find_by_accessible_label(&f, nome).next().is_some();
        let pulsante = |nome: &str| {
            ElementHandle::find_by_accessible_label(&f, nome)
                .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
                .unwrap_or_else(|| panic!("pulsante «{nome}»"))
        };

        // RC-46: con la chiave, le schede delle API si aprono anche da qui.
        let dettagli = std::rc::Rc::new(std::cell::Cell::new(0));
        let d = dettagli.clone();
        f.on_api_dettagli(move || d.set(d.get() + 1));
        pulsante("Dettagli delle API").invoke_accessible_default_action();
        assert_eq!(dettagli.get(), 1);

        pulsante("Togli").invoke_accessible_default_action();
        assert_eq!(tolte.get(), 0, "il primo «Togli» chiede soltanto");
        assert!(ce(domanda), "la domanda c'è");
        assert!(col_fuoco(&f).ends_with("annulla-togli"), "fuoco su «{}»", col_fuoco(&f));
        tasto_finestra(&f, Key::Return);
        assert!(!ce(domanda) && tolte.get() == 0, "Invio su «Annulla» chiude senza togliere");

        pulsante("Togli").invoke_accessible_default_action();
        tasto_finestra(&f, Key::Escape);
        assert!(!ce(domanda) && tolte.get() == 0 && !chiusa.get(), "Esc chiude la conferma, non la finestra");

        pulsante("Togli").invoke_accessible_default_action();
        tasto_finestra(&f, Key::Tab);
        assert!(col_fuoco(&f).ends_with("conferma-togli"), "Tab porta a «Togli»: «{}»", col_fuoco(&f));
        tasto_finestra(&f, Key::Return);
        assert_eq!(tolte.get(), 1, "il «Togli» rosso toglie");
        assert!(!ce(domanda));
        // Tolta la chiave (Rust riscrive lo stato) la conferma non resta appesa.
        f.set_api_presente(false);
        assert!(!ce("Togli"));
    }

    /// Le Impostazioni sulla scheda Collegamenti, coi controlli veri dei campi; restituisce gli
    /// eventi (salvataggi, eliminazioni, spostamenti, chiusura della finestra).
    fn scheda_collegamenti() -> (FinestraImpostazioni, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_COLLEGAMENTI);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        f.set_collegamenti(quattro_collegamenti());
        f.on_controlla_nome_collegamento(|n| crate::collegamenti::valida_nome(&n).err().unwrap_or_default().into());
        f.on_controlla_indirizzo_collegamento(|u| crate::collegamenti::valida_indirizzo(&u).err().unwrap_or_default().into());
        let eventi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let (e1, e2, e3, e4) = (eventi.clone(), eventi.clone(), eventi.clone(), eventi.clone());
        f.on_salva_collegamento(move |id, nome, url| {
            e1.borrow_mut().push(format!("salva [{id}] [{nome}] [{url}]"));
            "".into()
        });
        f.on_elimina_collegamento(move |id| e2.borrow_mut().push(format!("elimina {id}")));
        f.on_sposta_collegamento(move |id, verso| e3.borrow_mut().push(format!("sposta {id} {verso}")));
        f.on_chiudi(move || e4.borrow_mut().push("chiudi finestra".into()));
        (f, eventi)
    }

    fn tasto_finestra(f: &FinestraImpostazioni, testo: impl Into<slint::SharedString> + Clone) {
        use slint::platform::WindowEvent;
        f.window().dispatch_event(WindowEvent::KeyPressed { text: testo.clone().into() });
        f.window().dispatch_event(WindowEvent::KeyReleased { text: testo.into() });
    }

    fn scrivi(f: &FinestraImpostazioni, testo: &str) {
        for c in testo.chars() {
            tasto_finestra(f, c.to_string());
        }
    }

    fn campo(f: &FinestraImpostazioni, etichetta: &str) -> ElementHandle {
        ElementHandle::find_by_accessible_label(f, etichetta)
            .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
            .unwrap_or_else(|| panic!("nessun campo «{etichetta}»"))
    }

    /// La scheda: sezione «Collegamenti» fra Dispositivi e Sistema; righe coi pulsanti nominati;
    /// le frecce ai bordi spente; le azioni arrivano a Rust con l'id giusto.
    #[test]
    fn scheda_collegamenti_righe_e_ordine() {
        let (f, eventi) = scheda_collegamenti();
        assert_eq!(elemento(&f, "Collegamenti").accessible_item_selected(), Some(true));
        assert_eq!(elemento(&f, "Sposta su «Proxmox»").accessible_enabled(), Some(false), "già in cima");
        assert_eq!(elemento(&f, "Sposta giù «Stampante»").accessible_enabled(), Some(false), "già in fondo");
        assert!(ElementHandle::find_by_accessible_label(&f, "http://nas.esempio.lan/admin?x=1").next().is_some(), "indirizzo intero");
        elemento(&f, "Sposta giù «Proxmox»").invoke_accessible_default_action();
        elemento(&f, "Sposta su «Router»").invoke_accessible_default_action();
        assert_eq!(*eventi.borrow(), ["sposta proxmox 1", "sposta router -1"]);
        // Senza collegamenti: lo stato vuoto, e «Aggiungi un collegamento» resta.
        f.set_collegamenti(ModelRc::new(VecModel::from(Vec::<crate::CollegamentoUi>::new())));
        assert!(ElementHandle::find_by_accessible_label(&f, "Nessun collegamento").next().is_some());
        assert!(ElementHandle::find_by_accessible_label(&f, "Aggiungi un collegamento").next().is_some());
        // 18/11: a elenco vuoto il pulsante sta sotto il messaggio e al centro (come nel pannello).
        let messaggio = elemento(&f, "Nessun collegamento");
        let pulsante = elemento(&f, "Aggiungi un collegamento");
        let centro = |e: &ElementHandle| e.absolute_position().x + e.size().width / 2.0;
        assert!((centro(&messaggio) - centro(&pulsante)).abs() < 2.0, "centrato: {} contro {}", centro(&messaggio), centro(&pulsante));
        assert!(pulsante.absolute_position().y > messaggio.absolute_position().y + messaggio.size().height, "sotto il messaggio");
    }

    /// Il modulo: etichette visibili; controllo al blur solo su un campo toccato; l'errore sparisce
    /// appena corretto; Invio salva; Esc a livelli (campo, modulo, finestra).
    #[test]
    fn scheda_collegamenti_modulo_con_controlli() {
        use slint::platform::Key;
        let (f, eventi) = scheda_collegamenti();
        elemento(&f, "Aggiungi un collegamento").invoke_accessible_default_action();
        assert!(ElementHandle::find_by_accessible_label(&f, "NUOVO COLLEGAMENTO").next().is_some());
        // Il fuoco è nel Nome: Tab senza scrivere non segnala nulla (campo solo attraversato).
        tasto_finestra(&f, Key::Tab);
        assert_eq!(campo(&f, "Nome").accessible_description().as_deref(), Some(""));
        // Indirizzo sbagliato: al blur l'errore compare.
        scrivi(&f, "file:///x");
        tasto_finestra(&f, Key::Tab);
        let errore = campo(&f, "Indirizzo").accessible_description().unwrap_or_default();
        assert_eq!(errore, "Solo indirizzi http:// o https://");
        assert!(ElementHandle::find_by_accessible_label(&f, "Solo indirizzi http:// o https://").next().is_some(), "testo visibile");
        // Si torna nel campo, si seleziona tutto e si riscrive: l'errore sparisce al primo
        // carattere che rende l'indirizzo valido, prima di lasciare il campo.
        con_modificatori_finestra(&f, &[Key::Shift], Key::Tab);
        con_modificatori_finestra(&f, &[Key::Control], "a");
        scrivi(&f, "e");
        assert_eq!(campo(&f, "Indirizzo").accessible_description().as_deref(), Some(""));
        scrivi(&f, "sempio.lan:8006");
        // Invio col nome vuoto: il nome si segnala e prende il fuoco; nulla si salva.
        tasto_finestra(&f, Key::Return);
        assert_eq!(campo(&f, "Nome").accessible_description().as_deref(), Some("Scrivi un nome"));
        assert!(eventi.borrow().is_empty(), "{:?}", eventi.borrow());
        scrivi(&f, "Proxmox");
        assert_eq!(campo(&f, "Nome").accessible_description().as_deref(), Some(""), "corretto: errore via");
        tasto_finestra(&f, Key::Return);
        assert_eq!(*eventi.borrow(), ["salva [] [Proxmox] [esempio.lan:8006]"]);
        assert!(ElementHandle::find_by_accessible_label(&f, "NUOVO COLLEGAMENTO").next().is_none(), "salvato: modulo chiuso");
        // Modifica: i campi partono dai valori salvati; Esc esce dal campo, poi chiude il modulo
        // (senza salvare), poi chiude la finestra.
        elemento(&f, "Modifica «NAS»").invoke_accessible_default_action();
        assert_eq!(campo(&f, "Nome").accessible_value().as_deref(), Some("NAS"));
        assert_eq!(campo(&f, "Indirizzo").accessible_value().as_deref(), Some("http://nas.esempio.lan/admin?x=1"));
        tasto_finestra(&f, Key::Escape);
        assert!(ElementHandle::find_by_accessible_label(&f, "MODIFICA «NAS»").next().is_some(), "il primo Esc esce solo dal campo");
        tasto_finestra(&f, Key::Escape);
        assert!(ElementHandle::find_by_accessible_label(&f, "MODIFICA «NAS»").next().is_none(), "il secondo chiude il modulo");
        assert_eq!(eventi.borrow().len(), 1, "niente salvato né chiuso: {:?}", eventi.borrow());
        tasto_finestra(&f, Key::Escape);
        assert_eq!(eventi.borrow().last().map(String::as_str), Some("chiudi finestra"));
    }

    fn con_modificatori_finestra(f: &FinestraImpostazioni, modificatori: &[slint::platform::Key], t: impl Into<slint::SharedString> + Clone) {
        use slint::platform::WindowEvent;
        for m in modificatori {
            f.window().dispatch_event(WindowEvent::KeyPressed { text: (*m).into() });
        }
        tasto_finestra(f, t);
        for m in modificatori.iter().rev() {
            f.window().dispatch_event(WindowEvent::KeyReleased { text: (*m).into() });
        }
    }

    /// Il testo del controllo col fuoco (id dell'elemento, «Componente::id»), "" se nessuno.
    fn col_fuoco(f: &FinestraImpostazioni) -> String {
        let fuoco = i_slint_core::window::WindowInner::from_pub(f.window()).focus_item.borrow().upgrade();
        fuoco
            .as_ref()
            .and_then(|i| i.element_type_names_and_ids(0))
            .and_then(|v| v.first().map(|(_, id)| id.to_string()))
            .unwrap_or_default()
    }

    /// L'eliminazione chiede conferma in linea, dentro la riga, nominando il collegamento (Task
    /// 11b: la stessa forma della rimozione di una casa); il fuoco parte da «Annulla» (Invio lì
    /// non elimina); Esc annulla; «Rimuovi» elimina quell'id.
    #[test]
    fn scheda_collegamenti_conferma_di_eliminazione() {
        use slint::platform::Key;
        let (f, eventi) = scheda_collegamenti();
        let domanda = "Rimuovere «NAS»? Sparisce dal pannello e dalle Impostazioni.";
        let conferma = |f: &FinestraImpostazioni| {
            ElementHandle::find_by_accessible_label(f, domanda).find(|e| e.accessible_role() == Some(AccessibleRole::Text))
        };
        elemento(&f, "Rimuovi «NAS»…").invoke_accessible_default_action();
        let gruppo = ElementHandle::find_by_accessible_label(&f, "Conferma della rimozione di «NAS»").next().expect("il gruppo della conferma");
        assert_eq!(gruppo.accessible_role(), Some(AccessibleRole::Groupbox));
        assert!(conferma(&f).is_some(), "la domanda c'è, nel testo");
        assert!(col_fuoco(&f).ends_with("::annulla"), "fuoco su «{}»", col_fuoco(&f));
        tasto_finestra(&f, Key::Return);
        assert!(conferma(&f).is_none(), "Invio su «Annulla» chiude la conferma");
        // Tab resta nella conferma; Esc annulla senza chiudere la finestra.
        elemento(&f, "Rimuovi «NAS»…").invoke_accessible_default_action();
        tasto_finestra(&f, Key::Tab);
        assert!(col_fuoco(&f).ends_with("::rimuovi"), "fuoco su «{}»", col_fuoco(&f));
        tasto_finestra(&f, Key::Tab);
        assert!(col_fuoco(&f).ends_with("::annulla"), "fuoco su «{}»", col_fuoco(&f));
        tasto_finestra(&f, Key::Escape);
        assert!(conferma(&f).is_none());
        assert!(eventi.borrow().is_empty(), "{:?}", eventi.borrow());
        // «Rimuovi» elimina.
        elemento(&f, "Rimuovi «NAS»…").invoke_accessible_default_action();
        assert!(conferma(&f).is_some());
        elemento(&f, "Rimuovi «NAS»").invoke_accessible_default_action();
        assert!(conferma(&f).is_none());
        assert_eq!(*eventi.borrow(), ["elimina nas"]);
    }

    /// Giro di rifinitura del 14f: Esc a livelli anche nel modulo degli ambienti di Home
    /// Assistant (prima chiudeva la finestra, perdendo quanto scritto, token compreso).
    #[test]
    fn modulo_ambienti_esc_a_livelli() {
        use slint::platform::Key;
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        let chiusa = std::rc::Rc::new(std::cell::Cell::new(false));
        let c = chiusa.clone();
        f.on_chiudi(move || c.set(true));
        elemento(&f, "Aggiungi una casa").invoke_accessible_default_action();
        assert!(ElementHandle::find_by_accessible_label(&f, "NUOVA CASA").next().is_some());
        scrivi(&f, "Casa");
        tasto_finestra(&f, Key::Escape);
        assert!(ElementHandle::find_by_accessible_label(&f, "NUOVA CASA").next().is_some(), "il primo Esc esce dal campo");
        tasto_finestra(&f, Key::Escape);
        assert!(ElementHandle::find_by_accessible_label(&f, "NUOVA CASA").next().is_none(), "il secondo chiude il modulo");
        assert!(!chiusa.get(), "la finestra resta aperta");
        tasto_finestra(&f, Key::Escape);
        assert!(chiusa.get(), "il terzo chiude la finestra");
    }

    /// R1-17: un campo col fuoco ha l'anello bianco di tutti gli altri controlli, fuori dalla
    /// casella; uscito il fuoco l'anello sparisce. R1-19: il filo dei petali in cima è quello della
    /// gestione, 1,5 px arrotondato al pixel fisico.
    #[test]
    fn campo_col_fuoco_ha_l_anello_comune_e_filo_sul_pixel() {
        use slint::platform::Key;
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        let anelli = || ElementHandle::find_by_element_type_name(&f, "Anello").collect::<Vec<_>>();
        elemento(&f, "Aggiungi una casa").invoke_accessible_default_action();
        let nome = campo(&f, "Nome");
        let a = anelli();
        assert_eq!(a.len(), 1, "un anello sul campo col fuoco");
        let (pa, la) = (a[0].absolute_position(), a[0].size());
        let (pn, ln) = (nome.absolute_position(), nome.size());
        // L'anello circonda la casella: comincia a sinistra del testo e la copre in altezza.
        assert!(pa.x < pn.x && pa.x + la.width > pn.x + ln.width, "anello {pa:?} {la:?} campo {pn:?} {ln:?}");
        tasto_finestra(&f, Key::Escape);
        assert!(anelli().is_empty(), "fuori dal campo niente anello");

        let filo = |scala: f32| {
            f.global::<crate::Tema>().set_scala(scala);
            ElementHandle::find_by_element_id(&f, "FinestraImpostazioni::filo-petali").next().expect("filo").size().height
        };
        assert_eq!(filo(1.0), 2.0, "a 100% 2 px");
        assert!((filo(1.75) - 3.0 / 1.75).abs() < 0.001, "a 175% 3 px fisici: {}", filo(1.75));
    }

    /// Con la conferma aperta i pulsanti delle altre righe sono spenti (Narrator e UIA non li
    /// invocano) e la conferma non cambia; Esc la chiude e li riaccende. (Task 11b: la conferma è
    /// in linea, nella sua riga, non un riquadro sopra l'elenco: «un clic fuori annulla» non c'è
    /// più, non c'è nulla sopra da cliccare fuori.)
    #[test]
    fn conferma_righe_spente() {
        use slint::platform::Key;
        let (f, eventi) = scheda_collegamenti();
        let domanda = "Rimuovere «NAS»? Sparisce dal pannello e dalle Impostazioni.";
        elemento(&f, "Rimuovi «NAS»…").invoke_accessible_default_action();
        assert_eq!(elemento(&f, "Rimuovi «Router»…").accessible_enabled(), Some(false));
        elemento(&f, "Rimuovi «Router»…").invoke_accessible_default_action();
        assert!(ElementHandle::find_by_accessible_label(&f, domanda).next().is_some(), "la conferma non cambia");
        tasto_finestra(&f, Key::Escape);
        assert!(ElementHandle::find_by_accessible_label(&f, domanda).next().is_none(), "Esc annulla");
        assert_eq!(elemento(&f, "Rimuovi «Router»…").accessible_enabled(), Some(true));
        assert!(eventi.borrow().is_empty(), "{:?}", eventi.borrow());
    }

    // ─── M2, Task 4: lati della pillola, sezione Isola, selettore, quadranti ───

    fn testo_lato(t: &str) -> crate::ContenutoLatoUi {
        crate::ContenutoLatoUi { tipo: 1, testo: t.into(), ..Default::default() }
    }

    /// Le misure della pillola coi lati sono quelle di `lati::larghezza_riposo` e
    /// `lati::scarto_occhi_riposo`: un lato, due lati, la batteria col glifo; da allargata i lati
    /// non contano. Il nome per Narrator dice i valori, nell'ordine.
    #[test]
    fn misure_dei_lati_slint_e_rust() {
        use crate::lati::{larghezza_riposo, scarto_occhi_riposo};
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        assert_eq!(p.get_larghezza_pillola(), larghezza_riposo(0.0, 0.0), "senza lati: la pillola di riposo");
        assert_eq!(larghezza_riposo(0.0, 0.0), 116.0, "ridisegno F4: 116 come TwoCode");
        assert_eq!(p.get_scarto_occhi_riposo(), 0.0);

        p.set_lato_destro(testo_lato("CPU 23%"));
        let destro = p.get_ingombro_lato_destro();
        assert!(destro > 30.0, "il testo ha una larghezza: {destro}");
        assert_eq!(p.get_larghezza_pillola(), larghezza_riposo(0.0, destro));
        assert_eq!(p.get_scarto_occhi_riposo(), scarto_occhi_riposo(0.0, destro));
        assert_eq!(elemento(&p, "ItsyHome, CPU 23%").accessible_role(), Some(AccessibleRole::Button));

        p.set_lato_sinistro(crate::ContenutoLatoUi {
            tipo: 2,
            testo: "80%".into(),
            frazione: 0.8,
            tinta: crate::TintaBatteriaUi::Normale,
            ..Default::default()
        });
        let sinistro = p.get_ingombro_lato_sinistro();
        assert!(sinistro > 23.0, "glifo (19 + 4) più il testo: {sinistro}");
        assert_eq!(p.get_larghezza_pillola(), larghezza_riposo(sinistro, destro));
        assert_eq!(p.get_scarto_occhi_riposo(), 0.0, "due lati: occhi al centro");
        assert!(elemento(&p, "ItsyHome, batteria 80%, CPU 23%").accessible_role().is_some());
        assert_eq!(ElementHandle::find_by_element_type_name(&p, "GlifoBatteria").count(), 1);

        // Col puntino i lati restano; allargata la larghezza è quella dell'attenzione.
        p.set_aspetto(AspettoPillolaUi::Puntino);
        assert!(elemento(&p, "ItsyHome, batteria 80%, CPU 23%, una voce in attesa").accessible_role().is_some());
        assert_eq!(p.get_larghezza_pillola(), larghezza_riposo(sinistro, destro));
        p.set_aspetto(AspettoPillolaUi::Allargata);
        assert_eq!(p.get_larghezza_pillola(), crate::finestre::LARGHEZZA_ATTENZIONE);
        assert!(p.get_larghezza_riposo() <= crate::finestre::LARGHEZZA_BLOCCANTE);
    }

    /// Ridisegno F4, Task 3: la pillola a riposo senza lati è 116 × 32 (spec §5.8); coi due lati la
    /// larghezza segue `lati::larghezza_riposo`. Il ritaglio (`larghezza-visibile` ×
    /// `altezza-visibile`) è la pillola con le orecchie e il margine sopra, nient'altro: a riposo,
    /// coi lati, nell'attività e allargata (`finestre::visibile_pillola`).
    #[test]
    fn pillola_riposo_116_per_32() {
        use crate::finestre::{visibile_pillola, LARGHEZZA_ATTIVITA, LARGHEZZA_BLOCCANTE, ORECCHIO};
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        let visibile = |p: &Pillola| (p.get_larghezza_visibile(), p.get_altezza_visibile());
        assert_eq!((p.get_larghezza_pillola(), p.get_altezza_pillola()), (116.0, 32.0), "a riposo senza lati");
        assert_eq!(visibile(&p), visibile_pillola(116.0, 32.0));
        assert_eq!(visibile(&p), (116.0 + 2.0 * ORECCHIO, 8.0 + 32.0), "orecchie comprese, niente sotto la pillola");

        p.set_lato_sinistro(testo_lato("09:45"));
        p.set_lato_destro(testo_lato("21,5°"));
        let (sinistro, destro) = (p.get_ingombro_lato_sinistro(), p.get_ingombro_lato_destro());
        assert!(sinistro > 30.0 && destro > 30.0, "i lati hanno una larghezza: {sinistro} {destro}");
        assert_eq!(p.get_larghezza_pillola(), crate::lati::larghezza_riposo(sinistro, destro));
        assert!(p.get_larghezza_pillola() > 116.0);
        assert_eq!(p.get_altezza_pillola(), 32.0);
        assert_eq!(visibile(&p), visibile_pillola(p.get_larghezza_pillola(), 32.0));

        // Attività (Task 4, alta 36) e allargata di oggi (C4), col ritaglio che comprende le orecchie.
        p.set_testo_nome("Claude".into());
        crate::pillola::scrivi_stato(&p, crate::StatoPillolaUi::Attivita);
        assert_eq!(visibile(&p), visibile_pillola(LARGHEZZA_ATTIVITA, 36.0));
        p.set_aspetto(AspettoPillolaUi::Allargata);
        p.set_ferma(true);
        assert_eq!((p.get_larghezza_pillola(), p.get_altezza_pillola()), (LARGHEZZA_BLOCCANTE, 40.0));
        assert_eq!(visibile(&p), visibile_pillola(LARGHEZZA_BLOCCANTE, 40.0));
        assert!(visibile(&p).0 <= p.get_larghezza_finestra() && visibile(&p).1 <= p.get_altezza_finestra());
    }

    /// La foto della pillola (disegno vero, skia senza schermo) e la sua scala.
    fn foto_pillola(p: &Pillola) -> (slint::SharedPixelBuffer<slint::Rgba8Pixel>, f32) {
        let foto = p.window().take_snapshot().expect("il disegno della pillola");
        let scala = foto.width() as f32 / p.window().size().to_logical(p.window().scale_factor()).width;
        (foto, scala)
    }

    /// Il punto (x, y) logici della foto.
    fn punto(foto: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, scala: f32, x: f32, y: f32) -> slint::Rgba8Pixel {
        foto.as_slice()[(y * scala) as usize * foto.width() as usize + (x * scala) as usize]
    }

    /// Lascia finire le animazioni della pillola (la luce dura 1,2 s).
    fn fine_luce() {
        slint::platform::update_timers_and_animations();
        avanza(1300);
        slint::platform::update_timers_and_animations();
    }

    /// Ridisegno F4, Task 3: la pillola a riposo è la forma nera dell'isola, attaccata al bordo
    /// alto con le orecchie di 10 (nere in alto fuori dal corpo, concave: trasparenti sotto la
    /// curva e oltre i 10 px); angoli alti dritti, bassi tondi. Nessun petalo dell'aura di prima.
    #[test]
    fn pillola_riposo_nera_con_orecchie() {
        super::piattaforma_che_disegna();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        fine_luce();
        let (foto, scala) = foto_pillola(&p);
        let (l, a, o) = (p.get_larghezza_pillola(), p.get_altezza_pillola(), p.get_orecchio());
        let sinistra = (p.get_larghezza_finestra() - l) / 2.0;
        let destra = sinistra + l;
        let alto = p.get_margine_aura();
        let c = |x: f32, y: f32| punto(&foto, scala, x, y);
        let nero = |q: slint::Rgba8Pixel| q.a > 200 && q.r < 10 && q.g < 10 && q.b < 10;
        // Le orecchie, sulla prima riga: nere vicino al corpo, ai due lati.
        for (x, dove) in [(sinistra - 3.0, "orecchio sinistro"), (sinistra - 5.0, "orecchio sinistro"), (destra + 3.0, "orecchio destro"), (destra + 5.0, "orecchio destro")] {
            assert!(nero(c(x, alto + 0.5)), "{dove} a x {x}: {:?}", c(x, alto + 0.5));
        }
        // Oltre i 10 px e sotto la curva: trasparente.
        for (x, y, dove) in [
            (sinistra - o - 2.0, alto + 0.5, "oltre l'orecchio sinistro"),
            (destra + o + 2.0, alto + 0.5, "oltre l'orecchio destro"),
            (sinistra - 5.0, alto + 8.0, "sotto la curva a sinistra"),
            (destra + 5.0, alto + 8.0, "sotto la curva a destra"),
            (sinistra + 1.0, alto + a - 1.0, "angolo basso sinistro tondo"),
            (destra - 1.0, alto + a - 1.0, "angolo basso destro tondo"),
        ] {
            assert_eq!(c(x, y).a, 0, "{dove}: {:?}", c(x, y));
        }
        // Angoli alti dritti: il corpo è nero fin sul bordo, attaccato in alto.
        assert!(nero(c(sinistra + 1.0, alto + 0.5)) && nero(c(destra - 1.0, alto + 0.5)), "angoli alti dritti");
        // Nessun petalo nella pillola a riposo (orecchie comprese).
        let petali: Vec<(u8, u8, u8)> = (1..=6).map(|i| rgb_del_token(&format!("petalo-{i}"))).collect();
        for y in (alto as usize)..((alto + a) as usize) {
            for x in ((sinistra - o) as usize)..((destra + o) as usize) {
                let q = c(x as f32 + 0.5, y as f32 + 0.5);
                let petalo = petali.iter().any(|t| q.a > 0 && q.r.abs_diff(t.0) <= 12 && q.g.abs_diff(t.1) <= 12 && q.b.abs_diff(t.2) <= 12);
                assert!(!petalo, "un petalo dell'aura a ({x}, {y}): {q:?}");
            }
        }
    }

    /// Ridisegno F4, Task 3: `ContornoIsola` ora prende orecchie e raggi da fuori; il pannello
    /// resta quello di F1 (820 × 340, orecchie 10, angoli bassi 34), nel disegno vero.
    #[test]
    fn isola_del_pannello_invariata() {
        super::piattaforma_che_disegna();
        let p = pannello();
        let foto = p.window().take_snapshot().expect("il disegno del pannello");
        let scala = foto.width() as f32 / p.window().size().to_logical(p.window().scale_factor()).width;
        let c = |x: f32, y: f32| foto.as_slice()[(y * scala) as usize * foto.width() as usize + (x * scala) as usize];
        let nero = |q: slint::Rgba8Pixel| q.a > 200 && q.r < 10 && q.g < 10 && q.b < 10;
        // Orecchie: nere sulla prima riga vicino all'isola, trasparenti sotto la curva.
        for x in [5.0, 7.0, 813.0, 815.0] {
            assert!(nero(c(x, 0.5)), "orecchio a x {x}: {:?}", c(x, 0.5));
        }
        for (x, y) in [(5.0, 8.0), (815.0, 8.0)] {
            assert_eq!(c(x, y).a, 0, "sotto la curva a ({x}, {y}): {:?}", c(x, y));
        }
        // Angoli bassi di 34: trasparente nell'angolo, nero dove la curva è già passata.
        for (x, y) in [(12.0, 338.0), (808.0, 338.0)] {
            assert_eq!(c(x, y).a, 0, "angolo basso a ({x}, {y}): {:?}", c(x, y));
        }
        for (x, y) in [(10.0 + 34.0, 339.0), (810.0 - 34.0, 339.0), (11.0, 340.0 - 34.0)] {
            assert!(nero(c(x, y)), "isola a ({x}, {y}): {:?}", c(x, y));
        }
        // La luce del pannello c'è ancora: col tono «ti aspetta» il fondo dell'isola si accende.
        p.set_tono_isola(crate::TonoModuloUi::Aspetta);
        fine_luce();
        let foto = p.window().take_snapshot().expect("il disegno del pannello");
        let q = foto.as_slice()[(338.0 * scala) as usize * foto.width() as usize + (410.0 * scala) as usize];
        assert!(q.r > 60 && q.r > q.b + 40, "luce ambra in fondo all'isola: {q:?}");
    }

    /// Ridisegno F4, Task 3: la luce sale dal basso solo col tono che ce l'ha. `calmo`: nessun
    /// punto colorato nella pillola (occhi bianchi su nero); `guarda`, finita la dissolvenza: punti
    /// del colore di `Tema.luce-tono(guarda)` (attenuato sul nero) nella metà bassa.
    #[test]
    fn luce_solo_col_tono() {
        use crate::TonoModuloUi;
        super::piattaforma_che_disegna();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        let (l, a) = (p.get_larghezza_pillola(), p.get_altezza_pillola());
        let sinistra = (p.get_larghezza_finestra() - l) / 2.0;
        let alto = p.get_margine_aura();
        let meta_bassa = |foto: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, scala: f32| -> Vec<slint::Rgba8Pixel> {
            let mut v = vec![];
            for y in ((alto + a / 2.0) as usize)..((alto + a) as usize) {
                for x in ((sinistra + 2.0) as usize)..((sinistra + l - 2.0) as usize) {
                    v.push(punto(foto, scala, x as f32 + 0.5, y as f32 + 0.5));
                }
            }
            v
        };
        let colorato = |q: &slint::Rgba8Pixel| q.r.max(q.g).max(q.b) - q.r.min(q.g).min(q.b) > 24;

        p.set_tono(TonoModuloUi::Calmo);
        fine_luce();
        let (foto, scala) = foto_pillola(&p);
        let colorati = meta_bassa(&foto, scala).into_iter().filter(|q| colorato(q)).count();
        assert_eq!(colorati, 0, "calmo: nessuna luce sotto gli occhi");

        p.set_tono(TonoModuloUi::Guarda);
        fine_luce();
        let (foto, scala) = foto_pillola(&p);
        let luce = p.global::<crate::Tema>().invoke_luce_tono(TonoModuloUi::Guarda);
        let (r, g, b) = (luce.red(), luce.green(), luce.blue());
        let della_luce = |q: &slint::Rgba8Pixel| {
            let k = f32::from(q.b) / f32::from(b);
            q.b > 40 && (f32::from(q.r) - f32::from(r) * k).abs() <= 14.0 && (f32::from(q.g) - f32::from(g) * k).abs() <= 14.0
        };
        let accesi = meta_bassa(&foto, scala).iter().filter(|q| della_luce(q)).count();
        assert!(accesi > 20, "guarda: la luce blu dal basso ({accesi} punti)");
    }

    /// Ridisegno F4, Task 4 (spec §5.8, bozza `tc-pill-lavora`): l'attività è alta 36 e larga
    /// ferma per tipo: né il cronometro che scorre né un altro nome la cambiano. Con altre attività
    /// la capsula «+N» 32 × 28 sta a destra, dopo il cronometro, e il nome per Narrator le dice.
    #[test]
    fn pillola_attivita_alta_36_larghezza_ferma() {
        use crate::finestre::{visibile_pillola, LARGHEZZA_ATTIVITA};
        use crate::{StatoPillolaUi, TonoModuloUi};
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        p.set_icona_modulo(crate::pannello::icona("agenti"));
        p.set_testo_nome("my-shop".into());
        p.set_testo_resto("Modifica".into());
        p.set_cronometro("0:09".into());
        p.set_nome_attivita("my-shop, Modifica, meno di un minuto".into());
        p.set_stato(StatoPillolaUi::Attivita);
        p.set_tono(TonoModuloUi::Attivo);
        assert_eq!(p.get_altezza_pillola(), 36.0, "attività alta 36");
        assert_eq!(p.get_larghezza_pillola(), LARGHEZZA_ATTIVITA);
        assert!(!p.get_lati_visibili(), "i lati si nascondono");
        assert_eq!((p.get_larghezza_visibile(), p.get_altezza_visibile()), visibile_pillola(LARGHEZZA_ATTIVITA, 36.0));

        let ferma = |p: &Pillola, perche: &str| assert_eq!(p.get_larghezza_pillola(), LARGHEZZA_ATTIVITA, "{perche}");
        p.set_cronometro("12:34".into());
        ferma(&p, "cronometro più lungo");
        p.set_testo_nome("una sessione dal nome lunghissimo che non ci starebbe mai tutto nella pillola".into());
        ferma(&p, "nome lungo");
        // Il cronometro sta intero dentro la pillola e dopo il nome, anche col nome lungo.
        let (cx, cl) = (p.get_cronometro_x(), p.get_cronometro_larghezza());
        assert!(cl > 30.0, "il cronometro ha una larghezza: {cl}");
        assert!(cx + cl <= LARGHEZZA_ATTIVITA - 10.0, "il cronometro esce dalla pillola: {cx} + {cl}");
        assert!(cx >= 100.0, "il cronometro non copre occhi, icona e nome: {cx}");
        assert_eq!(p.get_capsula_larghezza(), 0.0, "senza altre attività niente capsula");

        p.set_altre("+2".into());
        p.set_nome_altre("altre 2 attività: blog, conti".into());
        ferma(&p, "con «+2»");
        assert_eq!((p.get_capsula_larghezza(), p.get_capsula_altezza()), (32.0, 28.0), "capsula «+N» 32 × 28");
        let (x, l) = (p.get_capsula_x(), p.get_capsula_larghezza());
        assert!(x + l <= LARGHEZZA_ATTIVITA - 4.0 && x + l >= LARGHEZZA_ATTIVITA - 16.0, "la capsula sta a destra: {x} + {l}");
        assert!(p.get_cronometro_x() + p.get_cronometro_larghezza() <= x - 6.0, "il cronometro prima della capsula");
        let nome = "ItsyHome, my-shop, Modifica, meno di un minuto, altre 2 attività: blog, conti";
        assert_eq!(elemento(&p, nome).accessible_role(), Some(AccessibleRole::Button));
    }

    /// Ridisegno F4, Task 6 (revisione del Task 4, m5): a scala 1 e 1,75 l'attività con un nome
    /// lungo, il cronometro più largo e «+2» tiene la stessa geometria logica: larghezza ferma,
    /// cronometro intero fra il nome e la capsula, capsula 32 × 28 a destra; il nome si accorcia.
    /// La vista è quella che scrive Rust dalla scelta dell'arbitro (`pillola::imposta`).
    #[test]
    fn pillola_attivita_a_175_cronometro_e_capsula_dentro() {
        use crate::arbitro::{Arbitro, Attivita};
        use crate::finestre::LARGHEZZA_ATTIVITA;
        use slint::platform::WindowEvent;
        piattaforma_di_prova();
        let t = std::time::Instant::now();
        let lungo = "una sessione dal nome lunghissimo che non ci starebbe mai tutto nella pillola";
        let at: Vec<Attivita> = [("a", "blog"), ("b", "conti"), ("c", lungo)]
            .iter()
            .enumerate()
            .map(|(i, (id, nome))| Attivita {
                modulo: "agenti",
                id: (*id).into(),
                nome: (*nome).into(),
                resto: "Modifica".into(),
                dal: Some(t),
                iniziata: t + std::time::Duration::from_secs(i as u64),
                copertina: false,
                rovescia: None,
            })
            .collect();
        let a = crate::attenzione::Attese::default();
        let m = Arbitro::default().scegli(&a, &at, &[], &["agenti"], false, t);
        let vista = crate::pillola::da_mostra(crate::umore::Umore::Tranquillo, &m, &a, &at, &[]);
        let mut misure = vec![];
        for scala in [1.0f32, 1.75] {
            let p = Pillola::new().expect("pillola");
            p.show().expect("pillola mostrata nel backend di prova");
            p.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scala });
            p.window().set_size(slint::PhysicalSize::new(
                (p.get_larghezza_finestra() * scala).round() as u32,
                (p.get_altezza_finestra() * scala).round() as u32,
            ));
            crate::pillola::imposta(&p, &vista);
            crate::pillola::scrivi_tempo(&p, &vista, t + std::time::Duration::from_secs(3725));
            assert_eq!(p.get_stato(), crate::StatoPillolaUi::Attivita);
            assert_eq!((p.get_testo_nome().as_str(), p.get_altre().as_str(), p.get_cronometro().as_str()), (lungo, "+2", "1:02:05"));
            assert_eq!(p.get_larghezza_pillola(), LARGHEZZA_ATTIVITA, "scala {scala}: larghezza ferma");
            let (cx, cl) = (p.get_cronometro_x(), p.get_cronometro_larghezza());
            let (kx, kl) = (p.get_capsula_x(), p.get_capsula_larghezza());
            assert_eq!((kl, p.get_capsula_altezza()), (32.0, 28.0), "scala {scala}: capsula «+2» 32 × 28");
            assert!(kx + kl <= LARGHEZZA_ATTIVITA - 4.0, "scala {scala}: la capsula dentro: {kx} + {kl}");
            assert!(cl > 30.0 && cx + cl <= kx - 6.0, "scala {scala}: cronometro intero prima della capsula: {cx} + {cl}, {kx}");
            assert!(cx >= 100.0, "scala {scala}: il cronometro non copre occhi, icona e nome: {cx}");
            let nome = "ItsyHome, ".to_owned() + p.get_nome_attivita().as_str() + ", " + p.get_nome_altre().as_str();
            assert_eq!(elemento(&p, &nome).accessible_role(), Some(AccessibleRole::Button), "scala {scala}");
            misure.push((cx, cl, kx, kl));
        }
        assert_eq!(misure[0], misure[1], "la geometria logica non cambia con la scala");
    }

    /// Ridisegno F4, Task 4 (bozza `tc-pill-fatto`): il fatto ha gli occhi ad arco «^ ^» e la luce
    /// verde acqua (`fatto`, decisione di Paolo del 10/12: non più blu) finché non lo guardi; visto,
    /// la luce resta verde acqua e sfuma in 2,8 s (una volta sola, nessun timer), poi nessuna luce.
    #[test]
    fn pillola_fatto_occhi_ad_arco_luce_verde_acqua() {
        use crate::finestre::{ALTEZZA_ATTIVITA, LARGHEZZA_FATTO};
        use crate::{StatoPillolaUi, TonoModuloUi};
        super::piattaforma_che_disegna();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        p.set_testo_nome("blog".into());
        p.set_testo_resto("ha finito".into());
        p.set_stato(StatoPillolaUi::Fatto);
        p.set_tono(TonoModuloUi::Fatto);
        fine_luce();
        assert!(p.get_occhi_ad_arco(), "fatto: occhi ad arco");
        assert_eq!((p.get_larghezza_pillola(), p.get_altezza_pillola()), (LARGHEZZA_FATTO, ALTEZZA_ATTIVITA));

        // I punti della metà bassa che hanno la tinta `t` (attenuata sul nero dalla radiale).
        let tinti = |p: &Pillola, t: (u8, u8, u8)| -> usize {
            let (foto, scala) = foto_pillola(p);
            let (l, a) = (p.get_larghezza_pillola(), p.get_altezza_pillola());
            let sinistra = (p.get_larghezza_finestra() - l) / 2.0;
            let alto = p.get_margine_aura();
            let massimo = f32::from(t.0.max(t.1).max(t.2));
            let mut n = 0;
            for y in ((alto + a / 2.0) as usize)..((alto + a) as usize) {
                for x in ((sinistra + 2.0) as usize)..((sinistra + l - 2.0) as usize) {
                    let q = punto(&foto, scala, x as f32 + 0.5, y as f32 + 0.5);
                    let qm = f32::from(q.r.max(q.g).max(q.b));
                    let k = qm / massimo;
                    let vicino = |c: u8, v: u8| (f32::from(v) - f32::from(c) * k).abs() <= 12.0;
                    if qm > 40.0 && vicino(t.0, q.r) && vicino(t.1, q.g) && vicino(t.2, q.b) {
                        n += 1;
                    }
                }
            }
            n
        };
        let (blu, verde) = (rgb_del_token("petalo-3"), rgb_del_token("fatto"));
        assert_eq!(blu, (0x60, 0xa5, 0xfa));
        assert_eq!(verde, (0x2d, 0xd4, 0xbf));
        let (b, v) = (tinti(&p, blu), tinti(&p, verde));
        assert!(v > 20 && b == 0, "non visto: luce verde acqua ({v} punti verdi, {b} blu)");

        // Visto: all'inizio della sfumatura la luce è sempre verde acqua, mai blu.
        p.set_fatto_visto(true);
        slint::platform::update_timers_and_animations();
        avanza(50);
        slint::platform::update_timers_and_animations();
        let (b, v) = (tinti(&p, blu), tinti(&p, verde));
        assert!(v > 20 && b == 0, "visto: luce verde acqua ({v} punti verdi, {b} blu)");
        assert!(p.get_occhi_ad_arco(), "visto: sempre ad arco");
        // Finita la sfumatura (2,8 s), nessuna luce.
        avanza(2900);
        slint::platform::update_timers_and_animations();
        let (b, v) = (tinti(&p, blu), tinti(&p, verde));
        assert!(b == 0 && v == 0, "sfumata: nessuna luce ({b} blu, {v} verdi)");

        // Revisione finale F4 (Minor T4 m7): col movimento ridotto niente sfumatura. Un fatto
        // nuovo ha subito la luce verde acqua e, visto, la luce si spegne di colpo (0 ms, non 2,8 s).
        p.global::<crate::Movimento>().set_ridotto(true);
        p.set_fatto_visto(false);
        slint::platform::update_timers_and_animations();
        let (b, v) = (tinti(&p, blu), tinti(&p, verde));
        assert!(v > 20 && b == 0, "ridotto, non visto: luce verde acqua subito ({b} blu, {v} verdi)");
        p.set_fatto_visto(true);
        slint::platform::update_timers_and_animations();
        avanza(50);
        slint::platform::update_timers_and_animations();
        let (b, v) = (tinti(&p, blu), tinti(&p, verde));
        assert!(b == 0 && v == 0, "ridotto, visto: luce spenta subito ({b} blu, {v} verdi)");
        assert!(p.get_occhi_ad_arco(), "ridotto, visto: il fatto resta (occhi ad arco) fino alla fine dei 2,8 s");
    }

    /// La pillola nell'attività della Musica com'è scritta da Rust (G1.5): «Yellow» di Queen, che
    /// suona, con la copertina se `copertina` (l'immagine la scrive il ponte, qui a mano).
    fn musica_nella_pillola(p: &Pillola, copertina: bool) {
        use crate::arbitro::{Arbitro, Attivita};
        let t = std::time::Instant::now();
        let at = [Attivita { modulo: "musica", id: "musica".into(), nome: "Yellow".into(), resto: "Queen".into(), dal: None, iniziata: t, copertina, rovescia: None }];
        let a = crate::attenzione::Attese::default();
        let m = Arbitro::default().scegli(&a, &at, &[], &["agenti", "musica"], false, t);
        let mut vista = crate::pillola::da_mostra(crate::umore::Umore::Tranquillo, &m, &a, &at, &[]);
        vista.nome_copertina = "Pausa, Yellow".into();
        crate::pillola::imposta(p, &vista);
        crate::pillola::scrivi_tempo(p, &vista, t);
    }

    /// Una copertina 64 × 64 tutta di un colore (rosso pieno: nella pillola nera non c'è altro rosso).
    fn copertina_rossa() -> slint::Image {
        let mut b = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(64, 64);
        for q in b.make_mut_slice() {
            *q = slint::Rgba8Pixel { r: 255, g: 0, b: 0, a: 255 };
        }
        slint::Image::from_rgba8(b)
    }

    /// G1.5 (spec Focus + Musica §5.3): nell'attività della Musica la copertina prende il posto
    /// dell'icona del modulo, 16 × 16 con gli angoli di raggio 4 (l'angolo resta nero, il centro è
    /// la copertina); senza copertina l'icona `music`, come ogni attività.
    #[test]
    fn pillola_musica_copertina() {
        super::piattaforma_che_disegna();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        p.set_icona_modulo(crate::pannello::icona("musica"));
        p.set_copertina(copertina_rossa());
        musica_nella_pillola(&p, true);
        assert!(p.get_con_copertina(), "Rust scrive che c'è la copertina");
        fine_luce();
        let riquadro = ElementHandle::find_by_element_id(&p, "Pillola::riquadro-copertina").next().expect("il riquadro della copertina");
        assert_eq!((riquadro.size().width, riquadro.size().height), (16.0, 16.0), "copertina 16 × 16");
        assert_eq!(super::lunghezza_del_token(&super::tema_slint(), "raggio-copertina"), 4.0, "angoli di raggio 4");
        assert!(ElementHandle::find_by_element_id(&p, "Pillola::icona-attivita").next().is_none(), "niente icona del modulo");
        let (foto, scala) = foto_pillola(&p);
        let pos = riquadro.absolute_position();
        let rosso = |q: slint::Rgba8Pixel| q.r > 200 && q.g < 40 && q.b < 40;
        assert!(rosso(punto(&foto, scala, pos.x + 8.0, pos.y + 8.0)), "il centro è la copertina");
        assert!(rosso(punto(&foto, scala, pos.x + 8.0, pos.y + 0.5)), "il bordo alto al centro è la copertina");
        for (dx, dy) in [(0.5, 0.5), (15.5, 0.5), (0.5, 15.5), (15.5, 15.5)] {
            let q = punto(&foto, scala, pos.x + dx, pos.y + dy);
            assert!(!rosso(q), "angolo ({dx}, {dy}) tondo, di raggio 4: {q:?}");
        }

        // Senza copertina: l'icona del modulo (`music`), nessun rosso.
        musica_nella_pillola(&p, false);
        assert!(!p.get_con_copertina());
        assert!(ElementHandle::find_by_element_id(&p, "Pillola::riquadro-copertina").next().is_none(), "niente copertina");
        let icona = ElementHandle::find_by_element_id(&p, "Pillola::icona-attivita").next().expect("l'icona del modulo");
        assert_eq!((icona.size().width, icona.size().height), (16.0, 16.0));
        let (foto, scala) = foto_pillola(&p);
        let pos = icona.absolute_position();
        for y in 0..16 {
            for x in 0..16 {
                let q = punto(&foto, scala, pos.x + x as f32 + 0.5, pos.y + y as f32 + 0.5);
                assert!(!rosso(q), "nessuna copertina vecchia a ({x}, {y}): {q:?}");
            }
        }
    }

    /// G1.5 (spec §5.3, approvato da Paolo): nell'attività della Musica il clic si divide in due
    /// zone. La copertina (bersaglio di 32 px attorno ai 16 dell'immagine, fra gli occhi e il nome)
    /// è un pulsante per Narrator col nome composto in Rust («Pausa, Yellow») e manda
    /// `copertina-premuta`; il resto (il nome) apre il pannello come oggi (`cliccata`). Fuori dalla
    /// Musica la zona non c'è e il punto della copertina apre il pannello.
    #[test]
    fn clic_sulla_copertina_avvia_pausa() {
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        let eventi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<&str>::new()));
        let e = eventi.clone();
        p.on_cliccata(move || e.borrow_mut().push("cliccata"));
        let e = eventi.clone();
        p.on_copertina_premuta(move || e.borrow_mut().push("copertina"));
        musica_nella_pillola(&p, true);

        let zona = elemento(&p, "Pausa, Yellow");
        assert_eq!(zona.accessible_role(), Some(AccessibleRole::Button), "la copertina è un pulsante per Narrator");
        let (pos, lato) = (zona.absolute_position(), zona.size());
        assert!(lato.width >= 32.0 && lato.height >= 32.0, "bersaglio di almeno 32 px: {lato:?}");
        let sinistra = (p.get_larghezza_finestra() - p.get_larghezza_pillola()) / 2.0;
        let riquadro = ElementHandle::find_by_element_id(&p, "Pillola::riquadro-copertina").next().expect("la copertina");
        let r = riquadro.absolute_position();
        assert!(pos.x <= r.x && pos.x + lato.width >= r.x + 16.0, "la zona contiene la copertina");
        assert!(pos.x >= sinistra + 14.0 + 28.0, "la zona non copre gli occhi: {}", pos.x - sinistra);
        let nome = ElementHandle::find_by_element_id(&p, "Pillola::nome-testo").next().expect("il nome");
        assert!(pos.x + lato.width <= nome.absolute_position().x, "la zona finisce prima del nome");

        clic_sulla_pillola(&p, pos.x + lato.width / 2.0, pos.y + lato.height / 2.0, true);
        assert_eq!(*eventi.borrow(), ["copertina"], "clic sulla copertina: avvia/pausa, non il pannello");
        let n = nome.absolute_position();
        clic_sulla_pillola(&p, n.x + 4.0, n.y + nome.size().height / 2.0, true);
        assert_eq!(*eventi.borrow(), ["copertina", "cliccata"], "clic sul nome: il pannello come oggi");
        zona.invoke_accessible_default_action();
        assert_eq!(*eventi.borrow(), ["copertina", "cliccata", "copertina"], "Narrator: l'azione predefinita della copertina");
        // La rotella sopra la copertina resta il volume del PC (spec §5.3): la zona non la prende.
        let volume = std::rc::Rc::new(std::cell::RefCell::new(Vec::<f32>::new()));
        let v = volume.clone();
        p.on_rotella(move |d| v.borrow_mut().push(d));
        p.set_rotella_attiva(true);
        zona.scroll(0.0, 60.0);
        assert_eq!(*volume.borrow(), [60.0], "la rotella sulla copertina cambia il volume");

        // Un'attività di Claude: nessuna zona, il punto della copertina apre il pannello.
        eventi.borrow_mut().clear();
        let t = std::time::Instant::now();
        let at = [crate::arbitro::Attivita { modulo: "agenti", id: "x".into(), nome: "my-shop".into(), resto: "Modifica".into(), dal: Some(t), iniziata: t, copertina: false, rovescia: None }];
        let a = crate::attenzione::Attese::default();
        let m = crate::arbitro::Arbitro::default().scegli(&a, &at, &[], &["agenti"], false, t);
        crate::pillola::imposta(&p, &crate::pillola::da_mostra(crate::umore::Umore::Tranquillo, &m, &a, &at, &[]));
        assert_eq!(p.get_nome_copertina(), "", "fuori dalla Musica nessun nome per la copertina");
        assert!(ElementHandle::find_by_accessible_label(&p, "Pausa, Yellow").next().is_none());
        clic_sulla_pillola(&p, pos.x + lato.width / 2.0, pos.y + lato.height / 2.0, true);
        assert_eq!(*eventi.borrow(), ["cliccata"]);
    }

    /// G1.5 (spec §5.3, D5): l'avanzamento è una linea alta 2 in fondo alla pillola d'attività,
    /// larga quanto la frazione (0.25: un quarto della pillola), nel colore del tono; con −1
    /// nessuna linea (assenza ≠ zero).
    #[test]
    fn avanzamento_in_pillola() {
        use crate::finestre::LARGHEZZA_ATTIVITA;
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        musica_nella_pillola(&p, false);
        assert_eq!(p.get_avanzamento(), -1.0, "di partenza nessuna linea");
        assert!(ElementHandle::find_by_element_id(&p, "Pillola::linea-avanzamento").next().is_none(), "−1: nessuna linea");
        p.set_avanzamento(0.25);
        let linea = ElementHandle::find_by_element_id(&p, "Pillola::linea-avanzamento").next().expect("la linea");
        assert_eq!((linea.size().width, linea.size().height), (LARGHEZZA_ATTIVITA / 4.0, 2.0), "un quarto, alta 2");
        let sinistra = (p.get_larghezza_finestra() - p.get_larghezza_pillola()) / 2.0;
        let pos = linea.absolute_position();
        assert_eq!(pos.x, sinistra, "parte dal bordo sinistro della pillola");
        assert_eq!(pos.y + 2.0, p.get_margine_aura() + p.get_altezza_pillola(), "in fondo alla pillola");
        p.set_avanzamento(-1.0);
        assert!(ElementHandle::find_by_element_id(&p, "Pillola::linea-avanzamento").next().is_none(), "−1: nessuna linea");
        // Fuori dall'attività (a riposo) nessuna linea, anche con un valore rimasto.
        p.set_avanzamento(0.5);
        crate::pillola::imposta(&p, &crate::pillola::VistaPillola::riposo(crate::umore::Umore::Tranquillo));
        assert!(ElementHandle::find_by_element_id(&p, "Pillola::linea-avanzamento").next().is_none(), "a riposo nessuna linea");
    }

    /// Un permesso di Claude Code nella pillola, come lo scrive Rust (la scelta dell'arbitro,
    /// `pillola::da_mostra` e `pillola::imposta`): la voce `id` col nome della sessione e il
    /// comando, «Nega» e «Consenti», e `altri` bloccanti più nuovi dietro di lei (« +N»).
    fn permesso_nella_pillola(p: &Pillola, id: &str, sessione: &str, comando: &str, altri: usize) {
        use crate::attenzione::{Attese, DatiPermesso, Livello, Pulsante};
        let t = std::time::Instant::now();
        let mut a = Attese::default();
        let mut v = crate::attenzione::test::voce(id, Livello::Bloccante, t - std::time::Duration::from_secs(60));
        v.fonte = crate::attenzione::Fonte::Claude;
        v.titolo = format!("Claude chiede: Comando {comando}");
        v.pulsanti = vec![Pulsante::new("nega", "Nega"), Pulsante::delicato("consenti", "Consenti")];
        v.permesso = Some(DatiPermesso {
            sessione: sessione.into(),
            strumento: "Comando".into(),
            campo: "TERMINALE".into(),
            comando: comando.into(),
            cartella: sessione.into(),
            alle: 0,
        });
        a.metti(v);
        for i in 0..altri {
            a.metti(crate::attenzione::test::voce(&format!("altro.{i}"), Livello::Bloccante, t));
        }
        let scelta = crate::arbitro::Arbitro::default().scegli(&a, &[], &[], &["agenti"], false, t);
        crate::pillola::imposta(p, &crate::pillola::da_mostra(crate::umore::Umore::TiCerca, &scelta, &a, &[], &[]));
    }

    /// Giro grafico, Task 4 (A4): nel bloccante fermo 540 × 40 il nome ha il suo minimo e il
    /// comando intero tiene «Consenti»; «Apri» scatta solo se è il comando a non starci. I
    /// pulsanti restano dove erano (Nega 364, secondo 454, larghi 80).
    #[test]
    fn geometria_bloccante_ferma_e_nome_col_minimo() {
        use crate::moduli::misura::{larghezza, Stile};
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        // Un comando che ci sta anche col nome al minimo: «Consenti», nome oltre i 40 px di prima.
        permesso_nella_pillola(&p, "claude.permesso.1", "progetto-alfa", "npm test -- app", 0);
        assert_eq!((p.get_larghezza_pillola(), p.get_altezza_pillola()), (540.0, 40.0));
        assert!(!p.get_testo_tagliato(), "il comando ci sta intero");
        assert_eq!(p.get_pulsanti().row_data(1).expect("secondo").testo, "Consenti");
        // «progetto-alfa» intero (84 px) ci sta: il minimo garantito è 88, non lo si taglia prima.
        assert!(!p.get_nome_tagliato() && p.get_larghezza_nome_allerta() >= 80.0, "nome intero: {}", p.get_larghezza_nome_allerta());
        // Le posizioni dei pulsanti dentro la pillola.
        let sinistra = (p.get_larghezza_finestra() - 540.0) / 2.0;
        let x = |nome: &str| ElementHandle::find_by_accessible_label(&p, nome).next().unwrap_or_else(|| panic!("«{nome}»")).absolute_position().x - sinistra;
        assert_eq!((x("Nega"), x("Consenti")), (364.0, 454.0));
        // Il minimo di Slint è quello di Rust.
        assert_eq!(p.get_minimo_nome_bloccante(), crate::pillola::MINIMO_NOME_BLOCCANTE);
        // Il comando lungo (34 caratteri, ~245 px) non ci sta nei 302 px con il nome a 88 + 8:
        // «Apri» (decisione di Paolo, 05/12: vale il comando, il nome ha il suo minimo).
        permesso_nella_pillola(&p, "claude.permesso.1", "progetto-alfa", "npm test -- checkout --watch=false", 0);
        assert!(larghezza("npm test -- checkout --watch=false", Stile::ComandoBloccante) > 206.0);
        assert!(p.get_testo_tagliato() && p.get_resto_tagliato());
        assert_eq!(p.get_pulsanti().row_data(1).expect("secondo").testo, "Apri");
        // 80 caratteri: sempre «Apri».
        permesso_nella_pillola(&p, "claude.permesso.1", "blog", &"x".repeat(80), 0);
        assert!(p.get_testo_tagliato());
        assert_eq!(p.get_pulsanti().row_data(1).expect("secondo").testo, "Apri");
        assert_eq!((p.get_larghezza_pillola(), p.get_altezza_pillola()), (540.0, 40.0));
    }

    /// «Nega» e il secondo pulsante della pillola hanno lo stesso peso: nessun peso scritto nel
    /// blocco dei pulsanti e il componente li pesa tutti con `Tema.peso-pulsante`.
    #[test]
    fn nega_e_secondo_stesso_peso() {
        let pillola = include_str!("../ui/pillola.slint");
        let blocco = &pillola[pillola.find("for p[i] in pulsanti: Pulsante {").expect("blocco dei pulsanti")..];
        assert!(!blocco.contains("font-weight"), "la pillola non pesa i suoi pulsanti");
        assert!(include_str!("../ui/componenti.slint").contains("font-weight: Tema.peso-pulsante;"));
    }

    /// Giro grafico, Task 4 (tavola 11A): con «Non disturbare» la pillola a riposo ha gli occhi
    /// socchiusi (metà altezza, senza bagliore) e il suo nome per Narrator lo dice.
    #[test]
    fn non_disturbare_si_vede() {
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        // Il segno: occhi socchiusi (metà altezza) e senza bagliore, fermi, solo a riposo.
        assert!(include_str!("../ui/pillola.slint").contains("socchiusi: non-disturbare && !allargata && !media;"));
        let faccia = include_str!("../ui/faccia.slint");
        assert!(faccia.contains("socchiuso ? 4px : altezza-occhio") && faccia.contains("border-top-left-radius: socchiuso ? 0px") && faccia.contains("forma == FormaOcchio.aperto && !socchiuso ? 5px : 0px"));
        assert!(faccia.contains("running: attivo && !dorme && !contento && !socchiusi;"), "niente battito");
        assert!(elemento(&p, "ItsyHome").accessible_role().is_some());
        p.set_non_disturbare(true);
        assert!(elemento(&p, "ItsyHome, Non disturbare").accessible_role().is_some(), "il nome dice «Non disturbare»");
        p.set_aspetto(AspettoPillolaUi::Puntino);
        assert!(elemento(&p, "ItsyHome, Non disturbare, una voce in attesa").accessible_role().is_some());
        p.set_non_disturbare(false);
        assert!(ElementHandle::find_by_accessible_label(&p, "ItsyHome, Non disturbare").next().is_none());
    }

    /// G A19 e prova dal vivo di Paolo (11/12): il puntino è pieno e sta sotto, al centro fra i
    /// due occhi (accanto all'occhio destro non piaceva); nessun anello nel codice.
    #[test]
    fn puntino_pieno_sotto_fra_gli_occhi() {
        let pillola = include_str!("../ui/pillola.slint");
        let puntino = &pillola[pillola.find("if aspetto == AspettoPillolaUi.puntino: Rectangle {").expect("puntino")..];
        let puntino = &puntino[..puntino.find("\n            }").expect("fine del puntino")];
        assert!(puntino.contains("x: (parent.width - self.width) / 2;"), "al centro fra gli occhi: {puntino}");
        assert!(puntino.contains("y: parent.height - 8px;"), "sotto gli occhi, dentro la pillola");
        assert!(puntino.contains("background: Tema.colore-livello(livello);"), "pieno per ogni livello");
        assert!(!puntino.contains("border-width") && !puntino.contains("transparent"), "mai un anello");
    }

    /// UX A23: il fatto con la durata dice «ha finito in 3:12» (e a parole «in 3 minuti»).
    #[test]
    fn fatto_dice_in() {
        use crate::arbitro::{Arbitro, Fatto};
        use crate::attenzione::Attese;
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        let t = std::time::Instant::now();
        let f = [Fatto {
            modulo: "agenti",
            id: "f".into(),
            nome: "progetto-a".into(),
            resto: "ha finito".into(),
            durata: Some(std::time::Duration::from_secs(192)),
            finito: t,
            visto_alle: None,
        }];
        let m = Arbitro::default().scegli(&Attese::default(), &[], &f, &["agenti"], false, t);
        let v = crate::pillola::da_mostra(crate::umore::Umore::Tranquillo, &m, &Attese::default(), &[], &f);
        crate::pillola::imposta(&p, &v);
        crate::pillola::scrivi_tempo(&p, &v, t);
        assert_eq!((p.get_testo_nome().as_str(), p.get_testo_resto().as_str()), ("progetto-a", "ha finito in 3:12"));
        assert_eq!(p.get_cronometro().as_str(), "");
        assert_eq!(p.get_nome_attivita().as_str(), "progetto-a, ha finito in 3 minuti");
    }

    /// UX A26: i lati scrivono «80 %» come il pannello. Il carattere dei lati (mono) non ha lo
    /// spazio stretto U+202F (il pannello scrive lo spazio comune): eccezione documentata, si usa
    /// lo spazio comune, lo stesso del pannello.
    #[test]
    fn percento_con_spazio_stretto() {
        use crate::lati::{contenuto, ContenutoLato, DatiLati, Lato};
        let mono = ttf_parser::Face::parse(include_bytes!("../assets/font/JetBrainsMonoNL-Medium.ttf"), 0).expect("mono");
        assert!(mono.glyph_index('\u{202f}').is_none(), "se il mono avesse U+202F andrebbe usato");
        let d = DatiLati { cpu: Some(80.0), ..Default::default() };
        assert_eq!(contenuto(&Lato::Cpu, &d), ContenutoLato::Testo("CPU 80 %".into()));
    }

    /// Un clic sinistro sulla pillola nel punto (x, y) della finestra: `mosso` = il puntatore ci
    /// arriva da un punto accanto (come una mano), altrimenti premuto e rilasciato da fermo.
    fn clic_sulla_pillola(p: &Pillola, x: f32, y: f32, mosso: bool) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let posizione = slint::LogicalPosition::new(x, y);
        if mosso {
            p.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x - 1.0, y) });
            p.window().dispatch_event(WindowEvent::PointerMoved { position: posizione });
        }
        p.window().dispatch_event(WindowEvent::PointerPressed { position: posizione, button: PointerEventButton::Left });
        p.window().dispatch_event(WindowEvent::PointerReleased { position: posizione, button: PointerEventButton::Left });
    }

    /// Il canale rosso più alto nella fascia [x0, x1) × [y0, y1) logici della foto (il testo
    /// bianco arriva a 255, il grigio `testo-2` a 0xc4; la luce blu dal basso resta bassa in rosso).
    fn rosso_massimo(foto: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, scala: f32, (x0, x1): (f32, f32), (y0, y1): (f32, f32)) -> u8 {
        let mut massimo = 0;
        for y in (y0 * scala) as usize..(y1 * scala) as usize {
            for x in (x0 * scala) as usize..(x1 * scala) as usize {
                massimo = massimo.max(foto.as_slice()[y * foto.width() as usize + x].r);
            }
        }
        massimo
    }

    /// Ridisegno F4, Task 5 (bozza `tc-pill-casa`): l'attenzione è alta 36, con gli occhi piccoli
    /// a sinistra, l'icona del modulo, il fatto in grassetto e bianco e il resto in grigio; stato
    /// `attenzione`, luce del tono `guarda` (blu) dal basso. Disegno vero (skia senza schermo).
    #[test]
    fn pillola_attenzione_icona_e_fatto() {
        use crate::finestre::{ALTEZZA_ATTENZIONE, LARGHEZZA_ATTENZIONE};
        use crate::{StatoPillolaUi, TonoModuloUi};
        super::piattaforma_che_disegna();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        p.set_aspetto(AspettoPillolaUi::Allargata);
        p.set_icona_fonte(crate::pillola::icona_fonte(crate::attenzione::Fonte::Casa));
        p.set_messaggio("Garage aperto".into());
        p.set_messaggio_resto("da 40 min".into());
        crate::pillola::scrivi_stato(&p, StatoPillolaUi::Attenzione);
        fine_arrivo();
        fine_luce();
        assert_eq!((p.get_stato(), p.get_tono()), (StatoPillolaUi::Attenzione, TonoModuloUi::Guarda));
        assert_eq!((p.get_larghezza_pillola(), p.get_altezza_pillola()), (LARGHEZZA_ATTENZIONE, ALTEZZA_ATTENZIONE));
        assert_eq!(ALTEZZA_ATTENZIONE, 36.0, "attenzione alta 36");
        assert_eq!(p.get_altezza_occhi(), 8.0, "occhi piccoli come nell'attività");
        assert!(!p.get_testo_tagliato(), "il fatto ci sta tutto");
        assert_eq!(elemento(&p, "Garage aperto da 40 min").accessible_role(), Some(AccessibleRole::Button));

        let (foto, scala) = foto_pillola(&p);
        let sinistra = (p.get_larghezza_finestra() - p.get_larghezza_pillola()) / 2.0;
        let (alto, a) = (p.get_margine_aura(), p.get_altezza_pillola());
        let righe = (alto + 9.0, alto + a - 9.0);
        // Occhi (14..42), icona del modulo (52..68), poi il testo: nell'ordine della bozza.
        assert!(rosso_massimo(&foto, scala, (sinistra + 14.0, sinistra + 42.0), righe) > 120, "gli occhi a sinistra");
        let icona = rosso_massimo(&foto, scala, (sinistra + 52.0, sinistra + 68.0), righe);
        assert!(icona > 120, "l'icona del modulo dopo gli occhi ({icona})");
        let (xn, ln) = (p.get_x_nome_allerta(), p.get_larghezza_nome_allerta());
        let (xr, lr) = (p.get_x_resto_allerta(), p.get_larghezza_resto_allerta());
        assert!(xn >= 68.0 + 10.0 && ln > 40.0 && xr >= xn + ln && lr > 30.0, "testo dopo l'icona: {xn} {ln} {xr} {lr}");
        let nome = rosso_massimo(&foto, scala, (sinistra + xn, sinistra + xn + ln), righe);
        let resto = rosso_massimo(&foto, scala, (sinistra + xr, sinistra + xr + lr), righe);
        let grigio = rgb_del_token("testo-2").0;
        assert!(nome >= 245, "il fatto in bianco ({nome})");
        assert!(resto.abs_diff(grigio) <= 8, "il resto in grigio: {resto}, atteso {grigio}");
        let sorgente = include_str!("../ui/pillola.slint");
        let inizio = sorgente.find("nome-allerta := Text").expect("il nome della pillola allargata");
        assert!(sorgente[inizio..inizio + 500].contains("font-weight: 700"), "il fatto in grassetto");
        // La luce blu del tono `guarda` dal basso, al centro.
        let fondo = punto(&foto, scala, sinistra + p.get_larghezza_pillola() / 2.0, alto + a - 2.0);
        assert!(fondo.b > 80 && fondo.b > fondo.r + 40, "luce blu dal basso: {fondo:?}");
    }

    /// Ridisegno F4, Task 5 (bozza `tc-pill-permesso`, D5): il permesso è 540 × 40 e fermo (finito
    /// l'arrivo nulla si muove: due foto a 1 s di distanza sono identiche), occhi sorpresi (più alti
    /// di 2 px), «Nega» e «Consenti» disegnati neutri, dello stesso grigio (come
    /// `consenti_disegnato_neutro_come_nega` nel pannello).
    #[test]
    fn bloccante_540_per_40_fermo() {
        use crate::finestre::{ALTEZZA_BLOCCANTE, LARGHEZZA_BLOCCANTE};
        super::piattaforma_che_disegna();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        // Prima a riposo, disegnata: il permesso che arriva è un cambio vero (forma e luce si
        // animano), non il primo valore.
        fine_luce();
        let _ = foto_pillola(&p);
        permesso_nella_pillola(&p, "claude.permesso.1", "my-shop", "npm test -- checkout", 2);
        assert_eq!(p.get_stato(), crate::StatoPillolaUi::Bloccante);
        assert_eq!((p.get_larghezza_pillola(), p.get_altezza_pillola()), (LARGHEZZA_BLOCCANTE, ALTEZZA_BLOCCANTE));
        assert_eq!((LARGHEZZA_BLOCCANTE, ALTEZZA_BLOCCANTE), (540.0, 40.0));
        assert_eq!(p.get_altezza_occhi(), 8.0 + 2.0, "occhi sorpresi: più alti di 2 px");
        assert!(!p.get_testo_tagliato(), "sessione e comando corti si leggono tutti");
        assert_eq!((p.get_sessione().as_str(), p.get_comando().as_str(), p.get_altre().as_str()), ("my-shop", "npm test -- checkout", "+2"));
        fine_arrivo();
        fine_luce();
        let (prima, _) = foto_pillola(&p);
        avanza(1000);
        slint::platform::update_timers_and_animations();
        let (dopo, scala) = foto_pillola(&p);
        assert!(prima.as_slice() == dopo.as_slice(), "fermo: dopo l'arrivo nulla si muove");

        let colore = |nome: &str| {
            let (x0, y0, _, y1) = rettangolo(&elemento(&p, nome));
            let q = punto(&dopo, scala, x0 + 6.0, (y0 + y1) / 2.0);
            (q.r, q.g, q.b)
        };
        let neutro = rgb_del_token("g3");
        let vicino = |c: (u8, u8, u8)| c.0.abs_diff(neutro.0) <= 3 && c.1.abs_diff(neutro.1) <= 3 && c.2.abs_diff(neutro.2) <= 3;
        let (nega, consenti) = (colore("Nega"), colore("Consenti"));
        assert!(vicino(nega), "«Nega» disegnato {nega:?}, atteso il neutro {neutro:?}");
        assert!(vicino(consenti), "«Consenti» disegnato {consenti:?}, atteso il neutro {neutro:?} (D5)");
    }

    /// Ridisegno F4, Task 5 (Review Focus 5): nel permesso un nome di sessione di 80 caratteri e un
    /// comando di 200 non spostano «+2», «Nega» e il secondo pulsante (rettangoli identici a quelli
    /// coi testi corti, a scala 1 e 1,75); si accorcia prima il nome (fino a 88 px), poi il comando;
    /// «Apri» solo se è il comando a essere tagliato (dalla pillola non si consente un testo che
    /// non si legge). 10 px fra i pulsanti e nessuna sovrapposizione.
    #[test]
    fn bloccante_testi_lunghi_pulsanti_fermi() {
        use slint::platform::WindowEvent;
        piattaforma_di_prova();
        let sessione_lunga: String = "sessione-dal-nome-lunghissimo-".repeat(3).chars().take(80).collect();
        let comando_lungo: String = "npm run test -- --watch --coverage ".repeat(6).chars().take(200).collect();
        assert_eq!((sessione_lunga.chars().count(), comando_lungo.chars().count()), (80, 200));
        for scala in [1.0f32, 1.75] {
            let p = Pillola::new().expect("pillola");
            p.show().expect("pillola mostrata nel backend di prova");
            p.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scala });
            p.window().set_size(slint::PhysicalSize::new(
                (p.get_larghezza_finestra() * scala).round() as u32,
                (p.get_altezza_finestra() * scala).round() as u32,
            ));
            let sinistra = (p.get_larghezza_finestra() - crate::finestre::LARGHEZZA_BLOCCANTE) / 2.0;
            let secondo = |p: &Pillola| p.get_pulsanti().row_data(1).expect("due pulsanti");
            // (capsula, «Nega», secondo pulsante), in coordinate della finestra.
            let rettangoli = |p: &Pillola| {
                let x = sinistra + p.get_capsula_x();
                (
                    (x, x + p.get_capsula_larghezza(), p.get_capsula_altezza()),
                    rettangolo(&elemento(p, "Nega")),
                    rettangolo(&elemento(p, secondo(p).testo.as_str())),
                )
            };

            permesso_nella_pillola(&p, "claude.permesso.1", "my-shop", "npm test -- checkout", 2);
            fine_arrivo();
            assert!(!p.get_testo_tagliato(), "scala {scala}: testi corti interi");
            assert_eq!(secondo(&p).testo, "Consenti");
            let corti = rettangoli(&p);
            let (capsula, nega, consenti) = corti;
            assert_eq!((capsula.1 - capsula.0, capsula.2), (32.0, 28.0), "scala {scala}: capsula «+2» 32 × 28");
            assert!(capsula.1 + 8.0 <= nega.0, "scala {scala}: la capsula prima di «Nega»: {capsula:?} {nega:?}");
            assert!((consenti.0 - nega.2 - 10.0).abs() < 0.01, "scala {scala}: 10 px fra «Nega» e «Consenti»: {nega:?} {consenti:?}");
            assert!(consenti.2 <= sinistra + 540.0, "scala {scala}: «Consenti» dentro la pillola");

            // Nome corto, comando lungo (il caso più comune): il nome resta intero, il comando si
            // accorcia; il comando non si legge tutto, quindi «Apri» (regola M3, giro 1, I1). Il
            // nome è più corto del suo minimo: «blog».
            permesso_nella_pillola(&p, "claude.permesso.1", "blog", &comando_lungo, 2);
            fine_arrivo();
            assert!(!p.get_nome_tagliato() && p.get_resto_tagliato(), "scala {scala}: si accorcia il comando");
            assert!(p.get_testo_tagliato(), "scala {scala}: comando tagliato");
            assert_eq!(
                (secondo(&p).id.as_str(), secondo(&p).testo.as_str(), secondo(&p).delicato),
                (crate::attenzione::PULSANTE_APRI, "Apri", false),
                "scala {scala}: col comando tagliato niente «Consenti»"
            );
            assert_eq!(rettangoli(&p), corti, "scala {scala}: nulla si sposta col comando lungo");

            // Nome lungo, comando corto: si accorcia il nome, il comando resta intero; «Apri» solo
            // se è il comando a non starci (decisione di Paolo, 05/12): qui «Consenti».
            permesso_nella_pillola(&p, "claude.permesso.1", &sessione_lunga, "ls -la", 2);
            fine_arrivo();
            assert!(p.get_nome_tagliato() && !p.get_resto_tagliato(), "scala {scala}: prima il nome");
            assert!(!p.get_testo_tagliato(), "scala {scala}: il nome non decide");
            assert_eq!(
                (secondo(&p).id.as_str(), secondo(&p).testo.as_str(), secondo(&p).delicato),
                ("consenti", "Consenti", true),
                "scala {scala}: col comando intero resta «Consenti» (delicato, neutro)"
            );
            assert_eq!(rettangoli(&p), corti, "scala {scala}: nulla si sposta col nome lungo");

            // Tutti e due lunghi: il nome resta a 88 px, il comando prende il resto; fermi.
            permesso_nella_pillola(&p, "claude.permesso.1", &sessione_lunga, &comando_lungo, 2);
            fine_arrivo();
            assert!(p.get_nome_tagliato() && p.get_resto_tagliato() && p.get_testo_tagliato());
            assert_eq!(p.get_larghezza_nome_allerta(), 88.0, "scala {scala}: il nome si ferma a 88 px");
            assert!(p.get_larghezza_resto_allerta() > 100.0, "scala {scala}: il comando prende il resto");
            assert_eq!(secondo(&p).testo, "Apri");
            assert_eq!(rettangoli(&p), corti, "scala {scala}: nulla si sposta coi testi lunghi");
            let fine_testo = sinistra + p.get_x_resto_allerta() + p.get_larghezza_resto_allerta();
            assert!(fine_testo + 8.0 <= capsula.0, "scala {scala}: il comando non copre la capsula: {fine_testo} {capsula:?}");
            assert_eq!(p.get_larghezza_pillola(), 540.0);
        }
    }

    /// Ridisegno F4, Task 5 (Review Focus 4): nei 600 ms dopo la comparsa del bloccante (Rust sposta
    /// la guardia e la pillola conta un armamento) i pulsanti della pillola sono inerti: un clic su
    /// «Nega», anche col puntatore mosso, non produce `azione`; a 600 ms sì. Come nel pannello, un
    /// pulsante nato sotto il puntatore fermo non prende il clic ripetuto nello stesso punto: serve
    /// il puntatore mosso sopra di lui dopo la comparsa.
    #[test]
    fn pillola_inerte_nei_primi_600_ms() {
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        let azioni = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let a = azioni.clone();
        p.on_azione(move |voce, id| a.borrow_mut().push(format!("{voce}:{id}")));
        permesso_nella_pillola(&p, "claude.permesso.1", "my-shop", "ls", 0);
        // La comparsa: `sposta_armamento` conta un armamento anche sulla pillola.
        p.set_armamenti(p.get_armamenti() + 1);
        fine_arrivo();
        let (x, y) = centro(&elemento(&p, "Nega"));
        assert!(p.get_inerte(), "appena comparso: inerte");
        clic_sulla_pillola(&p, x, y, true);
        assert!(azioni.borrow().is_empty(), "a 420 ms il clic non vale: {:?}", azioni.borrow());
        avanza(150);
        slint::platform::update_timers_and_animations();
        assert!(p.get_inerte(), "a 570 ms ancora inerte");
        clic_sulla_pillola(&p, x, y, true);
        assert!(azioni.borrow().is_empty(), "a 570 ms il clic non vale: {:?}", azioni.borrow());
        avanza(40);
        slint::platform::update_timers_and_animations();
        assert!(!p.get_inerte(), "a 610 ms non più inerte");
        clic_sulla_pillola(&p, x, y, true);
        assert_eq!(*azioni.borrow(), ["claude.permesso.1:nega"], "a 600 ms «Nega» vale");
        azioni.borrow_mut().clear();

        // Un altro permesso compare sotto il puntatore fermo: inerte per 600 ms, poi un clic da
        // fermo nello stesso punto non vale; il puntatore che si muove sopra sì.
        permesso_nella_pillola(&p, "claude.permesso.2", "blog", "ls", 0);
        p.set_armamenti(p.get_armamenti() + 1);
        fine_arrivo();
        avanza(300);
        slint::platform::update_timers_and_animations();
        assert!(!p.get_inerte());
        clic_sulla_pillola(&p, x, y, false);
        assert!(azioni.borrow().is_empty(), "nato sotto il puntatore fermo: {:?}", azioni.borrow());
        clic_sulla_pillola(&p, x, y, true);
        assert_eq!(*azioni.borrow(), ["claude.permesso.2:nega"]);
    }

    /// M3, Task 4: la pillola media dell'attività di Claude Code. Larga `LARGHEZZA_ATTIVITA`, i lati
    /// si nascondono, il nome per Narrator è quello a parole; da allargata l'attività non si vede.
    #[test]
    fn pillola_media_misure() {
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        assert_eq!(p.get_larghezza_attivita(), crate::finestre::LARGHEZZA_ATTIVITA);
        p.set_lato_destro(testo_lato("CPU 23%"));
        assert!(p.get_lati_visibili() && !p.get_attivita_visibile());
        assert_ne!(p.get_larghezza_pillola(), crate::finestre::LARGHEZZA_ATTIVITA);

        // Ridisegno F4, Task 4: il testo dice a Rust che c'è un'attività, lo stato la disegna.
        let attivita = |p: &Pillola, nome: &str, resto: &str, cronometro: &str| {
            p.set_testo_nome(nome.into());
            p.set_testo_resto(resto.into());
            p.set_cronometro(cronometro.into());
            // Lo stato lo sceglie l'arbitro (Task 6): senza testo, nessuna attività.
            let stato = if nome.is_empty() { crate::StatoPillolaUi::Riposo } else { crate::StatoPillolaUi::Attivita };
            crate::pillola::scrivi_stato(p, stato);
        };
        attivita(&p, "Claude", "Modifica", "3:12");
        p.set_nome_attivita("Claude, Modifica, 3 minuti".into());
        assert!(p.get_attivita_visibile());
        assert_eq!(p.get_stato(), crate::StatoPillolaUi::Attivita);
        assert_eq!(p.get_larghezza_pillola(), crate::finestre::LARGHEZZA_ATTIVITA);
        assert!(!p.get_lati_visibili(), "i lati si nascondono");
        assert!(p.get_larghezza_visibile() <= p.get_larghezza_finestra());
        assert_eq!(elemento(&p, "ItsyHome, Claude, Modifica, 3 minuti").accessible_role(), Some(AccessibleRole::Button));
        // Col puntino resta; il testo sta dentro la pillola (occhi + testo + margine).
        p.set_aspetto(AspettoPillolaUi::Puntino);
        assert_eq!(p.get_larghezza_pillola(), crate::finestre::LARGHEZZA_ATTIVITA);
        assert!(elemento(&p, "ItsyHome, Claude, Modifica, 3 minuti, una voce in attesa").accessible_role().is_some());
        // Il testo più lungo che Rust può scrivere: la pillola non cresce.
        attivita(&p, "Claude", "UnNomeLunghi", "1:02:05");
        assert_eq!(p.get_larghezza_pillola(), crate::finestre::LARGHEZZA_ATTIVITA);
        // La durata sta sempre intera dentro la pillola: si tagliano solo nome e resto.
        let (x, l) = (p.get_cronometro_x(), p.get_cronometro_larghezza());
        assert!(l > 30.0, "la durata ha una larghezza: {l}");
        assert!(x + l <= crate::finestre::LARGHEZZA_ATTIVITA, "la durata esce dalla pillola: {x} + {l}");
        assert!(x >= 50.0, "la durata non copre gli occhi: {x}");

        // Allargata (una voce che chiama): l'attività non si vede e la larghezza è quella dell'attenzione.
        p.set_aspetto(AspettoPillolaUi::Allargata);
        assert!(!p.get_attivita_visibile());
        assert_eq!(p.get_larghezza_pillola(), crate::finestre::LARGHEZZA_ATTENZIONE);
        // Ritirata: nemmeno.
        p.set_aspetto(AspettoPillolaUi::Riposo);
        p.set_ritirata(true);
        assert!(!p.get_attivita_visibile());
        // Senza testo la pillola torna quella di prima, coi lati.
        p.set_ritirata(false);
        attivita(&p, "", "", "");
        assert!(!p.get_attivita_visibile() && p.get_lati_visibili());
        assert_ne!(p.get_larghezza_pillola(), crate::finestre::LARGHEZZA_ATTIVITA);
    }

    /// La sezione «Isola» ha il suo identificativo (3) e, dal Task 11b, il primo posto fra le
    /// sezioni mostrate; Agenti il terzo (dopo Avvisi, H2 Task 5); Sistema e Informazioni gli
    /// ultimi due.
    #[test]
    fn sezione_isola_e_informazioni_spostata() {
        let (f, _) = scheda_isola();
        f.set_sezione(0);
        assert_eq!(elemento(&f, "Isola").accessible_item_index(), Some(0));
        assert_eq!(elemento(&f, "Agenti").accessible_item_index(), Some(2));
        assert_eq!(elemento(&f, "Sistema").accessible_item_index(), Some(6));
        assert_eq!(elemento(&f, "Informazioni").accessible_item_index(), Some(7));
        assert_eq!(crate::finestra_impostazioni::SEZIONE_CLAUDE, 4);
        assert_eq!(crate::finestra_impostazioni::SEZIONE_INFORMAZIONI, 6);
        f.set_sezione(3);
        assert_eq!(elemento(&f, "Isola").accessible_item_selected(), Some(true));
        for nome in ["A sinistra degli occhi", "A destra degli occhi", "Meteo da"] {
            let e = ElementHandle::find_by_accessible_label(&f, nome)
                .find(|e| e.accessible_role() == Some(AccessibleRole::Combobox))
                .unwrap_or_else(|| panic!("selettore «{nome}»"));
            assert_eq!(e.accessible_expandable(), Some(true));
        }
        // Le note «solo su Windows» compaiono solo fuori da Windows (e con la minuscola dopo i due punti).
        let rete = "«Rete»: solo su Windows, solo l'icona della connessione. Il nome della rete non compare mai nella pillola.";
        assert!(ElementHandle::find_by_accessible_label(&f, rete).next().is_none(), "nota Rete su Windows");
        f.set_fuori_da_windows(true);
        assert!(ElementHandle::find_by_accessible_label(&f, rete).next().is_some(), "nota Rete fuori da Windows");
        // L'avviso delle cuffie ha la sua sezione «AVVISI», fuori da «PILLOLA».
        assert!(ElementHandle::find_by_accessible_label(&f, "AVVISI").next().is_none(), "AVVISI senza cuffie");
        f.set_avvisi_bt_disponibile(true);
        assert!(ElementHandle::find_by_accessible_label(&f, "AVVISI").next().is_some(), "AVVISI con le cuffie");
    }

    /// Le scelte arrivate a Rust: (0/1 lato, indice).
    type Scelte = std::rc::Rc<std::cell::RefCell<Vec<(i32, i32)>>>;

    /// Impostazioni › Isola coi selettori riempiti come fa il ponte.
    fn scheda_isola() -> (FinestraImpostazioni, Scelte) {
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        let voci = |v: &[&str]| -> ModelRc<slint::SharedString> {
            ModelRc::new(VecModel::from(v.iter().map(|s| slint::SharedString::from(*s)).collect::<Vec<_>>()))
        };
        f.set_scelte_lati(voci(&["Niente", "Ora", "CPU", "RAM"]));
        f.set_scelte_meteo(voci(&["Automatico"]));
        f.set_sezione(3);
        f.show().expect("impostazioni mostrate nel backend di prova");
        // Alta abbastanza da vedere tutte le righe (la ricerca salta ciò che lo scorrimento nasconde).
        f.window().set_size(slint::LogicalSize::new(720.0, 900.0));
        f.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        let scelti = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let s = scelti.clone();
        f.on_scegli_lato(move |quale, i| s.borrow_mut().push((quale, i)));
        (f, scelti)
    }

    fn selettore(f: &FinestraImpostazioni, nome: &str) -> ElementHandle {
        ElementHandle::find_by_accessible_label(f, nome)
            .find(|e| e.accessible_role() == Some(AccessibleRole::Combobox))
            .unwrap_or_else(|| {
                let tutti: Vec<String> = i_slint_backend_testing::ElementQuery::from_root(f)
                    .match_descendants()
                    .match_accessible_role(AccessibleRole::Combobox)
                    .find_all()
                    .iter()
                    .map(|e| format!("{:?}", e.accessible_label()))
                    .collect();
                panic!("selettore «{nome}» (ci sono: {tutti:?})")
            })
    }

    /// `Scelta` da tastiera: Tab ci arriva, Invio apre, ↓ e Invio scelgono la seconda voce, Esc
    /// chiude senza scegliere e il fuoco resta sul pulsante.
    #[test]
    fn scelta_da_tastiera() {
        use slint::platform::Key;
        let (f, scelti) = scheda_isola();
        f.set_indice_lato_sinistro(0);
        let sinistra = selettore(&f, "A sinistra degli occhi");
        assert_eq!(sinistra.accessible_value().as_deref(), Some("Niente"));
        assert_eq!(sinistra.accessible_expanded(), Some(false));
        // Tab fino al primo selettore (dopo le sei sezioni: «Panoramica», Task 9), poi al secondo.
        for _ in 0..12 {
            if col_fuoco(&f).ends_with("selettore") {
                break;
            }
            tasto_finestra(&f, Key::Tab);
        }
        assert!(col_fuoco(&f).ends_with("selettore"), "Tab arriva al selettore: {}", col_fuoco(&f));
        tasto_finestra(&f, Key::Return);
        assert_eq!(sinistra.accessible_expanded(), Some(false), "il primo selettore è «Panoramica»");
        tasto_finestra(&f, Key::Escape);
        tasto_finestra(&f, Key::Tab);
        assert!(col_fuoco(&f).ends_with("selettore"), "Tab arriva al selettore dei lati: {}", col_fuoco(&f));
        tasto_finestra(&f, Key::Return);
        assert_eq!(sinistra.accessible_expanded(), Some(true), "Invio apre l'elenco");
        assert!(ElementHandle::find_by_accessible_label(&f, "Ora")
            .any(|e| e.accessible_role() == Some(AccessibleRole::ListItem)), "le voci dell'elenco sono accessibili");
        tasto_finestra(&f, Key::DownArrow);
        tasto_finestra(&f, Key::Return);
        assert_eq!(*scelti.borrow(), [(0, 1)], "↓ e Invio scelgono «Ora»");
        assert_eq!(sinistra.accessible_expanded(), Some(false));
        assert!(col_fuoco(&f).ends_with("selettore"), "il fuoco torna al pulsante: {}", col_fuoco(&f));
        // Il ponte riscrive la scelta: il valore per Narrator la segue.
        f.set_indice_lato_sinistro(1);
        assert_eq!(sinistra.accessible_value().as_deref(), Some("Ora"));
        // Riaperto: Esc chiude, nulla di scelto, il fuoco resta.
        tasto_finestra(&f, Key::Return);
        assert_eq!(sinistra.accessible_expanded(), Some(true));
        tasto_finestra(&f, Key::DownArrow);
        tasto_finestra(&f, Key::Escape);
        assert_eq!(sinistra.accessible_expanded(), Some(false));
        assert_eq!(scelti.borrow().len(), 1, "Esc non sceglie");
        assert!(col_fuoco(&f).ends_with("selettore"), "Esc lascia il fuoco sul pulsante: {}", col_fuoco(&f));
        // Un secondo Esc (fuori dall'elenco) arriva alla finestra, come altrove.
        assert!(ElementHandle::find_by_accessible_label(&f, "Isola").next().is_some());
    }

    /// Il selettore di un lato: dice la scelta, Narrator lo apre e sceglie. Ridisegno F1, Task 8:
    /// niente più «Quadrante n» né campo «Massimo».
    #[test]
    fn selettore_del_lato_e_niente_quadranti() {
        let (f, scelti) = scheda_isola();
        f.set_indice_lato_destro(2);
        let destra = selettore(&f, "A destra degli occhi");
        assert_eq!(destra.accessible_value().as_deref(), Some("CPU"));
        destra.invoke_accessible_default_action();
        assert_eq!(destra.accessible_expanded(), Some(true));
        ElementHandle::find_by_accessible_label(&f, "RAM")
            .find(|e| e.accessible_role() == Some(AccessibleRole::ListItem))
            .expect("voce «RAM»")
            .invoke_accessible_default_action();
        assert_eq!(*scelti.borrow(), [(1, 3)], "a destra → «RAM»");
        assert!(ElementHandle::find_by_accessible_label(&f, "Quadrante 1").next().is_none());
        assert!(ElementHandle::find_by_accessible_label(&f, "QUADRANTI").next().is_none());
        let massimi = i_slint_backend_testing::ElementQuery::from_root(&f)
            .match_descendants()
            .find_all()
            .into_iter()
            .filter(|e| e.accessible_label().is_some_and(|l| l.ends_with(", massimo")))
            .count();
        assert_eq!(massimi, 0, "nessun campo «Massimo»");
    }

    /// M3, Task 12: Impostazioni › Claude › Avvisi. «Avvisa quando un limite supera (%)» parte da 80;
    /// un testo che non è un numero da 50 a 100 si rifiuta con un errore che dice cosa scrivere e
    /// non si salva; lo stesso per la soglia di spesa (vuota = nessuna).
    #[test]
    fn soglie_nelle_impostazioni() {
        use slint::platform::{Key, PointerEventButton, WindowEvent};
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_soglia_limite("80".into());
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().set_size(slint::LogicalSize::new(760.0, 1400.0));
        f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        let salvati = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let s = salvati.clone();
        f.on_soglia_limite_scritta(move |t| match crate::claude::leggi_soglia_limite(&t) {
            Ok(v) => {
                s.borrow_mut().push(format!("limite {v}"));
                "".into()
            }
            Err(e) => e.into(),
        });
        let s = salvati.clone();
        f.on_soglia_spesa_scritta(move |t| match crate::claude::leggi_soglia_spesa(&t) {
            Ok(v) => {
                s.borrow_mut().push(format!("spesa {v:?}"));
                "".into()
            }
            Err(e) => e.into(),
        });
        let campo = |nome: &str| {
            ElementHandle::find_by_accessible_label(&f, nome)
                .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
                .unwrap_or_else(|| panic!("campo «{nome}»"))
        };
        // Scrive nel campo e preme Invio (dopo averci dato il fuoco con un clic).
        let scrivi = |nome: &str, testo: &str| {
            let c = campo(nome);
            let (pos, misura) = (c.absolute_position(), c.size());
            let centro = slint::LogicalPosition::new(pos.x + misura.width / 2.0, pos.y + misura.height / 2.0);
            f.window().dispatch_event(WindowEvent::PointerMoved { position: centro });
            f.window().dispatch_event(WindowEvent::PointerPressed { position: centro, button: PointerEventButton::Left });
            f.window().dispatch_event(WindowEvent::PointerReleased { position: centro, button: PointerEventButton::Left });
            c.set_accessible_value(testo);
            f.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Return.into() });
            f.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Return.into() });
        };
        // RC-47: un'etichetta senza i puntini che sembravano un testo tagliato.
        const LIMITE: &str = "Avvisa quando un limite supera (%)";
        const SPESA: &str = "Soglia di spesa mensile ($)";
        // RC-47: le caselle della chiave e degli avvisi partono dalla stessa colonna.
        let x = |nome: &str| campo(nome).absolute_position().x;
        assert_eq!(x("Chiave da amministratore"), x(LIMITE));
        assert_eq!(x(SPESA), x(LIMITE));
        assert_eq!(campo(LIMITE).accessible_value().as_deref(), Some("80"), "il predefinito");
        assert_eq!(campo(SPESA).accessible_value().as_deref(), Some(""), "nessuna soglia di spesa");
        assert_eq!(campo(LIMITE).accessible_description().as_deref(), Some(""), "nessun errore a riposo");

        scrivi(LIMITE, "abc");
        assert!(salvati.borrow().is_empty(), "«abc» non si salva");
        let errore = campo(LIMITE).accessible_description().unwrap_or_default();
        assert!(errore.contains("50 a 100"), "l'errore dice cosa scrivere: {errore:?}");
        scrivi(LIMITE, "101");
        assert!(salvati.borrow().is_empty(), "oltre 100 non si salva");
        scrivi(LIMITE, "90");
        assert!(!salvati.borrow().is_empty() && salvati.borrow().iter().all(|s| s == "limite 90"), "{:?}", salvati.borrow());
        assert_eq!(campo(LIMITE).accessible_description().as_deref(), Some(""), "salvato: l'errore sparisce");

        let spese = || salvati.borrow().iter().filter(|s| s.starts_with("spesa")).cloned().collect::<Vec<_>>();
        scrivi(SPESA, "zero");
        assert!(spese().is_empty(), "«zero» non si salva");
        assert!(campo(SPESA).accessible_description().unwrap_or_default().contains("maggiore di zero"));
        scrivi(SPESA, "99,5");
        assert_eq!(spese(), ["spesa Some(99.5)"]);
        scrivi(SPESA, "");
        assert_eq!(spese(), ["spesa Some(99.5)", "spesa None"], "vuota = nessuna soglia");
    }

    // ─── M2, Task 7: volume del PC ───

    /// La barra del volume sta dove stanno gli occhi: con `volume-mostrato` 0.5 c'è la barra
    /// (40 × 6, centrata sugli occhi) e gli occhi no, e la pillola per Narrator è «Volume 50%»;
    /// con −1 tornano gli occhi.
    #[test]
    fn barra_del_volume_al_posto_degli_occhi() {
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        let conta = |id: &str| ElementHandle::find_by_element_id(&p, id).count();
        assert_eq!(conta("Pillola::occhi"), 1);
        assert_eq!(conta("Pillola::barra-volume"), 0);

        p.set_volume_mostrato(0.5);
        assert_eq!(conta("Pillola::barra-volume"), 1, "barra visibile");
        assert_eq!(conta("Pillola::occhi"), 0, "occhi nascosti");
        let barra = ElementHandle::find_by_element_id(&p, "Pillola::barra-volume").next().expect("barra");
        assert_eq!((barra.size().width, barra.size().height), (40.0, 6.0));
        let centro = barra.absolute_position().x + barra.size().width / 2.0;
        assert_eq!(centro, p.get_larghezza_finestra() / 2.0, "senza lati gli occhi (e la barra) stanno al centro");
        // Task 10: lo stesso nome della barra e della vista PC, con lo spazio prima di «%».
        assert_eq!(elemento(&p, "Volume 50 %").accessible_role(), Some(AccessibleRole::Button));
        p.set_volume_muto(true);
        assert!(ElementHandle::find_by_accessible_label(&p, "Volume 50 %, muto").next().is_some());

        p.set_volume_mostrato(-1.0);
        assert_eq!(conta("Pillola::occhi"), 1, "occhi di nuovo visibili");
        assert_eq!(conta("Pillola::barra-volume"), 0);
        assert!(ElementHandle::find_by_accessible_label(&p, "ItsyHome").next().is_some());
    }

    /// La rotella sopra la pillola arriva a Rust solo se accesa (Windows e interruttore) e solo a
    /// riposo o col puntino, mai da allargata.
    #[test]
    fn rotella_sulla_pillola_solo_a_riposo() {
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        let ricevuti = std::rc::Rc::new(std::cell::RefCell::new(Vec::<f32>::new()));
        let r = ricevuti.clone();
        p.on_rotella(move |d| r.borrow_mut().push(d));
        elemento(&p, "ItsyHome").scroll(0.0, 60.0);
        assert!(ricevuti.borrow().is_empty(), "spenta di serie");
        p.set_rotella_attiva(true);
        elemento(&p, "ItsyHome").scroll(0.0, 60.0);
        elemento(&p, "ItsyHome").scroll(0.0, -60.0);
        p.set_aspetto(AspettoPillolaUi::Puntino);
        elemento(&p, "ItsyHome, una voce in attesa").scroll(0.0, 60.0);
        assert_eq!(*ricevuti.borrow(), [60.0, -60.0, 60.0]);
        p.set_aspetto(AspettoPillolaUi::Allargata);
        p.set_messaggio("La casa chiede di te".into());
        elemento(&p, "La casa chiede di te").scroll(0.0, 60.0);
        assert_eq!(ricevuti.borrow().len(), 3, "allargata la rotella non cambia il volume");
    }

    /// Quanti elementi accessibili parlano di volume nel pannello.
    fn elementi_volume(p: &Pannello) -> usize {
        i_slint_backend_testing::ElementQuery::from_root(p)
            .match_descendants()
            .find_all()
            .iter()
            .filter(|e| e.accessible_label().is_some_and(|l| l.to_lowercase().contains("volume")))
            .count()
    }


    /// Impostazioni › Isola: «Volume con la rotella sulla pillola» solo dove c'è il volume
    /// (Windows), acceso di serie; il commutatore lo dice a Rust.
    #[test]
    fn interruttore_del_volume_nella_sezione_isola() {
        let (f, _) = scheda_isola();
        let interruttore = |f: &FinestraImpostazioni| {
            ElementHandle::find_by_accessible_label(f, "Volume con la rotella sulla pillola")
                .find(|e| e.accessible_role() == Some(AccessibleRole::Switch))
        };
        assert!(interruttore(&f).is_none(), "senza volume la riga non c'è");
        f.set_volume_rotella_disponibile(true);
        let i = interruttore(&f).expect("interruttore");
        assert_eq!(i.accessible_checked(), Some(true), "acceso di serie");
        let cambi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<bool>::new()));
        let c = cambi.clone();
        f.on_cambia_volume_rotella(move |si| c.borrow_mut().push(si));
        i.invoke_accessible_default_action();
        assert_eq!(*cambi.borrow(), [false]);
        assert_eq!(i.accessible_checked(), Some(false));
    }

    /// G1, Task 1 (D4) e G2.3 (D1): Impostazioni › Isola ha il gruppo «MODULI» su tutti i sistemi,
    /// con l'interruttore «Focus» e, solo su Windows, «Musica» (Narrator col nome), accesi di serie;
    /// il commutatore chiede a Rust di spegnere il modulo.
    #[test]
    fn interruttori_in_isola() {
        let (f, _) = scheda_isola();
        f.window().set_size(slint::LogicalSize::new(720.0, 1400.0));
        // «MODULI» c'è già una volta: l'etichetta del gruppo di sezioni nella colonna a sinistra.
        let gruppi = |f: &FinestraImpostazioni| ElementHandle::find_by_accessible_label(f, "MODULI").count();
        assert_eq!(gruppi(&f), 1, "senza moduli spegnibili nessun gruppo nella sezione");
        f.set_moduli_spegnibili(ModelRc::new(VecModel::from(crate::moduli::modulo::interruttori(&[], crate::moduli::disponibili()))));
        let interruttore = |f: &FinestraImpostazioni, nome: &str| {
            ElementHandle::find_by_accessible_label(f, nome).find(|e| e.accessible_role() == Some(AccessibleRole::Switch))
        };
        assert_eq!(gruppi(&f), 2, "il gruppo «MODULI» della sezione Isola, su ogni sistema");
        let focus = interruttore(&f, "Focus").expect("l'interruttore «Focus»");
        assert_eq!(focus.accessible_checked(), Some(true), "acceso di serie");
        assert!(ElementHandle::find_by_accessible_label(&f, "Timer e modalità per concentrarti.").next().is_some(), "la riga sotto il nome");
        let cambi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<(String, bool)>::new()));
        let c = cambi.clone();
        f.on_cambia_modulo_attivo(move |id, acceso| c.borrow_mut().push((id.to_string(), acceso)));
        focus.invoke_accessible_default_action();
        assert_eq!(*cambi.borrow(), [("focus".to_owned(), false)]);
        // Agenti, Casa, PC e Collegamenti non hanno un interruttore.
        for nome in ["Agenti", "Casa", "PC", "Collegamenti"] {
            assert!(
                ElementHandle::find_by_accessible_label(&f, nome).all(|e| e.accessible_role() != Some(AccessibleRole::Switch)),
                "«{nome}» resta sempre acceso"
            );
        }
        if cfg!(not(windows)) {
            assert!(interruttore(&f, "Musica").is_none(), "fuori da Windows la Musica non c'è");
            return;
        }
        let musica = interruttore(&f, "Musica").expect("l'interruttore «Musica»");
        assert_eq!(musica.accessible_checked(), Some(true), "accesa di serie");
        let descrizione = "Cosa suona sul PC, nella Panoramica e nella pillola.";
        assert!(ElementHandle::find_by_accessible_label(&f, descrizione).next().is_some(), "la riga sotto il nome");
        musica.invoke_accessible_default_action();
        assert_eq!(*cambi.borrow(), [("focus".to_owned(), false), ("musica".to_owned(), false)]);
    }

    /// Impostazioni › Isola: «Avvisa quando le cuffie Bluetooth sono scariche» solo su Windows,
    /// acceso di serie; il commutatore lo dice a Rust.
    #[test]
    fn interruttore_degli_avvisi_bt_nella_sezione_isola() {
        let (f, _) = scheda_isola();
        let nome = "Avvisa quando le cuffie Bluetooth sono scariche";
        let interruttore = |f: &FinestraImpostazioni| {
            ElementHandle::find_by_accessible_label(f, nome).find(|e| e.accessible_role() == Some(AccessibleRole::Switch))
        };
        assert!(interruttore(&f).is_none(), "fuori da Windows la riga non c'è");
        f.set_avvisi_bt_disponibile(true);
        let i = interruttore(&f).expect("interruttore");
        assert_eq!(i.accessible_checked(), Some(true), "acceso di serie");
        let cambi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<bool>::new()));
        let c = cambi.clone();
        f.on_cambia_avvisi_bt(move |si| c.borrow_mut().push(si));
        i.invoke_accessible_default_action();
        assert_eq!(*cambi.borrow(), [false]);
        assert_eq!(i.accessible_checked(), Some(false));
    }

    // ─── G3, Task 5: Impostazioni › Focus ───

    /// Impostazioni › Focus come la riempie il ponte (nove siti accesi), alta abbastanza da vedere
    /// tutte le righe; `con_focus` come Rust lo scrive (vero solo su Windows).
    fn scheda_focus(con_focus: bool) -> FinestraImpostazioni {
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        let siti: Vec<crate::SitoUi> = crate::moduli::focus::SITI
            .iter()
            .map(|s| crate::SitoUi { id: s.id.into(), nome: s.nome.into(), acceso: true })
            .collect();
        f.set_siti(ModelRc::new(VecModel::from(siti)));
        f.set_con_focus(con_focus);
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_FOCUS);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().set_size(slint::LogicalSize::new(720.0, 1800.0));
        f.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        f
    }

    fn di_ruolo(f: &FinestraImpostazioni, nome: &str, ruolo: AccessibleRole) -> Option<ElementHandle> {
        ElementHandle::find_by_accessible_label(f, nome).find(|e| e.accessible_role() == Some(ruolo))
    }

    /// G3.5, D21: la voce «Focus» sta dopo «Isola» e «Avvisi» (H3, Task 4: dieci sezioni) e
    /// contiene «Guardiano sempre acceso», un interruttore per ognuno dei nove siti della lista, il
    /// campo «Parole tue» con l'etichetta visibile e l'aiuto (sottostringa, 2 caratteri), le scelte
    /// 3/5/10 s e 5/15/30 min. Ogni comando lo dice a Rust. Fuori da Windows (`con-focus` falso) la
    /// voce non c'è.
    #[test]
    fn sezione_focus_su_windows() {
        let f = scheda_focus(true);
        let voce = di_ruolo(&f, "Focus", AccessibleRole::Tab).expect("la voce «Focus»");
        let isola = di_ruolo(&f, "Isola", AccessibleRole::Tab).expect("la voce «Isola»");
        assert_eq!(isola.accessible_item_index(), Some(0));
        assert_eq!((voce.accessible_item_index(), voce.accessible_item_count()), (Some(2), Some(10)), "dopo Isola e Avvisi, dieci sezioni");
        assert_eq!(voce.accessible_item_selected(), Some(true));
        assert_eq!(di_ruolo(&f, "Informazioni", AccessibleRole::Tab).and_then(|e| e.accessible_item_index()), Some(9));
        // Giro 1, m2: ↑ e ↓ nella colonna seguono l'ordine a dieci (`posto-sezione` è l'inverso).
        {
            use slint::platform::Key;
            let g = scheda_focus(true);
            g.set_sezione(3);
            super::tasto(&g, Key::Tab);
            assert_eq!(etichetta_col_fuoco(&g), "Isola");
            let dopo: Vec<i32> = (0..10)
                .map(|_| {
                    super::tasto(&g, Key::DownArrow);
                    g.get_sezione()
                })
                .collect();
            assert_eq!(dopo, [8, 7, 4, 9, 0, 1, 2, 5, 6, 6], "↓ da Isola: Avvisi, Focus, Agenti, Account Google, … fino a Informazioni, l'ultima");
            for attesa in [5, 2, 1, 0, 9, 4, 7, 8, 3, 3] {
                super::tasto(&g, Key::UpArrow);
                assert_eq!(g.get_sezione(), attesa, "↑ all'indietro");
            }
            assert_eq!(etichetta_col_fuoco(&g), "Isola", "il fuoco segue");
        }

        let cambi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let c = cambi.clone();
        f.on_cambia_guardiano_sempre(move |si| c.borrow_mut().push(format!("sempre {si}")));
        let c = cambi.clone();
        f.on_cambia_sito(move |id, si| c.borrow_mut().push(format!("sito {id} {si}")));
        let c = cambi.clone();
        f.on_cambia_respiro(move |s| c.borrow_mut().push(format!("respiro {s}")));
        let c = cambi.clone();
        f.on_cambia_permesso(move |m| c.borrow_mut().push(format!("permesso {m}")));

        let sempre = di_ruolo(&f, "Guardiano sempre acceso", AccessibleRole::Switch).expect("«Guardiano sempre acceso»");
        assert_eq!(sempre.accessible_checked(), Some(false), "spento di serie");
        assert_eq!(sempre.accessible_enabled(), Some(true));
        sempre.invoke_accessible_default_action();
        for s in crate::moduli::focus::SITI {
            let e = di_ruolo(&f, s.nome, AccessibleRole::Switch).unwrap_or_else(|| panic!("l'interruttore «{}»", s.nome));
            assert_eq!(e.accessible_checked(), Some(true), "{}", s.nome);
        }
        di_ruolo(&f, "TikTok", AccessibleRole::Switch).expect("TikTok").invoke_accessible_default_action();

        let campo = di_ruolo(&f, "Parole tue", AccessibleRole::TextInput).expect("il campo «Parole tue»");
        assert_eq!(campo.accessible_enabled(), Some(true));
        assert!(di_ruolo(&f, "Parole tue", AccessibleRole::Text).is_some(), "l'etichetta visibile");
        let aiuto = i_slint_backend_testing::ElementQuery::from_root(&f)
            .match_descendants()
            .match_accessible_role(AccessibleRole::Text)
            .find_all()
            .into_iter()
            .filter_map(|e| e.accessible_label())
            .find(|l| l.contains("anche dentro altre parole"))
            .expect("l'aiuto delle parole");
        assert!(aiuto.contains("almeno 2 caratteri"), "{aiuto}");

        let respiro = di_ruolo(&f, "Respiro prima di «Apri comunque»", AccessibleRole::Combobox).expect("la scelta del respiro");
        assert_eq!(respiro.accessible_value().as_deref(), Some("5 s"), "di serie");
        f.set_respiro(10);
        assert_eq!(respiro.accessible_value().as_deref(), Some("10 s"));
        // Le voci dell'elenco aperto, una volta ciascuna (la ricerca può trovare la stessa più volte).
        let voci_aperte = || {
            let mut voci: Vec<String> = Vec::new();
            for e in i_slint_backend_testing::ElementQuery::from_root(&f).match_descendants().match_accessible_role(AccessibleRole::ListItem).find_all() {
                if let Some(l) = e.accessible_label().map(|l| l.to_string()).filter(|l| !voci.contains(l)) {
                    voci.push(l);
                }
            }
            voci
        };
        respiro.invoke_accessible_default_action();
        assert_eq!(voci_aperte(), ["3 s", "5 s", "10 s"]);
        di_ruolo(&f, "3 s", AccessibleRole::ListItem).expect("3 s").invoke_accessible_default_action();

        let permesso = di_ruolo(&f, "«Apri comunque» vale", AccessibleRole::Combobox).expect("la scelta dei minuti");
        assert_eq!(permesso.accessible_value().as_deref(), Some("5 min"), "di serie");
        permesso.invoke_accessible_default_action();
        assert_eq!(voci_aperte(), ["5 min", "15 min", "30 min"]);
        di_ruolo(&f, "30 min", AccessibleRole::ListItem).expect("30 min").invoke_accessible_default_action();

        assert_eq!(*cambi.borrow(), ["sempre true", "sito tiktok false", "respiro 3", "permesso 30"]);
        assert!(ElementHandle::find_by_accessible_label(&f, "Il Focus è spento in Isola › Moduli").next().is_none(), "Focus acceso: nessuna nota");

        // Fuori da Windows la voce non c'è: le otto di sempre (Avvisi compresa).
        let f = scheda_focus(false);
        assert!(di_ruolo(&f, "Focus", AccessibleRole::Tab).is_none(), "fuori da Windows nessuna voce «Focus»");
        assert_eq!(di_ruolo(&f, "Isola", AccessibleRole::Tab).and_then(|e| e.accessible_item_count()), Some(8));
        assert!(di_ruolo(&f, "Guardiano sempre acceso", AccessibleRole::Switch).is_none(), "nessun contenuto");
    }

    /// G3.5, D21: col Focus spento in Isola › Moduli la sezione lo dice e nessun comando risponde:
    /// né l'azione di Narrator né il clic né la tastiera; le scelte non si aprono, il campo non si scrive.
    #[test]
    fn focus_spento_controlli_inattivi() {
        use slint::platform::{Key, PointerEventButton, WindowEvent};
        let f = scheda_focus(true);
        f.set_focus_acceso(false);
        let nota = ElementHandle::find_by_accessible_label(&f, "Il Focus è spento in Isola › Moduli").next();
        assert!(nota.is_some(), "la nota");
        let cambi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let c = cambi.clone();
        f.on_cambia_guardiano_sempre(move |si| c.borrow_mut().push(format!("sempre {si}")));
        let c = cambi.clone();
        f.on_cambia_sito(move |id, si| c.borrow_mut().push(format!("sito {id} {si}")));
        let c = cambi.clone();
        f.on_cambia_parole(move |t| c.borrow_mut().push(format!("parole {t}")));
        let c = cambi.clone();
        f.on_cambia_respiro(move |s| c.borrow_mut().push(format!("respiro {s}")));
        let c = cambi.clone();
        f.on_cambia_permesso(move |m| c.borrow_mut().push(format!("permesso {m}")));
        let clic = |e: &ElementHandle| {
            let (pos, lato) = (e.absolute_position(), e.size());
            let centro = slint::LogicalPosition::new(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
            f.window().dispatch_event(WindowEvent::PointerMoved { position: centro });
            f.window().dispatch_event(WindowEvent::PointerPressed { position: centro, button: PointerEventButton::Left });
            f.window().dispatch_event(WindowEvent::PointerReleased { position: centro, button: PointerEventButton::Left });
        };
        for nome in ["Guardiano sempre acceso", "YouTube", "Discord"] {
            let e = di_ruolo(&f, nome, AccessibleRole::Switch).unwrap_or_else(|| panic!("«{nome}»"));
            assert_eq!(e.accessible_enabled(), Some(false), "{nome}");
            e.invoke_accessible_default_action();
            clic(&e);
        }
        for nome in ["Respiro prima di «Apri comunque»", "«Apri comunque» vale"] {
            let e = di_ruolo(&f, nome, AccessibleRole::Combobox).unwrap_or_else(|| panic!("«{nome}»"));
            assert_eq!(e.accessible_enabled(), Some(false), "{nome}");
            e.invoke_accessible_default_action();
            clic(&e);
            assert_eq!(e.accessible_expanded(), Some(false), "{nome}: l'elenco non si apre");
        }
        let campo = di_ruolo(&f, "Parole tue", AccessibleRole::TextInput).expect("il campo");
        assert_eq!(campo.accessible_enabled(), Some(false));
        clic(&campo);
        super::tasto(&f, "a");
        super::tasto(&f, Key::Return);
        assert_eq!(campo.accessible_value().as_deref(), Some(""), "il campo non si scrive");
        // Nemmeno con Tab: nessun comando della sezione prende il fuoco.
        for _ in 0..16 {
            super::tasto(&f, Key::Tab);
            super::tasto(&f, Key::Space);
        }
        assert!(cambi.borrow().is_empty(), "nessun comando risponde: {:?}", cambi.borrow());
        // Riacceso, rispondono.
        f.set_focus_acceso(true);
        di_ruolo(&f, "YouTube", AccessibleRole::Switch).expect("YouTube").invoke_accessible_default_action();
        assert_eq!(*cambi.borrow(), ["sito youtube false"]);
    }

    /// G3.5, D21 (Ruling 22: «caratteri», come la spec §8.1): 25 parole → sotto il campo «Valgono le
    /// prime 20 parole di almeno 2 caratteri»; il valore salvato ha al più 300 caratteri, e una
    /// parola tagliata a metà non diventa una parola nuova.
    #[test]
    fn parole_troppe_dice_perche() {
        use slint::platform::{Key, PointerEventButton, WindowEvent};
        let (_s, ponte, _pl, _d) = crate::ponte::test::ponte_di_prova();
        let f = scheda_focus(true);
        ponte.collega_focus_di_prova(&f);
        // Giro 1, I1: la sezione si prova su ogni sistema; `con-focus` vero lo scrive Rust solo su
        // Windows (`collega_focus`), quindi qui si rimette a mano.
        f.set_con_focus(true);
        let nota = "Valgono le prime 20 parole di almeno 2 caratteri.";
        assert!(ElementHandle::find_by_accessible_label(&f, nota).next().is_none(), "nessuna nota a campo vuoto");
        let scrivi = |testo: &str| {
            let c = di_ruolo(&f, "Parole tue", AccessibleRole::TextInput).expect("il campo");
            let (pos, misura) = (c.absolute_position(), c.size());
            let centro = slint::LogicalPosition::new(pos.x + misura.width / 2.0, pos.y + misura.height / 2.0);
            f.window().dispatch_event(WindowEvent::PointerMoved { position: centro });
            f.window().dispatch_event(WindowEvent::PointerPressed { position: centro, button: PointerEventButton::Left });
            f.window().dispatch_event(WindowEvent::PointerReleased { position: centro, button: PointerEventButton::Left });
            c.set_accessible_value(testo);
            super::tasto(&f, Key::Return);
        };
        let venticinque: Vec<String> = (1..=25).map(|i| format!("serie{i}")).collect();
        scrivi(&venticinque.join(", "));
        assert_eq!(ponte.casa().config().focus.guardiano.parole, venticinque.join(", "), "salvate come scritte");
        assert!(ElementHandle::find_by_accessible_label(&f, nota).next().is_some(), "la nota dice perché");
        assert_eq!(f.get_parole_nota().as_str(), nota);

        // Oltre 300 caratteri: si salva al più 300, senza il moncone dell'ultima parola.
        let lungo = format!("{}, discorsi", "a".repeat(295));
        scrivi(&lungo);
        let salvato = ponte.casa().config().focus.guardiano.parole;
        assert!(salvato.chars().count() <= 300, "{} caratteri", salvato.chars().count());
        assert_eq!(salvato, "a".repeat(295));
        let campo = di_ruolo(&f, "Parole tue", AccessibleRole::TextInput).expect("il campo");
        assert_eq!(campo.accessible_value().as_deref(), Some(salvato.as_str()), "il campo mostra ciò che vale");
        assert_eq!(f.get_parole_nota().as_str(), nota, "una parola ignorata");
        // Giro 1, I2: uscendo dal campo (Tab) il testo già accorciato torna a Rust, ma la nota resta.
        super::tasto(&f, Key::Tab);
        assert_eq!(f.get_parole_nota().as_str(), nota, "la nota resta dopo l'uscita dal campo");
        assert_eq!(ponte.casa().config().focus.guardiano.parole, salvato);
        // Narrator sente aiuto e nota entrando nel campo (giro 1, m3).
        let descrizione = di_ruolo(&f, "Parole tue", AccessibleRole::TextInput).and_then(|c| c.accessible_description()).unwrap_or_default();
        assert!(descrizione.contains("anche dentro altre parole") && descrizione.contains(nota), "{descrizione}");

        // Poche parole valide: la nota sparisce; il guardiano le usa (lo prova `config_cambiata`).
        scrivi("serie, film");
        assert_eq!(ponte.casa().config().focus.guardiano.parole, "serie, film");
        assert_eq!(f.get_parole_nota().as_str(), "");
    }

    // ─── M2, Task 9: le cuffie Bluetooth nella vista PC ───

    fn lettura_bt(imp: &str, nome: &str, percentuale: u8) -> crate::sistema::batterie_bt::LetturaBt {
        crate::sistema::batterie_bt::LetturaBt { impronta: imp.into(), nome: nome.into(), percentuale, connesso: true }
    }

    // ─── Ridisegno F3, Task 7: la pagina PC sull'impianto Misure ───
    //
    // I test della vista PC di M2 rinascono qui (pre-flight C2): `la_vista_pc_dice_nome_e_valore`,
    // `riga_batteria_col_glifo`, `riga_gpu_solo_se_c_e` → `misure_dicono_nome_e_valore` (e
    // `pagina_pc::test::misure_per_posto`); `vista_pc_entra_nel_pannello`,
    // `vista_pc_un_solo_stile_e_ritmo_4_8` → `misure_geometria`; `dettaglio_ram_e_disco_non_tagliato`
    // → `misure_testi_lunghi_nei_posti`; `riquadri_wifi_e_bluetooth` → `righe_wifi_e_bluetooth`;
    // `cursore_da_tastiera`, `altoparlante_assente_senza_volume` → `riga_volume_da_tastiera`;
    // `riga_cuffie_nella_vista_pc` → `riga_cuffie`; `connessioni_da_tastiera` →
    // `righe_wifi_e_bluetooth`, `rimandi_a_windows` e `misure_senza_radio_ne_volume`;
    // `rifiuto_mostra_errore_e_stato_reale` e `esito_a_vista_pc_lasciata_ignorato` →
    // `ponte::con_pagine::test`.

    use crate::moduli::pagina_pc::{self, RighePc};
    use crate::pc_stats::{LetturaBatteria, StatPc, StatoBatteria};

    const GIB: u64 = 1 << 30;

    /// Il campione pieno: CPU 12 %, RAM 7,7 di 16 GB, disco 182 GB liberi su 476, batteria in
    /// carica all'84 %, GPU 37 %.
    fn stat_pieno() -> StatPc {
        StatPc {
            cpu_pct: Some(12.0),
            ram_usata: GIB * 77 / 10,
            ram_totale: 16 * GIB,
            disco_usato: 294 * GIB,
            disco_totale: 476 * GIB,
            rete_giu_bps: 1_258_291,
            rete_su_bps: 314_573,
            batteria: Some(LetturaBatteria { percentuale: 84.0, stato: StatoBatteria::InCarica }),
            gpu_pct: Some(37.0),
        }
    }

    /// Le righe di Windows con tutto: Wi-Fi acceso su «Casa» col traffico, Bluetooth spento,
    /// volume al 40 %.
    fn righe_piene() -> RighePc<'static> {
        RighePc {
            windows: true,
            velocita: Some((1_258_291, 314_573)),
            nome_rete: Some("Casa"),
            wifi: Some((true, true)),
            bluetooth: Some((true, false)),
            cuffie: None,
            volume: Some((0.4, false)),
            errore_radio: None,
        }
    }

    /// Scrive la pagina PC come la scrive Rust (`pagina_pc`): misure, righe, stato e sintesi, e il
    /// volume del pannello (che il cursore segue). Il quarto posto deciso dal campione stesso.
    fn scrivi_pc(p: &Pannello, stat: &StatPc, righe: &RighePc) {
        let scelta = pagina_pc::decidi_quarto(stat, true);
        p.set_misure_valori(ModelRc::new(VecModel::from(pagina_pc::misure(Some(stat), true, true, scelta).to_vec())));
        p.set_misure_righe(ModelRc::new(VecModel::from(pagina_pc::righe(righe))));
        p.set_misure_stato(pagina_pc::stato(Some(stat), true));
        let r1 = crate::moduli::R1 { fatto: "Tutto regolare".into(), valore: String::new() };
        p.set_misure_sintesi(pagina_pc::sintesi(crate::moduli::Tono::Calmo, &r1, "aggiornato ora"));
        p.set_volume_disponibile(righe.volume.is_some());
        if let Some((livello, muto)) = righe.volume {
            p.set_volume(livello);
            p.set_volume_muto(muto);
        }
    }

    /// Un pannello sulla pagina PC, la tastiera pronta, con queste misure e queste righe. Gli
    /// eventi verso Rust: «radio {t} {acceso}», «pagina {i}», «volume {pct}», «muto {si}»,
    /// «azione {modulo} {azione}», «chiudi».
    fn pannello_pc(stat: &StatPc, righe: &RighePc) -> (Pannello, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
        piattaforma_di_prova();
        let p = pannello();
        p.set_schede(schede());
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        scrivi_pc(&p, stat, righe);
        p.set_vista("pc".into());
        let eventi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let (e1, e2, e3, e4, e5, e6) = (eventi.clone(), eventi.clone(), eventi.clone(), eventi.clone(), eventi.clone(), eventi.clone());
        p.on_commuta_radio(move |t, a| e1.borrow_mut().push(format!("radio {t} {a}")));
        p.on_apri_pagina(move |i| e2.borrow_mut().push(format!("pagina {i}")));
        p.on_imposta_volume(move |v| e3.borrow_mut().push(format!("volume {}", (v * 100.0).round() as i32)));
        p.on_muto_volume(move |si| e4.borrow_mut().push(format!("muto {si}")));
        p.on_azione_pagina(move |m, a, _| e5.borrow_mut().push(format!("azione {m} {a}")));
        p.on_chiudi(move || e6.borrow_mut().push("chiudi".into()));
        (p, eventi)
    }

    fn impianto_misure(p: &Pannello) -> ElementHandle {
        ElementHandle::find_by_element_type_name(p, "ImpiantoMisure").next().expect("impianto Misure")
    }

    /// Gli elementi di `radice` con questo ruolo.
    fn con_ruolo(radice: &ElementHandle, ruolo: AccessibleRole) -> Vec<ElementHandle> {
        radice.query_descendants().find_all().into_iter().filter(|e| e.accessible_role() == Some(ruolo)).collect()
    }

    /// L'interruttore di una riga per il nome che comincia così («Wi-Fi», «Bluetooth»).
    fn interruttore(p: &Pannello, nome: &str) -> ElementHandle {
        con_ruolo(&impianto_misure(p), AccessibleRole::Switch)
            .into_iter()
            .find(|e| e.accessible_label().is_some_and(|l| l.starts_with(&format!("{nome}, "))))
            .unwrap_or_else(|| panic!("nessun interruttore «{nome}»"))
    }

    fn eventi_pc(e: &std::rc::Rc<std::cell::RefCell<Vec<String>>>) -> Vec<String> {
        e.borrow().clone()
    }

    /// Da `la_vista_pc_dice_nome_e_valore`, `riga_batteria_col_glifo` e `riga_gpu_solo_se_c_e` (e F1
    /// Task 10): ogni carta è un gruppo col nome intero; la GPU sta nel dettaglio della CPU con la
    /// batteria, al quarto posto senza; né l'una né l'altra: tre carte. Nessun nome per Narrator è
    /// tutto maiuscolo (C12: tranne le sigle, che cominciano il nome) e nessun testo della pagina si
    /// legge una seconda volta («MEMORIA» si vede, non si legge).
    #[test]
    fn misure_dicono_nome_e_valore() {
        let (p, _) = pannello_pc(&stat_pieno(), &righe_piene());
        let carte: Vec<ElementHandle> = ElementHandle::find_by_element_type_name(&p, "CartaMisura").collect();
        let nomi: Vec<String> = carte.iter().map(|c| c.accessible_label().unwrap_or_default().to_string()).collect();
        assert_eq!(nomi, ["CPU, 12 %, GPU 37 %", "Memoria, 48 %, 7,7 di 16 GB", "Disco, 182 GB liberi su 476 GB", "Batteria, 84 %, In carica"]);
        assert!(carte.iter().all(|c| c.accessible_role() == Some(AccessibleRole::Groupbox)));
        for e in impianto_misure(&p).query_descendants().find_all() {
            let nome = e.accessible_label().unwrap_or_default().to_string();
            if e.accessible_role().is_none_or(|r| r == AccessibleRole::None) || nome.is_empty() {
                continue;
            }
            let sigla = nome.starts_with("CPU, ") || nome.starts_with("GPU, ");
            assert!(sigla || nome.chars().any(char::is_lowercase), "nome tutto maiuscolo per Narrator: «{nome}»");
            assert!(!["CPU", "MEMORIA", "DISCO", "BATTERIA", "GPU"].contains(&nome.as_str()), "un'etichetta letta da sola: «{nome}»");
        }

        // Senza batteria: la GPU al quarto posto, la CPU senza dettaglio.
        scrivi_pc(&p, &StatPc { batteria: None, ..stat_pieno() }, &righe_piene());
        let nomi: Vec<String> = ElementHandle::find_by_element_type_name(&p, "CartaMisura").map(|c| c.accessible_label().unwrap_or_default().to_string()).collect();
        assert_eq!(nomi, ["CPU, 12 %", "Memoria, 48 %, 7,7 di 16 GB", "Disco, 182 GB liberi su 476 GB", "GPU, 37 %"]);
        // Né batteria né GPU: il quarto posto vuoto, nessuna carta e nessun nome per lui.
        scrivi_pc(&p, &StatPc { batteria: None, gpu_pct: None, ..stat_pieno() }, &righe_piene());
        assert_eq!(ElementHandle::find_by_element_type_name(&p, "CartaMisura").count(), 3);
        assert!(ElementHandle::find_by_accessible_label(&p, "GPU, 37 %").next().is_none());
    }

    /// Da `vista_pc_entra_nel_pannello` e `vista_pc_un_solo_stile_e_ritmo_4_8` (decisioni di
    /// Paolo): quattro carte 182 × 86 a y 48 del corpo, con 8 fra l'una e l'altra; due file di righe
    /// alte 36 in due colonne da 372 da y 142 (Wi-Fi · Bluetooth, poi Volume · rimandi), tutto
    /// dentro il corpo 752 × 224. Senza volume il suo posto resta vuoto e i rimandi non si spostano.
    #[test]
    fn misure_geometria() {
        let (p, _) = pannello_pc(&stat_pieno(), &righe_piene());
        let impianto = impianto_misure(&p);
        let (o, lato) = (impianto.absolute_position(), impianto.size());
        assert_eq!((o.x, o.y, lato.width, lato.height), (34.0, 44.0, 752.0, 224.0), "il corpo intero");
        let carte: Vec<ElementHandle> = ElementHandle::find_by_element_type_name(&p, "CartaMisura").collect();
        assert_eq!(carte.len(), 4);
        for (i, c) in carte.iter().enumerate() {
            let (a, l) = (c.absolute_position(), c.size());
            assert_eq!((a.x - o.x, a.y - o.y, l.width, l.height), (i as f32 * 190.0, 48.0, 182.0, 86.0), "carta {i}");
        }
        let posti = |p: &Pannello| -> Vec<(f32, f32, f32, f32)> {
            ElementHandle::find_by_element_type_name(p, "RigaMisura")
                .map(|r| (r.absolute_position().x - o.x, r.absolute_position().y - o.y, r.size().width, r.size().height))
                .collect()
        };
        assert_eq!(posti(&p), [(0.0, 142.0, 372.0, 36.0), (380.0, 142.0, 372.0, 36.0), (0.0, 186.0, 372.0, 36.0), (380.0, 186.0, 372.0, 36.0)]);
        // Nulla fuori dal corpo, nulla fuori dalla sua carta o dalla sua riga.
        let dentro = |contenitore: &ElementHandle, nome: &str| {
            let (cp, cs) = (contenitore.absolute_position(), contenitore.size());
            for e in contenitore.query_descendants().find_all() {
                let (pos, l) = (e.absolute_position(), e.size());
                if l.width <= 0.0 || l.height <= 0.0 || e.type_name().as_deref() == Some("Anello") {
                    continue;
                }
                let fuori = pos.x < cp.x - 0.5 || pos.y < cp.y - 0.5 || pos.x + l.width > cp.x + cs.width + 0.5 || pos.y + l.height > cp.y + cs.height + 0.5;
                assert!(!fuori, "{:?} «{}» esce da {nome}: {pos:?} {l:?} fuori da {cp:?} {cs:?}", e.type_name(), e.accessible_label().unwrap_or_default());
            }
        };
        dentro(&impianto, "il corpo");
        for c in &carte {
            dentro(c, "la sua carta");
        }
        for r in ElementHandle::find_by_element_type_name(&p, "RigaMisura") {
            dentro(&r, "la sua riga");
        }
        // Senza volume: Wi-Fi, Bluetooth e i rimandi ai loro posti, il terzo vuoto.
        scrivi_pc(&p, &stat_pieno(), &RighePc { volume: None, ..righe_piene() });
        assert_eq!(posti(&p), [(0.0, 142.0, 372.0, 36.0), (380.0, 142.0, 372.0, 36.0), (380.0, 186.0, 372.0, 36.0)]);
    }

    /// A12 (bozza `tc-pc`): l'anatomia della carta di misura. Il valore mono 28 con l'unità, la barra
    /// sottile sotto, e il dettaglio (12, `testo-tenue`) su una riga sotto la barra, a sinistra come
    /// il valore: mai accanto al valore.
    #[test]
    fn carta_misura_pc_anatomia() {
        let (p, _) = pannello_pc(&stat_pieno(), &righe_piene());
        for carta in ElementHandle::find_by_element_type_name(&p, "CartaMisura") {
            let nome = carta.accessible_label().unwrap_or_default().to_string();
            let (c, valore) = (carta.absolute_position(), carta.query_descendants().match_id("CartaMisura::valore-testo").find_first().expect("valore"));
            let unita = carta.query_descendants().match_id("CartaMisura::unita-testo").find_first().expect("unità");
            let posto = carta.query_descendants().match_id("CartaMisura::posto-dettaglio").find_first().expect("dettaglio");
            let barra = carta
                .query_descendants()
                .find_all()
                .into_iter()
                .find(|e| e.size().height == 4.0 && e.size().width == carta.size().width - 28.0 && e.type_name().as_deref() == Some("Rectangle"))
                .unwrap_or_else(|| panic!("«{nome}»: la barra sottile"));
            let (v, u, b, d) = (valore.absolute_position(), unita.absolute_position(), barra.absolute_position(), posto.absolute_position());
            assert!(u.x >= v.x + valore.size().width, "«{nome}»: l'unità segue il valore, sulla stessa riga");
            assert!(b.y >= v.y + valore.size().height - 0.5, "«{nome}»: la barra sotto il valore");
            assert!(d.y >= b.y + 4.0, "«{nome}»: il dettaglio sotto la barra, non accanto al valore: {d:?} {b:?}");
            assert_eq!(d.x, v.x, "«{nome}»: il dettaglio comincia dove comincia il valore");
            assert!(d.y + posto.size().height <= c.y + carta.size().height, "«{nome}»: il dettaglio sta nella carta");
            assert!(posto.size().width >= carta.size().width - 28.5, "«{nome}»: il dettaglio ha tutta la larghezza della carta");
        }
        // Il corpo e il colore sono dei token: valore Tema.testo-misura (28), dettaglio testo-tenue 12.
        let sorgente = include_str!("../ui/impianti/misure.slint");
        let blocco = |inizio: &str| -> &str {
            let a = sorgente.find(inizio).unwrap_or_else(|| panic!("manca {inizio}"));
            &sorgente[a..a + sorgente[a..].find("
    }").expect("fine del blocco")]
        };
        let valore = blocco("valore-testo := Text");
        assert!(valore.contains("font-size: Tema.testo-misura") && valore.contains("Tema.carattere-mono"), "valore mono 28");
        let dettaglio = blocco("dettaglio-testo := Text");
        assert!(dettaglio.contains("font-size: Tema.testo-piccolo") && dettaglio.contains("color: Tema.testo-tenue"), "dettaglio 12 tenue");
        assert!(!dettaglio.contains("wrap: word-wrap"), "una riga sola");
    }

    /// A25: parole chiare nella pagina PC. La batteria piena dice «Carica completa» (non «Carica»,
    /// che poteva voler dire «in carica»), la riga dei rimandi «Impostazioni di Windows», e «Muto»
    /// non è più nella testata: resta il pulsante del volume (la barra) e quello della riga.
    #[test]
    fn pc_parole_chiare() {
        let piena = StatPc { batteria: Some(LetturaBatteria { percentuale: 100.0, stato: StatoBatteria::Piena }), ..stat_pieno() };
        let (p, _) = pannello_pc(&piena, &righe_piene());
        elemento(&p, "Batteria, 100 %, Carica completa");
        scrivi_pc(&p, &stat_pieno(), &righe_piene());
        elemento(&p, "Batteria, 84 %, In carica");
        let righe = p.get_misure_righe();
        assert_eq!(righe.row_data(3).map(|r| r.nome.to_string()).as_deref(), Some("Impostazioni di Windows"));
        assert!(ElementHandle::find_by_accessible_label(&p, "Muto").next().is_none(), "«Muto» non è nella testata");
        elemento(&p, "Disattiva l'audio");
        assert_eq!(p.get_misure_sintesi().azione_testo.as_str(), "");
        // I due rimandi stanno nella riga con tutto il nome e i loro pulsanti.
        let riga = ElementHandle::find_by_element_type_name(&p, "RigaMisura").last().expect("riga dei rimandi");
        let (r, rl) = (riga.absolute_position().x, riga.size().width);
        for nome in ["Reti Wi-Fi", "Dispositivi Bluetooth"] {
            let e = elemento(&p, nome);
            assert!(e.absolute_position().x >= r && e.absolute_position().x + e.size().width <= r + rl + 6.5, "«{nome}» esce dalla riga");
        }
        let testo = riga.query_descendants().match_type_name("Text").find_all();
        let nome = testo.first().expect("nome della riga");
        let primo = elemento(&p, "Reti Wi-Fi");
        assert!(nome.absolute_position().x + nome.size().width <= primo.absolute_position().x, "il nome «Impostazioni di Windows» intero, prima dei pulsanti");
    }

    /// Da `riquadri_wifi_e_bluetooth` e `connessioni_da_tastiera`: Wi-Fi e Bluetooth sono
    /// interruttori per Narrator col nome intero e lo stato; Narrator, il clic e Invio chiedono a
    /// Rust il valore opposto (`commuta-radio`). Una radio «Non presente» non si comanda e da
    /// tastiera non si raggiunge: Tab la salta.
    #[test]
    fn righe_wifi_e_bluetooth() {
        use slint::platform::Key;
        let (p, eventi) = pannello_pc(&stat_pieno(), &righe_piene());
        let wifi = interruttore(&p, "Wi-Fi");
        assert_eq!(wifi.accessible_label().as_deref(), Some("Wi-Fi, acceso, Casa, 1,2 MB/s giù, 307,2 KB/s su"));
        assert_eq!((wifi.accessible_checked(), wifi.accessible_enabled()), (Some(true), Some(true)));
        let bt = interruttore(&p, "Bluetooth");
        assert_eq!((bt.accessible_label().as_deref(), bt.accessible_checked()), (Some("Bluetooth, spento"), Some(false)));
        // Narrator.
        bt.invoke_accessible_default_action();
        assert_eq!(eventi_pc(&eventi), ["radio 1 true"]);
        // Il clic sulla riga del Wi-Fi.
        let riga = ElementHandle::find_by_element_type_name(&p, "RigaMisura").next().expect("riga del Wi-Fi");
        let centro = riga.absolute_position().x + riga.size().width / 2.0;
        p.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position: slint::LogicalPosition::new(centro, riga.absolute_position().y + 18.0), button: slint::platform::PointerEventButton::Left });
        p.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position: slint::LogicalPosition::new(centro, riga.absolute_position().y + 18.0), button: slint::platform::PointerEventButton::Left });
        assert_eq!(eventi_pc(&eventi).last().map(String::as_str), Some("radio 0 false"), "il clic sulla riga");
        // Invio: il fuoco del contenuto parte dalla prima riga, il Wi-Fi.
        eventi.borrow_mut().clear();
        tasto(&p, Key::Return);
        assert_eq!(etichetta_col_fuoco(&p), "Wi-Fi, acceso, Casa, 1,2 MB/s giù, 307,2 KB/s su");
        assert_eq!(eventi_pc(&eventi), ["radio 0 false"]);
        // → al Bluetooth, Invio lo accende; Tab lo stesso ordine.
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::Space);
        assert_eq!(eventi_pc(&eventi).last().map(String::as_str), Some("radio 1 true"));

        // Senza Wi-Fi: «Non presente», non attivabile, Tab la salta.
        scrivi_pc(&p, &stat_pieno(), &RighePc { wifi: Some((false, false)), ..righe_piene() });
        let wifi = interruttore(&p, "Wi-Fi");
        assert_eq!((wifi.accessible_label().as_deref(), wifi.accessible_enabled(), wifi.accessible_checked()), (Some("Wi-Fi, non presente"), Some(false), Some(false)));
        eventi.borrow_mut().clear();
        wifi.invoke_accessible_default_action();
        assert!(eventi_pc(&eventi).is_empty(), "una radio che manca non si comanda");
        p.set_misure_fuoco(0);
        tasto(&p, Key::Return);
        assert_eq!(etichetta_col_fuoco(&p), "Bluetooth, spento", "il fuoco salta la radio che manca");
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Altre opzioni", "Maiusc+Tab dalla prima riga: la testata non ha più «Muto» (A25), si esce dal contenuto");
    }

    /// Da `cursore_da_tastiera` e `altoparlante_assente_senza_volume` (D3 di Paolo): sul cursore
    /// ←/→ ±2 punti, Home e Fine 0 e 100, Invio muto sì/no; il cursore segue `volume` subito, senza
    /// aspettare il modello; Narrator lo sposta di 2 punti; l'altoparlante fa muto sì/no. Senza
    /// uscita audio nessun elemento «Volume» (né la riga né il pulsante della barra) e niente «Muto».
    #[test]
    fn riga_volume_da_tastiera() {
        use slint::platform::Key;
        let (p, eventi) = pannello_pc(&stat_pieno(), &righe_piene());
        let cursore = elemento(&p, "Volume");
        assert_eq!(cursore.accessible_role(), Some(AccessibleRole::Slider));
        assert_eq!(cursore.accessible_value().as_deref(), Some("40 %"));
        assert_eq!((cursore.accessible_value_minimum(), cursore.accessible_value_maximum()), (Some(0.0), Some(100.0)));
        assert_eq!(cursore.accessible_description().as_deref(), Some("Invio: silenzia o riattiva"));
        // Il fuoco sul cursore (terza riga, comando 0).
        p.set_misure_fuoco(4);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Volume", "fuoco sul cursore");
        tasto(&p, Key::RightArrow);
        assert_eq!(elemento(&p, "Volume").accessible_value().as_deref(), Some("44 %"), "il cursore segue subito, senza il modello");
        tasto(&p, Key::LeftArrow);
        tasto(&p, Key::Home);
        tasto(&p, Key::End);
        tasto(&p, Key::Return);
        assert_eq!(eventi_pc(&eventi), ["volume 42", "volume 44", "volume 42", "volume 0", "volume 100", "muto true"]);
        elemento(&p, "Volume").invoke_accessible_decrement_action();
        assert_eq!(eventi_pc(&eventi).last().map(String::as_str), Some("volume 98"), "Narrator: 2 punti in meno");
        elemento(&p, "Volume").invoke_accessible_increment_action();
        assert_eq!(eventi_pc(&eventi).last().map(String::as_str), Some("volume 100"));
        // L'altoparlante.
        elemento(&p, "Disattiva l'audio").invoke_accessible_default_action();
        assert_eq!(eventi_pc(&eventi).last().map(String::as_str), Some("muto true"));
        assert_eq!(p.get_vista(), "pc", "le frecce non cambiano vista");

        // Senza uscita audio: nessun elemento «Volume», nessun «Muto».
        scrivi_pc(&p, &stat_pieno(), &RighePc { volume: None, ..righe_piene() });
        assert_eq!(elementi_volume(&p), 0, "senza volume nessun elemento «Volume»");
        assert!(ElementHandle::find_by_accessible_label(&p, "Muto").next().is_none());
        assert!(ElementHandle::find_by_accessible_label(&p, "Disattiva l'audio").next().is_none());
    }

    /// Da `riga_cuffie_nella_vista_pc`: le cuffie lette entrando nella pagina stanno nella riga del
    /// Bluetooth acceso: a vista il nome del più scarico con la percentuale («Cuffie finte 18 %», in
    /// tinta d'avviso a 20 % o meno), intero per Narrator; a Bluetooth spento o senza dispositivi
    /// non si dicono.
    #[test]
    fn riga_cuffie() {
        use crate::sistema::batterie_bt::riga_cuffie;
        let c = riga_cuffie(&[lettura_bt("a", "Cuffie finte", 18), lettura_bt("b", "Mouse finto", 60)]).expect("cuffie");
        let righe = RighePc { bluetooth: Some((true, true)), cuffie: Some((c.nome.as_str(), c.percentuale)), ..righe_piene() };
        let (p, _) = pannello_pc(&stat_pieno(), &righe);
        assert_eq!(interruttore(&p, "Bluetooth").accessible_label().as_deref(), Some("Bluetooth, acceso, Cuffie finte 18 %"));
        assert_eq!(p.get_misure_righe().row_data(1).map(|r| (r.valore.to_string(), r.avviso)), Some(("Cuffie finte 18 %".into(), true)), "il nome, e la tinta a 20 % o meno");
        scrivi_pc(&p, &stat_pieno(), &RighePc { bluetooth: Some((true, false)), ..righe });
        assert_eq!(interruttore(&p, "Bluetooth").accessible_label().as_deref(), Some("Bluetooth, spento"));
        scrivi_pc(&p, &stat_pieno(), &RighePc { bluetooth: Some((true, true)), cuffie: None, ..righe_piene() });
        assert_eq!(interruttore(&p, "Bluetooth").accessible_label().as_deref(), Some("Bluetooth, acceso"));
    }

    /// Da `connessioni_da_tastiera`: i rimandi sono due pulsanti («Reti Wi-Fi», «Dispositivi
    /// Bluetooth») che aprono le Impostazioni; Invio sul primo apre la pagina 0, → e Invio sul
    /// secondo la pagina 1, Narrator lo stesso; ↑ torna alla prima fila; Esc chiude il pannello.
    #[test]
    fn rimandi_a_windows() {
        use slint::platform::Key;
        let (p, eventi) = pannello_pc(&stat_pieno(), &righe_piene());
        let reti = elemento(&p, "Reti Wi-Fi");
        let bt = elemento(&p, "Dispositivi Bluetooth");
        for r in [&reti, &bt] {
            assert_eq!(r.accessible_role(), Some(AccessibleRole::Button));
            assert_eq!(r.accessible_description().as_deref(), Some("Apre le Impostazioni di Windows"));
        }
        p.set_misure_fuoco(6);
        tasto(&p, Key::Return);
        assert_eq!(etichetta_col_fuoco(&p), "Reti Wi-Fi");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Dispositivi Bluetooth");
        tasto(&p, Key::Return);
        assert_eq!(eventi_pc(&eventi), ["pagina 0", "pagina 1"]);
        bt.invoke_accessible_default_action();
        assert_eq!(eventi_pc(&eventi).last().map(String::as_str), Some("pagina 1"));
        // ↑ dai rimandi (seconda fila, a destra): il Bluetooth sopra. La testata non ha più «Muto»
        // (A25): nessuna azione di pagina, da nessuna parte.
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Bluetooth, spento");
        assert!(ElementHandle::find_by_accessible_label(&p, "Muto").next().is_none(), "«Muto» non è nella testata");
        // Tab dai rimandi: il dock (le frecce lì non comandano nulla della pagina).
        p.set_misure_fuoco(7);
        tasto(&p, Key::Tab);
        tasto(&p, Key::RightArrow);
        assert_eq!(p.get_vista(), "pc");
        assert!(eventi_pc(&eventi).iter().all(|e| !e.starts_with("azione")), "nessuna azione di pagina: {:?}", eventi_pc(&eventi));
        tasto(&p, Key::Escape);
        assert_eq!(eventi_pc(&eventi).last().map(String::as_str), Some("chiudi"));
    }

    /// Review Focus 4: fuori da Windows e senza audio la pagina ha solo la riga della rete (un
    /// testo), nessun comando: nessun interruttore, cursore o pulsante, e Tab passa dalla testata
    /// alle schede senza fermarsi su nulla. Su Windows con le radio non ancora lette restano solo
    /// i rimandi.
    #[test]
    fn misure_senza_radio_ne_volume() {
        use slint::platform::Key;
        let fuori = RighePc { windows: false, nome_rete: None, wifi: None, bluetooth: None, cuffie: None, volume: None, ..righe_piene() };
        let (p, eventi) = pannello_pc(&stat_pieno(), &fuori);
        let impianto = impianto_misure(&p);
        for ruolo in [AccessibleRole::Switch, AccessibleRole::Slider, AccessibleRole::Button] {
            assert!(con_ruolo(&impianto, ruolo).is_empty(), "{ruolo:?} senza nulla da comandare");
        }
        let rete = elemento(&p, "Rete, 1,2 MB/s giù, 307,2 KB/s su");
        assert_eq!(rete.accessible_role(), Some(AccessibleRole::Text));
        assert!(ElementHandle::find_by_element_type_name(&p, "TestataPagina").next().is_some(), "la testata c'è");
        tasto(&p, Key::Tab);
        assert!(etichetta_col_fuoco(&p).contains("scheda"), "Tab dritto alle schede: «{}»", etichetta_col_fuoco(&p));
        con_modificatori_pannello(&p, &[Key::Shift], Key::Tab);
        assert!(!etichetta_col_fuoco(&p).starts_with("Rete"), "all'indietro non si ferma sulla pagina: «{}»", etichetta_col_fuoco(&p));
        tasto(&p, Key::Return);
        assert!(eventi_pc(&eventi).iter().all(|e| !e.starts_with("radio") && !e.starts_with("pagina")));

        // Windows, radio non ancora lette, nessuna uscita audio: Tab entra sui rimandi.
        scrivi_pc(&p, &stat_pieno(), &RighePc { wifi: None, bluetooth: None, volume: None, ..righe_piene() });
        assert_eq!(interruttore(&p, "Wi-Fi").accessible_enabled(), Some(false));
        // Dal menu «⋯» Tab torna in giro alla pagina: il primo bersaglio sono i rimandi.
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Reti Wi-Fi");
    }

    /// Review Focus 2 (da `dettaglio_ram_e_disco_non_tagliato`): coi testi più lunghi nulla esce dal
    /// suo posto. Il nome della rete di 32 caratteri si accorcia accanto al traffico, che non si
    /// accorcia mai e non tocca l'interruttore; il nome intero lo dice Narrator. «1023,9 di 1023,9
    /// GB» resta dentro la sua carta, intero per Narrator.
    #[test]
    fn misure_testi_lunghi_nei_posti() {
        let rete = "Rete-finta-con-un-nome-di-32-car";
        assert_eq!(rete.chars().count(), 32);
        let stat = StatPc { ram_usata: GIB * 10239 / 10, ram_totale: GIB * 10239 / 10, disco_usato: 0, disco_totale: GIB * 10239 / 10, ..stat_pieno() };
        let righe = RighePc { nome_rete: Some(rete), velocita: Some((1_048_471_142, 1_048_471_142)), ..righe_piene() };
        let (p, _) = pannello_pc(&stat, &righe);
        let wifi = interruttore(&p, "Wi-Fi");
        assert_eq!(wifi.accessible_label().as_deref(), Some(format!("Wi-Fi, acceso, {rete}, 999,9 MB/s giù, 999,9 MB/s su").as_str()));
        let memoria = elemento(&p, "Memoria, 100 %, 1023,9 di 1023,9 GB");
        assert_eq!(memoria.accessible_role(), Some(AccessibleRole::Groupbox));
        elemento(&p, "Disco, 1024 GB liberi su 1024 GB");

        // Giro di correzione 1 (regola «dettaglio non tagliato» di M2, in pixel): nei casi peggiori
        // ogni dettaglio entra intero nel suo posto, con 2 px di margine. La misura va a capo in 2 px
        // meno del posto: se una parola non ci sta, si spezza e la misura supera le due righe. In
        // tutti e tre i casi le carte sono quattro (il quarto posto è la batteria o la GPU): il
        // ciclo non può passare a vuoto (revisione finale di F3).
        let peggiori = [
            StatPc { cpu_pct: Some(100.0), gpu_pct: Some(100.0), batteria: Some(LetturaBatteria { percentuale: 100.0, stato: StatoBatteria::InCarica }), ..stat },
            StatPc { cpu_pct: Some(100.0), gpu_pct: Some(100.0), batteria: None, ..stat },
            StatPc { batteria: Some(LetturaBatteria { percentuale: 100.0, stato: StatoBatteria::Scarica }), ..stat },
        ];
        for s in &peggiori {
            scrivi_pc(&p, s, &righe);
            let mut carte = 0;
            for carta in ElementHandle::find_by_element_type_name(&p, "CartaMisura") {
                carte += 1;
                let nome = carta.accessible_label().unwrap_or_default();
                let posto = carta.query_descendants().match_id("CartaMisura::posto-dettaglio").find_first().expect("posto del dettaglio");
                let misura = carta.query_descendants().match_id("CartaMisura::misura-dettaglio").find_first().expect("misura del dettaglio");
                let (pl, ml) = (posto.size(), misura.size());
                assert!(ml.height <= pl.height + 0.01, "«{nome}»: il dettaglio non entra intero (alto {} in {}, largo {})", ml.height, pl.height, pl.width);
                let (cp, cl) = (carta.absolute_position(), carta.size());
                assert!(posto.absolute_position().x + pl.width <= cp.x + cl.width - 12.0 + 0.5, "«{nome}»: il posto del dettaglio esce dalla carta");
            }
            assert_eq!(carte, 4, "quattro carte misurate: {:?}", s.batteria);
        }

        // Le righe: ogni pezzo nella sua riga; il traffico intero fra il nome della rete e
        // l'interruttore.
        let riga = ElementHandle::find_by_element_type_name(&p, "RigaMisura").next().expect("riga del Wi-Fi");
        let (rx, rl) = (riga.absolute_position().x, riga.size().width);
        let traffico = riga.query_descendants().match_type_name("Traffico").find_first().expect("traffico");
        let interruttore_el = riga.query_descendants().match_type_name("Interruttore").find_first().expect("interruttore");
        let (tx, tl) = (traffico.absolute_position().x, traffico.size().width);
        assert!(tx + tl <= interruttore_el.absolute_position().x - 8.0 + 0.5, "il traffico tocca l'interruttore");
        // Largo quanto i suoi pezzi (due frecce, due valori, gli spazi): non si accorcia.
        let pezzi: f32 = traffico.query_descendants().find_all().iter().filter(|e| matches!(e.type_name().as_deref(), Some("Text"))).map(|e| e.size().width).sum();
        assert!(pezzi >= 120.0 && tl >= pezzi + 2.0 * 12.0, "traffico {tl} per testi {pezzi}");
        for e in traffico.query_descendants().find_all() {
            assert!(e.absolute_position().x >= tx - 0.5 && e.absolute_position().x + e.size().width <= tx + tl + 0.5, "un pezzo del traffico fuori dal suo posto");
        }
        // Il nome e il nome della rete si fermano prima del traffico.
        let testi: Vec<ElementHandle> = riga.query_descendants().match_type_name("Text").find_all().into_iter().filter(|e| e.absolute_position().x < tx - 0.5).collect();
        assert_eq!(testi.len(), 2, "il nome della riga e quello della rete");
        for t in &testi {
            assert!(t.absolute_position().x + t.size().width <= tx - 8.0 + 0.5, "un testo sotto il traffico: {:?} {:?}", t.absolute_position(), t.size());
            assert!(t.absolute_position().x >= rx - 0.5 && t.absolute_position().x + t.size().width <= rx + rl + 0.5);
        }
    }


    /// La pillola col lato «Rete»: solo l'icona (16 px, posto riservato anche prima della
    /// lettura), e Narrator dice il tipo e le tacche, mai il nome della rete.
    #[test]
    fn lato_rete_nella_pillola() {
        use crate::lati::{DatiLati, Lato};
        use crate::sistema::radio::StatoRete;
        use crate::sorgenti_lati::lato_ui;
        piattaforma_di_prova();
        let p = Pillola::new().expect("pillola");
        p.show().expect("pillola mostrata nel backend di prova");
        let mut d = DatiLati::default();
        p.set_lato_destro(lato_ui(&Lato::Rete, &d, false));
        assert_eq!(p.get_ingombro_lato_destro(), 16.0, "il posto dell'icona c'è già");
        assert!(ElementHandle::find_by_accessible_label(&p, "ItsyHome").next().is_some());
        d.rete = Some(StatoRete::WiFi { tacche: 2 });
        p.set_lato_destro(lato_ui(&Lato::Rete, &d, false));
        assert_eq!(p.get_ingombro_lato_destro(), 16.0);
        assert_eq!(p.get_larghezza_pillola(), crate::lati::larghezza_riposo(0.0, 16.0));
        assert!(ElementHandle::find_by_accessible_label(&p, "ItsyHome, Wi-Fi, 2 tacche su 3").next().is_some());
        assert_eq!(ElementHandle::find_by_element_type_name(&p, "IconaRete").count(), 1);
        d.rete = Some(StatoRete::Cavo);
        p.set_lato_destro(lato_ui(&Lato::Rete, &d, false));
        assert!(ElementHandle::find_by_accessible_label(&p, "ItsyHome, rete via cavo").next().is_some());
        // In «dorme» `OsservaRete` è spento: l'icona si svuota (non mostra una rete forse caduta),
        // ma il posto resta e la pillola non cambia larghezza (m1 della revisione finale di M2).
        let larghezza = p.get_larghezza_pillola();
        p.set_lato_destro(lato_ui(&Lato::Rete, &d, true));
        assert_eq!(ElementHandle::find_by_element_type_name(&p, "IconaRete").count(), 0, "in «dorme» l'icona si svuota");
        assert!(ElementHandle::find_by_accessible_label(&p, "ItsyHome").next().is_some(), "Narrator non legge la rete ferma");
        assert_eq!(p.get_ingombro_lato_destro(), 16.0, "il posto resta");
        assert_eq!(p.get_larghezza_pillola(), larghezza, "stessa larghezza");
    }

    // ─── Menu «⋯» scuro in Slint (RC-58, Task 8) ───

    /// Due monitor: il secondo con la spunta.
    fn due_schermi_di_prova() -> Vec<(String, bool)> {
        vec![("Schermo principale".into(), false), ("Schermo 2 · 2560×1440".into(), true)]
    }

    type IdScelti = std::rc::Rc<std::cell::RefCell<Vec<String>>>;
    type ChiusureChieste = std::rc::Rc<std::cell::Cell<u32>>;

    /// Un pannello con il menu pronto (come lo riempie Rust a ogni apertura), il fuoco attivo e
    /// due contatori: gli id delle voci scelte e quante volte il pannello ha chiesto di chiudersi.
    fn pannello_con_menu(ritirata: bool, schermi: &[(String, bool)]) -> (Pannello, IdScelti, ChiusureChieste) {
        pannello_con_menu_nd(ritirata, schermi, false)
    }

    /// Come `pannello_con_menu`, con la spunta di «Non disturbare» data.
    fn pannello_con_menu_nd(ritirata: bool, schermi: &[(String, bool)], non_disturbare: bool) -> (Pannello, IdScelti, ChiusureChieste) {
        piattaforma_di_prova();
        let p = pannello();
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        crate::pannello::riempi_menu(&p, &crate::sistema::menu::voci_pannello(ritirata, schermi, non_disturbare));
        crate::pannello::collega_iniziali(&p);
        let scelte = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let s = scelte.clone();
        p.on_scelta_menu(move |id| s.borrow_mut().push(id.to_string()));
        let chiusure = std::rc::Rc::new(std::cell::Cell::new(0));
        let c = chiusure.clone();
        p.on_chiudi(move || c.set(c.get() + 1));
        (p, scelte, chiusure)
    }

    /// «⋯» attivato come da Narrator o da tastiera (la prima voce parte evidenziata).
    fn apri_menu(p: &Pannello) {
        elemento(p, "Altre opzioni").invoke_accessible_default_action();
        // Il menu cresce da scala 0,6 a 1 (16 ms di attesa, poi 220 ms): le prove sulla posizione
        // delle righe guardano il menu già grande.
        crescita_del_menu();
    }

    /// Lascia finire la crescita del menu (il timer da 16 ms, poi 220 ms di scala).
    fn crescita_del_menu() {
        slint::platform::update_timers_and_animations();
        avanza(20);
        slint::platform::update_timers_and_animations();
        avanza(300);
        slint::platform::update_timers_and_animations();
    }

    fn riga_menu(p: &Pannello, testo: &str) -> Option<ElementHandle> {
        ElementHandle::find_by_accessible_label(p, testo).next()
    }

    /// RC-58: stesse voci e stesso ordine di `voci_pannello` (unica fonte, anche per la tray),
    /// il filo prima di «Esci», il sottomenu «Schermo» solo con più monitor.
    #[test]
    fn il_menu_del_pannello_ha_le_voci_di_voci_pannello_nello_stesso_ordine() {
        use crate::sistema::menu::{voci_pannello, Voce};
        for schermi in [Vec::new(), vec![("Schermo principale".to_owned(), true)], due_schermi_di_prova()] {
            for ritirata in [false, true] {
                let (p, _, _) = pannello_con_menu(ritirata, &schermi);
                assert!(riga_menu(&p, "Impostazioni").is_none(), "chiuso: nessuna voce");
                apri_menu(&p);
                let attese: Vec<String> = voci_pannello(ritirata, &schermi, false)
                    .iter()
                    .map(|v| match v {
                        Voce::Semplice(_, t) | Voce::Spunta { testo: t, .. } => t.clone(),
                        Voce::Schermo(_) => "Schermo".to_owned(),
                    })
                    .collect();
                let y: Vec<f32> = attese
                    .iter()
                    .map(|t| riga_menu(&p, t).unwrap_or_else(|| panic!("manca la voce «{t}»")).absolute_position().y)
                    .collect();
                assert!(y.windows(2).all(|w| w[0] < w[1]), "{attese:?} nello stesso ordine: {y:?}");
                // Il filo prima di «Esci»: lo scarto con la voce prima è più grande degli altri.
                let n = y.len();
                let passo = y[1] - y[0];
                assert!((y[n - 1] - y[n - 2]) > passo + 4.0, "il filo sta prima di «Esci»: {y:?}");
                assert!(y.windows(2).take(n - 2).all(|w| (w[1] - w[0] - passo).abs() < 0.5), "le altre voci a passo fermo: {y:?}");
                assert_eq!(attese.contains(&"Schermo".to_owned()), schermi.len() > 1);
                assert_eq!(attese.contains(&"Mostra l'isola".to_owned()), ritirata);
                assert!(riga_menu(&p, "Apri").is_none(), "«Apri» non c'è nel pannello (è già aperto)");
            }
        }
    }

    /// Ogni voce chiama la stessa azione di prima: l'id che Slint passa a Rust torna al `Comando`
    /// della voce, per ogni voce e per ogni riga del sottomenu.
    #[test]
    fn ogni_voce_del_menu_porta_al_suo_comando() {
        use crate::sistema::menu::{comando, Comando};
        let schermi = due_schermi_di_prova();
        let attese = [
            ("Impostazioni", Comando::Impostazioni),
            ("Informazioni", Comando::Informazioni),
            ("Ritira l'isola", Comando::Ritirata),
            ("Non disturbare", Comando::NonDisturbare),
            ("Esci", Comando::Esci),
            ("Schermo principale", Comando::Schermo(0)),
            ("Schermo 2 · 2560×1440", Comando::Schermo(1)),
        ];
        for (testo, atteso) in attese {
            let (p, scelte, chiusure) = pannello_con_menu(false, &schermi);
            apri_menu(&p);
            if matches!(atteso, Comando::Schermo(_)) {
                riga_menu(&p, "Schermo").expect("il sottomenu").invoke_accessible_default_action();
            }
            riga_menu(&p, testo).unwrap_or_else(|| panic!("manca «{testo}»")).invoke_accessible_default_action();
            assert_eq!(scelte.borrow().len(), 1, "{testo}: una scelta sola");
            assert_eq!(comando(&scelte.borrow()[0]), Some(atteso), "{testo}");
            assert!(riga_menu(&p, "Impostazioni").is_none(), "{testo}: scelta fatta il menu si chiude");
            assert_eq!(chiusure.get(), 0, "{testo}: il pannello lo chiude Rust, non il menu");
            assert_eq!(etichetta_col_fuoco(&p), "Altre opzioni", "{testo}: il fuoco torna su «⋯»");
        }
        // «Mostra l'isola» è la stessa azione della ritirata.
        let (p, scelte, _) = pannello_con_menu(true, &[]);
        apri_menu(&p);
        riga_menu(&p, "Mostra l'isola").expect("la voce").invoke_accessible_default_action();
        assert_eq!(comando(&scelte.borrow()[0]), Some(Comando::Ritirata));
    }

    /// F4, Task 2: «Non disturbare» nel «⋯» è una casella per Narrator con la spunta
    /// dell'interruttore (e la spunta disegnata solo se acceso).
    #[test]
    fn non_disturbare_nel_menu_e_una_casella_con_la_spunta() {
        use i_slint_backend_testing::AccessibleRole;
        for acceso in [false, true] {
            let (p, _, _) = pannello_con_menu_nd(false, &[], acceso);
            apri_menu(&p);
            let riga = riga_menu(&p, "Non disturbare").expect("la voce «Non disturbare»");
            assert_eq!(riga.accessible_role(), Some(AccessibleRole::Checkbox), "acceso {acceso}");
            assert_eq!(riga.accessible_checkable(), Some(true));
            assert_eq!(riga.accessible_checked(), Some(acceso), "la spunta segue l'interruttore");
        }
    }

    /// Da tastiera: Invio e Spazio attivano la voce col fuoco, che parte dalla prima.
    #[test]
    fn invio_e_spazio_attivano_la_voce_col_fuoco() {
        use crate::sistema::menu::{comando, Comando};
        use slint::platform::Key;
        for (tasto_scelta, giu, atteso) in [
            (Key::Return, 0, Comando::Impostazioni),
            (Key::Space, 1, Comando::Informazioni),
            (Key::Return, 2, Comando::NonDisturbare),
            (Key::Space, 3, Comando::Ritirata),
            (Key::Return, 4, Comando::Esci),
        ] {
            let (p, scelte, _) = pannello_con_menu(false, &[]);
            apri_menu(&p);
            // Le righe nascono al primo ridisegno (qui: alla prima ricerca): allora prendono il fuoco.
            assert!(riga_menu(&p, "Impostazioni").is_some());
            assert_eq!(etichetta_col_fuoco(&p), "Impostazioni", "aperto da tastiera: la prima voce");
            for _ in 0..giu {
                tasto(&p, Key::DownArrow);
            }
            tasto(&p, tasto_scelta);
            assert_eq!(comando(&scelte.borrow()[0]), Some(atteso));
        }
        // Con due monitor: → apre «Schermo», ↓ scende, Invio sceglie lo schermo.
        let (p, scelte, _) = pannello_con_menu(false, &due_schermi_di_prova());
        apri_menu(&p);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Schermo");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Schermo 2 · 2560×1440", "il sottomenu parte dallo schermo spuntato");
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::Return);
        assert_eq!(comando(&scelte.borrow()[0]), Some(Comando::Schermo(0)));
    }

    /// ↑ e ↓ girano intorno: ↑ dalla prima va all'ultima, ↓ dall'ultima torna alla prima (come i
    /// menu di Windows, che sostituiscono).
    #[test]
    fn frecce_nel_menu_girano_intorno() {
        use slint::platform::Key;
        let (p, _, _) = pannello_con_menu(false, &[]);
        apri_menu(&p);
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Esci");
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Impostazioni");
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Informazioni");
        // Nel sottomenu girano allo stesso modo.
        let (p, _, _) = pannello_con_menu(false, &due_schermi_di_prova());
        apri_menu(&p);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Schermo principale", "dall'ultimo schermo al primo");
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Schermo 2 · 2560×1440");
    }

    /// Esc chiude SOLO il menu (a un livello per volta: prima il sottomenu), il pannello resta e il
    /// fuoco torna su «⋯»; un secondo Esc chiude il pannello come sempre.
    #[test]
    fn esc_chiude_solo_il_menu_e_il_fuoco_torna_su_altre_opzioni() {
        use slint::platform::Key;
        let (p, scelte, chiusure) = pannello_con_menu(false, &due_schermi_di_prova());
        apri_menu(&p);
        assert!(riga_menu(&p, "Esci").is_some());
        tasto(&p, Key::Escape);
        assert!(riga_menu(&p, "Esci").is_none(), "il menu si è chiuso");
        assert_eq!(chiusure.get(), 0, "il pannello resta");
        assert_eq!(etichetta_col_fuoco(&p), "Altre opzioni", "fuoco su «⋯»");
        assert!(scelte.borrow().is_empty(), "nessuna voce eseguita");
        // Con il sottomenu aperto: Esc lo chiude, il menu resta, il fuoco torna su «Schermo».
        apri_menu(&p);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::RightArrow);
        assert!(riga_menu(&p, "Schermo principale").is_some());
        tasto(&p, Key::Escape);
        assert!(riga_menu(&p, "Schermo principale").is_none(), "il sottomenu si è chiuso");
        assert!(riga_menu(&p, "Esci").is_some(), "il menu resta");
        assert_eq!(etichetta_col_fuoco(&p), "Schermo");
        tasto(&p, Key::Escape);
        assert!(riga_menu(&p, "Esci").is_none());
        assert_eq!((chiusure.get(), etichetta_col_fuoco(&p).as_str()), (0, "Altre opzioni"));
        // Chiuso il menu, Esc è di nuovo del pannello.
        tasto(&p, Key::Escape);
        assert_eq!(chiusure.get(), 1, "il secondo Esc chiude il pannello");
    }

    /// ← chiude il sottomenu (e basta), → su una voce senza sottomenu non fa nulla.
    #[test]
    fn freccia_sinistra_chiude_il_sottomenu() {
        use slint::platform::Key;
        let (p, scelte, chiusure) = pannello_con_menu(false, &due_schermi_di_prova());
        apri_menu(&p);
        tasto(&p, Key::RightArrow);
        assert!(riga_menu(&p, "Schermo principale").is_none(), "→ su «Impostazioni»: niente");
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::RightArrow);
        assert!(riga_menu(&p, "Schermo principale").is_some());
        tasto(&p, Key::LeftArrow);
        assert!(riga_menu(&p, "Schermo principale").is_none());
        assert_eq!(etichetta_col_fuoco(&p), "Schermo");
        assert!(riga_menu(&p, "Esci").is_some());
        assert!((chiusure.get(), scelte.borrow().len()) == (0, 0));
    }

    /// Lo schermo di adesso ha la spunta (per Narrator e nel disegno), gli altri no.
    #[test]
    fn lo_schermo_scelto_ha_la_spunta() {
        let (p, _, _) = pannello_con_menu(false, &due_schermi_di_prova());
        apri_menu(&p);
        riga_menu(&p, "Schermo").expect("il sottomenu").invoke_accessible_default_action();
        let primo = riga_menu(&p, "Schermo principale").expect("primo schermo");
        let secondo = riga_menu(&p, "Schermo 2 · 2560×1440").expect("secondo schermo");
        assert_eq!(primo.accessible_checkable(), Some(true));
        assert_eq!(primo.accessible_checked(), Some(false));
        assert_eq!(secondo.accessible_checked(), Some(true));
        // Le voci semplici non sono a spunta.
        assert_ne!(riga_menu(&p, "Esci").expect("Esci").accessible_checkable(), Some(true));
    }

    /// Il clic fuori chiude il menu e non fa altro (il pannello resta); il clic su «⋯» col mouse lo
    /// apre senza anello sulle voci; un clic su una voce la sceglie.
    #[test]
    fn clic_fuori_chiude_il_menu() {
        use slint::platform::{PointerEventButton, WindowEvent};
        let (p, scelte, chiusure) = pannello_con_menu(false, &[]);
        let clic = |x: f32, y: f32| {
            let position = slint::LogicalPosition::new(x, y);
            p.window().dispatch_event(WindowEvent::PointerMoved { position });
            p.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            p.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        };
        let piu = elemento(&p, "Altre opzioni");
        let (pos, lato) = (piu.absolute_position(), piu.size());
        clic(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
        assert!(riga_menu(&p, "Esci").is_some(), "il clic su «⋯» apre il menu");
        // Un punto del pannello lontano dal menu (in basso a sinistra).
        clic(40.0, 220.0);
        assert!(riga_menu(&p, "Esci").is_none(), "il clic fuori lo chiude");
        assert_eq!(chiusure.get(), 0, "e non chiude il pannello");
        assert!(scelte.borrow().is_empty());
        assert_eq!(etichetta_col_fuoco(&p), "Pannello di ItsyHome", "col mouse il fuoco va al pannello");
        // Chiuso, il clic fuori torna a passare agli elementi sotto (qui: gli occhi chiudono il pannello).
        let occhi = elemento(&p, "Chiudi il pannello");
        let (pos, lato) = (occhi.absolute_position(), occhi.size());
        clic(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
        assert_eq!(chiusure.get(), 1, "a menu chiuso gli elementi sotto rispondono");
        // Un clic su una voce la sceglie.
        let (p, scelte, _) = pannello_con_menu(false, &[]);
        let clic = |x: f32, y: f32| {
            let position = slint::LogicalPosition::new(x, y);
            p.window().dispatch_event(WindowEvent::PointerMoved { position });
            p.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            p.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        };
        let piu = elemento(&p, "Altre opzioni");
        let (pos, lato) = (piu.absolute_position(), piu.size());
        clic(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
        let esci = riga_menu(&p, "Esci").expect("Esci");
        let (pos, lato) = (esci.absolute_position(), esci.size());
        clic(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
        assert_eq!(*scelte.borrow(), ["esci"]);
    }

    /// m-1 (revisione finale): a menu aperto la rotella non attraversa il menu (il volume della
    /// barra non cambia sotto); chiuso, la rotella sul volume torna a cambiarlo.
    #[test]
    fn la_rotella_non_attraversa_il_menu_aperto() {
        use slint::platform::WindowEvent;
        let (p, _, _) = pannello_con_menu(false, &[]);
        p.set_vista("panoramica".into());
        p.set_volume_disponibile(true);
        p.set_volume(0.4);
        p.set_rotella_volume(true);
        let scorsi = std::rc::Rc::new(std::cell::Cell::new(0));
        let s = scorsi.clone();
        p.on_imposta_volume(move |_| s.set(s.get() + 1));
        let volume = elemento(&p, "Volume 40 %");
        let (pos, lato) = (volume.absolute_position(), volume.size());
        let rotella = || {
            let position = slint::LogicalPosition::new(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
            p.window().dispatch_event(WindowEvent::PointerMoved { position });
            p.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: 60.0 });
        };
        apri_menu(&p);
        assert!(riga_menu(&p, "Esci").is_some());
        rotella();
        assert_eq!(scorsi.get(), 0, "a menu aperto il volume non cambia");
        assert!(riga_menu(&p, "Esci").is_some(), "e il menu resta aperto");
        tasto(&p, slint::platform::Key::Escape);
        assert!(riga_menu(&p, "Esci").is_none());
        rotella();
        assert_eq!(scorsi.get(), 1, "a menu chiuso la rotella cambia il volume");
    }

    /// Il mouse sul centro di un elemento (lo «passa sopra») e, con `clicca`, il clic sinistro.
    fn mouse_su(p: &Pannello, e: &ElementHandle, clicca: bool) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let (pos, lato) = (e.absolute_position(), e.size());
        let position = slint::LogicalPosition::new(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
        p.window().dispatch_event(WindowEvent::PointerMoved { position });
        if clicca {
            p.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            p.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        }
    }

    /// I-1: col mouse «Schermo» si apre al passaggio e il clic (il gesto naturale) NON lo richiude.
    #[test]
    fn col_mouse_il_clic_su_schermo_non_chiude_il_sottomenu() {
        let (p, _, _) = pannello_con_menu(false, &due_schermi_di_prova());
        apri_menu(&p);
        let schermo = riga_menu(&p, "Schermo").expect("il sottomenu");
        mouse_su(&p, &schermo, false);
        assert!(riga_menu(&p, "Schermo principale").is_some(), "il passaggio lo apre");
        mouse_su(&p, &schermo, true);
        assert!(riga_menu(&p, "Schermo principale").is_some(), "il clic non lo richiude");
        // E si sceglie lo schermo col mouse.
        let (p, scelte, _) = pannello_con_menu(false, &due_schermi_di_prova());
        apri_menu(&p);
        let schermo = riga_menu(&p, "Schermo").expect("il sottomenu");
        mouse_su(&p, &schermo, true);
        let primo = riga_menu(&p, "Schermo principale").expect("primo schermo");
        mouse_su(&p, &primo, true);
        assert_eq!(*scelte.borrow(), ["schermo:0"]);
    }

    /// m-6: le voci sotto «Schermo» accanto al sottomenu non lo chiudono (il mouse che scende in
    /// diagonale le attraversa); una voce sopra, o oltre il sottomenu, sì.
    #[test]
    fn il_sottomenu_resta_aperto_mentre_il_mouse_scende_verso_di_lui() {
        let tre: Vec<(String, bool)> = (0..3).map(|i| (format!("Monitor {i}"), i == 0)).collect();
        let (p, _, _) = pannello_con_menu(false, &tre);
        apri_menu(&p);
        mouse_su(&p, &riga_menu(&p, "Schermo").expect("Schermo"), false);
        assert!(riga_menu(&p, "Monitor 0").is_some());
        mouse_su(&p, &riga_menu(&p, "Ritira l'isola").expect("Ritira"), false);
        assert!(riga_menu(&p, "Monitor 0").is_some(), "accanto al sottomenu: resta");
        mouse_su(&p, &riga_menu(&p, "Informazioni").expect("Informazioni"), false);
        assert!(riga_menu(&p, "Monitor 0").is_none(), "una voce sopra lo chiude");
    }

    /// m-2: aperto col mouse, il primo tasto porta il fuoco vero sulla voce (non su «⋯»).
    #[test]
    fn dopo_il_clic_su_altre_opzioni_la_freccia_porta_il_fuoco_sulla_voce() {
        use slint::platform::Key;
        let (p, _, _) = pannello_con_menu(false, &[]);
        let piu = elemento(&p, "Altre opzioni");
        mouse_su(&p, &piu, true);
        assert!(riga_menu(&p, "Impostazioni").is_some());
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Impostazioni");
    }

    /// m-3: il menu è un gruppo con nome e «⋯» dice se è aperto.
    #[test]
    fn il_menu_ha_un_nome_e_altre_opzioni_dice_se_e_aperto() {
        let (p, _, _) = pannello_con_menu(false, &[]);
        assert_eq!(elemento(&p, "Altre opzioni").accessible_expanded(), Some(false));
        apri_menu(&p);
        assert_eq!(elemento(&p, "Altre opzioni").accessible_expanded(), Some(true));
        assert_eq!(elemento(&p, "Menu Altre opzioni").accessible_role(), Some(AccessibleRole::Groupbox));
    }

    /// m-4: la lettera salta alla voce che comincia così (anche nel sottomenu).
    #[test]
    fn la_lettera_salta_alla_voce_nel_menu() {
        use slint::platform::Key;
        let (p, _, _) = pannello_con_menu(false, &due_schermi_di_prova());
        apri_menu(&p);
        tasto(&p, "r");
        assert_eq!(etichetta_col_fuoco(&p), "Ritira l'isola");
        tasto(&p, "E");
        assert_eq!(etichetta_col_fuoco(&p), "Esci");
        tasto(&p, "i");
        assert_eq!(etichetta_col_fuoco(&p), "Impostazioni");
        tasto(&p, "i");
        assert_eq!(etichetta_col_fuoco(&p), "Informazioni");
        tasto(&p, "s");
        tasto(&p, Key::RightArrow);
        tasto(&p, "schermo 2");
        assert_eq!(etichetta_col_fuoco(&p), "Schermo 2 · 2560×1440", "il nome intero non è una lettera");
        tasto(&p, "s");
        assert_eq!(etichetta_col_fuoco(&p), "Schermo principale", "nel sottomenu dopo l'ultima si riparte");
    }

    /// m-7: con molti monitor il sottomenu sta dentro il pannello e scorre col fuoco.
    #[test]
    fn con_molti_monitor_il_sottomenu_scorre_dentro_il_pannello() {
        use slint::platform::Key;
        let molti: Vec<(String, bool)> = (0..12).map(|i| (format!("Monitor {i}"), i == 0)).collect();
        let (p, _, _) = pannello_con_menu(false, &molti);
        apri_menu(&p);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::RightArrow);
        let dentro = |t: &str| {
            let r = riga_menu(&p, t).unwrap_or_else(|| panic!("manca «{t}»"));
            let (a, l) = (r.absolute_position(), r.size());
            a.y >= 0.0 && a.y + l.height <= p.get_altezza_pannello()
        };
        assert!(dentro("Monitor 0"), "la prima si vede all'apertura");
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Monitor 11");
        assert!(dentro("Monitor 11"), "l'ultima si vede quando ha il fuoco");
    }

    /// Il menu sta dentro l'isola (800 × 340, nessuna finestra nuova), sotto «⋯» e a filo del
    /// suo bordo destro, anche col sottomenu aperto.
    #[test]
    fn il_menu_sta_dentro_il_pannello_sotto_il_pulsante() {
        let (p, _, _) = pannello_con_menu(false, &due_schermi_di_prova());
        apri_menu(&p);
        riga_menu(&p, "Schermo").expect("il sottomenu").invoke_accessible_default_action();
        let piu = elemento(&p, "Altre opzioni");
        let (pp, pl) = (piu.absolute_position(), piu.size());
        let esci = riga_menu(&p, "Esci").expect("Esci");
        let (ep, el) = (esci.absolute_position(), esci.size());
        assert!(ep.y > pp.y + pl.height, "sotto il pulsante");
        assert!(ep.x + el.width <= pp.x + pl.width + 0.5, "a filo del bordo destro: {ep:?} {el:?}");
        for testo in ["Impostazioni", "Esci", "Schermo principale", "Schermo 2 · 2560×1440"] {
            let r = riga_menu(&p, testo).expect("riga");
            let (a, l) = (r.absolute_position(), r.size());
            assert!(a.x >= 10.0 && a.y >= 0.0 && a.x + l.width <= 810.0 && a.y + l.height <= 340.0, "{testo} dentro l'isola: {a:?} {l:?}");
        }
        let sotto = riga_menu(&p, "Schermo 2 · 2560×1440").expect("riga");
        assert!(sotto.absolute_position().x + sotto.size().width <= esci.absolute_position().x, "il sottomenu sta a sinistra del menu");
    }

    // ─── Ridisegno F1, Task 10: le superfici di oggi sulla base nera ───

    /// Le viste di oggi stanno nel corpo della cornice e lo usano tutto: 752 × 224 a (34, 44)
    /// (prima stavano sopra la vecchia riga dei puntini, alte 202). Nessun elemento accessibile
    /// esce dal corpo.
    #[test]
    fn pagine_dentro_il_corpo() {
        let (casa, _) = pannello_casa();
        // Agenti (ridisegno F2, Task 6): l'impianto Elenco + dettaglio, con sintesi piena.
        let (agenti, _) = pannello_agenti(pagina_piena(), tre_righe_agenti());
        agenti.set_elenco_sintesi(sintesi_agenti(true));
        // PC (ridisegno F3, Task 7): l'impianto Misure, col caso più pieno.
        let (pc, _) = pannello_pc(&stat_pieno(), &righe_piene());
        // Collegamenti (ridisegno F3, Task 5): lo stesso impianto Comandi della Casa, senza filtri.
        let (collegamenti, _) = pannello_collegamenti(&sei_collegamenti());
        for (p, tipo) in [(&casa, "ImpiantoComandi"), (&agenti, "ImpiantoElencoDettaglio"), (&pc, "ImpiantoMisure"), (&collegamenti, "ImpiantoComandi")] {
            // Lo scorrimento del cambio di vista finito.
            fine_scorrimento();
            fine_scorrimento();
            let vista = ElementHandle::find_by_element_type_name(p, tipo).next().unwrap_or_else(|| panic!("{tipo} assente"));
            let (pos, lato) = (vista.absolute_position(), vista.size());
            assert_eq!((pos.x, pos.y, lato.width, lato.height), (34.0, 44.0, 752.0, 224.0), "{tipo}: il corpo intero");
            for e in vista.query_descendants().find_all() {
                let (a, l) = (e.absolute_position(), e.size());
                if e.accessible_role().is_none_or(|r| r == AccessibleRole::None) || l.width <= 0.0 || l.height <= 0.0 {
                    continue;
                }
                assert!(
                    a.x >= 34.0 - 0.5 && a.y >= 44.0 - 0.5 && a.x + l.width <= 34.0 + 752.0 + 0.5 && a.y + l.height <= 44.0 + 224.0 + 0.5,
                    "{tipo}: «{}» esce dal corpo: {a:?} {l:?}",
                    e.accessible_label().unwrap_or_default()
                );
            }
        }
        // Le testate delle pagine Agenti, Casa e PC, sorelle dell'impianto: anche loro nel corpo.
        for p in [&agenti, &casa, &pc] {
            let testata = ElementHandle::find_by_element_type_name(p, "TestataPagina").next().expect("testata");
            for e in testata.query_descendants().find_all() {
                let (a, l) = (e.absolute_position(), e.size());
                if e.accessible_role().is_none_or(|r| r == AccessibleRole::None) || l.width <= 0.0 || l.height <= 0.0 {
                    continue;
                }
                assert!(a.x >= 34.0 - 0.5 && a.y >= 44.0 - 0.5 && a.x + l.width <= 34.0 + 752.0 + 0.5 && a.y + l.height <= 44.0 + 40.0 + 0.5, "testata: «{}» {a:?} {l:?}", e.accessible_label().unwrap_or_default());
            }
        }
    }

    /// L'anello del fuoco è quello di Windows: 2 px bianchi e, fuori, 1 px nero (si vede sul nero
    /// e sul bianco del primario).
    #[test]
    fn anello_bianco_e_nero_come_windows() {
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        elemento(&f, "Aggiungi una casa").invoke_accessible_default_action();
        let anello = ElementHandle::find_by_element_type_name(&f, "Anello").next().expect("anello sul campo col fuoco");
        let base = anello.size().width;
        let mut larghezze: Vec<f32> = anello.query_descendants().find_all().iter().map(|e| e.size().width - base).collect();
        larghezze.sort_by(f32::total_cmp);
        // Distanza 2 di serie: il bianco largo 2 + 2 + 2 per lato, il nero 1 px ancora più fuori.
        assert_eq!(larghezze, [8.0, 10.0], "un filo bianco e uno nero fuori");
    }

    /// I pulsanti visibili di una finestra: nessuno esce dalla finestra né ha il testo accorciato.
    /// Il testo di un `Pulsante` è largo al più quanto lui meno 12: se lo tocca, è tagliato.
    pub(super) fn pulsanti_tagliati(f: &FinestraImpostazioni, larghezza: f32) -> Vec<String> {
        use i_slint_backend_testing::ElementRoot;
        let mut tagliati = Vec::new();
        for e in f.root_element().query_descendants().find_all() {
            if e.accessible_role() != Some(AccessibleRole::Button) {
                continue;
            }
            let (a, l) = (e.absolute_position(), e.size());
            if l.width <= 0.0 || l.height <= 0.0 {
                continue;
            }
            let nome = e.accessible_label().unwrap_or_default();
            if a.x < -0.5 || a.x + l.width > larghezza + 0.5 {
                tagliati.push(format!("«{nome}» fuori dalla finestra: {a:?} {l:?}"));
            }
            if matches!(e.type_name().as_deref(), Some("Pulsante" | "Bottone")) {
                for t in e.query_descendants().find_all() {
                    if t.type_name().as_deref() == Some("Text") && t.size().width > l.width - 12.0 - 0.5 {
                        tagliati.push(format!("«{nome}» col testo accorciato: {} su {}", t.size().width, l.width));
                    }
                }
            }
        }
        tagliati
    }

    /// Task 10: a finestra minima (600 px) coi caratteri nuovi nessun pulsante tagliato, in ogni
    /// sezione, coi testi più lunghi che le sezioni mostrano.
    #[test]
    fn impostazioni_a_finestra_minima() {
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().set_size(slint::LogicalSize::new(600.0, 420.0));
        f.set_ambienti(ModelRc::new(VecModel::from(vec![crate::AmbienteUi {
            id: "a".into(),
            nome: "Una casa dal nome davvero molto lungo".into(),
            url: "https://casa.esempio.lan:8123".into(),
            stato: "Non raggiungibile".into(),
            attivo: true,
            collegato: true,
            ..Default::default()
        }])));
        f.set_collegamenti(quattro_collegamenti());
        f.set_claude_collegato(true);
        f.set_claude_da_aggiornare(true);
        f.set_claude_stato("Da aggiornare".into());
        f.set_api_presente(true);
        let mut tagliati = Vec::new();
        for sezione in 0..=crate::finestra_impostazioni::SEZIONE_INFORMAZIONI {
            f.set_sezione(sezione);
            tagliati.extend(pulsanti_tagliati(&f, 600.0).into_iter().map(|t| format!("sezione {sezione}: {t}")));
        }
        assert!(tagliati.is_empty(), "{}", tagliati.join("\n"));
    }

    /// Giro grafico, Task 2: «Aggiorna il collegamento» a peso 700 sta nel suo pulsante, a 100 % e a
    /// 175 %, a finestra minima: il testo non tocca il bordo (accorciato) né esce dalla finestra, e
    /// il pulsante, senza altezza propria, è alto 32.
    #[test]
    fn testi_lunghi_non_sforano_a_700() {
        for scala in [1.0_f32, 1.75] {
            piattaforma_di_prova();
            let f = FinestraImpostazioni::new().expect("impostazioni");
            f.show().expect("impostazioni mostrate nel backend di prova");
            f.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scala });
            f.window().set_size(slint::LogicalSize::new(600.0, 420.0));
            assert_eq!(f.window().scale_factor(), scala, "la scala della finestra di prova");
            f.global::<crate::Tema>().set_scala(scala);
            f.set_claude_collegato(true);
            f.set_claude_da_aggiornare(true);
            f.set_claude_stato("Da aggiornare".into());
            f.set_api_presente(true);
            f.set_sezione(crate::finestra_impostazioni::SEZIONE_CLAUDE);
            let tagliati = pulsanti_tagliati(&f, 600.0);
            assert!(tagliati.is_empty(), "scala {scala}: {}", tagliati.join("\n"));
            let aggiorna = elemento(&f, "Aggiorna il collegamento");
            assert_eq!(aggiorna.size().height, 32.0, "scala {scala}: il pulsante senza altezza propria è alto 32");
            let testo = aggiorna
                .query_descendants()
                .find_all()
                .into_iter()
                .find(|t| t.type_name().as_deref() == Some("Text"))
                .expect("il testo del pulsante");
            assert!(testo.size().width <= aggiorna.size().width - 12.0 - 0.5, "scala {scala}: il testo sfora: {} su {}", testo.size().width, aggiorna.size().width);
            assert!(testo.size().width > 100.0, "scala {scala}: il testo c'è intero: {}", testo.size().width);
        }
    }

    /// Giro grafico, Task 2: l'anello `dentro` sta esattamente sul bordo dell'elemento a ogni scala
    /// (la distanza è −spessore, `sul-pixel(2px)`: a 175 % non −2). Il filtro col fuoco della Casa.
    #[test]
    fn anello_dentro_sul_bordo_a_175() {
        use slint::platform::{Key, WindowEvent};
        for scala in [1.0_f32, 1.75] {
            let (p, _) = pannello_casa();
            p.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scala });
            p.window().set_size(slint::PhysicalSize::new((820.0 * scala).round() as u32, (340.0 * scala).round() as u32));
            p.global::<crate::Tema>().set_scala(scala);
            fine_arrivo();
            // Il fuoco dalle card ai filtri.
            tasto(&p, Key::LeftArrow);
            let filtro = elemento(&p, &etichetta_col_fuoco(&p));
            assert_eq!(filtro.accessible_role(), Some(AccessibleRole::Tab), "scala {scala}: il fuoco è su un filtro");
            let (fp, fl) = (filtro.absolute_position(), filtro.size());
            let interno = ElementHandle::find_by_element_id(&p, "Anello::interno")
                .find(|a| (a.absolute_position().x - fp.x).abs() < 0.01 && (a.absolute_position().y - fp.y).abs() < 0.01)
                .unwrap_or_else(|| panic!("scala {scala}: nessun anello sul filtro"));
            assert!((interno.size().width - fl.width).abs() < 0.01, "scala {scala}: anello largo {} su un filtro largo {}", interno.size().width, fl.width);
            assert!((interno.size().height - fl.height).abs() < 0.01, "scala {scala}: anello alto {} su un filtro alto {}", interno.size().height, fl.height);
        }
    }

    /// Giro di correzione del Task 2 (I1): il fuoco della ricerca sta sempre nel campo, quindi il
    /// campo non porta l'anello (FE13: solo da tastiera); il campo di un modulo, col fuoco, sì.
    #[test]
    fn campo_della_ricerca_senza_anello_quello_dei_moduli_con() {
        use slint::platform::Key;
        let (p, _, _, _) = pannello_ricerca();
        p.set_risultati(risultati_di(3));
        scrivi_con(&p, &[Key::Control], "k");
        lascia_girare(&p);
        assert_eq!(etichetta_col_fuoco(&p), "Cerca", "il fuoco è nel campo");
        assert!(ElementHandle::find_by_element_id(&p, "Anello::interno").next().is_none(), "ricerca: anello acceso sul campo");
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        elemento(&f, "Aggiungi una casa").invoke_accessible_default_action();
        assert!(ElementHandle::find_by_element_id(&f, "Anello::interno").next().is_some(), "Impostazioni: nessun anello sul campo col fuoco");
    }

    // ─── Ridisegno F5, Task 2: il velo della ricerca e i tasti ───

    type Chiamate = std::rc::Rc<std::cell::RefCell<Vec<String>>>;

    /// Un tasto di testo (`testo`) con i modificatori premuti prima e rilasciati dopo.
    fn scrivi_con(p: &Pannello, modificatori: &[slint::platform::Key], testo: &str) {
        use slint::platform::WindowEvent;
        for m in modificatori {
            p.window().dispatch_event(WindowEvent::KeyPressed { text: (*m).into() });
        }
        tasto(p, testo);
        for m in modificatori.iter().rev() {
            p.window().dispatch_event(WindowEvent::KeyReleased { text: (*m).into() });
        }
    }

    /// Un risultato di prova: genere 1 (oggetto), 3 per HIRIS.
    fn risultato(id: &str, titolo: &str, genere: i32) -> crate::RisultatoUi {
        crate::RisultatoUi {
            id: id.into(),
            genere,
            icona: Default::default(),
            titolo: titolo.into(),
            sotto: "Casa, Studio".into(),
            valore: Default::default(),
            tono: Default::default(),
            narratore: format!("{titolo}, Casa, Studio").into(),
        }
    }

    /// `n` oggetti «Luce 1…» più, in fondo, la riga di HIRIS.
    fn risultati_di(n: usize) -> ModelRc<crate::RisultatoUi> {
        let mut v: Vec<crate::RisultatoUi> = (1..=n).map(|i| risultato(&format!("luce{i}"), &format!("Luce {i}"), 1)).collect();
        v.push(risultato("hiris", "Chiedi a HIRIS: «luci»", 3));
        ModelRc::new(VecModel::from(v))
    }

    /// Un pannello pronto per la ricerca, coi callback che registrano: le richieste di ricerca, le
    /// righe aperte («id» o «id+ctrl») e quante volte il velo è stato chiuso.
    fn pannello_ricerca() -> (Pannello, Chiamate, Chiamate, std::rc::Rc<std::cell::Cell<u32>>) {
        piattaforma_di_prova();
        let p = pannello();
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        let cerche: Chiamate = Default::default();
        let c = cerche.clone();
        p.on_cerca(move |t| c.borrow_mut().push(t.to_string()));
        let aperte: Chiamate = Default::default();
        let a = aperte.clone();
        p.on_apri_risultato(move |id, ctrl| a.borrow_mut().push(if ctrl { format!("{id}+ctrl") } else { id.to_string() }));
        let chiusure = std::rc::Rc::new(std::cell::Cell::new(0));
        let k = chiusure.clone();
        p.on_ricerca_chiusa(move || k.set(k.get() + 1));
        (p, cerche, aperte, chiusure)
    }

    /// Il fuoco vero è nel campo della ricerca.
    fn fuoco_nel_campo(p: &Pannello) -> bool {
        etichetta_col_fuoco(p) == "Cerca"
    }

    #[test]
    fn ctrl_k_apre_la_ricerca() {
        use slint::platform::Key;
        let (p, cerche, _, _) = pannello_ricerca();
        assert!(!p.get_ricerca_aperta());
        scrivi_con(&p, &[Key::Control], "k");
        assert!(p.get_ricerca_aperta());
        assert!(fuoco_nel_campo(&p), "fuoco: {}", etichetta_col_fuoco(&p));
        assert_eq!(*cerche.borrow(), [""], "Rust è avvisato dell'apertura, col testo vuoto");
        assert_eq!(p.get_testo_ricerca(), "");
    }

    #[test]
    fn ctrl_maiusc_k_apre_la_ricerca() {
        use slint::platform::Key;
        let (p, _, _, _) = pannello_ricerca();
        scrivi_con(&p, &[Key::Control, Key::Shift], "K");
        assert!(p.get_ricerca_aperta());
        assert!(fuoco_nel_campo(&p));
    }

    #[test]
    fn ctrl_k_con_bloc_maiusc() {
        // Review Focus 1: col Bloc Maiusc il testo del tasto è «K» (senza Maiusc).
        use slint::platform::Key;
        let (p, _, _, _) = pannello_ricerca();
        scrivi_con(&p, &[Key::Control], "K");
        assert!(p.get_ricerca_aperta());
        assert!(fuoco_nel_campo(&p));
        assert_eq!(p.get_testo_ricerca(), "", "la «K» non finisce nel campo");
    }

    #[test]
    fn altgr_non_apre_la_ricerca() {
        // Review Focus 1: su Windows AltGr arriva come Ctrl+Alt e Slint lo toglie dai
        // modificatori, se nasce un carattere: «[» (AltGr+è) sembra una lettera semplice. Lo salva
        // solo la lettura vera di Alt.
        use slint::platform::Key;
        let (p, cerche, _, _) = pannello_ricerca();
        p.on_alt_premuto(|| true);
        scrivi_con(&p, &[Key::Control, Key::Alt], "k");
        assert!(!p.get_ricerca_aperta(), "Ctrl+Alt+K");
        scrivi_con(&p, &[Key::AltGr], "[");
        assert!(!p.get_ricerca_aperta(), "AltGr+è");
        scrivi_con(&p, &[Key::AltGr], "€");
        assert!(!p.get_ricerca_aperta(), "AltGr+E");
        scrivi_con(&p, &[], "l");
        assert!(!p.get_ricerca_aperta(), "una lettera con Alt tenuto giù");
        assert_eq!(p.get_testo_ricerca(), "");
        assert!(cerche.borrow().is_empty(), "nessuna ricerca partita: {:?}", cerche.borrow());
        // Senza Alt la stessa lettera apre: la lettura è l'unica differenza.
        p.on_alt_premuto(|| false);
        scrivi_con(&p, &[], "l");
        assert!(p.get_ricerca_aperta());
    }

    #[test]
    fn comincia_a_scrivere() {
        use slint::platform::Key;
        let (p, cerche, _, _) = pannello_ricerca();
        // Spazio: non è un carattere da scrivere (resta «attiva»).
        tasto(&p, Key::Space);
        assert!(!p.get_ricerca_aperta(), "Spazio");
        // Una lettera con Ctrl (che non è K) o con Alt non apre.
        scrivi_con(&p, &[Key::Control], "l");
        scrivi_con(&p, &[Key::Alt], "l");
        assert!(!p.get_ricerca_aperta(), "con un modificatore");
        // Tasti che non sono caratteri.
        for k in [Key::Tab, Key::LeftArrow, Key::Home, Key::F1] {
            tasto(&p, k);
        }
        assert!(!p.get_ricerca_aperta(), "tasti speciali");
        assert!(cerche.borrow().is_empty());
        // Una lettera col fuoco sulla Panoramica: il velo si apre con «l» già scritta.
        tasto(&p, "l");
        assert!(p.get_ricerca_aperta());
        assert_eq!(p.get_testo_ricerca(), "l");
        assert_eq!(*cerche.borrow(), ["l"], "cerca(\"l\") una volta sola");
        assert!(fuoco_nel_campo(&p));
        // La lettera dopo si scrive in fondo, nel campo (non apre di nuovo e non sostituisce).
        tasto(&p, "u");
        assert_eq!(p.get_testo_ricerca(), "lu");
        assert_eq!(*cerche.borrow(), ["l", "lu"]);
        // Maiuscola con Maiusc: anche lei comincia a scrivere.
        tasto(&p, Key::Escape);
        scrivi_con(&p, &[Key::Shift], "L");
        assert_eq!(p.get_testo_ricerca(), "L");
    }

    #[test]
    fn comincia_a_scrivere_dalla_coda_e_dalle_schede() {
        // Anche col fuoco su una riga della Coda o su una scheda della barra.
        use slint::platform::Key;
        let (p, _) = pannello_in_coda(ModelRc::new(VecModel::from(vec![voce_coda(
            "r",
            "Casa non raggiungibile",
            LivelloUi::Attenzione,
            "Guarda presto · Casa",
            false,
        )])));
        tasto(&p, Key::DownArrow);
        tasto(&p, "c");
        assert_eq!(p.get_testo_ricerca(), "c");
        assert!(p.get_ricerca_aperta());
    }

    #[test]
    fn lettera_col_menu_aperto_non_cerca() {
        // Review Focus 2: a menu aperto una lettera cerca la voce che comincia così, non apre la
        // ricerca; Esc chiude prima il menu, il velo resta chiuso.
        use slint::platform::Key;
        let (p, _, _) = pannello_con_menu(false, &[]);
        apri_menu(&p);
        tasto(&p, "n");
        assert!(!p.get_ricerca_aperta(), "lettera");
        scrivi_con(&p, &[Key::Control], "k");
        assert!(!p.get_ricerca_aperta(), "nemmeno Ctrl+K: i tasti sono del menu");
        assert!(riga_menu(&p, "Impostazioni").is_some(), "il menu è ancora aperto");
        tasto(&p, Key::Escape);
        assert!(riga_menu(&p, "Impostazioni").is_none(), "Esc ha chiuso il menu");
        assert!(!p.get_ricerca_aperta());
    }

    #[test]
    fn lettera_col_permesso_aperto_non_cerca() {
        // Review Focus 2: col permesso aperto per intero una lettera non apre la ricerca. Dal giro
        // di correzione 1 nemmeno Ctrl+K (C1): vedi `ricerca_mai_sopra_un_consenti`.
        use slint::platform::Key;
        let voci = std::rc::Rc::new(VecModel::from(vec![permesso_con_dati("claude.permesso.1", "npm test -- checkout")]));
        let (p, azioni) = pannello_in_coda(ModelRc::from(voci));
        tasto(&p, Key::Return);
        lascia_girare(&p);
        assert!(permesso_aperto(&p), "il permesso è aperto");
        tasto(&p, "n");
        assert!(!p.get_ricerca_aperta(), "una lettera non cerca");
        scrivi_con(&p, &[Key::Shift], "N");
        assert!(!p.get_ricerca_aperta(), "una maiuscola nemmeno");
        scrivi_con(&p, &[Key::Control], "k");
        assert!(!p.get_ricerca_aperta(), "Ctrl+K nemmeno");
        assert!(permesso_aperto(&p), "il permesso è ancora aperto");
        assert!(azioni.borrow().is_empty(), "nessuna decisione: {:?}", azioni.borrow());
    }

    /// Giro di correzione 1, C1 (regole M3): la ricerca non si apre mai quando sullo schermo c'è un
    /// «Consenti» possibile, in nessun modo (Ctrl+K, scrivendo, pulsante «Ctrl K» col clic o da
    /// Narrator, Invio sul pulsante). Altrimenti chiuderla riconsegnerebbe «Consenti» senza riarmo,
    /// senza fuoco su «Nega» e con un clic ereditato.
    fn ricerca_non_si_apre(p: &Pannello, dove: &str) {
        use slint::platform::Key;
        scrivi_con(p, &[Key::Control], "k");
        assert!(!p.get_ricerca_aperta(), "{dove}: Ctrl+K");
        scrivi_con(p, &[Key::Control, Key::Shift], "K");
        assert!(!p.get_ricerca_aperta(), "{dove}: Ctrl+Maiusc+K");
        tasto(p, "l");
        assert!(!p.get_ricerca_aperta(), "{dove}: scrivendo");
        // Il pulsante lo dice a Narrator: non è più «Cerca, Ctrl K».
        assert!(ElementHandle::find_by_accessible_label(p, "Cerca, Ctrl K").next().is_none(), "{dove}: nome del pulsante");
        elemento(p, "Cerca, non disponibile mentre un permesso aspetta").invoke_accessible_default_action();
        assert!(!p.get_ricerca_aperta(), "{dove}: pulsante");
        p.invoke_apri_ricerca("x".into(), true);
        assert!(!p.get_ricerca_aperta(), "{dove}: da Rust");
        assert_eq!(p.get_testo_ricerca(), "", "{dove}: nessun testo");
    }

    #[test]
    fn ricerca_mai_sopra_un_consenti() {
        use slint::platform::Key;
        // Il permesso aperto nella Coda: le due sequenze del revisore, Ctrl+K, Esc, Ctrl+Invio non
        // concede, e il doppio clic sul punto di «Consenti» non fa niente più di prima.
        let (p, azioni) = coda_sul_consenso();
        ricerca_non_si_apre(&p, "Coda");
        tasto(&p, Key::Escape);
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(azioni.borrow().is_empty(), "Ctrl+K, Esc, Ctrl+Invio ha concesso: {:?}", azioni.borrow());
        // Il doppio clic: con e senza Ctrl+K prima, stesso esito (il velo non c'entra).
        let doppio_clic = |con_ctrl_k: bool| {
            use slint::platform::{PointerEventButton, WindowEvent};
            let (p, azioni) = coda_sul_consenso();
            // Passata l'inerzia: così un velo che si aprisse davvero farebbe concedere.
            avanza(700);
            slint::platform::update_timers_and_animations();
            let consenti = elemento(&p, "Consenti");
            let (a, d) = (consenti.absolute_position(), consenti.size());
            let position = slint::LogicalPosition::new(a.x + d.width / 2.0, a.y + d.height / 2.0);
            p.window().dispatch_event(WindowEvent::PointerMoved { position });
            if con_ctrl_k {
                scrivi_con(&p, &[Key::Control], "k");
                assert!(!p.get_ricerca_aperta(), "Ctrl+K sopra «Consenti»");
            }
            for _ in 0..2 {
                p.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
                p.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
            }
            let esito = azioni.borrow().clone();
            esito
        };
        assert_eq!(doppio_clic(true), doppio_clic(false), "il velo non cambia l'esito del doppio clic");
        // La voce che ti aspetta nella Panoramica, quando è un permesso.
        let (p, _) = voce_sul_consenso();
        ricerca_non_si_apre(&p, "Panoramica");
        // Il dettaglio di un permesso in Agenti.
        let (p, _, _) = agenti_sul_consenso();
        ricerca_non_si_apre(&p, "Agenti, fuoco su «Consenti»");
        // Giro 2: il permesso si vede anche col fuoco sulla riga (pagina appena aperta).
        let (p, eventi, _) = agenti_permesso_corto();
        assert_ne!(etichetta_col_fuoco(&p), "Consenti", "il fuoco è sulla riga");
        elemento(&p, "Consenti");
        ricerca_non_si_apre(&p, "Agenti, fuoco sulla riga");
        assert!(eventi.borrow().is_empty());
    }

    #[test]
    fn un_permesso_che_compare_chiude_il_velo() {
        // Il velo è aperto e arriva un permesso nella Panoramica: il velo si chiude subito.
        let (p, _, _, chiusure) = pannello_ricerca();
        tasto(&p, "l");
        assert!(p.get_ricerca_aperta());
        p.set_attese(ModelRc::new(VecModel::from(vec![voce_coda("p", "Permesso", LivelloUi::Bloccante, "Ti aspetta · prova", true)])));
        lascia_girare(&p);
        assert!(!p.get_ricerca_aperta());
        assert_eq!(chiusure.get(), 1);
    }

    #[test]
    fn permesso_sulla_riga_scelta_di_agenti_chiude_il_velo() {
        // Giro 2: velo aperto su una riga senza permesso; Rust dà a quella riga un permesso (col
        // fuoco sulla riga, non nel dettaglio): il velo si chiude, la guardia si riarma e nessun
        // gesto concede.
        use slint::platform::Key;
        let (p, eventi, riarmi) = agenti_col_permesso(
            vec![riga_agenti("pppp", "my-shop", crate::TonoModuloUi::Attivo), riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo)],
            vec![],
        );
        tasto(&p, "l");
        assert!(p.get_ricerca_aperta());
        let prima = riarmi.get();
        p.set_attese(ModelRc::new(VecModel::from(vec![permesso_con_dati(VOCE_P, "npm test -- checkout --watch=false")])));
        p.set_elenco_righe(ModelRc::new(VecModel::from(vec![
            riga_col_permesso("pppp", "my-shop", VOCE_P, 0),
            riga_agenti("aaaa", "uno", crate::TonoModuloUi::Attivo),
        ])));
        lascia_girare(&p);
        assert!(!p.get_ricerca_aperta(), "il velo si è chiuso");
        assert!(riarmi.get() > prima, "la guardia si è riarmata: {} -> {}", prima, riarmi.get());
        assert_ne!(etichetta_col_fuoco(&p), "Consenti");
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(eventi.borrow().is_empty(), "nessun gesto concede: {:?}", eventi.borrow());
    }

    #[test]
    fn il_menu_chiude_il_velo() {
        // I1: aprendo «⋯» col velo aperto, il velo si chiude e un solo livello prende i tasti.
        use slint::platform::Key;
        let (p, _, chiusure) = pannello_con_menu(false, &[]);
        tasto(&p, "l");
        assert!(p.get_ricerca_aperta());
        apri_menu(&p);
        assert!(!p.get_ricerca_aperta(), "il velo si è chiuso");
        assert_eq!(chiusure.get(), 0, "(il contatore del menu è un altro)");
        assert!(riga_menu(&p, "Impostazioni").is_some(), "il menu è aperto");
        tasto(&p, Key::Escape);
        assert!(riga_menu(&p, "Impostazioni").is_none(), "Esc chiude il menu");
        assert!(!p.get_ricerca_aperta());
    }

    #[test]
    fn frecce_scelgono_invio_apre_la_scelta() {
        use slint::platform::Key;
        let (p, _, aperte, chiusure) = pannello_ricerca();
        p.set_risultati(ModelRc::new(VecModel::from(vec![
            risultato("a", "Alfa", 0),
            risultato("b", "Beta", 1),
            risultato("c", "Gamma", 1),
        ])));
        scrivi_con(&p, &[slint::platform::Key::Control], "k");
        assert_eq!(p.get_risultato_scelto(), 0);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        assert_eq!(p.get_risultato_scelto(), 2);
        tasto(&p, Key::DownArrow);
        assert_eq!(p.get_risultato_scelto(), 2, "ai bordi si resta");
        tasto(&p, Key::Return);
        assert_eq!(*aperte.borrow(), ["c"], "Invio apre il terzo");
        assert!(!p.get_ricerca_aperta(), "Invio chiude il velo");
        assert_eq!(chiusure.get(), 1);
        assert_eq!(etichetta_col_fuoco(&p), "Pannello di ItsyHome");
    }

    #[test]
    fn invio_senza_risultati_non_fa_niente() {
        use slint::platform::Key;
        let (p, _, aperte, chiusure) = pannello_ricerca();
        scrivi_con(&p, &[Key::Control], "k");
        tasto(&p, Key::Return);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::Return);
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert!(aperte.borrow().is_empty());
        assert!(p.get_ricerca_aperta(), "il velo resta aperto");
        assert_eq!(chiusure.get(), 0);
    }

    #[test]
    fn invio_con_altri_modificatori_non_apre() {
        use slint::platform::Key;
        let (p, _, aperte, _) = pannello_ricerca();
        p.set_risultati(risultati_di(2));
        scrivi_con(&p, &[Key::Control], "k");
        for m in [Key::Shift, Key::Alt, Key::Meta] {
            con_modificatori(&p, &[m], Key::Return);
        }
        assert!(aperte.borrow().is_empty(), "{:?}", aperte.borrow());
        assert!(p.get_ricerca_aperta());
    }

    #[test]
    fn la_scelta_fuori_dal_modello_non_apre_un_altra_riga() {
        // Review Focus 3 (lato Slint): se il modello si accorcia sotto la scelta, Invio apre la
        // riga evidenziata (l'ultima rimasta), mai una oltre il modello.
        use slint::platform::Key;
        let (p, _, aperte, _) = pannello_ricerca();
        p.set_risultati(risultati_di(5));
        scrivi_con(&p, &[Key::Control], "k");
        for _ in 0..4 {
            tasto(&p, Key::DownArrow);
        }
        assert_eq!(p.get_risultato_scelto(), 4);
        p.set_risultati(ModelRc::new(VecModel::from(vec![risultato("x", "Unica", 1)])));
        tasto(&p, Key::Return);
        assert_eq!(*aperte.borrow(), ["x"]);
    }

    #[test]
    fn ctrl_invio_solo_hiris() {
        use slint::platform::Key;
        let (p, _, aperte, chiusure) = pannello_ricerca();
        p.set_risultati(risultati_di(3));
        scrivi_con(&p, &[Key::Control], "k");
        // La scelta su un oggetto: Ctrl+Invio apre comunque la riga di HIRIS, con ctrl.
        assert_eq!(p.get_risultato_scelto(), 0);
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(*aperte.borrow(), ["hiris+ctrl"]);
        assert_eq!(chiusure.get(), 1);
        // La riga di HIRIS si sceglie anche con le frecce e Invio (senza ctrl).
        scrivi_con(&p, &[Key::Control], "k");
        for _ in 0..3 {
            tasto(&p, Key::DownArrow);
        }
        assert_eq!(p.get_risultato_scelto(), 3);
        tasto(&p, Key::Return);
        assert_eq!(*aperte.borrow(), ["hiris+ctrl", "hiris"]);
        // Senza la riga di HIRIS (modello d'altro genere) Ctrl+Invio non apre niente.
        scrivi_con(&p, &[Key::Control], "k");
        p.set_risultati(ModelRc::new(VecModel::from(vec![risultato("a", "Alfa", 1)])));
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(aperte.borrow().len(), 2);
        assert!(p.get_ricerca_aperta());
    }

    #[test]
    fn esc_chiude_e_riporta_il_fuoco() {
        use slint::platform::Key;
        let (p, _, _, chiusure) = pannello_ricerca();
        p.set_schede(schede());
        // Aperto da tastiera col pulsante «Ctrl K» (Tab fin lì, poi Invio): Esc torna al pulsante.
        for _ in 0..7 {
            tasto(&p, Key::Tab);
            if etichetta_col_fuoco(&p) == "Cerca, Ctrl K" {
                break;
            }
        }
        assert_eq!(etichetta_col_fuoco(&p), "Cerca, Ctrl K");
        tasto(&p, Key::Return);
        assert!(p.get_ricerca_aperta());
        assert!(fuoco_nel_campo(&p));
        tasto(&p, Key::Escape);
        assert!(!p.get_ricerca_aperta());
        assert_eq!(etichetta_col_fuoco(&p), "Cerca, Ctrl K", "torna al pulsante");
        assert_eq!(chiusure.get(), 1, "ricerca-chiusa chiamato");
        // Aperto scrivendo: Esc torna al pannello; e il pannello non si chiude.
        let richieste_di_chiusura = std::rc::Rc::new(std::cell::Cell::new(0));
        let r = richieste_di_chiusura.clone();
        p.on_chiudi(move || r.set(r.get() + 1));
        tasto(&p, "l");
        assert!(fuoco_nel_campo(&p));
        tasto(&p, Key::Escape);
        assert_eq!(etichetta_col_fuoco(&p), "Pannello di ItsyHome");
        assert_eq!(chiusure.get(), 2);
        assert_eq!(richieste_di_chiusura.get(), 0, "Esc ha chiuso solo il velo");
        assert_eq!(p.get_testo_ricerca(), "", "il testo si butta");
        // Un secondo Esc, a velo chiuso, chiude il pannello come sempre.
        tasto(&p, Key::Escape);
        assert_eq!(richieste_di_chiusura.get(), 1);
    }

    #[test]
    fn ricerca_con_clic_apre_e_riporta_il_fuoco_al_pannello() {
        // Col mouse (o Narrator) il fuoco non torna al pulsante: torna al pannello.
        use slint::platform::Key;
        let (p, _, _, _) = pannello_ricerca();
        elemento(&p, "Cerca, Ctrl K").invoke_accessible_default_action();
        assert!(p.get_ricerca_aperta());
        assert!(fuoco_nel_campo(&p));
        tasto(&p, Key::Escape);
        assert_eq!(etichetta_col_fuoco(&p), "Pannello di ItsyHome");
    }

    #[test]
    fn dentro_il_velo_i_tasti_restano_nel_campo() {
        // Tab non porta il fuoco altrove, Backspace cancella nel campo (non torna indietro di
        // pagina), Maiusc+lettere scrivono.
        use slint::platform::Key;
        let (p, _, _, _) = pannello_ricerca();
        p.set_vista("coda".into());
        tasto(&p, "a");
        tasto(&p, "b");
        tasto(&p, Key::Tab);
        assert!(fuoco_nel_campo(&p));
        tasto(&p, Key::Backspace);
        assert_eq!(p.get_testo_ricerca(), "a");
        assert_eq!(p.get_vista(), "coda", "Backspace non torna indietro");
        tasto(&p, " ");
        tasto(&p, "x");
        assert_eq!(p.get_testo_ricerca(), "a x", "lo Spazio si scrive dentro il campo");
    }

    #[test]
    fn un_cambio_di_pagina_chiude_il_velo() {
        let (p, _, _, chiusure) = pannello_ricerca();
        tasto(&p, "l");
        assert!(p.get_ricerca_aperta());
        p.set_vista("coda".into());
        lascia_girare(&p);
        assert!(!p.get_ricerca_aperta());
        assert_eq!(chiusure.get(), 1);
    }

    #[test]
    fn clic_fuori_chiude_e_clic_su_una_riga_la_apre() {
        use slint::platform::{PointerEventButton, WindowEvent};
        use slint::LogicalPosition;
        let (p, _, aperte, chiusure) = pannello_ricerca();
        p.set_risultati(risultati_di(1));
        tasto(&p, "l");
        let clic = |x: f32, y: f32| {
            let position = LogicalPosition::new(x, y);
            p.window().dispatch_event(WindowEvent::PointerMoved { position });
            p.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            p.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        };
        // La prima riga («Luce 1»): si apre e il velo si chiude.
        let riga = elemento(&p, "Luce 1, Casa, Studio");
        let (a, d) = (riga.absolute_position(), riga.size());
        clic(a.x + d.width / 2.0, a.y + d.height / 2.0);
        assert_eq!(*aperte.borrow(), ["luce1"]);
        assert!(!p.get_ricerca_aperta());
        // Il velo aperto di nuovo, un clic sul vuoto sotto le righe lo chiude senza aprire niente.
        tasto(&p, "l");
        assert!(p.get_ricerca_aperta());
        clic(400.0, 200.0);
        assert!(!p.get_ricerca_aperta(), "clic fuori");
        assert_eq!(aperte.borrow().len(), 1);
        assert_eq!(chiusure.get(), 2);
        assert_eq!(etichetta_col_fuoco(&p), "Pannello di ItsyHome");
    }

    /// Le misure del velo a 100 % e a 175 %: dentro il pannello 800 × 340, la riga alta e la barra
    /// restano libere, campo alto 40, righe da 36, nessuna riga sotto la barra, i testi lunghi in
    /// ellissi dentro la riga.
    #[test]
    fn velo_geometria() {
        use slint::platform::{Key, WindowEvent};
        for scala in [1.0f32, 1.75] {
            let (p, _, _, _) = pannello_ricerca();
            p.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scala });
            p.window().set_size(slint::PhysicalSize::new((820.0 * scala).round() as u32, (340.0 * scala).round() as u32));
            let lungo = "Una luce dal nome davvero troppo lungo per stare in una riga sola della ricerca ".repeat(4);
            let mut v: Vec<crate::RisultatoUi> = (1..=8).map(|i| risultato(&format!("o{i}"), &format!("Oggetto {i}"), 1)).collect();
            v[0].titolo = lungo.clone().into();
            v[0].sotto = lungo.into();
            v[0].narratore = "Lungo".into();
            v.push(risultato("hiris", "Chiedi a HIRIS: «luci»", 3));
            p.set_risultati(ModelRc::new(VecModel::from(v)));
            scrivi_con(&p, &[Key::Control], "k");
            lascia_girare(&p);
            let velo = elemento(&p, "Ricerca");
            let (vp, vs) = (velo.absolute_position(), velo.size());
            assert!(vp.x >= 10.0 && vp.x + vs.width <= 810.0, "scala {scala}: dentro l'isola: {vp:?} {vs:?}");
            assert!(vp.y >= 44.0 && vp.y + vs.height <= 340.0 - 64.0, "scala {scala}: fra la riga alta e la barra: {vp:?} {vs:?}");
            let campo = elemento(&p, "Cerca");
            assert_eq!(campo.size().height, 40.0, "scala {scala}: campo alto 40");
            let barra = elemento(&p, "Cerca, Ctrl K").absolute_position().y;
            assert!(barra >= vp.y + vs.height, "scala {scala}: il pulsante della barra non è coperto");
            let righe: Vec<ElementHandle> = ElementHandle::find_by_element_type_name(&p, "RigaRisultato").collect();
            assert!(!righe.is_empty());
            let mut viste = 0;
            for r in righe {
                let (a, d) = (r.absolute_position(), r.size());
                // Una riga fuori dalla finestra delle visibili non si disegna: conta solo ciò che si vede.
                if a.y + d.height > 340.0 - 64.0 || a.y < vp.y + 70.0 {
                    continue;
                }
                viste += 1;
                assert_eq!(d.height, 36.0, "scala {scala}: righe da 36");
                assert!(a.x >= vp.x && a.x + d.width <= vp.x + vs.width + 0.5, "scala {scala}: riga dentro il velo");
            }
            assert!(viste >= 4, "scala {scala}: almeno quattro righe sopra la barra: {viste}");
            // I testi lunghi finiscono in ellissi dentro la riga.
            let riga = elemento(&p, "Lungo");
            for id in ["RigaRisultato::titolo", "RigaRisultato::sotto"] {
                let t = ElementHandle::find_by_element_id(&p, id).find(|t| sta_dentro(t, &riga));
                assert!(t.is_some(), "scala {scala}: «{id}» dentro la riga lunga");
            }
            let titolo = ElementHandle::find_by_element_id(&p, "RigaRisultato::titolo").find(|t| sta_dentro(t, &riga)).unwrap();
            let sotto = ElementHandle::find_by_element_id(&p, "RigaRisultato::sotto").find(|t| sta_dentro(t, &riga)).unwrap();
            assert!(titolo.absolute_position().x + titolo.size().width <= sotto.absolute_position().x, "scala {scala}: titolo e dove non si toccano");
            assert!(sotto.absolute_position().x + sotto.size().width <= riga.absolute_position().x + riga.size().width - 8.0, "scala {scala}: «dove» prima del bordo");
        }
    }

    #[test]
    fn velo_scorre_con_la_scelta_e_resta_sopra_la_barra() {
        use slint::platform::Key;
        let (p, _, _, _) = pannello_ricerca();
        p.set_risultati(risultati_di(8));
        scrivi_con(&p, &[Key::Control], "k");
        let sopra_la_barra = |p: &Pannello, nome: &str| {
            let r = elemento(p, nome);
            let (a, d) = (r.absolute_position(), r.size());
            a.y >= 44.0 + 76.0 && a.y + d.height <= 340.0 - 64.0
        };
        for passo in 0..=8 {
            lascia_girare(&p);
            let scelta = p.get_risultato_scelto() as usize;
            let nome = if scelta == 8 { "Chiedi a HIRIS: «luci», Casa, Studio".to_owned() } else { format!("Luce {}, Casa, Studio", scelta + 1) };
            assert!(sopra_la_barra(&p, &nome), "passo {passo}: la riga scelta «{nome}» si vede sopra la barra");
            // I2: «Chiedi a HIRIS» è fissa in fondo e sempre visibile, dentro il corpo, ultima.
            let hiris = elemento(&p, "Chiedi a HIRIS: «luci», Casa, Studio");
            assert!(sopra_la_barra(&p, "Chiedi a HIRIS: «luci», Casa, Studio"), "passo {passo}: HIRIS in vista");
            assert_eq!(hiris.absolute_position().y, 44.0 + 224.0 - 36.0, "passo {passo}: HIRIS ferma in fondo");
            for n in 1..=8 {
                if let Some(r) = ElementHandle::find_by_accessible_label(&p, &format!("Luce {n}, Casa, Studio")).next() {
                    assert!(r.absolute_position().y + 36.0 <= hiris.absolute_position().y, "passo {passo}: Luce {n} sopra HIRIS");
                }
            }
            tasto(&p, Key::DownArrow);
        }
        assert_eq!(p.get_risultato_scelto(), 8);
        // Tornando su la finestra non salta: la scelta è sempre in vista.
        for _ in 0..8 {
            tasto(&p, Key::UpArrow);
            lascia_girare(&p);
            let scelta = p.get_risultato_scelto() as usize;
            assert!(sopra_la_barra(&p, &format!("Luce {}, Casa, Studio", scelta + 1)), "salendo, riga {scelta}");
        }
    }

    #[test]
    fn velo_chiuso_non_si_vede_ne_si_legge() {
        let (p, _, _, _) = pannello_ricerca();
        p.set_risultati(risultati_di(2));
        assert!(ElementHandle::find_by_accessible_label(&p, "Cerca").next().is_none(), "il campo chiuso non c'è per Narrator");
        assert!(ElementHandle::find_by_accessible_label(&p, "Luce 1, Casa, Studio").next().is_none());
    }

    /// Decisione del giro grafico (Paolo, tavola 7B): il velo non è più all'82 % ma al 94 % del
    /// colore di fondo, la pagina sotto resta una sagoma. L'alfa sta nel token `velo-alfa`
    /// (non scritto a mano) e il colore è quello del fondo (`nero`).
    #[test]
    fn velo_al_94() {
        let (p, _, _, _) = pannello_ricerca();
        let tema = p.global::<crate::Tema>();
        let velo = tema.get_velo();
        let alfa = f32::from(velo.alpha()) / 255.0;
        assert!((alfa - 0.94).abs() <= 0.01, "alfa del velo: {alfa}");
        assert!((tema.get_velo_alfa() - 0.94).abs() < 1e-6, "il token velo-alfa dice 0,94");
        let fondo = tema.get_nero();
        assert_eq!((velo.red(), velo.green(), velo.blue()), (fondo.red(), fondo.green(), fondo.blue()), "il colore è quello del fondo");
        // L'82 % non c'è più, né nel tema né nel velo.
        assert!(!super::tema_slint().contains("0.82"), "nessun 82 % rimasto nel tema");
    }

    // ─── Giro grafico, Task 8: la ricerca ───

    /// Il pannello con la ricerca aperta e il testo scritto (senza passare dal ponte: i risultati
    /// li dà il test).
    fn ricerca_con(testo: &str, risultati: ModelRc<crate::RisultatoUi>) -> Pannello {
        use slint::platform::Key;
        let (p, _, _, _) = pannello_ricerca();
        p.set_risultati(risultati);
        scrivi_con(&p, &[Key::Control], "k");
        p.set_testo_ricerca(testo.into());
        lascia_girare(&p);
        p
    }

    /// I valori che si vedono: quelli con una larghezza (una riga senza valore ne ha uno di 0 px).
    fn valori_mostrati(p: &Pannello) -> Vec<ElementHandle> {
        ElementHandle::find_by_element_id(p, "RigaRisultato::valore").filter(|e| e.size().width > 0.0).collect()
    }

    fn con_id(p: &Pannello, id: &str) -> usize {
        ElementHandle::find_by_element_id(p, id).count()
    }

    /// La riga «Chiedi a HIRIS» scelta ha la resa delle altre righe scelte: fondo `g2` più filo,
    /// nessuna luce dietro. Letto dal disegno vero: in fondo alla riga, dove la luce sarebbe più
    /// forte, il pixel è `g2` e non più chiaro.
    #[test]
    fn hiris_senza_bagliore() {
        super::piattaforma_che_disegna();
        let p = ricerca_con("luci", risultati_di(2));
        for _ in 0..2 {
            tasto(&p, slint::platform::Key::DownArrow);
        }
        lascia_girare(&p);
        assert_eq!(p.get_risultato_scelto(), 2, "la scelta è su HIRIS");
        let sorgente = super::senza_commenti(include_str!("../ui/guscio/ricerca.slint"));
        assert!(!sorgente.contains("Luce {") && !sorgente.contains("luce-hiris"), "nessuna luce nella riga di HIRIS");
        let foto = p.window().take_snapshot().expect("il disegno del pannello");
        let scala = foto.width() as f32 / p.window().size().to_logical(p.window().scale_factor()).width;
        let riga = elemento(&p, "Chiedi a HIRIS: «luci», Casa, Studio");
        let (x0, _, x1, y1) = rettangolo(&riga);
        let px = foto.as_slice()[(((y1 - 3.0) * scala) as usize) * foto.width() as usize + (((x0 + x1) / 2.0 * scala) as usize)];
        let g2 = super::colore_del_token(&super::tema_slint(), "g2");
        let atteso = (
            u8::from_str_radix(&g2[1..3], 16).unwrap(),
            u8::from_str_radix(&g2[3..5], 16).unwrap(),
            u8::from_str_radix(&g2[5..7], 16).unwrap(),
        );
        assert!(
            px.r.abs_diff(atteso.0) <= 3 && px.g.abs_diff(atteso.1) <= 3 && px.b.abs_diff(atteso.2) <= 3,
            "in fondo alla riga HIRIS scelta {:?}, atteso g2 {atteso:?}",
            (px.r, px.g, px.b)
        );
    }

    /// Senza risultati la ricerca dice la frase e offre HIRIS come azione: l'etichetta «RISULTATI»
    /// sparisce, «Nessun risultato per «zzqx»» compare (Narrator la legge), la riga HIRIS c'è.
    #[test]
    fn nessun_risultato_dice_la_frase() {
        let p = ricerca_con("zzqx", risultati_di(0));
        assert_eq!(con_id(&p, "VeloRicerca::etichetta"), 0, "«RISULTATI» nascosta senza risultati");
        let frase = elemento(&p, "Nessun risultato per «zzqx»");
        let blocco = blocco_slint(include_str!("../ui/guscio/ricerca.slint"), "text: \"Nessun risultato per «\"");
        assert!(blocco.contains("color: Tema.informazione;"), "la frase è un'informazione, nel suo colore neutro: {blocco}");
        assert!(frase.size().height >= 16.0);
        assert!(ElementHandle::find_by_accessible_label(&p, "Chiedi a HIRIS: «luci», Casa, Studio").next().is_some(), "HIRIS resta l'azione");
        // Con dei risultati, né la frase né l'etichetta mancano o avanzano.
        let q = ricerca_con("luci", risultati_di(2));
        assert_eq!(con_id(&q, "VeloRicerca::etichetta"), 1);
        assert!(ElementHandle::find_by_accessible_label(&q, "Nessun risultato per «luci»").next().is_none());
        // Il testo cambia: la frase lo segue (il nome per Narrator con lui).
        let r = ricerca_con("zzqx", risultati_di(0));
        r.set_testo_ricerca("kkjw".into());
        lascia_girare(&r);
        assert!(ElementHandle::find_by_accessible_label(&r, "Nessun risultato per «kkjw»").next().is_some());
        assert!(ElementHandle::find_by_accessible_label(&r, "Nessun risultato per «zzqx»").next().is_none());
    }

    /// La ricerca vuota dice cosa si può cercare: una riga neutra (`testo-tenue`, 13 px), in fondo
    /// al velo dove con un testo c'è «Chiedi a HIRIS»; con un testo scritto non c'è.
    #[test]
    fn ricerca_vuota_dice_cosa_si_cerca() {
        let moduli = ModelRc::new(VecModel::from(vec![risultato("agenti", "Agenti", 0), risultato("casa", "Casa", 0)]));
        let p = ricerca_con("", moduli);
        let frase = elemento(&p, "Cerca dispositivi, stanze, agenti e collegamenti");
        assert!(frase.size().height >= 16.0);
        let velo = elemento(&p, "Ricerca");
        let (vp, vs) = (velo.absolute_position(), velo.size());
        assert!(frase.absolute_position().y + frase.size().height <= vp.y + vs.height, "dentro il velo");
        // Corpo e colore della riga vuota, letti nel suo blocco (non altrove nel file).
        let blocco = blocco_slint(include_str!("../ui/guscio/ricerca.slint"), "\"Cerca dispositivi, stanze, agenti e collegamenti\"");
        assert!(blocco.contains("font-size: Tema.testo-corpo;") && blocco.contains("color: Tema.testo-tenue;"), "{blocco}");
        let q = ricerca_con("ag", risultati_di(1));
        assert!(ElementHandle::find_by_accessible_label(&q, "Cerca dispositivi, stanze, agenti e collegamenti").next().is_none());
        assert!(ElementHandle::find_by_accessible_label(&q, "Nessun risultato per «ag»").next().is_none());
    }

    /// Il valore a destra: la riga che ne ha uno lo mostra (e lo lascia fuori dal tasto «Invio»),
    /// quella che non ne ha no. È solo lettura: il valore non è un bersaglio.
    #[test]
    fn risultati_col_valore() {
        let mut luce = risultato("luce1", "Luce 1", 1);
        luce.valore = "Accesa".into();
        let altro = risultato("luce2", "Luce 2", 1);
        let p = ricerca_con("luci", ModelRc::new(VecModel::from(vec![luce, altro, risultato("hiris", "Chiedi a HIRIS: «luci»", 3)])));
        let riga = |nome: &str| elemento(&p, nome);
        let valori = valori_mostrati(&p);
        assert_eq!(valori.len(), 1, "solo la riga con un valore ne mostra uno");
        let v = &valori[0];
        let r = riga("Luce 1, Casa, Studio");
        assert!(sta_dentro(v, &r), "il valore è nella sua riga");
        assert!(v.absolute_position().x > r.absolute_position().x + r.size().width / 2.0, "a destra");
        let sotto = ElementHandle::find_by_element_id(&p, "RigaRisultato::sotto").find(|t| sta_dentro(t, &r)).unwrap();
        assert!(sotto.absolute_position().x + sotto.size().width <= v.absolute_position().x, "il contesto non tocca il valore");
        // Scelta o no, il valore resta dov'è e fuori dal tasto «Invio».
        assert_eq!(p.get_risultato_scelto(), 0);
        assert!(v.absolute_position().x + v.size().width <= r.absolute_position().x + r.size().width - 8.0);
    }

    /// Il blocco `.slint` (senza commenti) che contiene `ancora`: dalla riga di apertura
    /// dell'elemento (quella che finisce con `{`, più in alto) alla sua chiusura.
    fn blocco_slint(sorgente: &str, ancora: &str) -> String {
        let s = super::senza_commenti(sorgente);
        let i = s.find(ancora).unwrap_or_else(|| panic!("«{ancora}» non c'è nel sorgente"));
        let da = s[..i].rfind("{\n").map_or(0, |k| s[..k].rfind('\n').map_or(0, |n| n + 1));
        let a = s[i..].find("\n    }").map_or(s.len(), |f| i + f);
        s[da..a].to_owned()
    }

    /// La riga di HIRIS lo dice («presto», dal modello) e sta in tono tenue (titolo e valore); «al
    /// lavoro» ha il colore del suo stato, e solo lui.
    #[test]
    fn hiris_presto_in_tono_tenue() {
        let mut hiris = risultato("hiris", "Chiedi a HIRIS: «luci»", 3);
        hiris.valore = "presto".into();
        let p = ricerca_con("luci", ModelRc::new(VecModel::from(vec![risultato("luce1", "Luce 1", 1), hiris])));
        assert_eq!(valori_mostrati(&p).len(), 1, "«presto» sulla riga di HIRIS");
        let sorgente = include_str!("../ui/guscio/ricerca.slint");
        assert!(blocco_slint(sorgente, "text: risultato.titolo;").contains("color: root.hiris ? Tema.testo-tenue : Tema.testo;"));
        let valore = blocco_slint(sorgente, "text: risultato.valore;");
        assert!(valore.contains("risultato.tono == TonoModuloUi.attivo ? Tema.attivo : Tema.testo-tenue"), "{valore}");
    }

    /// D1: Ctrl+Invio sulla riga di HIRIS non manda né comandi né testo. Dal pannello esce solo
    /// «apri questo id con Ctrl» (nessun testo, nessuna nuova ricerca); la pagina inerte la apre il
    /// ponte (`ctrl_invio_apre_hiris`).
    #[test]
    fn ctrl_invio_su_hiris_non_manda_ne_comandi_ne_testo() {
        use slint::platform::Key;
        let (p, cerche, aperte, _) = pannello_ricerca();
        p.set_risultati(risultati_di(2));
        scrivi_con(&p, &[Key::Control], "k");
        let prima = cerche.borrow().clone();
        con_modificatori(&p, &[Key::Control], Key::Return);
        assert_eq!(*aperte.borrow(), ["hiris+ctrl"], "un solo gesto, con l'id e basta");
        assert_eq!(*cerche.borrow(), prima, "nessuna ricerca né testo in uscita");
    }

    /// Il posto del tasto a destra (`Tema.posto-tasto-ricerca`) basta al tasto più largo, «Ctrl
    /// Invio», con almeno 8 px prima del valore.
    #[test]
    fn posto_del_tasto_basta_a_ctrl_invio() {
        for scala in [1.0f32, 1.75] {
            let (p, _, _, _) = pannello_ricerca();
            p.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scala });
            p.window().set_size(slint::PhysicalSize::new((820.0 * scala).round() as u32, (340.0 * scala).round() as u32));
            let mut hiris = risultato("hiris", "Chiedi a HIRIS: «luci»", 3);
            hiris.valore = "presto".into();
            p.set_risultati(ModelRc::new(VecModel::from(vec![risultato("luce1", "Luce 1", 1), hiris])));
            scrivi_con(&p, &[slint::platform::Key::Control], "k");
            lascia_girare(&p);
            let riga = elemento(&p, "Chiedi a HIRIS: «luci», Casa, Studio");
            let tasto = ElementHandle::find_by_element_type_name(&p, "Tasto").find(|t| sta_dentro(t, &riga)).expect("il tasto «Ctrl Invio»");
            let posto = p.global::<crate::Tema>().get_posto_tasto_ricerca();
            assert!(tasto.size().width + 8.0 <= posto, "scala {scala}: il tasto ({}) più 8 px sta nel posto ({posto})", tasto.size().width);
            let valore = ElementHandle::find_by_element_id(&p, "RigaRisultato::valore").find(|v| v.size().width > 0.0 && sta_dentro(v, &riga)).expect("«presto»");
            assert!(valore.absolute_position().x + valore.size().width + 8.0 <= tasto.absolute_position().x, "scala {scala}: «presto» prima del tasto");
        }
    }

    /// «RISULTATI» è un'`EtichettaMono` col tracking delle etichette di gruppo.
    #[test]
    fn etichetta_risultati_e_etichettamono() {
        let sorgente = super::senza_commenti(include_str!("../ui/guscio/ricerca.slint"));
        let i = sorgente.find("etichetta := EtichettaMono").expect("«RISULTATI» è un'EtichettaMono");
        let blocco = &sorgente[i..sorgente[i..].find("\n    }").map_or(sorgente.len(), |f| i + f)];
        assert!(blocco.contains("\"RISULTATI\"") && blocco.contains("letter-spacing: Tema.traccia-etichetta"), "{blocco}");
        let p = ricerca_con("luci", risultati_di(1));
        assert_eq!(con_id(&p, "VeloRicerca::etichetta"), 1);
    }

    // ─── «Tieni premuto» dell'azione delicata (ridisegno F5, Task 6) ───

    type Eventi = std::rc::Rc<std::cell::RefCell<Vec<String>>>;

    /// Un modulo con l'azione delicata «Chiudi» (il garage).
    fn modulo_delicato() -> crate::ModuloUi {
        crate::ModuloUi { azione_delicata: true, azione_id: "garage.chiudi".into(), ..modulo("casa", "Casa", "Garage", Some("Chiudi")) }
    }

    /// La Panoramica con quattro moduli, il secondo (Casa) con l'azione delicata, il pannello
    /// aperto. Gli eventi: «premuto m a», «rilasciato», «completato m a», «azione-modulo m a».
    fn pannello_delicato() -> (Pannello, Eventi) {
        let p = pannello_panoramica(ModelRc::new(VecModel::from(vec![
            modulo("agenti", "Agenti", "2 al lavoro", Some("Apri il terminale")),
            modulo_delicato(),
            modulo("pc", "PC", "Tutto regolare", None),
            modulo("collegamenti", "Collegamenti", "6", Some("Apri NAS")),
        ])));
        p.set_aperto(true);
        let eventi: Eventi = Default::default();
        let (a, b, c, d) = (eventi.clone(), eventi.clone(), eventi.clone(), eventi.clone());
        p.on_tieni_premuto(move |m, az| {
            a.borrow_mut().push(format!("premuto {m} {az}"));
            false
        });
        p.on_tieni_rilasciato(move || b.borrow_mut().push("rilasciato".into()));
        p.on_tieni_completato(move |m, az| c.borrow_mut().push(format!("completato {m} {az}")));
        p.on_azione_modulo(move |m, az| d.borrow_mut().push(format!("azione-modulo {m} {az}")));
        slint::platform::update_timers_and_animations();
        (p, eventi)
    }

    /// Un passo di tempo finto seguito dal giro di timer e animazioni.
    fn passa(ms: u64) {
        avanza(ms);
        slint::platform::update_timers_and_animations();
    }

    fn punto_sul(p: &Pannello, e: &ElementHandle) -> slint::LogicalPosition {
        let _ = p;
        let (x, y) = centro(e);
        slint::LogicalPosition::new(x, y)
    }

    /// Il puntatore sulla carta Casa e poi sul suo «tieni premuto», e un clic premuto (non ancora
    /// rilasciato).
    fn premi_col_mouse(p: &Pannello) {
        use slint::platform::{PointerEventButton, WindowEvent};
        p.window().dispatch_event(WindowEvent::PointerMoved { position: punto_sul(p, &posti(p)[1]) });
        slint::platform::update_timers_and_animations();
        let posizione = punto_sul(p, &nella_carta(p, 1, "TieniPremuto::area"));
        p.window().dispatch_event(WindowEvent::PointerMoved { position: posizione });
        p.window().dispatch_event(WindowEvent::PointerPressed { position: posizione, button: PointerEventButton::Left });
        slint::platform::update_timers_and_animations();
    }

    fn rilascia_il_mouse(p: &Pannello) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let posizione = punto_sul(p, &nella_carta(p, 1, "TieniPremuto::area"));
        p.window().dispatch_event(WindowEvent::PointerReleased { position: posizione, button: PointerEventButton::Left });
        slint::platform::update_timers_and_animations();
    }

    fn riempimento(p: &Pannello) -> f32 {
        nella_carta(p, 1, "TieniPremuto::riempimento").size().width
    }

    /// Il fuoco da tastiera sul «tieni premuto» di Casa (Tab fino a lì).
    fn fuoco_sul_tieni(p: &Pannello) {
        for _ in 0..6 {
            if etichetta_col_fuoco(p) == "Tieni premuto 4 secondi: Chiudi" {
                return;
            }
            tasto(p, slint::platform::Key::Tab);
            slint::platform::update_timers_and_animations();
        }
        assert_eq!(etichetta_col_fuoco(p), "Tieni premuto 4 secondi: Chiudi", "Tab arriva al «tieni premuto»");
    }

    #[test]
    fn tieni_premuto_riempie_e_completa() {
        let (p, eventi) = pannello_delicato();
        assert_eq!(riempimento(&p), 0.0, "a riposo nessun riempimento");
        premi_col_mouse(&p);
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi"]);
        let intero = nella_carta(&p, 1, "TieniPremuto::area").size().width;
        passa(2000);
        let meta = riempimento(&p);
        assert!((meta - intero / 2.0).abs() <= intero * 0.06, "a metà strada il riempimento è a metà: {meta} su {intero}");
        passa(1000);
        let tre_quarti = riempimento(&p);
        assert!(tre_quarti > meta && (tre_quarti - intero * 0.75).abs() <= intero * 0.06, "lineare: {tre_quarti}");
        assert_eq!(eventi_di(&eventi).len(), 1, "prima dei 4 s nessun completato");
        passa(1100);
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi", "completato casa garage.chiudi"]);
        assert_eq!(riempimento(&p), 0.0, "finita la pressione il riempimento torna a zero");
        // Il rilascio dopo il completato non è un secondo evento, e il tempo che passa nemmeno.
        rilascia_il_mouse(&p);
        passa(9000);
        assert_eq!(eventi_di(&eventi).len(), 2, "il timer è una tantum");
    }

    /// m2 della revisione finale di F5: una pressione che Rust rifiuta (la guardia dei 600 ms) non
    /// riempie la card: il riempimento resta a zero e il timer da 4 s non parte.
    #[test]
    fn pressione_rifiutata_dal_ponte_non_riempie() {
        let (p, eventi) = pannello_delicato();
        let e = eventi.clone();
        p.on_tieni_premuto(move |m, az| {
            e.borrow_mut().push(format!("premuto {m} {az}"));
            true
        });
        premi_col_mouse(&p);
        passa(2000);
        assert_eq!(riempimento(&p), 0.0, "una pressione rifiutata non riempie");
        passa(3000);
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi"], "nessun completato, nessun rilascio");
    }

    #[test]
    fn rilascio_ferma_il_riempimento() {
        let (p, eventi) = pannello_delicato();
        premi_col_mouse(&p);
        passa(3900);
        assert!(riempimento(&p) > 100.0, "quasi pieno a 3,9 s");
        rilascia_il_mouse(&p);
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi", "rilasciato"]);
        assert_eq!(riempimento(&p), 0.0, "al rilascio torna subito a zero");
        passa(9000);
        assert_eq!(eventi_di(&eventi).len(), 2, "nessun completato dopo il rilascio");
        assert!(!eventi_di(&eventi).iter().any(|e| e.starts_with("azione-modulo")), "un clic non agisce mai");
    }

    #[test]
    fn uscita_del_puntatore_annulla() {
        use slint::platform::WindowEvent;
        let (p, eventi) = pannello_delicato();
        premi_col_mouse(&p);
        passa(1500);
        p.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(5.0, 5.0) });
        slint::platform::update_timers_and_animations();
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi", "rilasciato"]);
        assert_eq!(riempimento(&p), 0.0);
        passa(9000);
        assert_eq!(eventi_di(&eventi).len(), 2, "nessun completato dopo l'uscita");
    }

    #[test]
    fn pannello_chiuso_annulla() {
        let (p, eventi) = pannello_delicato();
        premi_col_mouse(&p);
        passa(1000);
        p.set_aperto(false);
        slint::platform::update_timers_and_animations();
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi", "rilasciato"]);
        passa(9000);
        assert_eq!(eventi_di(&eventi).len(), 2, "nessun completato a pannello chiuso");
    }

    #[test]
    fn azione_cambiata_annulla() {
        // Lo stato dell'elemento cambia a metà (HA ha chiuso il garage): la pressione si ferma.
        let (p, eventi) = pannello_delicato();
        premi_col_mouse(&p);
        passa(1000);
        let moduli = p.get_moduli();
        let mut casa = moduli.row_data(1).expect("casa");
        casa.azione_id = "garage.apri".into();
        moduli.set_row_data(1, casa);
        slint::platform::update_timers_and_animations();
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi", "rilasciato"]);
        passa(9000);
        assert_eq!(eventi_di(&eventi).len(), 2);
    }

    #[test]
    fn invio_non_tiene_premuto() {
        use slint::platform::Key;
        let (p, eventi) = pannello_delicato();
        fuoco_sul_tieni(&p);
        tasto(&p, Key::Return);
        slint::platform::update_timers_and_animations();
        passa(9000);
        assert!(eventi_di(&eventi).is_empty(), "Invio non fa nulla: {:?}", eventi_di(&eventi));
        // Nemmeno Invio tenuto giù né Ctrl+Invio.
        p.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: Key::Return.into() });
        passa(5000);
        p.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: Key::Return.into() });
        con_modificatori_pannello(&p, &[Key::Control], Key::Return);
        passa(1000);
        assert!(eventi_di(&eventi).is_empty(), "{:?}", eventi_di(&eventi));
    }

    #[test]
    fn spazio_tenuto_completa() {
        use slint::platform::{Key, WindowEvent};
        let (p, eventi) = pannello_delicato();
        fuoco_sul_tieni(&p);
        p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Space.into() });
        slint::platform::update_timers_and_animations();
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi"]);
        // La ripetizione automatica del tasto tenuto giù non riparte da zero.
        for _ in 0..3 {
            passa(1000);
            p.window().dispatch_event(WindowEvent::KeyPressRepeated { text: Key::Space.into() });
            slint::platform::update_timers_and_animations();
        }
        assert_eq!(eventi_di(&eventi).len(), 1, "la ripetizione non conta: {:?}", eventi_di(&eventi));
        passa(1100);
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi", "completato casa garage.chiudi"]);
        p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Space.into() });
        slint::platform::update_timers_and_animations();
        assert_eq!(eventi_di(&eventi).len(), 2);
        assert!(!eventi_di(&eventi).iter().any(|e| e.starts_with("azione-modulo")), "Spazio non agisce da solo");
    }

    #[test]
    fn spazio_rilasciato_prima_non_agisce() {
        use slint::platform::{Key, WindowEvent};
        let (p, eventi) = pannello_delicato();
        fuoco_sul_tieni(&p);
        p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Space.into() });
        passa(3000);
        p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Space.into() });
        slint::platform::update_timers_and_animations();
        passa(9000);
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi", "rilasciato"]);
    }

    #[test]
    fn movimento_ridotto_conta_i_secondi() {
        use slint::platform::{Key, WindowEvent};
        let (p, eventi) = pannello_delicato();
        p.global::<crate::Movimento>().set_ridotto(true);
        fuoco_sul_tieni(&p);
        let bottone = || elemento(&p, "Tieni premuto 4 secondi: Chiudi");
        assert_eq!(bottone().accessible_description().map(|d| d.to_string()).unwrap_or_default(), "", "a riposo nessun conto");
        p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Space.into() });
        slint::platform::update_timers_and_animations();
        let mut visti = vec![bottone().accessible_description().map(|d| d.to_string()).unwrap_or_default()];
        for _ in 0..3 {
            passa(1000);
            visti.push(bottone().accessible_description().map(|d| d.to_string()).unwrap_or_default());
        }
        assert_eq!(visti, ["4 s", "3 s", "2 s", "1 s"], "il numero scende ogni secondo");
        assert_eq!(riempimento(&p), 0.0, "col movimento ridotto il riempimento non si disegna");
        passa(1100);
        assert!(eventi_di(&eventi).contains(&"completato casa garage.chiudi".to_string()));
    }

    #[test]
    fn nome_per_narrator_del_tieni_premuto() {
        let (p, _) = pannello_delicato();
        let e = elemento(&p, "Tieni premuto 4 secondi: Chiudi");
        assert_eq!(e.accessible_role(), Some(AccessibleRole::Button));
        assert_eq!(pulsanti_senza_nome(&p), 0);
    }

    /// La carta con l'azione delicata ha «tieni premuto» al posto del bottone tondo; le altre
    /// il bottone di oggi.
    #[test]
    fn carta_con_azione_delicata() {
        let (p, _) = pannello_delicato();
        let tieni: Vec<_> = ElementHandle::find_by_accessible_label(&p, "Tieni premuto 4 secondi: Chiudi").collect();
        assert_eq!(tieni.len(), 1, "un solo «tieni premuto», sulla carta Casa");
        assert!(ElementHandle::find_by_accessible_label(&p, "Chiudi, Casa").next().is_none(), "niente bottone tondo sulla carta delicata");
        for nome in ["Apri il terminale, Agenti", "Apri NAS, Collegamenti"] {
            assert_eq!(elemento(&p, nome).accessible_role(), Some(AccessibleRole::Button), "{nome}");
        }
        assert!(ElementHandle::find_by_accessible_label(&p, "Tieni premuto 4 secondi: Apri NAS").next().is_none());
    }

    /// Senza `delicata` la carta si comporta come oggi: il bottone tondo agisce al clic.
    #[test]
    fn carta_senza_delicata_resta_col_bottone_tondo() {
        use slint::platform::{PointerEventButton, WindowEvent};
        let p = pannello_panoramica(quattro_moduli().into());
        p.set_aperto(true);
        let eventi: Eventi = Default::default();
        let e = eventi.clone();
        p.on_azione_modulo(move |m, az| e.borrow_mut().push(format!("azione-modulo {m} {az}")));
        let (x, y) = centro(&posti(&p)[1]);
        p.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
        let tondo = punto_sul(&p, &nella_carta(&p, 1, "Posto::tondo"));
        p.window().dispatch_event(WindowEvent::PointerMoved { position: tondo });
        p.window().dispatch_event(WindowEvent::PointerPressed { position: tondo, button: PointerEventButton::Left });
        p.window().dispatch_event(WindowEvent::PointerReleased { position: tondo, button: PointerEventButton::Left });
        assert_eq!(eventi_di(&eventi), ["azione-modulo casa Spegni tutte"], "il clic sul tondo agisce subito, come prima");
    }

    /// Le foto del «tieni premuto» a metà pressione (100 % e 175 %), nella cartella di `FOTO_TIENI`.
    /// Non gira nella suite: `FOTO_TIENI=<cartella> cargo test foto_del_tieni_premuto -- --ignored`.
    // `image` è una dipendenza solo di Windows (icona della tray).
    #[cfg(windows)]
    #[test]
    #[ignore = "scrive le foto del rapporto: si lancia a mano con FOTO_TIENI"]
    fn foto_del_tieni_premuto() {
        use slint::platform::WindowEvent;
        let Some(cartella) = std::env::var_os("FOTO_TIENI") else { return };
        super::piattaforma_che_disegna();
        let (p, _) = pannello_delicato();
        let logica = p.window().size().to_logical(p.window().scale_factor());
        for (scala, nome) in [(1.0_f32, "tieni-100.png"), (1.75, "tieni-175.png")] {
            p.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scala });
            p.window().set_size(slint::PhysicalSize::new((logica.width * scala).round() as u32, (logica.height * scala).round() as u32));
            p.global::<crate::Tema>().set_scala(scala);
            slint::platform::update_timers_and_animations();
            premi_col_mouse(&p);
            passa(2000);
            let foto = p.window().take_snapshot().expect("il disegno del pannello");
            let (l, a) = (foto.width(), foto.height());
            let byte: Vec<u8> = foto.as_slice().iter().flat_map(|px| [px.r, px.g, px.b, px.a]).collect();
            image::save_buffer(std::path::Path::new(&cartella).join(nome), &byte, l, a, image::ExtendedColorType::Rgba8).expect("foto scritta");
            rilascia_il_mouse(&p);
            passa(100);
        }
    }

    // ─── Garage, cancelli e serrature nella Casa (ridisegno F5, Task 7) ───

    const NOME_GARAGE: &str = "Garage, aperta, tieni premuto 4 secondi per chiudere";

    /// La pagina Casa con una luce e un garage aperto (card delicata); le card stanno in un
    /// `VecModel` che il test può cambiare, come fa il ponte.
    fn pannello_garage() -> (Pannello, Eventi, std::rc::Rc<VecModel<crate::CardUi>>) {
        use crate::TipoCardUi::{Delicata, Interruttore};
        let carte = vec![super::card_casa("cover.garage", "Garage", Delicata), super::card_casa("light.tavolo", "Tavolo", Interruttore)];
        let (p, eventi) = super::pannello_comandi("casa", filtri_di_prova(), carte.clone(), vec![]);
        let modello = std::rc::Rc::new(VecModel::from(carte));
        p.set_comandi_card(modello.clone().into());
        let (a, b, c) = (eventi.clone(), eventi.clone(), eventi.clone());
        p.on_tieni_premuto(move |m, az| {
            a.borrow_mut().push(format!("premuto {m} {az}"));
            false
        });
        p.on_tieni_rilasciato(move || b.borrow_mut().push("rilasciato".into()));
        p.on_tieni_completato(move |m, az| c.borrow_mut().push(format!("completato {m} {az}")));
        slint::platform::update_timers_and_animations();
        (p, eventi, modello)
    }

    fn premi_il_garage(p: &Pannello) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let posizione = punto_sul(p, &elemento(p, NOME_GARAGE));
        p.window().dispatch_event(WindowEvent::PointerMoved { position: posizione });
        p.window().dispatch_event(WindowEvent::PointerPressed { position: posizione, button: PointerEventButton::Left });
        slint::platform::update_timers_and_animations();
    }

    fn rilascia_il_garage(p: &Pannello) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let posizione = punto_sul(p, &elemento(p, NOME_GARAGE));
        p.window().dispatch_event(WindowEvent::PointerReleased { position: posizione, button: PointerEventButton::Left });
        slint::platform::update_timers_and_animations();
    }

    /// Il fuoco da tastiera sulla card del garage (due frecce: la prima card e la tastiera accesa).
    fn fuoco_sul_garage(p: &Pannello) {
        use slint::platform::Key;
        tasto(p, Key::RightArrow);
        tasto(p, Key::LeftArrow);
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(p), NOME_GARAGE, "il fuoco è sulla card del garage");
    }

    /// La card delicata ha il nome per Narrator composto da Rust, il ruolo di pulsante, e non c'è un
    /// secondo elemento accessibile per la stessa card.
    #[test]
    fn card_delicata_accessibile() {
        let (p, _, _) = pannello_garage();
        let tutti: Vec<_> = ElementHandle::find_by_accessible_label(&p, NOME_GARAGE).collect();
        assert_eq!(tutti.len(), 1, "un solo elemento per la card delicata");
        assert_eq!(tutti[0].accessible_role(), Some(AccessibleRole::Button));
        assert!(ElementHandle::find_by_accessible_label(&p, "Tieni premuto 4 secondi: Chiudi").next().is_none(), "il nome è quello della card");
    }

    /// Tenuta premuta col mouse 4 s: premuto, poi completato con l'id «entità/verbo»; mai un
    /// «tocca-card».
    #[test]
    fn card_delicata_si_tiene_premuta_4_s() {
        let (p, eventi, _) = pannello_garage();
        premi_il_garage(&p);
        passa(2000);
        assert_eq!(eventi_di(&eventi), ["premuto casa cover.garage/chiudi"]);
        passa(2100);
        assert_eq!(eventi_di(&eventi), ["premuto casa cover.garage/chiudi", "completato casa cover.garage/chiudi"]);
        rilascia_il_garage(&p);
        passa(9000);
        assert_eq!(eventi_di(&eventi).len(), 2, "il timer è una tantum");
        assert!(!eventi_di(&eventi).iter().any(|e| e.starts_with("tocca-card")), "mai un tocco");
    }

    /// Un clic semplice (premuto e subito rilasciato), un doppio clic e il rilascio a 3,9 s non
    /// comandano: nessun completato, nessun «tocca-card».
    #[test]
    fn un_clic_sulla_card_delicata_non_comanda() {
        let (p, eventi, _) = pannello_garage();
        for _ in 0..2 {
            premi_il_garage(&p);
            rilascia_il_garage(&p);
        }
        premi_il_garage(&p);
        passa(3900);
        rilascia_il_garage(&p);
        passa(9000);
        let e = eventi_di(&eventi);
        assert!(!e.iter().any(|x| x.starts_with("completato") || x.starts_with("tocca-card")), "{e:?}");
        assert_eq!(e.iter().filter(|x| x.starts_with("premuto")).count(), 3);
        assert_eq!(e.iter().filter(|x| *x == "rilasciato").count(), 3, "ogni pressione si chiude");
    }

    /// Invio sulla card delicata (anche ripetuto, anche tenuto giù) non fa nulla: né premuto, né
    /// completato, né tocco.
    #[test]
    fn nessun_comando_da_invio() {
        use slint::platform::{Key, WindowEvent};
        let (p, eventi, _) = pannello_garage();
        fuoco_sul_garage(&p);
        for _ in 0..3 {
            tasto(&p, Key::Return);
        }
        p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Return.into() });
        passa(5000);
        p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Return.into() });
        con_modificatori_pannello(&p, &[Key::Control], Key::Return);
        con_modificatori_pannello(&p, &[Key::Shift], Key::Return);
        passa(9000);
        assert!(eventi_di(&eventi).is_empty(), "Invio non comanda mai una card delicata: {:?}", eventi_di(&eventi));
    }

    /// Spazio tenuto giù 4 s sulla card col fuoco: come il puntatore (la ripetizione non conta).
    #[test]
    fn spazio_tenuto_4_s_sulla_card_delicata() {
        use slint::platform::{Key, WindowEvent};
        let (p, eventi, _) = pannello_garage();
        fuoco_sul_garage(&p);
        p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Space.into() });
        slint::platform::update_timers_and_animations();
        assert_eq!(eventi_di(&eventi), ["premuto casa cover.garage/chiudi"]);
        for _ in 0..3 {
            passa(1000);
            p.window().dispatch_event(WindowEvent::KeyPressRepeated { text: Key::Space.into() });
        }
        assert_eq!(eventi_di(&eventi).len(), 1, "la ripetizione non conta");
        passa(1100);
        assert_eq!(eventi_di(&eventi).last().map(String::as_str), Some("completato casa cover.garage/chiudi"));
        p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Space.into() });
        // Rilasciato prima dei 4 s: nulla.
        let (p, eventi, _) = pannello_garage();
        fuoco_sul_garage(&p);
        p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Space.into() });
        passa(3000);
        p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Space.into() });
        slint::platform::update_timers_and_animations();
        passa(9000);
        assert_eq!(eventi_di(&eventi), ["premuto casa cover.garage/chiudi", "rilasciato"]);
    }

    /// Il garage cambia stato a metà pressione (HA lo ha chiuso: ora il verbo è «Apri», o è «In
    /// chiusura…», o sparisce): la pressione si ferma e non c'è nessun completato, mai uno sul
    /// verbo nuovo.
    #[test]
    fn stato_cambiato_ferma_la_pressione() {
        use crate::TipoCardUi::{Delicata, Lettura};
        type Cambio = Box<dyn Fn(crate::CardUi) -> crate::CardUi>;
        let cambi: [(&str, Cambio); 3] = [
            ("verbo opposto", Box::new(|c| crate::CardUi { verbo: "Apri".into(), azione: "cover.garage/apri".into(), stato: "Chiusa".into(), ..c })),
            ("in movimento", Box::new(|c| crate::CardUi { tipo: Lettura, verbo: "".into(), azione: "".into(), stato: "In chiusura…".into(), ..c })),
            ("altra entità", Box::new(|c| crate::CardUi { id: "cover.cancello".into(), azione: "cover.cancello/chiudi".into(), ..c })),
        ];
        for (nome, cambia) in cambi {
            let (p, eventi, modello) = pannello_garage();
            premi_il_garage(&p);
            passa(1500);
            let prima = modello.row_data(0).expect("la card");
            assert_eq!(prima.tipo, Delicata);
            modello.set_row_data(0, cambia(prima));
            slint::platform::update_timers_and_animations();
            passa(9000);
            assert_eq!(eventi_di(&eventi), ["premuto casa cover.garage/chiudi", "rilasciato"], "{nome}");
        }
    }

    /// Il pannello che si chiude (o la pagina che cambia) ferma la pressione.
    #[test]
    fn pannello_chiuso_ferma_la_card_delicata() {
        let (p, eventi, _) = pannello_garage();
        premi_il_garage(&p);
        passa(1000);
        p.set_aperto(false);
        slint::platform::update_timers_and_animations();
        passa(9000);
        assert_eq!(eventi_di(&eventi), ["premuto casa cover.garage/chiudi", "rilasciato"]);
    }

    /// Il puntatore che esce dalla card a pulsante premuto annulla.
    #[test]
    fn uscita_dalla_card_delicata_annulla() {
        use slint::platform::WindowEvent;
        let (p, eventi, _) = pannello_garage();
        premi_il_garage(&p);
        passa(1500);
        p.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(5.0, 5.0) });
        slint::platform::update_timers_and_animations();
        passa(9000);
        assert_eq!(eventi_di(&eventi), ["premuto casa cover.garage/chiudi", "rilasciato"]);
    }

    /// Una card in sola lettura (garage in movimento, serratura bloccata) non ha «tieni premuto»:
    /// nessuna pressione parte, né col mouse né con Spazio.
    #[test]
    fn card_in_movimento_non_si_tiene_premuta() {
        use crate::TipoCardUi::Lettura;
        use slint::platform::{Key, WindowEvent};
        let carte = vec![crate::CardUi {
            stato: "In chiusura…".into(),
            narratore: "Garage, In chiusura…, sola lettura".into(),
            ..super::card_casa("cover.garage", "Garage", Lettura)
        }];
        let (p, eventi) = super::pannello_comandi("casa", filtri_di_prova(), carte, vec![]);
        p.on_tieni_premuto({
            let e = eventi.clone();
            move |m, az| {
                e.borrow_mut().push(format!("premuto {m} {az}"));
                false
            }
        });
        let posizione = punto_sul(&p, &elemento(&p, "Garage, In chiusura…, sola lettura"));
        p.window().dispatch_event(WindowEvent::PointerMoved { position: posizione });
        p.window().dispatch_event(WindowEvent::PointerPressed { position: posizione, button: slint::platform::PointerEventButton::Left });
        passa(5000);
        p.window().dispatch_event(WindowEvent::PointerReleased { position: posizione, button: slint::platform::PointerEventButton::Left });
        p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Space.into() });
        passa(5000);
        p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Space.into() });
        assert!(eventi_di(&eventi).is_empty(), "{:?}", eventi_di(&eventi));
    }

    /// A riposo la card delicata non muove nulla: nessuna animazione, nessun timer acceso.
    #[test]
    fn card_delicata_a_riposo_non_anima() {
        let (p, eventi, _) = pannello_garage();
        let attive = || {
            slint::platform::update_timers_and_animations();
            i_slint_core::animations::CURRENT_ANIMATION_DRIVER.with(|d| d.has_active_animations())
        };
        passa(300);
        assert!(!attive(), "a riposo nessuna animazione");
        passa(4600);
        assert!(eventi_di(&eventi).is_empty(), "il timer è spento a riposo");
        premi_il_garage(&p);
        passa(300);
        assert!(attive(), "premuta: il riempimento avanza");
        rilascia_il_garage(&p);
        passa(100);
        assert!(!attive(), "rilasciata: di nuovo nulla");
    }

    /// Col movimento ridotto il riempimento non si disegna e la card dice i secondi che restano.
    #[test]
    fn card_delicata_col_movimento_ridotto_conta_i_secondi() {
        let (p, _, _) = pannello_garage();
        p.global::<crate::Movimento>().set_ridotto(true);
        slint::platform::update_timers_and_animations();
        let riempimento = || ElementHandle::find_by_element_id(&p, "TieniPremuto::riempimento").next().expect("il riempimento").size().width;
        premi_il_garage(&p);
        passa(2000);
        assert_eq!(riempimento(), 0.0, "col movimento ridotto il riempimento non si disegna");
        passa(2100);
        rilascia_il_garage(&p);
    }

    /// Col movimento normale il riempimento avanza a metà strada a metà pressione (la card intera).
    #[test]
    fn card_delicata_si_riempie_da_sinistra() {
        let (p, _, _) = pannello_garage();
        let intero = elemento(&p, NOME_GARAGE).size().width;
        let riempimento = || ElementHandle::find_by_element_id(&p, "TieniPremuto::riempimento").next().expect("il riempimento").size().width;
        assert_eq!(riempimento(), 0.0, "a riposo nessun riempimento");
        premi_il_garage(&p);
        passa(2000);
        assert!((riempimento() - intero / 2.0).abs() <= intero * 0.06, "a metà strada è a metà della card: {} su {intero}", riempimento());
        rilascia_il_garage(&p);
        assert_eq!(riempimento(), 0.0, "al rilascio torna a zero");
    }

    // ─── Giro grafico, Task 6: Casa ───

    /// La card vera di Rust (`pagina_casa::card`) per un'entità di prova col nome dato.
    fn card_vera(e: casa_core::types::AppEntity, nome: &str) -> crate::CardUi {
        let mut p = crate::ponte::preferito(&e);
        p.nome = nome.into();
        crate::moduli::pagina_casa::card(&p, true)
    }

    const GARAGE_VERO: &str = "Garage, aperto, tieni premuto 4 secondi per chiudere";

    /// La pagina Casa con queste card (vere), come `pannello_garage`.
    fn pannello_casa_con(carte: Vec<crate::CardUi>) -> (Pannello, Eventi, std::rc::Rc<VecModel<crate::CardUi>>) {
        let (p, eventi) = super::pannello_comandi("casa", filtri_di_prova(), carte.clone(), vec![]);
        let modello = std::rc::Rc::new(VecModel::from(carte));
        p.set_comandi_card(modello.clone().into());
        let (a, b, c) = (eventi.clone(), eventi.clone(), eventi.clone());
        p.on_tieni_premuto(move |m, az| {
            a.borrow_mut().push(format!("premuto {m} {az}"));
            false
        });
        p.on_tieni_rilasciato(move || b.borrow_mut().push("rilasciato".into()));
        p.on_tieni_completato(move |m, az| c.borrow_mut().push(format!("completato {m} {az}")));
        slint::platform::update_timers_and_animations();
        (p, eventi, modello)
    }

    /// Ciò che la seconda riga della card `nome` dice adesso quando non è la riga di sempre: lo
    /// legge Narrator come descrizione della card (vuoto a riposo).
    fn riga_di(p: &Pannello, nome: &str) -> String {
        elemento(p, nome).accessible_description().map(|s| s.to_string()).unwrap_or_default()
    }

    fn mouse_sulla_card(p: &Pannello, nome: &str, premuto: bool) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let posizione = punto_sul(p, &elemento(p, nome));
        p.window().dispatch_event(WindowEvent::PointerMoved { position: posizione });
        if premuto {
            p.window().dispatch_event(WindowEvent::PointerPressed { position: posizione, button: PointerEventButton::Left });
        }
        slint::platform::update_timers_and_animations();
    }

    fn mouse_via(p: &Pannello) {
        p.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(5.0, 5.0) });
        p.window().dispatch_event(slint::platform::WindowEvent::PointerExited);
        passa(20);
    }

    fn garage_e_luce() -> Vec<crate::CardUi> {
        use crate::ponte::test::{garage, luce};
        vec![card_vera(garage("cover.garage", "open"), "Garage"), card_vera(luce("light.tavolo", false), "Tavolo")]
    }

    /// A1: al passaggio e col fuoco la seconda riga dice «Tieni premuto: Chiudi»; un clic breve
    /// mostra per 2 s «Tieni premuto 4 s per chiudere» (e Narrator lo legge); a riposo la riga di sempre.
    #[test]
    fn delicata_dice_tieni_premuto() {
        let (p, eventi, _) = pannello_casa_con(garage_e_luce());
        assert_eq!(riga_di(&p, GARAGE_VERO), "", "a riposo: la riga di sempre, stato e verbo");
        mouse_sulla_card(&p, GARAGE_VERO, false);
        assert_eq!(riga_di(&p, GARAGE_VERO), "Tieni premuto: Chiudi", "al passaggio");
        mouse_via(&p);
        assert_eq!(riga_di(&p, GARAGE_VERO), "");
        // Il clic breve: premuto e subito rilasciato.
        mouse_sulla_card(&p, GARAGE_VERO, true);
        rilascia_il_garage_vero(&p);
        assert_eq!(riga_di(&p, GARAGE_VERO), "Tieni premuto 4 s per chiudere");
        assert_eq!(elemento(&p, GARAGE_VERO).accessible_description().map(|d| d.to_string()).unwrap_or_default(), "Tieni premuto 4 s per chiudere");
        passa(1900);
        assert_eq!(riga_di(&p, GARAGE_VERO), "Tieni premuto 4 s per chiudere", "a 1,9 s c'è ancora");
        passa(200);
        assert_eq!(riga_di(&p, GARAGE_VERO), "Tieni premuto: Chiudi", "dopo 2 s torna il suggerimento (il puntatore è ancora sopra)");
        assert_eq!(eventi_di(&eventi), ["premuto casa cover.garage/chiudi", "rilasciato"], "un clic non comanda");
        // Col fuoco da tastiera (e senza puntatore).
        let (p, _, _) = pannello_casa_con(garage_e_luce());
        tasto(&p, slint::platform::Key::RightArrow);
        tasto(&p, slint::platform::Key::LeftArrow);
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&p), GARAGE_VERO);
        assert_eq!(riga_di(&p, GARAGE_VERO), "Tieni premuto: Chiudi", "col fuoco");
        // Una pressione annullata (puntatore uscito) non è un clic breve: nessun promemoria.
        let (p, _, _) = pannello_casa_con(garage_e_luce());
        mouse_sulla_card(&p, GARAGE_VERO, true);
        passa(500);
        mouse_via(&p);
        assert_eq!(riga_di(&p, GARAGE_VERO), "");
    }

    fn rilascia_il_garage_vero(p: &Pannello) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let posizione = punto_sul(p, &elemento(p, GARAGE_VERO));
        p.window().dispatch_event(WindowEvent::PointerReleased { position: posizione, button: PointerEventButton::Left });
        slint::platform::update_timers_and_animations();
    }

    /// A1: durante la pressione si vedono i secondi che restano (4, 3, 2, 1), una volta al secondo e
    /// solo durante la pressione; anche col movimento ridotto (dove il riempimento non si disegna).
    #[test]
    fn delicata_conta_i_secondi() {
        for ridotto in [false, true] {
            let (p, _, _) = pannello_casa_con(garage_e_luce());
            p.global::<crate::Movimento>().set_ridotto(ridotto);
            slint::platform::update_timers_and_animations();
            for _ in 0..3 {
                passa(1000);
                assert!(!riga_di(&p, GARAGE_VERO).contains("fra"), "a riposo nessun conto");
            }
            mouse_sulla_card(&p, GARAGE_VERO, true);
            let mut visti = vec![riga_di(&p, GARAGE_VERO)];
            for _ in 0..15 {
                passa(250);
                visti.push(riga_di(&p, GARAGE_VERO));
            }
            visti.dedup();
            assert_eq!(visti, ["Chiudo fra 4…", "Chiudo fra 3…", "Chiudo fra 2…", "Chiudo fra 1…"], "ridotto {ridotto}");
            assert_eq!(
                elemento(&p, GARAGE_VERO).accessible_description().map(|d| d.to_string()).unwrap_or_default(),
                "Chiudo fra 1…",
                "Narrator legge lo stesso conto"
            );
            if ridotto {
                let r = ElementHandle::find_by_element_id(&p, "TieniPremuto::riempimento").next().expect("il riempimento").size().width;
                assert_eq!(r, 0.0, "col movimento ridotto il riempimento non si disegna");
            }
            rilascia_il_garage_vero(&p);
            assert!(!riga_di(&p, GARAGE_VERO).contains("fra"), "rilasciata: il conto sparisce");
            passa(3000);
            assert!(!riga_di(&p, GARAGE_VERO).contains("fra"));
        }
    }

    /// A1: l'esito prende il posto della seconda riga, anche su una card diventata lettura.
    #[test]
    fn delicata_dice_l_esito_sulla_card() {
        use crate::moduli::pagina_casa::{con_esito, esito_inviato, ESITO_NON_PARTITO};
        use crate::ponte::test::garage;
        let base = card_vera(garage("cover.garage", "open"), "Garage");
        let (p, _, m) = pannello_casa_con(vec![con_esito(base.clone(), esito_inviato("chiudi"), false)]);
        let nome = "Garage, aperto, tieni premuto 4 secondi per chiudere, chiusura inviata";
        assert_eq!(riga_di(&p, nome), "Chiusura inviata");
        m.set_row_data(0, con_esito(base, ESITO_NON_PARTITO, true));
        slint::platform::update_timers_and_animations();
        assert_eq!(riga_di(&p, "Garage, aperto, tieni premuto 4 secondi per chiudere, non partito, riprova"), "Non partito, riprova");
    }

    /// A29: una card non disponibile è di testo (non un interruttore), attenuata e dice «non disponibile».
    #[test]
    fn non_disponibile_attenuata() {
        use crate::ponte::test::{luce, luce_non_disponibile};
        let carte = vec![card_vera(luce_non_disponibile("light.e"), "Lampada"), card_vera(luce("light.b", false), "Tavolo")];
        let (p, _) = super::pannello_comandi("casa", filtri_di_prova(), carte, vec![]);
        let fuori = elemento(&p, "Lampada, non disponibile");
        assert_eq!(fuori.accessible_role(), Some(AccessibleRole::Text), "nessun ruolo di interruttore");
        assert_eq!(elemento(&p, "Tavolo, Spenta").accessible_role(), Some(AccessibleRole::Switch));
    }

    /// A28: il nome tagliato nella vista resta intero per Narrator.
    #[test]
    fn nome_sola_lettura_intero_per_narrator() {
        use crate::ponte::test::sensore;
        let t = card_vera(sensore("sensor.t", "21.5", Some("°C")), "Temperatura soggiorno");
        assert_eq!(t.nome.as_str(), "Soggiorno");
        let (p, _) = super::pannello_comandi("casa", filtri_di_prova(), vec![t], vec![]);
        assert!(elemento(&p, "Temperatura soggiorno, 21,5°, sola lettura").accessible_role() == Some(AccessibleRole::Text));
    }

    /// A23: la griglia che scorre sfuma in fondo come la Coda; senza altro sotto non c'è.
    #[test]
    fn griglia_che_scorre_sfuma_in_fondo() {
        use crate::TipoCardUi::Interruttore;
        let molte: Vec<_> = (0..18).map(|i| super::card_casa(&format!("light.l{i}"), &format!("Luce {i}"), Interruttore)).collect();
        let (p, _) = super::pannello_comandi("casa", filtri_di_prova(), molte, vec![]);
        slint::platform::update_timers_and_animations();
        let sfuma = || ElementHandle::find_by_element_id(&p, "ImpiantoComandi::sfumatura").count();
        assert_eq!(sfuma(), 1, "altro sotto: la sfumatura");
        let (p2, _) = super::pannello_comandi("casa", filtri_di_prova(), card_di_prova(), vec![]);
        assert_eq!(ElementHandle::find_by_element_id(&p2, "ImpiantoComandi::sfumatura").count(), 0, "tutto in vista: nessuna sfumatura");
    }

    /// A6: aperta Casa dalla barra, il primo Tab va al filtro scelto, poi alle card.
    #[test]
    fn tab_entra_nella_pagina() {
        use slint::platform::Key;
        let (p, _) = pannello_casa();
        // Tab dalle card alle schede, poi si sceglie «Casa» con Invio.
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::Tab);
        for _ in 0..6 {
            if etichetta_col_fuoco(&p).contains("Casa") {
                break;
            }
            tasto(&p, Key::RightArrow);
        }
        assert!(etichetta_col_fuoco(&p).contains("Casa"), "la scheda Casa: {}", etichetta_col_fuoco(&p));
        tasto(&p, Key::Return);
        assert_eq!(p.get_vista(), "casa");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Preferiti", "il primo Tab entra nel filtro scelto");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Divano, Accesa, 80 %", "poi le card");
    }

    /// A6 (ramo clic): un clic sulla scheda della barra porta il primo Tab nel corpo della pagina,
    /// sul filtro scelto, non sulla ricerca.
    #[test]
    fn clic_sulla_scheda_poi_tab_entra_nella_pagina() {
        use slint::platform::{Key, PointerEventButton};
        let (p, _) = pannello_casa();
        tasto(&p, Key::RightArrow);
        let scheda = i_slint_backend_testing::ElementQuery::from_root(&p)
            .match_descendants()
            .match_accessible_role(AccessibleRole::Tab)
            .find_all()
            .into_iter()
            .find(|e| e.accessible_label().is_some_and(|l| l.contains("Casa") && l.contains("scheda")))
            .expect("la scheda Casa");
        scheda.mock_single_click(PointerEventButton::Left);
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_vista(), "casa");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Preferiti", "il primo Tab dopo il clic entra nel filtro scelto");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Divano, Accesa, 80 %");
    }

    /// Dal fuori servizio (fuoco sul secondo pulsante) alla pagina piena l'anello riparte dalla prima
    /// card, non dalla seconda.
    #[test]
    fn dal_fuori_servizio_alla_pagina_piena_il_fuoco_riparte() {
        use crate::{StatoPaginaUi, TipoStatoPaginaUi};
        use slint::platform::Key;
        let (p, _) = pannello_casa();
        p.set_comandi_stato(StatoPaginaUi {
            tipo: TipoStatoPaginaUi::FuoriServizio,
            azione_id: "casa.riprova".into(),
            azione_testo: "Riprova".into(),
            azione2_id: "casa.impostazioni".into(),
            azione2_testo: "Impostazioni della casa".into(),
            ..Default::default()
        });
        slint::platform::update_timers_and_animations();
        tasto(&p, Key::LeftArrow);
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Impostazioni della casa");
        p.set_comandi_stato(StatoPaginaUi { tipo: TipoStatoPaginaUi::Pieno, ..Default::default() });
        slint::platform::update_timers_and_animations();
        p.set_comandi_lato(1);
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_comandi_fuoco(), 0, "il pulsante non è l'indice di una card");
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::LeftArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Divano, Accesa, 80 %");
    }

    /// La card col fuoco si porta in vista sopra la sfumatura, non sotto.
    #[test]
    fn la_sfumatura_non_copre_la_card_col_fuoco() {
        use crate::TipoCardUi::Interruttore;
        use slint::platform::Key;
        let molte: Vec<_> = (0..18).map(|i| super::card_casa(&format!("light.l{i}"), &format!("Luce {i}"), Interruttore)).collect();
        let (p, _) = super::pannello_comandi("casa", filtri_di_prova(), molte, vec![]);
        tasto(&p, Key::RightArrow);
        tasto(&p, Key::LeftArrow);
        for passo in 0..5 {
            slint::platform::update_timers_and_animations();
            let card = elemento(&p, &etichetta_col_fuoco(&p));
            let (_, _, _, fondo) = rettangolo(&card);
            if let Some(sfuma) = ElementHandle::find_by_element_id(&p, "ImpiantoComandi::sfumatura").next() {
                assert!(fondo <= sfuma.absolute_position().y + 0.5, "passo {passo}: la card finisce a {fondo}, la sfumatura comincia a {}", sfuma.absolute_position().y);
            }
            tasto(&p, Key::DownArrow);
        }
    }

    /// A16: fuori servizio con due pulsanti: Tab e frecce li percorrono, «Provo…» non si preme.
    #[test]
    fn fuori_servizio_con_due_pulsanti_da_tastiera() {
        use crate::{StatoPaginaUi, TipoStatoPaginaUi};
        use slint::platform::Key;
        let (p, eventi) = pannello_casa();
        p.set_comandi_stato(StatoPaginaUi {
            tipo: TipoStatoPaginaUi::FuoriServizio,
            frase: "Casa non raggiungibile da 6 min".into(),
            azione_id: "casa.riprova".into(),
            azione_testo: "Riprova".into(),
            azione2_id: "casa.impostazioni".into(),
            azione2_testo: "Impostazioni della casa".into(),
            ..Default::default()
        });
        slint::platform::update_timers_and_animations();
        // Il primo tasto accende l'anello sul primo pulsante; → passa al secondo.
        tasto(&p, Key::LeftArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Riprova");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Impostazioni della casa");
        tasto(&p, Key::Return);
        assert_eq!(eventi_di(&eventi).last().map(String::as_str), Some("azione-pagina casa casa.impostazioni"));
        tasto(&p, Key::LeftArrow);
        tasto(&p, Key::Return);
        assert_eq!(eventi_di(&eventi).last().map(String::as_str), Some("azione-pagina casa casa.riprova"));
        let prima = eventi_di(&eventi).len();
        p.set_comandi_stato(StatoPaginaUi {
            tipo: TipoStatoPaginaUi::FuoriServizio,
            azione_id: "casa.riprova".into(),
            azione_testo: "Provo…".into(),
            azione_occupata: true,
            ..Default::default()
        });
        slint::platform::update_timers_and_animations();
        tasto(&p, Key::Return);
        assert_eq!(eventi_di(&eventi).len(), prima, "«Provo…» non si preme");
    }

    /// Le foto della Casa con un garage, un cancello e una serratura finti (100 % e 175 %), a riposo e
    /// col garage a metà pressione, nella cartella di `FOTO_DELICATE`. Non gira nella suite:
    /// `FOTO_DELICATE=<cartella> cargo test foto_della_casa_delicata -- --ignored`.
    // `image` è una dipendenza solo di Windows (icona della tray).
    #[cfg(windows)]
    #[test]
    #[ignore = "scrive le foto del rapporto: si lancia a mano con FOTO_DELICATE"]
    fn foto_della_casa_delicata() {
        use crate::TipoCardUi::{Delicata, Lettura};
        use slint::platform::WindowEvent;
        let Some(cartella) = std::env::var_os("FOTO_DELICATE") else { return };
        super::piattaforma_che_disegna();
        let delicata = |id: &str, nome: &str, stato: &str, verbo: &str| {
            let chiave = verbo.to_lowercase();
            let infinito = if verbo == "Apri" { "aprire" } else { "chiudere" };
            crate::CardUi {
                stato: stato.into(),
                verbo: verbo.into(),
                azione: format!("{id}/{chiave}").into(),
                narratore: format!("{nome}, {}, tieni premuto 4 secondi per {infinito}", stato.to_lowercase()).into(),
                ..super::card_casa(id, nome, Delicata)
            }
        };
        let lettura = |id: &str, nome: &str, stato: &str| crate::CardUi {
            stato: stato.into(),
            narratore: format!("{nome}, {stato}, sola lettura").into(),
            ..super::card_casa(id, nome, Lettura)
        };
        let carte = vec![
            delicata("cover.garage", "Garage", "Aperta", "Chiudi"),
            delicata("cover.cancello", "Cancello", "Chiusa", "Apri"),
            delicata("lock.porta", "Porta d'ingresso", "Chiusa", "Apri"),
            delicata("lock.cantina", "Porta della cantina", "Aperta", "Chiudi"),
            lettura("cover.garage2", "Garage nuovo", "In apertura…"),
            lettura("lock.studio", "Porta dello studio", "Bloccata"),
        ];
        // Sei card: due righe, tutte in vista (con una terza riga la pagina scorre e il riempimento
        // della prova non si vede: dubbio nel rapporto).
        let (p, eventi) = super::pannello_comandi("casa", filtri_di_prova(), carte, vec![]);
        let e = eventi.clone();
        p.on_tieni_premuto(move |m, az| {
            e.borrow_mut().push(format!("premuto {m} {az}"));
            false
        });
        let e = eventi.clone();
        p.on_tieni_rilasciato(move || e.borrow_mut().push("rilasciato".into()));
        let logica = p.window().size().to_logical(p.window().scale_factor());
        let scatta = |p: &Pannello, nome: &str| {
            let foto = p.window().take_snapshot().expect("il disegno del pannello");
            let (l, a) = (foto.width(), foto.height());
            let byte: Vec<u8> = foto.as_slice().iter().flat_map(|px| [px.r, px.g, px.b, px.a]).collect();
            image::save_buffer(std::path::Path::new(&cartella).join(nome), &byte, l, a, image::ExtendedColorType::Rgba8).expect("foto scritta");
        };
        for (scala, suffisso) in [(1.0_f32, "100"), (1.75, "175")] {
            if scala != 1.0 {
                p.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scala });
                p.window().set_size(slint::PhysicalSize::new((logica.width * scala).round() as u32, (logica.height * scala).round() as u32));
                p.global::<crate::Tema>().set_scala(scala);
            }
            passa(400);
            // Il garage tenuto premuto a metà (2 s su 4): la pressione prima di ogni disegno, perché
            // l'animazione del riempimento nasce alla prima lettura (come nelle foto del Task 6).
            let (x, y) = centro(&elemento(&p, "Garage, aperta, tieni premuto 4 secondi per chiudere"));
            let posizione = slint::LogicalPosition::new(x, y);
            p.window().dispatch_event(WindowEvent::PointerMoved { position: posizione });
            p.window().dispatch_event(WindowEvent::PointerPressed { position: posizione, button: slint::platform::PointerEventButton::Left });
            slint::platform::update_timers_and_animations();
            passa(2000);
            let riempito = ElementHandle::find_by_element_id(&p, "TieniPremuto::riempimento").map(|r| r.size().width).fold(0.0_f32, f32::max);
            assert!(riempito > 10.0, "il riempimento è a metà a 2 s: {riempito}; eventi {:?}; ridotto {}", eventi_di(&eventi), p.global::<crate::Movimento>().get_ridotto());
            scatta(&p, &format!("casa-tieni-{suffisso}.png"));
            p.window().dispatch_event(WindowEvent::PointerReleased { position: posizione, button: slint::platform::PointerEventButton::Left });
            passa(100);
            scatta(&p, &format!("casa-{suffisso}.png"));
        }
    }

    /// A riposo il componente non muove nulla: nessuna animazione in corso né timer acceso;
    /// mentre è premuto sì, e dopo il rilascio di nuovo no.
    #[test]
    fn a_riposo_nessuna_animazione() {
        let (p, eventi) = pannello_delicato();
        // Come a ogni fotogramma: si legge il valore (è la lettura che dichiara l'animazione) e
        // gira un giro di animazioni; se ne resta una, sta ancora andando.
        let attive = || {
            let _ = riempimento(&p);
            slint::platform::update_timers_and_animations();
            i_slint_core::animations::CURRENT_ANIMATION_DRIVER.with(|d| d.has_active_animations())
        };
        assert!(!attive(), "al primo fotogramma nessuna animazione");
        // I tempi stanno sotto i 4600 ms del battito degli occhi, l'unica altra animazione del
        // pannello (un battito in corso sarebbe preso per una nostra).
        passa(2000);
        assert!(!attive(), "a riposo nessuna animazione in corso");
        // Un `Timer` acceso a riposo scatterebbe da solo (a 4050 ms) e direbbe «completato».
        passa(2100);
        assert!(eventi_di(&eventi).is_empty(), "a riposo il timer è spento: {:?}", eventi_di(&eventi));
        premi_col_mouse(&p);
        passa(300);
        assert!(attive(), "premuto: il riempimento avanza");
        rilascia_il_mouse(&p);
        passa(100);
        assert!(!attive(), "rilasciato: di nuovo nulla in corso");
        passa(20_000);
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi", "rilasciato"], "rilasciato: il timer è spento");
        // Dopo il completato il timer non ricomincia da solo (una tantum).
        premi_col_mouse(&p);
        passa(4100);
        passa(20_000);
        let completati = eventi_di(&eventi).iter().filter(|e| e.starts_with("completato")).count();
        assert_eq!(completati, 1, "completato una sola volta, il timer non si ripete");
    }

    /// Il timer del componente non scende mai sotto i 4000 ms (Rust vuole 4 s pieni: il cuscinetto
    /// sta qui, 4050 ms): a 4000 ms non è ancora scattato, subito dopo sì.
    #[test]
    fn timer_del_tieni_non_scatta_prima_di_4_s() {
        let (p, eventi) = pannello_delicato();
        premi_col_mouse(&p);
        passa(3990);
        assert_eq!(eventi_di(&eventi), ["premuto casa garage.chiudi"], "a 3,99 s nessun completato");
        passa(10);
        assert_eq!(eventi_di(&eventi).len(), 1, "a 4,000 s ancora no: c'è il cuscinetto");
        passa(100);
        assert_eq!(eventi_di(&eventi).last().map(String::as_str), Some("completato casa garage.chiudi"));
        // E il sorgente dichiara un intervallo di almeno 4000 ms.
        let tieni = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/guscio/tieni.slint")).expect("tieni.slint");
        let dopo_timer = tieni.split("Timer {").nth(1).expect("un Timer");
        let ms: u32 = dopo_timer
            .split("interval:")
            .nth(1)
            .and_then(|r| r.trim_start().split("ms").next())
            .and_then(|n| n.trim().parse().ok())
            .expect("interval in ms");
        assert!(ms >= 4000, "il timer del tieni premuto dura {ms} ms: meno di 4000 abbassa la guardia");
    }

    /// Giro grafico, Task 9: le Impostazioni coi componenti comuni, i colori di stato, le parole
    /// neutre e il nome «Agenti».
    mod impostazioni_giro_grafico {
        use super::{
            ha_il_colore, rgb_del_token, scheda_collegamenti, tasto_finestra, con_modificatori_finestra, FinestraImpostazioni,
        };
        use super::{elemento, piattaforma_di_prova};
        use crate::{AmbienteUi, RigaDispositivoUi, TipoRigaUi, TonoUi};
        use i_slint_backend_testing::{AccessibleRole, ElementHandle};
        use slint::platform::{Key, PointerEventButton, WindowEvent};
        use slint::{ComponentHandle, ModelRc, VecModel};

        const SEZIONI: [&str; 8] = ["Casa", "Dispositivi", "Collegamenti", "Isola", "Agenti", "Sistema", "Informazioni", "Avvisi"];

        fn finestra(sezione: i32) -> FinestraImpostazioni {
            piattaforma_di_prova();
            let f = FinestraImpostazioni::new().expect("impostazioni");
            f.set_sezione(sezione);
            f.show().expect("impostazioni mostrate nel backend di prova");
            f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
            f
        }

        /// Il nome accessibile dell'elemento col fuoco, o del primo suo antenato che ne ha uno.
        fn etichetta_fuoco(f: &FinestraImpostazioni) -> String {
            use i_slint_core::accessibility::AccessibleStringProperty;
            use i_slint_core::item_tree::ParentItemTraversalMode;
            let mut corrente = i_slint_core::window::WindowInner::from_pub(f.window()).focus_item.borrow().upgrade();
            while let Some(item) = corrente {
                if let Some(e) = item.accessible_string_property(AccessibleStringProperty::Label).filter(|e| !e.is_empty()) {
                    return e.to_string();
                }
                corrente = item.parent_item(ParentItemTraversalMode::StopAtPopups);
            }
            String::new()
        }

        fn anelli(f: &FinestraImpostazioni) -> usize {
            ElementHandle::find_by_element_type_name(f, "Anello").count()
        }

        fn clic(f: &FinestraImpostazioni, e: &ElementHandle) {
            let (pos, lato) = (e.absolute_position(), e.size());
            let centro = slint::LogicalPosition::new(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
            // Un puntatore che arriva (due movimenti, come un mouse vero): i pulsanti che chiedono
            // il movimento (le conferme) valgono solo dopo.
            f.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(centro.x - 3.0, centro.y) });
            f.window().dispatch_event(WindowEvent::PointerMoved { position: centro });
            f.window().dispatch_event(WindowEvent::PointerPressed { position: centro, button: PointerEventButton::Left });
            f.window().dispatch_event(WindowEvent::PointerReleased { position: centro, button: PointerEventButton::Left });
        }

        fn case(toni: &[(&str, TonoUi)]) -> ModelRc<AmbienteUi> {
            ModelRc::new(VecModel::from(
                toni.iter()
                    .map(|(nome, tono)| AmbienteUi {
                        id: (*nome).into(),
                        nome: (*nome).into(),
                        url: "casa.esempio.lan:8123".into(),
                        stato: "stato".into(),
                        tono: *tono,
                        attivo: false,
                        collegato: false,
                    })
                    .collect::<Vec<_>>(),
            ))
        }

        /// Le sezioni sono `Filtro` coi loro segni: schede con nome, posizione e selezione, alte
        /// 32; una per sezione, senza un secondo elemento accessibile dentro.
        #[test]
        fn sezioni_sono_filtri() {
            let f = finestra(0);
            let filtri: Vec<_> = ElementHandle::find_by_element_type_name(&f, "Filtro").collect();
            assert_eq!(filtri.len(), 8, "un Filtro per sezione");
            // Task 11b: il posto è quello mostrato (Isola, Avvisi dal Task 5 di H2, Agenti, Casa,
            // Dispositivi, Collegamenti, Sistema, Informazioni); la scelta (finestra(0)) è Casa.
            let mostrate = ["Isola", "Avvisi", "Agenti", "Casa", "Dispositivi", "Collegamenti", "Sistema", "Informazioni"];
            for (i, nome) in mostrate.iter().enumerate() {
                let e = elemento(&f, nome);
                assert_eq!(e.accessible_role(), Some(AccessibleRole::Tab), "{nome}");
                assert_eq!((e.accessible_item_index(), e.accessible_item_count()), (Some(i), Some(8)), "{nome}");
                assert_eq!(e.accessible_item_selected(), Some(*nome == "Casa"), "{nome}");
                let schede = ElementHandle::find_by_accessible_label(&f, nome).filter(|e| e.accessible_role() == Some(AccessibleRole::Tab)).count();
                assert_eq!(schede, 1, "«{nome}»: una scheda sola, non due una dentro l'altra");
                assert!(e.size().height >= 32.0, "{nome}: bersaglio alto {}", e.size().height);
            }
            for filtro in &filtri {
                assert_eq!(filtro.size().height, 32.0, "il Filtro è alto 32");
            }
            let sezione = super::super::componente_slint("impostazioni.slint", "Sezione");
            assert!(sezione.contains("Filtro {") && sezione.contains("icona:"), "Sezione disegna un Filtro con l'icona");
            assert!(!sezione.contains("Tema.g3") && !sezione.contains("Tema.g2"), "niente pillola disegnata a mano");
        }

        #[test]
        fn sezione_si_chiama_agenti() {
            let f = finestra(4);
            let agenti = elemento(&f, "Agenti");
            assert_eq!(agenti.accessible_role(), Some(AccessibleRole::Tab));
            assert_eq!((agenti.accessible_item_index(), agenti.accessible_item_selected()), (Some(2), Some(true)), "terzo posto mostrato, dopo Avvisi");
            assert!(ElementHandle::find_by_accessible_label(&f, "Claude").next().is_none(), "nessuna sezione «Claude»");
            // La sezione si chiama Agenti, il suo contenuto no: il blocco resta «CLAUDE CODE».
            assert!(ElementHandle::find_by_accessible_label(&f, "CLAUDE CODE").next().is_some());
        }

        /// UX A7: entrando nella colonna delle sezioni il fuoco va sulla sezione scelta e la segue
        /// (↑ e ↓ cambiano sezione e il fuoco con lei); Tab ne esce senza passare per le altre.
        #[test]
        fn fuoco_sulla_sezione_scelta() {
            let f = finestra(3);
            tasto_finestra(&f, Key::Tab);
            assert_eq!(etichetta_fuoco(&f), "Isola", "il primo Tab entra sulla sezione scelta");
            // Task 11b: le frecce vanno nell'ordine mostrato (Isola, Avvisi, Agenti, Casa…).
            tasto_finestra(&f, Key::DownArrow);
            assert_eq!((f.get_sezione(), etichetta_fuoco(&f).as_str()), (8, "Avvisi"), "↓: la sezione e il fuoco");
            tasto_finestra(&f, Key::DownArrow);
            assert_eq!((f.get_sezione(), etichetta_fuoco(&f).as_str()), (4, "Agenti"));
            tasto_finestra(&f, Key::UpArrow);
            tasto_finestra(&f, Key::UpArrow);
            assert_eq!((f.get_sezione(), etichetta_fuoco(&f).as_str()), (3, "Isola"));
            // Ai capi non si esce.
            for _ in 0..5 {
                tasto_finestra(&f, Key::UpArrow);
            }
            assert_eq!((f.get_sezione(), etichetta_fuoco(&f).as_str()), (3, "Isola"));
            // Tab esce dalla colonna: non passa per le altre sezioni.
            tasto_finestra(&f, Key::Tab);
            assert!(!SEZIONI.contains(&etichetta_fuoco(&f).as_str()), "fuori dalla colonna: {}", etichetta_fuoco(&f));
            // Invio e Spazio sulla sezione scelta non cambiano nulla; il clic sì.
            con_modificatori_finestra(&f, &[Key::Shift], Key::Tab);
            assert_eq!(etichetta_fuoco(&f), "Isola");
            tasto_finestra(&f, Key::Return);
            assert_eq!(f.get_sezione(), 3);
            clic(&f, &elemento(&f, "Sistema"));
            assert_eq!(f.get_sezione(), 5, "il clic sceglie");
        }

        /// I campi sono `CampoTesto`: alti 40, bordo 1,5 px sul pixel fisico (`campo-bordo`).
        #[test]
        fn campi_40_bordo_netto() {
            let f = finestra(0);
            elemento(&f, "Aggiungi una casa").invoke_accessible_default_action();
            let campi: Vec<_> = ElementHandle::find_by_element_type_name(&f, "CampoTesto").collect();
            assert_eq!(campi.len(), 3, "nome, indirizzo e token");
            for c in &campi {
                assert_eq!(c.size().height, 40.0, "campo alto 40");
            }
            let tema = super::super::tema_slint();
            assert!(tema.contains("out property <length> campo-bordo: sul-pixel(1.5px);"), "bordo sul pixel fisico");
            let campo = super::super::componente_slint("componenti.slint", "CampoTesto");
            assert!(campo.contains("Tema.campo-bordo"), "la casella usa il token");
            let codice = super::super::impostazioni_slint();
            assert!(!codice.contains("component Campo "), "nessun campo fatto in casa");
        }

        /// Il pallino di `Stato` dice «fatto», «aspetta» o «errore» col colore del suo stato.
        #[test]
        fn pallino_dello_stato_ha_i_colori_di_stato() {
            super::super::piattaforma_che_disegna();
            let f = FinestraImpostazioni::new().expect("impostazioni");
            f.show().expect("mostrate");
            f.set_ambienti(case(&[("Uno", TonoUi::Ok), ("Due", TonoUi::Attesa), ("Tre", TonoUi::Errore)]));
            let foto = f.window().take_snapshot().expect("il disegno delle impostazioni");
            let scala = foto.width() as f32 / f.window().size().to_logical(f.window().scale_factor()).width;
            let righe: Vec<_> = ElementHandle::find_by_element_id(&f, "FinestraImpostazioni::riga-ambiente").collect();
            assert_eq!(righe.len(), 3);
            let (fatto, aspetta, errore) = (rgb_del_token("fatto"), rgb_del_token("aspetta"), rgb_del_token("errore"));
            for (riga, atteso, altri) in [(&righe[0], fatto, [aspetta, errore]), (&righe[1], aspetta, [fatto, errore]), (&righe[2], errore, [fatto, aspetta])] {
                let (p, d) = (riga.absolute_position(), riga.size());
                let r = (p.x, p.y, p.x + d.width, p.y + d.height);
                assert!(ha_il_colore(&foto, scala, r, atteso), "il pallino ha il colore dello stato {atteso:?}");
                for altro in altri {
                    assert!(!ha_il_colore(&foto, scala, r, altro), "e non {altro:?}");
                }
            }
        }

        /// «Le sessioni compaiono nella pillola, coi permessi da decidere» (UX A21), il commutatore
        /// «Mostra l'icona nell'area di notifica» e «Da aggiornare» con la riga del motivo (A27, A30).
        #[test]
        fn parole_neutre() {
            let f = finestra(4);
            let ce = |f: &FinestraImpostazioni, nome: &str| ElementHandle::find_by_accessible_label(f, nome).next().is_some();
            let frase = ElementHandle::find_by_accessible_label(&f, "Le sessioni compaiono nella pillola, coi permessi da decidere.");
            assert_eq!(frase.count(), 1, "la frase neutra (non «da consentire», non «di Claude Code»)");
            assert!(!ElementHandle::find_by_accessible_label(&f, "Le sessioni di Claude Code compaiono nella pillola, coi permessi da consentire.").next().is_some());
            // Da aggiornare: lo stato e, sotto, il motivo.
            f.set_claude_stato("Da aggiornare".into());
            f.set_claude_collegato(true);
            f.set_claude_da_aggiornare(true);
            assert!(!ce(&f, "Le voci non corrispondono più"), "senza motivo nessuna riga");
            f.set_claude_motivo("Le voci non corrispondono più".into());
            let stato = elemento(&f, "Da aggiornare");
            let motivo = elemento(&f, "Le voci non corrispondono più");
            assert!(motivo.absolute_position().y >= stato.absolute_position().y + stato.size().height - 1.0, "il motivo sta sotto lo stato");
            // Sistema.
            f.set_sezione(5);
            assert!(ce(&f, "Mostra l'icona nell'area di notifica"), "il nuovo nome");
            assert!(!ce(&f, "Mostra icona nella barra"), "il vecchio non c'è più");
        }

        /// Le stelle dei preferiti sono bianche e piene, non gialle (il giallo `#fcd34d` di un
        /// dispositivo acceso, non di un preferito).
        #[test]
        fn stelle_bianche() {
            super::super::piattaforma_che_disegna();
            let f = FinestraImpostazioni::new().expect("impostazioni");
            f.set_sezione(1);
            f.show().expect("mostrate");
            let riga = |id: &str, tipo, chiave: &str, nome: &str, preferito| RigaDispositivoUi {
                id: id.into(),
                tipo,
                chiave: chiave.into(),
                area: "cucina".into(),
                nome: nome.into(),
                icona: 6,
                preferito,
                ..Default::default()
            };
            f.set_righe_dispositivi(ModelRc::new(VecModel::from(vec![
                riga("h:", TipoRigaUi::TestataPreferiti, "__preferiti__", "Preferiti · 1", false),
                riga("d:light.a", TipoRigaUi::Dispositivo, "light.a", "Luce A", true),
            ])));
            let foto = f.window().take_snapshot().expect("il disegno delle impostazioni");
            let scala = foto.width() as f32 / f.window().size().to_logical(f.window().scale_factor()).width;
            let (bianco, giallo) = ((255, 255, 255), (0xfc, 0xd3, 0x4d));
            // La stella del dispositivo (il pulsante) e quella della testata (a destra del comprimi).
            let (p, d) = (elemento(&f, "Togli «Luce A» dai preferiti").absolute_position(), elemento(&f, "Togli «Luce A» dai preferiti").size());
            let stella = (p.x, p.y, p.x + d.width, p.y + d.height);
            assert!(ha_il_colore(&foto, scala, stella, bianco), "stella del dispositivo bianca");
            assert!(!ha_il_colore(&foto, scala, stella, giallo), "e non gialla");
            let comprimi = elemento(&f, "Comprimi «Preferiti · 1»");
            let (p, d) = (comprimi.absolute_position(), comprimi.size());
            let testata = (p.x + d.width, p.y, p.x + d.width + 36.0, p.y + d.height);
            assert!(ha_il_colore(&foto, scala, testata, bianco), "stella della testata bianca");
            assert!(!ha_il_colore(&foto, scala, testata, giallo), "e non gialla");
        }

        /// I pulsanti d'icona di Dispositivi e Collegamenti sono bersagli da 32.
        #[test]
        fn pulsanti_d_icona_da_32() {
            let f = finestra(1);
            let riga = |id: &str, tipo, chiave: &str, nome: &str| RigaDispositivoUi {
                id: id.into(),
                tipo,
                chiave: chiave.into(),
                area: "cucina".into(),
                nome: nome.into(),
                icona: 6,
                su: true,
                giu: true,
                puo_icona: tipo == TipoRigaUi::TestataStanza,
                ..Default::default()
            };
            f.set_righe_dispositivi(ModelRc::new(VecModel::from(vec![
                riga("s:cucina", TipoRigaUi::TestataStanza, "cucina", "Cucina"),
                riga("d:light.a", TipoRigaUi::Dispositivo, "light.a", "Luce A"),
            ])));
            for nome in ["Comprimi «Cucina»", "Cambia icona di «Cucina»", "Sposta su «Cucina»", "Sposta giù «Luce A»", "Aggiungi «Luce A» ai preferiti", "Nascondi «Luce A»"] {
                let d = elemento(&f, nome).size();
                assert!(d.width >= 32.0 && d.height >= 32.0, "«{nome}» è {}×{}", d.width, d.height);
            }
            let (c, _) = scheda_collegamenti();
            for nome in ["Sposta su «NAS»", "Modifica «NAS»", "Rimuovi «NAS»…"] {
                let d = elemento(&c, nome).size();
                assert!(d.width >= 32.0 && d.height >= 32.0, "«{nome}» è {}×{}", d.width, d.height);
            }
        }

        /// `Interruttore.con-tastiera` in uso: gli interruttori delle Impostazioni sono interruttori
        /// a sé (ruolo `switch`, Tab, Spazio, anello da tastiera), con un bersaglio di almeno 32.
        #[test]
        fn interruttori_con_tastiera() {
            let f = finestra(5);
            let chiamate = std::rc::Rc::new(std::cell::RefCell::new(Vec::<bool>::new()));
            let c = chiamate.clone();
            f.on_cambia_avvio(move |si| c.borrow_mut().push(si));
            let interruttore = ElementHandle::find_by_accessible_label(&f, "Avvia con il sistema")
                .find(|e| e.accessible_role() == Some(AccessibleRole::Switch))
                .expect("interruttore");
            let d = interruttore.size();
            assert!(d.width >= 32.0 && d.height >= 32.0, "bersaglio {}×{}", d.width, d.height);
            // Tab: prima la sezione, poi l'interruttore; l'anello c'è solo sull'elemento col fuoco.
            tasto_finestra(&f, Key::Tab);
            assert_eq!(etichetta_fuoco(&f), "Sistema");
            tasto_finestra(&f, Key::Tab);
            assert_eq!(etichetta_fuoco(&f), "Avvia con il sistema", "Tab raggiunge l'interruttore");
            assert_eq!(anelli(&f), 1, "l'anello dell'interruttore");
            tasto_finestra(&f, Key::Space);
            assert_eq!(*chiamate.borrow(), [true], "Spazio lo commuta");
            assert_eq!(interruttore.accessible_checked(), Some(true));
            tasto_finestra(&f, Key::Return);
            assert_eq!(*chiamate.borrow(), [true, false], "Invio anche");
            // Col mouse: commuta ma non lascia l'anello (il clic non dà il fuoco).
            con_modificatori_finestra(&f, &[Key::Shift], Key::Tab);
            assert_eq!(etichetta_fuoco(&f), "Sistema");
            clic(&f, &interruttore);
            assert_eq!(*chiamate.borrow(), [true, false, true], "il clic lo commuta");
            assert_eq!(anelli(&f), 1, "solo l'anello della sezione: il clic non ne aggiunge");
            // Il bersaglio è più grande del disegno (20 di altezza): un clic 2 px sotto il bordo
            // alto del bersaglio, fuori dal disegno, commuta lo stesso.
            let (p, d) = (interruttore.absolute_position(), interruttore.size());
            let alto = slint::LogicalPosition::new(p.x + d.width / 2.0, p.y + 2.0);
            f.window().dispatch_event(WindowEvent::PointerMoved { position: alto });
            f.window().dispatch_event(WindowEvent::PointerPressed { position: alto, button: PointerEventButton::Left });
            f.window().dispatch_event(WindowEvent::PointerReleased { position: alto, button: PointerEventButton::Left });
            assert_eq!(chiamate.borrow().len(), 4, "il clic sul margine del bersaglio commuta");
        }

        /// I1: il fuoco dato dal modulo che si apre porta l'anello solo se l'ultimo gesto era da
        /// tastiera: aperto col mouse niente anello, aperto con Invio sì.
        #[test]
        fn modulo_aperto_col_mouse_senza_anello_da_tastiera_con() {
            // Col mouse.
            let f = finestra(0);
            clic(&f, &elemento(&f, "Aggiungi una casa"));
            slint::platform::update_timers_and_animations();
            assert!(ElementHandle::find_by_accessible_label(&f, "NUOVA CASA").next().is_some(), "il modulo è aperto");
            assert_eq!(etichetta_fuoco(&f), "Nome");
            assert_eq!(anelli(&f), 0, "aperto col mouse: il cursore c'è, l'anello no");
            // Con la tastiera: Tab fino al pulsante, Invio.
            let f = finestra(0);
            tasto_finestra(&f, Key::Tab);
            tasto_finestra(&f, Key::Tab);
            assert_eq!(etichetta_fuoco(&f), "Aggiungi una casa");
            tasto_finestra(&f, Key::Return);
            slint::platform::update_timers_and_animations();
            assert!(ElementHandle::find_by_accessible_label(&f, "NUOVA CASA").next().is_some(), "il modulo è aperto");
            assert_eq!(etichetta_fuoco(&f), "Nome");
            assert_eq!(anelli(&f), 1, "aperto con Invio: l'anello");
            // Dopo un clic qualunque su un pulsante e un nuovo giro: di nuovo col mouse niente.
            clic(&f, &elemento(&f, "Annulla"));
            slint::platform::update_timers_and_animations();
            clic(&f, &elemento(&f, "Aggiungi una casa"));
            slint::platform::update_timers_and_animations();
            assert_eq!(anelli(&f), 0, "l'ultimo gesto è un clic");
        }

        /// Alt+Tab, Ctrl+Tab e Meta+Tab non sono il Tab del fuoco: il campo che prende il fuoco
        /// subito dopo (qui con Maiusc, per tornare a un campo) non mostra l'anello.
        #[test]
        fn tab_con_alt_ctrl_meta_non_dice_tastiera() {
            // `None` è il controllo: Tab da solo, l'anello c'è.
            // Alt non c'è: il backend di prova non lo registra fra i modificatori (winit sì); il
            // filtro su `alt` è lo stesso di quello su `control` e `meta`.
            for modificatore in [None, Some(Key::Control), Some(Key::Meta)] {
                let f = finestra(0);
                clic(&f, &elemento(&f, "Aggiungi una casa"));
                let nome = ElementHandle::find_by_accessible_label(&f, "Nome").find(|e| e.accessible_role() == Some(AccessibleRole::TextInput)).expect("campo");
                clic(&f, &nome);
                slint::platform::update_timers_and_animations();
                assert_eq!((etichetta_fuoco(&f).as_str(), anelli(&f)), ("Nome", 0));
                if let Some(m) = modificatore {
                    f.window().dispatch_event(WindowEvent::KeyPressed { text: m.into() });
                }
                f.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Tab.into() });
                slint::platform::update_timers_and_animations();
                // Slint non sposta il fuoco con Ctrl+Tab, e il rilascio di Alt+Tab va a un'altra
                // finestra: il Tab non si rilascia. Il clic su un campo non deve mostrare l'anello.
                match modificatore {
                    None => {
                        assert_eq!((etichetta_fuoco(&f).as_str(), anelli(&f)), ("Indirizzo", 1), "Tab da solo: l'anello");
                        f.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Tab.into() });
                    }
                    Some(m) => {
                        assert_eq!(anelli(&f), 0, "{m:?}+Tab non accende l'anello");
                    }
                }
                let token = ElementHandle::find_by_accessible_label(&f, "Token").find(|e| e.accessible_role() == Some(AccessibleRole::TextInput)).expect("campo");
                clic(&f, &token);
                slint::platform::update_timers_and_animations();
                assert_eq!((etichetta_fuoco(&f).as_str(), anelli(&f)), ("Token", 0), "{modificatore:?}: il clic dopo non porta l'anello");
            }
        }

        /// Col clic su una sezione la scelta passa alla finestra: la vecchia non resta con l'anello.
        #[test]
        fn clic_sulla_sezione_toglie_l_anello_alla_vecchia() {
            let f = finestra(3);
            tasto_finestra(&f, Key::Tab);
            assert_eq!(etichetta_fuoco(&f), "Isola");
            assert_eq!(anelli(&f), 1);
            clic(&f, &elemento(&f, "Sistema"));
            slint::platform::update_timers_and_animations();
            assert_eq!(f.get_sezione(), 5);
            assert!(!SEZIONI.contains(&etichetta_fuoco(&f).as_str()), "il fuoco non resta su una sezione: {}", etichetta_fuoco(&f));
            assert_eq!(anelli(&f), 0, "nessun anello sulla vecchia sezione");
            // Tab riprende dalla sezione scelta.
            tasto_finestra(&f, Key::Tab);
            assert_eq!(etichetta_fuoco(&f), "Sistema");
        }

        /// Un bianco per vista: in Casa solo con una casa da collegare, in Agenti solo l'azione di
        /// Claude Code quando c'è (altrimenti «Salva» della chiave).
        #[test]
        fn un_bianco_per_vista() {
            super::super::piattaforma_che_disegna();
            let f = FinestraImpostazioni::new().expect("impostazioni");
            f.show().expect("mostrate");
            let bianco = rgb_del_token("azione-fondo");
            // Si guarda il margine sinistro del pulsante (il testo dei grigi è bianco, ma sta più dentro).
            let margine = |e: &ElementHandle| {
                let (p, d) = (e.absolute_position(), e.size());
                (p.x + 3.0, p.y + 6.0, p.x + 8.0, p.y + d.height - 6.0)
            };
            let ha_bianco = |f: &FinestraImpostazioni, nome: &str| {
                let foto = f.window().take_snapshot().expect("disegno");
                let scala = foto.width() as f32 / f.window().size().to_logical(f.window().scale_factor()).width;
                ha_il_colore(&foto, scala, margine(&elemento(f, nome)), bianco)
            };
            // Casa: due da collegare, nessuna bianca; una sola, bianca.
            f.set_ambienti(case(&[("Uno", TonoUi::Spento), ("Due", TonoUi::Spento)]));
            let connetti: Vec<_> = ElementHandle::find_by_accessible_label(&f, "Connetti").collect();
            assert_eq!(connetti.len(), 2);
            let foto = f.window().take_snapshot().expect("disegno");
            let scala = foto.width() as f32 / f.window().size().to_logical(f.window().scale_factor()).width;
            for c in &connetti {
                assert!(!ha_il_colore(&foto, scala, margine(c), bianco), "con due case nessun «Connetti» è bianco");
            }
            f.set_ambienti(case(&[("Uno", TonoUi::Spento)]));
            assert!(ha_bianco(&f, "Connetti"), "con una casa sola «Connetti» è l'azione");
            // Agenti: Claude da collegare → bianco il suo pulsante, «Salva» grigio.
            f.set_sezione(4);
            assert!(ha_bianco(&f, "Collega Claude Code"));
            assert!(!ha_bianco(&f, "Salva"), "«Salva» è grigio quando Claude Code ha la sua azione");
            // Collegato e aggiornato: nessuna azione di Claude Code → il bianco passa alla chiave:
            // a «Prova» (Task 11b: «Salva» è spento finché la prova non riesce) e, a prova riuscita,
            // a «Salva».
            f.set_claude_collegato(true);
            assert!(ha_bianco(&f, "Prova"), "senza azione di Claude Code «Prova» è l'azione");
            assert!(!ha_bianco(&f, "Salva"), "«Salva» è spento: non è bianco");
            f.set_api_prova_riuscita(true);
            assert!(ha_bianco(&f, "Salva"), "a prova riuscita «Salva» è l'azione");
            assert!(!ha_bianco(&f, "Prova"), "e «Prova» torna grigio");
        }

        /// Nei campi l'anello compare col fuoco da tastiera (Tab) o dato dal modulo che si apre da
        /// tastiera (o da Narrator), come per ogni altro controllo; non col clic.
        #[test]
        fn anello_del_campo_solo_da_tastiera() {
            let f = finestra(0);
            elemento(&f, "Aggiungi una casa").invoke_accessible_default_action();
            slint::platform::update_timers_and_animations();
            assert_eq!(anelli(&f), 1, "aperto da Narrator (nessun clic): l'anello, come per ogni controllo");
            // Come fa il ciclo degli eventi: fra la pressione e il rilascio i `changed` girano.
            let tab = |f: &FinestraImpostazioni, maiusc: bool| {
                if maiusc {
                    f.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Shift.into() });
                }
                f.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Tab.into() });
                slint::platform::update_timers_and_animations();
                f.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Tab.into() });
                if maiusc {
                    f.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Shift.into() });
                }
                slint::platform::update_timers_and_animations();
            };
            assert_eq!(etichetta_fuoco(&f), "Nome");
            tab(&f, false);
            assert_eq!(etichetta_fuoco(&f), "Indirizzo");
            assert_eq!(anelli(&f), 1, "con Tab l'anello c'è, uno solo");
            tab(&f, true);
            assert_eq!(etichetta_fuoco(&f), "Nome");
            assert_eq!(anelli(&f), 1, "anche all'indietro");
            // Il clic su un altro campo: il fuoco ci va, l'anello no.
            let token = ElementHandle::find_by_accessible_label(&f, "Token").find(|e| e.accessible_role() == Some(AccessibleRole::TextInput)).expect("campo");
            clic(&f, &token);
            slint::platform::update_timers_and_animations();
            assert_eq!(etichetta_fuoco(&f), "Token", "il clic dà il fuoco");
            assert_eq!(anelli(&f), 0, "ma niente anello");
            // E dopo il clic, Tab riporta l'anello.
            tab(&f, true);
            assert_eq!(etichetta_fuoco(&f), "Indirizzo");
            assert_eq!(anelli(&f), 1);
            // Un clic sullo stesso campo che ha già il fuoco non cambia nulla; uno su un altro lo
            // toglie di nuovo (anche dopo un fuoco dato dal modulo).
            let nome = ElementHandle::find_by_accessible_label(&f, "Nome").find(|e| e.accessible_role() == Some(AccessibleRole::TextInput)).expect("campo");
            clic(&f, &nome);
            slint::platform::update_timers_and_animations();
            assert_eq!((etichetta_fuoco(&f).as_str(), anelli(&f)), ("Nome", 0), "il clic non mette l'anello");
        }
    }

    /// Giro grafico, Task 11b: Impostazioni ordinate per frequenza (voce 8A) e stati col personaggio
    /// con «Informazioni» come pagina «chi sono» (voce 9).
    mod giro_11b {
        use super::{
            elemento, ha_il_colore, pannello, pannello_collegamenti, piattaforma_di_prova, rgb_del_token, scheda_collegamenti, scrivi,
            sei_collegamenti, tasto_finestra, FinestraImpostazioni,
        };
        use crate::Pannello;
        use i_slint_backend_testing::{AccessibleRole, ElementHandle};
        use slint::platform::{Key, PointerEventButton, WindowEvent};
        use slint::{ComponentHandle, ModelRc, VecModel};
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        /// Le sezioni come le vede chi guarda: (nome, identificativo interno). Gli identificativi
        /// restano quelli di sempre (`SEZIONE_*`): cambia solo l'ordine in cui si mostrano.
        // H2, Task 5: «Avvisi» (8) subito dopo Isola.
        const ORDINE: [(&str, i32); 8] =
            [("Isola", 3), ("Avvisi", 8), ("Agenti", 4), ("Casa", 0), ("Dispositivi", 1), ("Collegamenti", 2), ("Sistema", 5), ("Informazioni", 6)];

        fn finestra(sezione: i32) -> FinestraImpostazioni {
            piattaforma_di_prova();
            let f = FinestraImpostazioni::new().expect("impostazioni");
            f.set_sezione(sezione);
            f.show().expect("impostazioni mostrate nel backend di prova");
            f.window().set_size(slint::LogicalSize::new(760.0, 1000.0));
            f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
            f
        }

        fn etichetta_fuoco(f: &FinestraImpostazioni) -> String {
            use i_slint_core::accessibility::AccessibleStringProperty;
            use i_slint_core::item_tree::ParentItemTraversalMode;
            let mut corrente = i_slint_core::window::WindowInner::from_pub(f.window()).focus_item.borrow().upgrade();
            while let Some(item) = corrente {
                if let Some(e) = item.accessible_string_property(AccessibleStringProperty::Label).filter(|e| !e.is_empty()) {
                    return e.to_string();
                }
                corrente = item.parent_item(ParentItemTraversalMode::StopAtPopups);
            }
            String::new()
        }

        /// Il testo (ruolo `Text`) con questo nome.
        fn testo(f: &impl i_slint_backend_testing::ElementRoot, nome: &str) -> Option<ElementHandle> {
            ElementHandle::find_by_accessible_label(f, nome).find(|e| e.accessible_role() == Some(AccessibleRole::Text))
        }

        fn pulsante(f: &impl i_slint_backend_testing::ElementRoot, nome: &str) -> ElementHandle {
            ElementHandle::find_by_accessible_label(f, nome)
                .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
                .unwrap_or_else(|| panic!("nessun pulsante «{nome}»"))
        }

        fn clic(f: &FinestraImpostazioni, e: &ElementHandle) {
            let (pos, lato) = (e.absolute_position(), e.size());
            let centro = slint::LogicalPosition::new(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
            // Un puntatore che arriva (due movimenti, come un mouse vero): i pulsanti che chiedono
            // il movimento (le conferme) valgono solo dopo.
            f.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(centro.x - 3.0, centro.y) });
            f.window().dispatch_event(WindowEvent::PointerMoved { position: centro });
            f.window().dispatch_event(WindowEvent::PointerPressed { position: centro, button: PointerEventButton::Left });
            f.window().dispatch_event(WindowEvent::PointerReleased { position: centro, button: PointerEventButton::Left });
        }

        fn case(nomi: &[&str]) -> ModelRc<crate::AmbienteUi> {
            ModelRc::new(VecModel::from(
                nomi.iter()
                    .map(|n| crate::AmbienteUi {
                        id: (*n).into(),
                        nome: (*n).into(),
                        url: "http://127.0.0.1:18181".into(),
                        stato: "Connessa".into(),
                        tono: crate::TonoUi::Ok,
                        attivo: true,
                        collegato: true,
                    })
                    .collect::<Vec<_>>(),
            ))
        }

        /// Le sezioni stanno in ordine di frequenza: Isola, Avvisi (H2, Task 5); poi, sotto
        /// «MODULI», Agenti, Casa, Dispositivi, Collegamenti; poi, staccate da un filo, Sistema e
        /// Informazioni. Ognuna è una scheda con la sua posizione; le frecce vanno per posizione,
        /// non per numero interno.
        #[test]
        fn sezioni_in_ordine_di_frequenza() {
            let f = finestra(0);
            let mut y_prima = -1.0;
            for (i, (nome, _)) in ORDINE.iter().enumerate() {
                let e = elemento(&f, nome);
                assert_eq!(e.accessible_role(), Some(AccessibleRole::Tab), "{nome}");
                assert_eq!((e.accessible_item_index(), e.accessible_item_count()), (Some(i), Some(8)), "{nome}: posto");
                let y = e.absolute_position().y;
                assert!(y > y_prima, "{nome} sta sotto la precedente");
                y_prima = y;
                assert_eq!(e.size().height, 32.0, "{nome}: alta 32");
            }
            // L'etichetta del gruppo sta fra Avvisi e Agenti; il filo fra Collegamenti e Sistema.
            let gruppo = testo(&f, "MODULI").expect("l'etichetta del gruppo");
            let y = |n: &str| elemento(&f, n).absolute_position().y;
            assert!(gruppo.absolute_position().y > y("Avvisi") + 32.0 && gruppo.absolute_position().y + gruppo.size().height <= y("Agenti"), "MODULI fra Avvisi e Agenti");
            assert!(y("Sistema") - (y("Collegamenti") + 32.0) >= 12.0, "il filo stacca Sistema dai moduli");
            assert!(testo(&f, "SISTEMA").is_none() && testo(&f, "ISOLA").is_none(), "solo MODULI porta l'etichetta (la bozza approvata)");
            // Le frecce seguono l'ordine mostrato; ai capi non si esce.
            let f = finestra(3);
            tasto_finestra(&f, Key::Tab);
            assert_eq!(etichetta_fuoco(&f), "Isola");
            tasto_finestra(&f, Key::UpArrow);
            assert_eq!(f.get_sezione(), 3, "Isola è la prima");
            for (nome, interno) in &ORDINE[1..] {
                tasto_finestra(&f, Key::DownArrow);
                assert_eq!((f.get_sezione(), etichetta_fuoco(&f).as_str()), (*interno, *nome), "↓ va a «{nome}»");
            }
            tasto_finestra(&f, Key::DownArrow);
            assert_eq!(f.get_sezione(), 6, "Informazioni è l'ultima");
            tasto_finestra(&f, Key::UpArrow);
            assert_eq!(f.get_sezione(), 5, "↑ da Informazioni va a Sistema");
            // Il segno di ognuna: un'icona per sezione, nell'ordine interno.
            let codice = super::super::impostazioni_slint();
            assert!(codice.contains("icona: Icone.sezioni[id];"), "la sezione prende il suo segno dall'identificativo");
        }

        /// Ogni sezione (tranne «Informazioni», che è la pagina «chi sono») ha una testata: il nome e,
        /// sotto, una riga che spiega a cosa serve.
        #[test]
        fn testata_con_spiegazione() {
            let attese = [
                (0, "Casa", "Le case Home Assistant da cui isola legge e comanda."),
                (1, "Dispositivi", "Stanze e dispositivi: ordine, preferiti e cosa nascondere."),
                (2, "Collegamenti", "Le pagine delle tue gestioni: il pannello le apre nel browser predefinito."),
                (3, "Isola", "Cosa mostra la pillola, il volume e da dove viene il meteo."),
                (4, "Agenti", "Il collegamento con Claude Code, la chiave per i consumi e gli avvisi."),
                (5, "Sistema", "Avvio con il sistema e icona nell'area di notifica."),
            ];
            for (sezione, nome, spiega) in attese {
                let f = finestra(sezione);
                let titolo = testo(&f, nome).unwrap_or_else(|| panic!("sezione {sezione}: manca il titolo «{nome}»"));
                let riga = testo(&f, spiega).unwrap_or_else(|| panic!("sezione {sezione}: manca la spiegazione «{spiega}»"));
                let (t, r) = (titolo.absolute_position(), riga.absolute_position());
                assert!(r.y >= t.y + titolo.size().height - 1.0, "{nome}: la spiegazione sta sotto il titolo");
                assert!((r.x - t.x).abs() < 1.0, "{nome}: titolo e spiegazione partono allo stesso punto");
                assert!(titolo.size().height >= 18.0 && riga.size().height >= 14.0, "{nome}: misure leggibili");
            }
            // Nessun titolo vecchio rimasto in giro.
            let f = finestra(0);
            assert!(testo(&f, "CASA (HOME ASSISTANT)").is_none(), "il vecchio titolo in maiuscolo non c'è più");
            let codice = super::super::impostazioni_slint();
            assert!(!codice.contains("Informazioni · "), "«Informazioni» non ha testata: è la pagina «chi sono»");
        }

        /// Rimuovere una casa: «Rimuovi…» sta all'estremità destra, staccato dagli altri pulsanti;
        /// la conferma è in linea («Rimuovere «X»? …» con «Annulla» e «Rimuovi»), il fuoco parte da
        /// «Annulla», Esc annulla, e nulla si rimuove senza il clic che conferma.
        #[test]
        fn rimuovi_con_conferma_in_linea() {
            let f = finestra(0);
            let rimosse = Rc::new(RefCell::new(Vec::<String>::new()));
            let r = rimosse.clone();
            f.on_rimuovi_ambiente(move |id| {
                r.borrow_mut().push(id.to_string());
                "".into()
            });
            let chiusa = Rc::new(Cell::new(false));
            let c = chiusa.clone();
            f.on_chiudi(move || c.set(true));
            f.set_ambienti(case(&["Casa finta"]));
            let domanda = "Rimuovere «Casa finta»? Si cancella anche il token.";
            // A riposo: nessuna domanda; «Rimuovi…» è l'ultimo pulsante a destra, staccato.
            assert!(testo(&f, domanda).is_none(), "la domanda non c'è finché non la si chiede");
            let rimuovi = pulsante(&f, "Rimuovi «Casa finta»…");
            let modifica = pulsante(&f, "Modifica");
            let fine = |e: &ElementHandle| e.absolute_position().x + e.size().width;
            assert!(rimuovi.absolute_position().x > fine(&modifica) + 24.0, "staccato dagli altri pulsanti");
            let scheda = ElementHandle::find_by_element_id(&f, "FinestraImpostazioni::riga-ambiente").next().expect("la card");
            assert!((fine(&scheda) - fine(&rimuovi)).abs() <= 24.0, "all'estremità destra della card: {} contro {}", fine(&scheda), fine(&rimuovi));
            // Il primo gesto chiede soltanto.
            rimuovi.invoke_accessible_default_action();
            assert!(rimosse.borrow().is_empty(), "il primo gesto non rimuove");
            let q = testo(&f, domanda).expect("la domanda in linea");
            assert!(q.absolute_position().y > modifica.absolute_position().y, "la domanda sta sotto i pulsanti, dentro la card");
            assert!(q.absolute_position().y + q.size().height <= scheda.absolute_position().y + scheda.size().height + 1.0, "e dentro la sua card");
            assert_eq!(etichetta_fuoco(&f), "Annulla", "il fuoco parte da «Annulla»");
            let conferma = pulsante(&f, "Rimuovi «Casa finta»");
            assert!(fine(&conferma) > fine(&q) - 1.0, "«Rimuovi» in fondo a destra");
            assert!(pulsante(&f, "Annulla").absolute_position().x < conferma.absolute_position().x, "prima «Annulla», poi «Rimuovi»");
            // Annulla (con Invio sul fuoco): niente rimosso.
            tasto_finestra(&f, Key::Return);
            assert!(testo(&f, domanda).is_none() && rimosse.borrow().is_empty(), "«Annulla» chiude e non rimuove");
            // Esc chiude la domanda, non la finestra.
            pulsante(&f, "Rimuovi «Casa finta»…").invoke_accessible_default_action();
            tasto_finestra(&f, Key::Escape);
            assert!(testo(&f, domanda).is_none() && !chiusa.get() && rimosse.borrow().is_empty(), "Esc: un livello");
            // Il clic che conferma rimuove, una volta.
            pulsante(&f, "Rimuovi «Casa finta»…").invoke_accessible_default_action();
            let conferma = pulsante(&f, "Rimuovi «Casa finta»");
            clic(&f, &conferma);
            assert_eq!(*rimosse.borrow(), ["Casa finta"], "rimossa una volta, quella giusta");
            assert!(testo(&f, domanda).is_none(), "la domanda si chiude");
            // Stessa forma per i collegamenti: domanda in linea, mai rimossi senza conferma.
            let (c, eventi) = scheda_collegamenti();
            pulsante(&c, "Rimuovi «NAS»…").invoke_accessible_default_action();
            let q = testo(&c, "Rimuovere «NAS»? Sparisce dal pannello e dalle Impostazioni.").expect("la domanda dei collegamenti");
            assert!(q.size().height > 0.0);
            assert!(eventi.borrow().is_empty(), "nulla rimosso senza conferma: {:?}", eventi.borrow());
            assert_eq!(etichetta_fuoco(&c), "Annulla");
            pulsante(&c, "Rimuovi «NAS»").invoke_accessible_default_action();
            assert_eq!(*eventi.borrow(), ["elimina nas"]);
        }

        /// Se nessun controllo prende il fuoco chiesto (campo che non c'è), la richiesta si
        /// dimentica da sola dopo 5 s: la rete del timer.
        #[test]
        fn richiesta_senza_controllo_si_dimentica_dopo_5_secondi() {
            piattaforma_di_prova();
            let f = FinestraImpostazioni::new().expect("impostazioni");
            f.set_campo_chiesto("campo-che-non-esiste".into());
            f.show().expect("mostrata");
            f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
            slint::platform::update_timers_and_animations();
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(4000));
            assert_eq!(f.get_campo_chiesto().as_str(), "campo-che-non-esiste", "a 4 s vale ancora");
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(2000));
            assert_eq!(f.get_campo_chiesto().as_str(), "", "a 6 s si è dimenticata");
        }

        /// Il secondo clic di un doppio clic sul cestino cade dove nasce «Rimuovi»: non deve
        /// rimuovere né annullare (la conferma in linea chiede un movimento del puntatore).
        #[test]
        fn doppio_clic_sul_cestino_non_rimuove() {
            let (f, eventi) = scheda_collegamenti();
            let cestino = pulsante(&f, "Rimuovi «NAS»…");
            let (p, d) = (cestino.absolute_position(), cestino.size());
            let punto = slint::LogicalPosition::new(p.x + d.width / 2.0, p.y + d.height / 2.0);
            let b = PointerEventButton::Left;
            f.window().dispatch_event(WindowEvent::PointerMoved { position: punto });
            for _ in 0..2 {
                f.window().dispatch_event(WindowEvent::PointerPressed { position: punto, button: b });
                f.window().dispatch_event(WindowEvent::PointerReleased { position: punto, button: b });
            }
            assert!(eventi.borrow().is_empty(), "il doppio clic non rimuove: {:?}", eventi.borrow());
            // Lo stesso per le case: «Rimuovi…» e il secondo clic dove nasce «Rimuovi».
            let f = finestra(0);
            let rimosse = Rc::new(Cell::new(0));
            let r = rimosse.clone();
            f.on_rimuovi_ambiente(move |_| {
                r.set(r.get() + 1);
                "".into()
            });
            f.set_ambienti(case(&["Casa finta"]));
            clic(&f, &pulsante(&f, "Rimuovi «Casa finta»…"));
            let conferma = pulsante(&f, "Rimuovi «Casa finta»");
            let (p, d) = (conferma.absolute_position(), conferma.size());
            let punto = slint::LogicalPosition::new(p.x + d.width / 2.0, p.y + d.height / 2.0);
            // Puntatore fermo sul punto, due pressioni senza muoversi.
            for _ in 0..2 {
                f.window().dispatch_event(WindowEvent::PointerPressed { position: punto, button: b });
                f.window().dispatch_event(WindowEvent::PointerReleased { position: punto, button: b });
            }
            assert_eq!(rimosse.get(), 0, "senza un movimento la conferma non vale");
        }

        /// La conferma della casa alla misura di serie (720 × 520) è nella forma larga: i pulsanti
        /// stanno accanto al testo; un nome lunghissimo si elide e non scende sotto i pulsanti; i
        /// pulsanti della riga sono bersagli da 32.
        #[test]
        fn conferma_larga_alla_misura_di_serie_e_nome_lungo() {
            piattaforma_di_prova();
            let f = FinestraImpostazioni::new().expect("impostazioni");
            f.show().expect("mostrata");
            f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
            f.set_ambienti(case(&["Casa finta"]));
            pulsante(&f, "Rimuovi «Casa finta»…").invoke_accessible_default_action();
            let q = testo(&f, "Rimuovere «Casa finta»? Si cancella anche il token.").expect("la domanda");
            let annulla = pulsante(&f, "Annulla");
            assert!(annulla.absolute_position().x >= q.absolute_position().x + q.size().width - 1.0, "a 720 la forma è larga: pulsanti accanto al testo");
            let lungo = "Casa al mare con un nome davvero troppo lungo per stare in una riga sola della conferma ".repeat(2);
            let lungo = lungo.trim();
            f.set_ambienti(case(&[lungo]));
            pulsante(&f, &format!("Rimuovi «{lungo}»…")).invoke_accessible_default_action();
            let q = testo(&f, &format!("Rimuovere «{lungo}»? Si cancella anche il token.")).expect("la domanda lunga");
            let annulla = pulsante(&f, "Annulla");
            let gruppo = ElementHandle::find_by_accessible_label(&f, &format!("Conferma della rimozione di «{lungo}»")).next().expect("il gruppo");
            let fondo = gruppo.absolute_position().y + gruppo.size().height;
            assert!(q.absolute_position().y + q.size().height <= fondo, "il testo sta nella conferma");
            // L'elisione stessa: il testo ha una larghezza e un'altezza fisse (non può crescere), quindi
            // un nome lungo non ci sta e si taglia; se non fosse `elide` il taglio sarebbe secco. Le
            // misure di un Text non dicono come si taglia, quindi qui sta il recinto sul sorgente:
            // il Text della conferma ha `overflow: elide` e non un'altra forma di taglio.
            let conferma_slint = super::super::componente_slint("impostazioni.slint", "ConfermaInLinea");
            let testo_slint = &conferma_slint[conferma_slint.find("text: root.domanda").expect("il testo della conferma")..];
            let testo_slint = &testo_slint[..testo_slint.find('}').unwrap_or(testo_slint.len())];
            assert!(testo_slint.contains("wrap: word-wrap;") && testo_slint.contains("overflow: elide;"), "il testo della conferma va a capo e si elide: {testo_slint}");
            // Il caso esercita davvero il taglio (Task 11c): il testo non sta nelle righe che il suo
            // posto ha. La larghezza media di un carattere di un testo italiano in Inter 13 supera i
            // 6 px (qualche lettera stretta, come «i» o «l», è sotto, ma la media no): se i
            // caratteri del testo intero, contati a 5 px l'uno, riempiono più righe di quelle del
            // posto (15 px di riga al più), il taglio c'è per forza.
            let righe_del_posto = (q.size().height / 15.0).floor().max(1.0);
            let intero = format!("Rimuovere «{lungo}»? Si cancella anche il token.");
            assert!(
                intero.chars().count() as f32 * 5.0 > q.size().width * righe_del_posto,
                "il nome non sfora il posto ({} caratteri, {righe_del_posto} righe da {} px): il taglio non è provato",
                intero.chars().count(),
                q.size().width
            );
            // Il testo (elisso) non arriva sotto i pulsanti: finisce prima di «Annulla».
            assert!(q.absolute_position().x + q.size().width <= annulla.absolute_position().x, "il testo finisce prima dei pulsanti: {} contro {}", q.absolute_position().x + q.size().width, annulla.absolute_position().x);
            assert!(annulla.absolute_position().y + annulla.size().height <= fondo + 0.5);
            f.set_ambienti(case(&["Casa finta"]));
            for n in ["Disconnetti", "Modifica", "Rimuovi «Casa finta»…"] {
                assert!(pulsante(&f, n).size().height >= 32.0, "{n} è alto {}", pulsante(&f, n).size().height);
            }
        }

        /// «Informazioni» alla misura minima (600 × 420) con il riquadro degli errori: il badge sta
        /// intero dentro la finestra e il riquadro non gli scende sopra.
        #[test]
        fn informazioni_alla_misura_minima_col_riquadro() {
            piattaforma_di_prova();
            let f = FinestraImpostazioni::new().expect("impostazioni");
            f.set_sezione(6);
            f.set_versione_slint("1.18.1".into());
            f.show().expect("mostrata");
            f.window().set_size(slint::LogicalSize::new(600.0, 420.0));
            f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
            f.set_dettagli_tecnici("Connessione: a\nImport: b\nConfigurazione: c\nCollegamento: d\nAltro: e\nAltro: f".into());
            f.set_errori_registrati(6);
            let riquadro = ElementHandle::find_by_element_id(&f, "PaginaInformazioni::riquadro-dettagli").next().expect("il riquadro");
            assert!(riquadro.size().height >= 48.0, "il riquadro si vede");
            let badge = ElementHandle::find_by_element_type_name(&f, "AboutSlint").next().expect("il badge");
            let fine = badge.absolute_position().y + badge.size().height;
            assert!(fine <= 420.0 - 24.0 + 0.5, "il badge sta dentro: finisce a {fine}");
            let fatto = testo(&f, "Fatto con Slint 1.18.1 · slint.dev").expect("la riga");
            assert!(riquadro.absolute_position().y + riquadro.size().height <= fatto.absolute_position().y, "il riquadro non scende sul badge");
        }

        /// Giro grafico, revisione finale M1: in Impostazioni › Agenti le righe che contengono pulsanti
        /// da 32 sono alte almeno 32 (prima 30: il bersaglio scendeva o sbordava di 2 px). Le righe
        /// dell'anteprima, di «Scollega», di «Prova»/«Salva» e della conferma di «Togli».
        #[test]
        fn righe_dei_pulsanti_di_agenti_alte_almeno_32() {
            let alta = |f: &FinestraImpostazioni, id: &str| {
                let riga = ElementHandle::find_by_element_id(f, &format!("FinestraImpostazioni::{id}")).next().unwrap_or_else(|| panic!("la riga «{id}»"));
                assert!(riga.size().height >= 32.0, "la riga «{id}» è alta {}", riga.size().height);
                riga
            };
            // Prova e Salva: la riga dei pulsanti della chiave.
            let f = finestra(4);
            alta(&f, "riga-api");
            for n in ["Prova", "Salva"] {
                assert!(pulsante(&f, n).size().height >= 32.0, "{n}");
            }
            // La conferma di «Togli»: dentro la card con la chiave presente.
            f.set_api_presente(true);
            pulsante(&f, "Togli").invoke_accessible_default_action();
            alta(&f, "riga-togli");
            assert!(pulsante(&f, "Annulla").size().height >= 32.0);
            // L'anteprima del collegamento e la conferma di «Scollega».
            let f = finestra(4);
            f.set_claude_passo(1);
            alta(&f, "pulsanti-anteprima");
            let f = finestra(4);
            f.set_claude_passo(2);
            alta(&f, "riga-scollega");
        }

        /// La chiave da amministratore: «Prova» viene prima di «Salva», e «Salva» si accende solo
        /// dopo una prova riuscita (Rust la dice riuscita); cambiare la chiave la spegne di nuovo.
        /// La chiave è finta e senza valore.
        #[test]
        fn prova_prima_di_salva() {
            let f = finestra(4);
            let salvate = Rc::new(RefCell::new(Vec::<String>::new()));
            let provate = Rc::new(RefCell::new(Vec::<String>::new()));
            let (s, p) = (salvate.clone(), provate.clone());
            f.on_api_salva(move |k| s.borrow_mut().push(k.to_string()));
            f.on_api_prova(move |k| p.borrow_mut().push(k.to_string()));
            let prova = pulsante(&f, "Prova");
            let salva = pulsante(&f, "Salva");
            assert!(prova.absolute_position().x < salva.absolute_position().x, "«Prova» prima di «Salva»");
            assert!((prova.absolute_position().y - salva.absolute_position().y).abs() < 1.0, "sulla stessa riga");
            assert_eq!(salva.accessible_enabled(), Some(false), "«Salva» spento senza prova");
            assert_eq!(prova.accessible_enabled(), Some(true));
            assert!(testo(&f, "«Salva» si accende dopo una prova riuscita.").is_some(), "la frase che lo spiega");
            // Salva non salva, né col clic di Narrator né con Invio nel campo (che fa la prova).
            salva.invoke_accessible_default_action();
            assert!(salvate.borrow().is_empty());
            let campo = ElementHandle::find_by_accessible_label(&f, "Chiave da amministratore")
                .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
                .expect("campo della chiave");
            clic(&f, &campo);
            scrivi(&f, "sk-ant-admin01-finta-di-prova");
            tasto_finestra(&f, Key::Return);
            assert!(salvate.borrow().is_empty(), "Invio senza prova non salva: {:?}", salvate.borrow());
            assert_eq!(*provate.borrow(), ["sk-ant-admin01-finta-di-prova"], "Invio fa la prova");
            // Prova esplicita; la risposta di Rust accende «Salva».
            provate.borrow_mut().clear();
            prova.invoke_accessible_default_action();
            assert_eq!(provate.borrow().len(), 1);
            assert!(!f.get_api_prova_riuscita(), "finché Rust non risponde");
            f.set_api_prova_riuscita(true);
            let salva = pulsante(&f, "Salva");
            assert_eq!(salva.accessible_enabled(), Some(true), "dopo la prova riuscita «Salva» si accende");
            // Invio nel campo ora salva.
            salva.invoke_accessible_default_action();
            assert_eq!(*salvate.borrow(), ["sk-ant-admin01-finta-di-prova"]);
            // Una chiave cambiata non è più quella provata.
            scrivi(&f, "x");
            assert!(!f.get_api_prova_riuscita(), "scrivere ancora spegne la prova");
            assert_eq!(pulsante(&f, "Salva").accessible_enabled(), Some(false));
            // L'esito dice cosa è successo.
            f.set_api_esito("Chiave valida.".into());
            assert!(testo(&f, "Chiave valida.").is_some());
            assert!(testo(&f, "«Salva» si accende dopo una prova riuscita.").is_none(), "la frase lascia il posto all'esito");
        }

        /// Ogni «Impostazioni di …» del pannello apre la sezione e il campo giusti: la finestra
        /// porta il fuoco sul controllo chiesto e poi dimentica la richiesta.
        #[test]
        fn impostazioni_di_apre_il_punto_giusto() {
            use crate::finestra_impostazioni::{PUNTO_CASA, PUNTO_CHIAVE, PUNTO_CLAUDE, PUNTO_COLLEGAMENTI};
            for (punto, atteso) in [
                (PUNTO_CASA, "Aggiungi una casa"),
                (PUNTO_CHIAVE, "Chiave da amministratore"),
                (PUNTO_CLAUDE, "Collega Claude Code"),
                (PUNTO_COLLEGAMENTI, "Aggiungi un collegamento"),
            ] {
                piattaforma_di_prova();
                let f = FinestraImpostazioni::new().expect("impostazioni");
                f.set_sezione(punto.sezione);
                f.set_campo_chiesto(punto.campo.into());
                f.show().expect("mostrate");
                f.window().set_size(slint::LogicalSize::new(760.0, 1000.0));
                f.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
                slint::platform::update_timers_and_animations();
                // Si guarda l'albero: gli elementi creati con `if` nascono solo così, nel backend di prova.
                let _ = ElementHandle::find_by_accessible_label(&f, atteso).count();
                slint::platform::update_timers_and_animations();
                assert_eq!(etichetta_fuoco(&f), atteso, "{punto:?}: il fuoco");
                // La richiesta vale poco: passato il tempo si dimentica (nessun timer resta acceso).
                i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(6000));
                assert_eq!(f.get_campo_chiesto().as_str(), "", "{punto:?}: la richiesta si dimentica");
            }
            // Ogni punto parla della sezione che la sua carta o la sua pagina chiede.
            assert_eq!(
                [PUNTO_CASA.sezione, PUNTO_CLAUDE.sezione, PUNTO_CHIAVE.sezione, PUNTO_COLLEGAMENTI.sezione],
                [crate::finestra_impostazioni::SEZIONE_CASA, crate::finestra_impostazioni::SEZIONE_CLAUDE, crate::finestra_impostazioni::SEZIONE_CLAUDE, crate::finestra_impostazioni::SEZIONE_COLLEGAMENTI]
            );
        }

        /// Il modulo di un nuovo collegamento nasce col fuoco nel campo «Nome» (non sulla finestra),
        /// aperto col clic, con Narrator e in modifica. Indagine del Task 11b: non era un difetto
        /// del modulo. Nel backend di prova gli elementi creati con `if` nascono solo quando
        /// qualcuno guarda l'albero (una ricerca, un disegno, un clic): finché nessuno guarda il
        /// modulo non esiste e il fuoco sta ancora sulla finestra (`radice`), dove l'ha lasciato
        /// il pulsante appena distrutto. Appena nasce, `init => prendi()` porta il fuoco in «Nome»,
        /// uguale a Casa. Qui si guarda l'albero prima di leggere il fuoco, come fanno le prove di Casa.
        #[test]
        fn modulo_collegamenti_nasce_col_fuoco_nel_nome() {
            let aperto = |f: &FinestraImpostazioni| {
                slint::platform::update_timers_and_animations();
                assert!(testo(f, "NUOVO COLLEGAMENTO").is_some() || testo(f, "MODIFICA «NAS»").is_some(), "il modulo è aperto");
            };
            let (f, _) = scheda_collegamenti();
            clic(&f, &elemento(&f, "Aggiungi un collegamento"));
            aperto(&f);
            assert_eq!(etichetta_fuoco(&f), "Nome", "aperto col clic");
            let (f, _) = scheda_collegamenti();
            elemento(&f, "Aggiungi un collegamento").invoke_accessible_default_action();
            aperto(&f);
            assert_eq!(etichetta_fuoco(&f), "Nome", "aperto da Narrator");
            let (f, _) = scheda_collegamenti();
            elemento(&f, "Modifica «NAS»").invoke_accessible_default_action();
            aperto(&f);
            assert_eq!(etichetta_fuoco(&f), "Nome", "aperto in modifica");
            // Da tastiera: Tab fino a «Aggiungi un collegamento», Invio.
            let (f, _) = scheda_collegamenti();
            for _ in 0..4 {
                if etichetta_fuoco(&f) == "Aggiungi un collegamento" {
                    break;
                }
                tasto_finestra(&f, Key::Tab);
            }
            assert_eq!(etichetta_fuoco(&f), "Aggiungi un collegamento");
            tasto_finestra(&f, Key::Return);
            aperto(&f);
            assert_eq!(etichetta_fuoco(&f), "Nome", "aperto con Invio");
        }

        fn occhi_dentro(radice: &impl i_slint_backend_testing::ElementRoot, contenitore: &ElementHandle) -> Vec<(f32, f32)> {
            let (p, d) = (contenitore.absolute_position(), contenitore.size());
            ElementHandle::find_by_element_type_name(radice, "Occhio")
                .filter(|o| {
                    let q = o.absolute_position();
                    q.x >= p.x - 0.5 && q.x <= p.x + d.width + 0.5 && q.y >= p.y - 0.5 && q.y <= p.y + d.height + 0.5
                })
                .map(|o| (o.size().width, o.size().height))
                .collect()
        }

        fn il_personaggio(p: &Pannello) -> ElementHandle {
            let tutti: Vec<_> = ElementHandle::find_by_element_type_name(p, "Personaggio").collect();
            assert_eq!(tutti.len(), 1, "un personaggio solo");
            tutti.into_iter().next().unwrap()
        }

        /// Gli stati vuoti e fermi hanno il personaggio: gli occhi grandi, fermi, sopra la frase;
        /// chiusi a trattino per HIRIS (con «Torna alla Panoramica», niente «Riprova»), tondi per
        /// «Nessun collegamento». Statico: nessun timer, nessun battito, nessuna ombra.
        #[test]
        fn stati_col_personaggio() {
            use crate::{PersonaggioUi, StatoHiris};
            piattaforma_di_prova();
            let p = pannello();
            p.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
            p.global::<crate::Fuochi>().set_pronti(true);
            p.invoke_vai_alla_vista("hiris".into());
            assert_eq!(p.get_vista(), "hiris");
            // HIRIS: occhi chiusi a trattino, sopra la frase.
            let pers = il_personaggio(&p);
            let occhi = occhi_dentro(&p, &pers);
            assert_eq!(occhi.len(), 2, "due occhi");
            assert!(occhi.iter().all(|(l, a)| (*l, *a) == (14.0, 2.0)), "chiusi: due trattini larghi 14 e alti 2: {occhi:?}");
            let frase = elemento(&p, "HIRIS non è ancora disponibile");
            assert!(pers.absolute_position().y + pers.size().height <= frase.absolute_position().y, "sopra la frase");
            let sotto = testo(&p, "Qui risponderà alle domande sulla casa e sugli agenti.").expect("la riga che spiega");
            assert!(sotto.absolute_position().y >= frase.absolute_position().y + frase.size().height - 1.0, "sotto la frase");
            let torna = pulsante(&p, "Torna alla Panoramica");
            assert!(ElementHandle::find_by_accessible_label(&p, "Riprova").next().is_none(), "HIRIS non c'è ancora: niente «Riprova»");
            assert!(ElementHandle::find_by_accessible_label(&p, "Impostazioni di HIRIS").next().is_none());
            assert!(torna.absolute_position().y > sotto.absolute_position().y);
            let s = p.global::<StatoHiris>().get_stato();
            assert_eq!((s.personaggio, s.azione_grigia, s.azione_ricarica), (PersonaggioUi::Chiusi, true, false));
            // Collegamenti senza nulla: occhi tondi, frase e invito.
            let (p, _) = pannello_collegamenti(&[]);
            let pers = il_personaggio(&p);
            let occhi = occhi_dentro(&p, &pers);
            assert_eq!(occhi.len(), 2);
            assert!(occhi.iter().all(|(l, a)| (*l, *a) == (14.0, 14.0)), "tondi: 14 × 14: {occhi:?}");
            let frase = elemento(&p, "Le tue gestioni a portata di clic");
            assert!(pers.absolute_position().y + pers.size().height <= frase.absolute_position().y, "sopra la frase");
            assert!(testo(&p, "Le pagine si aprono nel browser.").is_some());
            assert_eq!(pulsante(&p, "Aggiungi un collegamento").accessible_role(), Some(AccessibleRole::Button));
            // Con dei collegamenti la pagina è piena: nessun personaggio.
            let (p, _) = pannello_collegamenti(&sei_collegamenti());
            assert_eq!(ElementHandle::find_by_element_type_name(&p, "Personaggio").count(), 0);
            // Statico: il componente non ha né timer né animazioni né il battito.
            let personaggio = super::super::componente_slint("faccia.slint", "Personaggio");
            for vietato in ["Timer", "animate", "attivo: true", "drop-shadow"] {
                assert!(!personaggio.contains(vietato), "Personaggio contiene «{vietato}»");
            }
            assert!(personaggio.contains("con-bagliore: false;"), "senza bagliore");
            assert_eq!(crate::moduli::pagina_collegamenti::stato(0).personaggio, PersonaggioUi::Tondi);
            assert_eq!(crate::moduli::pagina_collegamenti::stato(3).personaggio, PersonaggioUi::Nessuno);
        }

        /// «Informazioni» è la pagina «chi sono»: gli occhi, «isola», la versione in mono con la
        /// data, l'autore, «Dettagli tecnici · nessun errore registrato», «Fatto con Slint 1.18.1 ·
        /// slint.dev» e, piccolo in fondo, il badge di Slint richiesto dalla licenza.
        #[test]
        fn informazioni_chi_sono() {
            let f = finestra(6);
            f.set_versione("3.0.0".into());
            f.set_data_versione("05/12/2026".into());
            f.set_versione_slint("1.18.1".into());
            let ordine: Vec<(&str, ElementHandle)> = [
                "isola",
                "versione 3.0.0 · 05/12/2026",
                "© Paolo Bets",
                "Dettagli tecnici · nessun errore registrato",
                "Fatto con Slint 1.18.1 · slint.dev",
            ]
            .into_iter()
            .map(|t| (t, testo(&f, t).unwrap_or_else(|| panic!("manca «{t}»"))))
            .collect();
            let mut y = -1.0;
            for (t, e) in &ordine {
                assert!(e.absolute_position().y > y, "«{t}» sta sotto la precedente");
                y = e.absolute_position().y;
            }
            // Gli occhi stanno sopra il nome, grandi (scala 2) e dritti.
            let occhi = ElementHandle::find_by_element_type_name(&f, "Occhio").collect::<Vec<_>>();
            assert_eq!(occhi.len(), 2, "due occhi nella pagina");
            assert!(occhi.iter().all(|o| (o.size().width, o.size().height) == (12.0, 20.0)), "occhi di scala 2: 12 × 20");
            assert!(occhi[0].absolute_position().y + 20.0 <= ordine[0].1.absolute_position().y, "sopra «isola»");
            // La pagina vecchia non c'è più.
            assert!(testo(&f, "ItsyHome assistente · versione 3.0.0").is_none());
            // Il badge richiesto dalla licenza resta, piccolo e in fondo.
            let badge = ElementHandle::find_by_element_type_name(&f, "AboutSlint").next().expect("il badge di Slint (licenza)");
            let (alto, largo) = (badge.size().height, badge.size().width);
            assert!(alto > 0.0 && alto <= 90.0 && largo <= 160.0, "piccolo: {largo} × {alto}");
            let ultimo = &ordine[ordine.len() - 1].1;
            assert!(badge.absolute_position().y >= ultimo.absolute_position().y, "il badge sta in fondo");
            let finestra_alta = f.window().size().to_logical(f.window().scale_factor()).height;
            assert!(badge.absolute_position().y + alto >= finestra_alta - 60.0, "in fondo alla pagina: y {} alto {alto} finestra {finestra_alta}", badge.absolute_position().y);
            // Il sorgente: la versione in mono, e il badge nella variante scura (palette scura).
            let codice = super::super::impostazioni_slint();
            assert!(codice.contains("Palette.color-scheme = ColorScheme.dark;"), "badge scuro");
            let versione = super::super::componente_slint("impostazioni.slint", "PaginaInformazioni");
            assert!(versione.contains("font-family: Tema.carattere-mono;"), "versione in mono");
            // Versione di Slint: quella del Cargo.toml, senza scriverla a mano due volte.
            let cargo = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).expect("Cargo.toml");
            assert!(cargo.contains(&format!("version = \"={}\"", crate::finestra_impostazioni::VERSIONE_SLINT)), "la versione di Slint è quella pinnata");
        }

        /// «Dettagli tecnici»: con degli errori registrati il riquadro si vede davvero (altezza
        /// positiva, dentro la finestra, testo disegnato) e la riga ne dice il conto; senza, niente
        /// riquadro. Prima, con un errore, il riquadro era alto 0.
        #[test]
        fn dettagli_tecnici_si_vedono() {
            super::super::piattaforma_che_disegna();
            let f = FinestraImpostazioni::new().expect("impostazioni");
            f.set_sezione(6);
            f.show().expect("mostrate");
            f.window().set_size(slint::LogicalSize::new(720.0, 520.0));
            assert!(ElementHandle::find_by_element_id(&f, "PaginaInformazioni::riquadro-dettagli").next().is_none(), "senza errori niente riquadro");
            let errori = "Connessione: 14:02 · token rifiutato\nConfigurazione: disco pieno";
            f.set_dettagli_tecnici(errori.into());
            f.set_errori_registrati(2);
            assert!(testo(&f, "Dettagli tecnici · 2 errori registrati").is_some(), "il conto degli errori");
            assert!(testo(&f, "Dettagli tecnici · nessun errore registrato").is_none());
            let riquadro = ElementHandle::find_by_element_id(&f, "PaginaInformazioni::riquadro-dettagli").next().expect("il riquadro");
            let (p, d) = (riquadro.absolute_position(), riquadro.size());
            assert!(d.height >= 40.0 && d.width >= 200.0, "il riquadro ha un'altezza vera: {} × {}", d.width, d.height);
            let finestra_alta = f.window().size().to_logical(f.window().scale_factor()).height;
            assert!(p.y + d.height <= finestra_alta, "sta dentro la finestra");
            let riga = testo(&f, errori).expect("il testo degli errori");
            assert!(riga.size().height > 0.0 && riga.absolute_position().y >= p.y, "il testo sta nel riquadro");
            // Si vede anche disegnato: dentro il riquadro ci sono pixel del colore del testo.
            let foto = f.window().take_snapshot().expect("il disegno");
            let scala = foto.width() as f32 / f.window().size().to_logical(f.window().scale_factor()).width;
            assert!(ha_il_colore(&foto, scala, (p.x, p.y, p.x + d.width, p.y + d.height), rgb_del_token("testo-tenue")), "il testo è disegnato");
            // Un solo errore: «1 errore registrato».
            f.set_errori_registrati(1);
            assert!(testo(&f, "Dettagli tecnici · 1 errore registrato").is_some());
        }
    }
}

/// G3.4: la card del velo del guardiano (variante B), creata col backend di prova: nessuna finestra
/// vera, nessun fondo Win32, nessun velo aperto davvero (vincolo a).
mod velo {
    use super::{etichetta_col_fuoco, piattaforma_di_prova, tasto};
    use crate::Velo;
    use i_slint_backend_testing::{AccessibleRole, ElementHandle};
    use slint::platform::{Key, PointerEventButton, WindowEvent};
    use slint::ComponentHandle;
    use std::cell::RefCell;
    use std::rc::Rc;

    type Eventi = Rc<RefCell<Vec<&'static str>>>;

    /// La card di YouTube col respiro di 5 s: «Apri comunque» col conto («· 4») o, `attivo`, già
    /// abilitato («(5 min)»). Restituisce le chiamate a `indietro` e `comunque`.
    fn velo(attivo: bool) -> (Velo, Eventi) {
        piattaforma_di_prova();
        let v = Velo::new().expect("velo");
        let (titolo, comunque) = crate::sistema::velo::testi("YouTube", if attivo { 0 } else { 4 }, 5);
        v.set_titolo(titolo.into());
        v.set_testo_comunque(comunque.into());
        v.set_comunque_attivo(attivo);
        v.set_respiro_ms(5000);
        let eventi: Eventi = Rc::new(RefCell::new(Vec::new()));
        let (e1, e2) = (eventi.clone(), eventi.clone());
        v.on_indietro(move || e1.borrow_mut().push("indietro"));
        v.on_comunque(move || e2.borrow_mut().push("comunque"));
        v.show().expect("card mostrata nel backend di prova");
        v.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        (v, eventi)
    }

    fn elemento(v: &Velo, nome: &str) -> ElementHandle {
        ElementHandle::find_by_accessible_label(v, nome).next().unwrap_or_else(|| panic!("nessun «{nome}»"))
    }

    fn prendi(e: &Eventi) -> Vec<&'static str> {
        std::mem::take(&mut *e.borrow_mut())
    }

    /// Spec §8.1: il fuoco iniziale è su «Torna indietro»; Invio (e Spazio) lì ed Esc ovunque lo
    /// scelgono. Invio su «Apri comunque» ancora spento non fa nulla.
    #[test]
    fn velo_fuoco_su_indietro() {
        let (v, e) = velo(false);
        assert_eq!(etichetta_col_fuoco(&v), "Torna indietro");
        tasto(&v, Key::Return);
        assert_eq!(prendi(&e), ["indietro"]);
        tasto(&v, " ");
        tasto(&v, Key::Escape);
        assert_eq!(prendi(&e), ["indietro", "indietro"]);
        tasto(&v, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&v), "Apri YouTube comunque · 4");
        tasto(&v, Key::Return);
        tasto(&v, " ");
        assert!(prendi(&e).is_empty(), "Invio su «Apri comunque» spento: nulla");
        // Esc vale anche da lì.
        tasto(&v, Key::Escape);
        assert_eq!(prendi(&e), ["indietro"]);
    }

    /// T8, C25: «Apri comunque» spento non risponde né al clic né a Narrator; acceso risponde al
    /// clic e a Narrator, ma mai a Invio o Spazio, nemmeno col fuoco sopra.
    #[test]
    fn comunque_solo_a_respiro_finito() {
        let (v, e) = velo(false);
        let pulsante = elemento(&v, "Apri YouTube comunque · 4");
        pulsante.mock_single_click(PointerEventButton::Left);
        pulsante.invoke_accessible_default_action();
        assert!(prendi(&e).is_empty(), "spento: né clic né Narrator");
        let (titolo, comunque) = crate::sistema::velo::testi("YouTube", 0, 5);
        assert_eq!(titolo, "Stai aprendo YouTube");
        v.set_testo_comunque(comunque.into());
        v.set_comunque_attivo(true);
        let pulsante = elemento(&v, "Apri YouTube comunque (5 min)");
        pulsante.mock_single_click(PointerEventButton::Left);
        assert_eq!(prendi(&e), ["comunque"], "il clic");
        pulsante.invoke_accessible_default_action();
        assert_eq!(prendi(&e), ["comunque"], "l'azione di Narrator");
        tasto(&v, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&v), "Apri YouTube comunque (5 min)");
        tasto(&v, Key::Return);
        tasto(&v, " ");
        assert!(prendi(&e).is_empty(), "Invio e Spazio non aprono mai comunque");
    }

    fn avanza(ms: u64) {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    }

    fn cerchio(v: &Velo) -> f32 {
        ElementHandle::find_by_element_id(v, "Velo::cerchio").next().expect("il cerchio").size().width
    }

    fn parola(v: &Velo) -> &'static str {
        let visibile = |p: &str| ElementHandle::find_by_accessible_label(v, p).next().is_some();
        match (visibile("Inspira"), visibile("Espira")) {
            (true, false) => "Inspira",
            (false, true) => "Espira",
            altro => panic!("parola del respiro: {altro:?}"),
        }
    }

    /// D24: col movimento ridotto il cerchio non si muove mai; la parola passa a «Espira» a metà del
    /// respiro. Senza, il cerchio cresce mentre si inspira.
    #[test]
    fn respiro_fermo_col_movimento_ridotto() {
        let (v, _e) = velo(false);
        v.set_movimento_ridotto(true);
        let fermo = cerchio(&v);
        assert_eq!(parola(&v), "Inspira");
        avanza(1000);
        assert_eq!(cerchio(&v), fermo);
        avanza(1400);
        assert_eq!((cerchio(&v), parola(&v)), (fermo, "Inspira"), "a 2,4 s ancora l'inspiro");
        avanza(200);
        assert_eq!((cerchio(&v), parola(&v)), (fermo, "Espira"), "a metà di 5 s l'espiro");
        avanza(3000);
        assert_eq!((cerchio(&v), parola(&v)), (fermo, "Espira"), "dopo il respiro resta fermo");

        // Senza movimento ridotto il cerchio cresce durante l'inspiro e cala nell'espiro.
        let (v, _e) = velo(false);
        let inizio = cerchio(&v);
        // Il timer dell'inspiro scatta al primo giro; l'animazione parte da lì (come
        // `fine_scorrimento`: in due passi).
        avanza(20);
        avanza(1000);
        let meta_inspiro = cerchio(&v);
        assert!(meta_inspiro > inizio, "il cerchio cresce: {inizio} → {meta_inspiro}");
        avanza(1600);
        assert_eq!(parola(&v), "Espira");
        avanza(2000);
        assert!(cerchio(&v) < meta_inspiro, "e poi cala");
    }

    /// Narrator: il velo è un gruppo col titolo come nome (Slint 1.18 non ha il ruolo «dialog»);
    /// «Apri YouTube comunque · 4» è un pulsante non attivo, «Torna indietro» uno attivo.
    #[test]
    fn velo_per_narrator() {
        let (v, _e) = velo(false);
        let gruppo = elemento(&v, "Stai aprendo YouTube");
        assert_eq!(gruppo.accessible_role(), Some(AccessibleRole::Groupbox));
        let comunque = elemento(&v, "Apri YouTube comunque · 4");
        assert_eq!(comunque.accessible_role(), Some(AccessibleRole::Button));
        assert_eq!(comunque.accessible_enabled(), Some(false));
        let indietro = elemento(&v, "Torna indietro");
        assert_eq!(indietro.accessible_role(), Some(AccessibleRole::Button));
        assert_eq!(indietro.accessible_enabled(), Some(true));
        // Il titolo si legge una volta sola: come nome del gruppo, non anche come testo.
        assert_eq!(ElementHandle::find_by_accessible_label(&v, "Stai aprendo YouTube").count(), 1);
    }

    /// La card è 420 × 440, come la variante B misurata in G3.0 (`sistema::velo` la centra).
    #[test]
    fn card_420_per_440() {
        let (v, _e) = velo(false);
        let s = v.window().size().to_logical(v.window().scale_factor());
        assert_eq!((s.width, s.height), (crate::sistema::velo::LARGHEZZA_CARD as f32, crate::sistema::velo::ALTEZZA_CARD as f32));
    }

    /// m5 di G3.4: il gancio di `main.rs` riconosce la card dal titolo (e la mostra senza
    /// attivarla): `TITOLO` dev'essere proprio il `title` di `velo.slint`.
    #[test]
    fn titolo_della_card() {
        let sorgente = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/velo.slint")).expect("velo.slint");
        assert!(sorgente.contains(&format!("title: \"{}\";", crate::sistema::velo::TITOLO)), "title di velo.slint = sistema::velo::TITOLO");
    }
}

/// H2, Task 5: Impostazioni › Avvisi. Un modulo a sé, in fondo al file: `verifica_permessi.py`
/// legge come corpo di un test protetto (`nega_e_secondo_stesso_peso`, con una `{` dentro una
/// stringa) anche i test che lo seguono in `accessibilita`, e qui non lo tocca.
mod avvisi {
    use super::{etichetta_col_fuoco, piattaforma_di_prova, tasto};
    use crate::FinestraImpostazioni;
    use i_slint_backend_testing::{AccessibleRole, ElementHandle};
    use slint::{ComponentHandle, Model, ModelRc, VecModel};

    fn di_ruolo(f: &FinestraImpostazioni, nome: &str, ruolo: AccessibleRole) -> Option<ElementHandle> {
        ElementHandle::find_by_accessible_label(f, nome).find(|e| e.accessible_role() == Some(ruolo))
    }

    /// Impostazioni › Avvisi con le righe di serie come le scrive il ponte (`righe(.., true)`, P7)
    /// e i suoni (`set_suoni_disponibili(true)`, come `set_con_focus`). Il «›» riscrive le righe
    /// come fa Rust, riga per riga: i controlli restano e il fuoco con loro.
    fn scheda_avvisi(con_focus: bool) -> FinestraImpostazioni {
        use crate::avvisi::{Regole, TipoAvviso};
        use crate::ponte::con_avvisi::righe_ui;
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        let modello = std::rc::Rc::new(VecModel::from(righe_ui(&Regole::default(), |_| true, None, true)));
        f.set_righe_avvisi(ModelRc::from(modello.clone()));
        f.on_apri_avviso(move |id| {
            let righe = righe_ui(&Regole::default(), |_| true, TipoAvviso::da_id(&id), true);
            for (i, r) in righe.into_iter().enumerate() {
                if modello.row_data(i).as_ref() != Some(&r) {
                    modello.set_row_data(i, r);
                }
            }
        });
        f.set_suoni_disponibili(true);
        f.set_con_focus(con_focus);
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_AVVISI);
        f.show().expect("impostazioni mostrate nel backend di prova");
        // Alta abbastanza da vedere tutte le righe (la ricerca salta ciò che lo scorrimento nasconde).
        f.window().set_size(slint::LogicalSize::new(720.0, 2600.0));
        f.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        f
    }

    /// Le schede della colonna, nell'ordine mostrato (la ricerca può trovare la stessa più volte).
    fn schede_mostrate(f: &FinestraImpostazioni) -> Vec<String> {
        let mut schede: Vec<(usize, String)> = i_slint_backend_testing::ElementQuery::from_root(f)
            .match_descendants()
            .match_accessible_role(AccessibleRole::Tab)
            .find_all()
            .into_iter()
            .filter_map(|e| Some((e.accessible_item_index()?, e.accessible_label()?.to_string())))
            .collect();
        schede.sort();
        schede.dedup();
        schede.into_iter().map(|(_, nome)| nome).collect()
    }

    /// H2, D18: «Avvisi» sta subito dopo «Isola» e prima del Focus, su ogni sistema; Narrator la
    /// dice «scheda 2 di 10» (col Focus), ↓ e ↑ la attraversano, `apri_alla_sezione` la apre.
    #[test]
    fn sezione_avvisi_dopo_isola() {
        use crate::finestra_impostazioni::{apri_alla_sezione, mostra_sezione_chiesta, SEZIONE_AVVISI};
        let f = scheda_avvisi(true);
        assert_eq!(
            schede_mostrate(&f),
            ["Isola", "Avvisi", "Focus", "Agenti", "Account Google", "Casa", "Dispositivi", "Collegamenti", "Sistema", "Informazioni"]
        );
        let avvisi = di_ruolo(&f, "Avvisi", AccessibleRole::Tab).expect("la voce «Avvisi»");
        assert_eq!((avvisi.accessible_item_index(), avvisi.accessible_item_count()), (Some(1), Some(10)), "scheda 2 di 10");
        assert_eq!(avvisi.accessible_item_selected(), Some(true));
        assert!(avvisi.size().height >= 32.0);
        // Il contenuto: la testata, i due interruttori generali e i gruppi.
        let testi: Vec<String> = i_slint_backend_testing::ElementQuery::from_root(&f)
            .match_descendants()
            .match_accessible_role(AccessibleRole::Text)
            .find_all()
            .into_iter()
            .filter_map(|e| e.accessible_label().map(|l| l.to_string()))
            .collect();
        for atteso in [
            "Dove arriva ogni avviso, per quanto resta, se suona.",
            "Gli avvisi che lo prevedono compaiono anche fra le notifiche di Windows.",
            "Un suono breve per gli avvisi che lo prevedono, al più uno ogni 10 secondi.",
            "AGENTI",
            "CASA",
            "PC",
            "FOCUS",
            "SISTEMA",
            "ACCOUNT GOOGLE",
        ] {
            assert!(testi.iter().any(|t| t == atteso), "manca «{atteso}»");
        }
        assert_eq!(di_ruolo(&f, "Notifiche di Windows", AccessibleRole::Switch).and_then(|e| e.accessible_checked()), Some(true));
        assert_eq!(di_ruolo(&f, "Suoni", AccessibleRole::Switch).and_then(|e| e.accessible_checked()), Some(false));
        // Una riga per tipo acceso, col nome e il riassunto per Narrator, «Prova» e il «›».
        for t in crate::avvisi::TUTTI.iter().filter(|t| t.disponibile()) {
            assert!(di_ruolo(&f, &format!("Prova: {}", t.nome()), AccessibleRole::Button).is_some(), "Prova di {t:?}");
            assert!(di_ruolo(&f, &format!("Apri le regole di {}", t.nome()), AccessibleRole::Button).is_some(), "› di {t:?}");
        }
        assert!(di_ruolo(&f, "Claude ti aspetta, Pillola e Windows · 20 s", AccessibleRole::Groupbox).is_some());
        assert!(di_ruolo(&f, "Permesso di Claude, Pillola, sempre · Windows", AccessibleRole::Groupbox).is_some());
        // Senza Focus (fuori da Windows): otto schede, Avvisi sempre seconda; «Suoni» non c'è.
        let g = scheda_avvisi(false);
        g.set_suoni_disponibili(false);
        assert_eq!(schede_mostrate(&g), ["Isola", "Avvisi", "Agenti", "Casa", "Dispositivi", "Collegamenti", "Sistema", "Informazioni"]);
        assert!(di_ruolo(&g, "Suoni", AccessibleRole::Switch).is_none(), "«Suoni» solo dove il sistema li regge");
        {
            use slint::platform::Key;
            g.set_sezione(3);
            tasto(&g, Key::Tab);
            assert_eq!(etichetta_col_fuoco(&g), "Isola");
            tasto(&g, Key::DownArrow);
            assert_eq!((g.get_sezione(), etichetta_col_fuoco(&g).as_str()), (SEZIONE_AVVISI, "Avvisi"), "↓ da Isola");
            tasto(&g, Key::DownArrow);
            assert_eq!(g.get_sezione(), crate::finestra_impostazioni::SEZIONE_CLAUDE, "poi Agenti");
            tasto(&g, Key::UpArrow);
            tasto(&g, Key::UpArrow);
            assert_eq!(g.get_sezione(), 3, "↑ torna a Isola");
        }
        // «Impostazioni › Avvisi» si chiede come le altre sezioni.
        let mut vista = None;
        apri_alla_sezione(SEZIONE_AVVISI, || {
            let h = FinestraImpostazioni::new().expect("impostazioni");
            mostra_sezione_chiesta(&h);
            vista = Some(h.get_sezione());
            true
        });
        assert_eq!(vista, Some(SEZIONE_AVVISI));
    }

    /// Impostazioni › Account Google, nello stato chiesto da `prepara`, alla misura data.
    fn scheda_google(misura: (f32, f32), prepara: impl Fn(&FinestraImpostazioni)) -> FinestraImpostazioni {
        piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_con_focus(true);
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_GOOGLE);
        prepara(&f);
        f.show().expect("impostazioni mostrate nel backend di prova");
        f.window().set_size(slint::LogicalSize::new(misura.0, misura.1));
        f.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        f
    }

    fn collegata(f: &FinestraImpostazioni) {
        f.set_google_con_client(true);
        f.set_google_client("Scelto".into());
        f.set_google_collegato(true);
        f.set_google_account("paolo@example.com · Agenda ✓ · Mail ✓".into());
    }

    /// H3, D8: «Account Google» sta subito dopo Agenti e solo dove c'è `con-focus` (Windows);
    /// testi, ruoli e nomi per Narrator, tastiera, e il pulsante che «Ricollega» chiede in ogni stato.
    #[test]
    fn sezione_google_si_vede_e_si_naviga() {
        use crate::finestra_impostazioni::{PUNTO_GOOGLE, SEZIONE_GOOGLE};
        use slint::platform::Key;
        let pulsante = |f: &FinestraImpostazioni, nome: &str| di_ruolo(f, nome, AccessibleRole::Button);
        let dice = |f: &FinestraImpostazioni, testo: &str| di_ruolo(f, testo, AccessibleRole::Text).is_some();
        let grande = (720.0, 900.0);

        // Senza file del client.
        let f = scheda_google(grande, |_| {});
        let voce = di_ruolo(&f, "Account Google", AccessibleRole::Tab).expect("la voce «Account Google»");
        assert_eq!((voce.accessible_item_index(), voce.accessible_item_count()), (Some(4), Some(10)), "scheda 5 di 10");
        assert_eq!(voce.accessible_item_selected(), Some(true));
        for testo in [
            "Agenda e numeri della Mail, in sola lettura.",
            "Su console.cloud.google.com, una volta sola:",
            "1. Crea un progetto e attiva Google Calendar API e Gmail API.",
            "2. Prepara la schermata di consenso, di tipo «Esterno», e aggiungi il tuo indirizzo agli utenti di test.",
            "3. Crea un client «App desktop» e scarica subito il file JSON: dopo, Google non mostra più il segreto.",
            "1 · File del client",
            "2 · Account",
            "Si apre il browser: scegli l'account e consenti. isola non legge le tue mail: solo quante sono da leggere.",
            "Google scriverà che isola può modificare le etichette: è il permesso più piccolo che dà i numeri. isola le legge e basta.",
        ] {
            assert!(dice(&f, testo), "manca «{testo}»");
        }
        assert_eq!(pulsante(&f, "Collega Google").expect("«Collega Google»").accessible_enabled(), Some(false), "prima il file");
        assert!(pulsante(&f, "Scollega").is_none());
        assert!(di_ruolo(&f, "Quando avvisarti di un impegno", AccessibleRole::Combobox).is_none());

        // I comandi, da tastiera: Tab porta al file, poi a «Collega Google»; Invio e Spazio premono.
        let detti = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let ascolta = |f: &FinestraImpostazioni| {
            let d = detti.clone();
            f.on_google_scegli_file(move || d.borrow_mut().push("file".into()));
            let d = detti.clone();
            f.on_google_collega(move || d.borrow_mut().push("collega".into()));
            let d = detti.clone();
            f.on_google_annulla(move || d.borrow_mut().push("annulla".into()));
            let d = detti.clone();
            f.on_google_scollega(move || d.borrow_mut().push("scollega".into()));
            let d = detti.clone();
            f.on_google_chiedi_scollega(move || d.borrow_mut().push("chiedi".into()));
            let d = detti.clone();
            f.on_google_cambia_avviso(move |i| d.borrow_mut().push(format!("avviso {i}")));
            let d = detti.clone();
            f.on_chiudi(move || d.borrow_mut().push("chiudi".into()));
        };
        ascolta(&f);
        f.set_google_con_client(true);
        f.set_google_client("Scelto".into());
        assert!(dice(&f, "Scelto"));
        assert!(!dice(&f, "Su console.cloud.google.com, una volta sola:"), "col file la guida non serve più");
        tasto(&f, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&f), "Account Google");
        tasto(&f, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&f), "Scegli il file del client…");
        tasto(&f, Key::Return);
        tasto(&f, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&f), "Collega Google");
        tasto(&f, Key::Space);
        // In attesa lo stesso pulsante dice «Annulla» e tiene il fuoco.
        f.set_google_attesa(true);
        f.set_google_account("In attesa del browser… Se Google mostra un errore, premi Annulla.".into());
        assert!(pulsante(&f, "Annulla").is_some() && pulsante(&f, "Collega Google").is_none());
        assert_eq!(etichetta_col_fuoco(&f), "Annulla");
        tasto(&f, Key::Return);
        assert_eq!(std::mem::take(&mut *detti.borrow_mut()), ["file", "collega", "annulla"]);

        // Collegato: «Scollega» e i minuti di preavviso; il fuoco rimasto senza pulsante va alla finestra.
        f.set_google_attesa(false);
        collegata(&f);
        f.invoke_google_fuoco();
        assert_eq!(etichetta_col_fuoco(&f), "");
        assert!(dice(&f, "paolo@example.com · Agenda ✓ · Mail ✓"));
        assert!(pulsante(&f, "Collega Google").is_none() && pulsante(&f, "Annulla").is_none() && pulsante(&f, "Ricollega").is_none());
        pulsante(&f, "Scollega").expect("«Scollega»").invoke_accessible_default_action();
        let minuti = di_ruolo(&f, "Quando avvisarti di un impegno", AccessibleRole::Combobox).expect("la scelta dei minuti");
        for (i, nome) in ["All'inizio", "5 min", "10 min", "15 min"].into_iter().enumerate() {
            f.set_google_avviso(i as i32);
            assert_eq!(minuti.accessible_value().as_deref(), Some(nome));
        }
        tasto(&f, Key::Escape);
        assert_eq!(std::mem::take(&mut *detti.borrow_mut()), ["chiedi", "chiudi"]);

        // Il fuoco altrove non si sposta quando i pulsanti cambiano; su «Scollega», che sparisce, sì.
        let g = scheda_google(grande, collegata);
        for atteso in ["Account Google", "Scegli il file del client…", "Scollega"] {
            tasto(&g, Key::Tab);
            assert_eq!(etichetta_col_fuoco(&g), atteso);
            if atteso != "Scollega" {
                g.set_google_collegato(false);
                g.invoke_google_fuoco();
                assert_eq!(etichetta_col_fuoco(&g), atteso, "il fuoco non si sposta");
                g.set_google_collegato(true);
            }
        }
        g.set_google_collegato(false);
        g.invoke_google_fuoco();
        assert_ne!(etichetta_col_fuoco(&g), "Scollega");

        // L'esito, anche il più lungo, sta intero nella sezione; e nessun pulsante è tagliato.
        let lungo = "Scollegato da isola, ma l'accesso su Google può essere rimasto. Toglilo dalla pagina del tuo account Google, fra le app collegate.";
        let rimasto = "L'accesso di prima può essere rimasto su Google. Toglilo dalla pagina del tuo account Google, fra le app collegate.";
        for (larga, alta) in [(720.0, 900.0), (600.0, 900.0)] {
            let g = scheda_google((larga, alta), |f| {
                collegata(f);
                f.set_google_ricollega(true);
                f.set_google_esito(lungo.into());
                f.set_google_esito_errore(true);
                f.set_google_rimasto(rimasto.into());
            });
            assert!(pulsante(&g, "Ricollega").is_some() && pulsante(&g, "Scollega").is_some());
            for testo in [lungo, rimasto, "paolo@example.com · Agenda ✓ · Mail ✓", "1 · File del client"] {
                let e = di_ruolo(&g, testo, AccessibleRole::Text).unwrap_or_else(|| panic!("«{testo}» a {larga}"));
                let (a, d) = (e.absolute_position(), e.size());
                assert!(d.width > 0.0 && d.height > 0.0 && a.x > 200.0 && a.x + d.width <= larga - 28.0 + 0.5, "«{testo}» a {larga}: {a:?} {d:?}");
                assert!(a.y + d.height <= alta - 24.0, "«{testo}» a {larga}: {a:?} {d:?}");
            }
            let tagliati = super::accessibilita::pulsanti_tagliati(&g, larga);
            assert!(tagliati.is_empty(), "{}", tagliati.join("\n"));
        }

        // «Ricollega» della voce: il fuoco va sul pulsante che serve, in ogni stato.
        type Prepara = fn(&FinestraImpostazioni);
        let stati: [(Prepara, &str); 3] = [
            (|_| {}, "Scegli il file del client…"),
            (|f| f.set_google_con_client(true), "Collega Google"),
            (
                |f| {
                    collegata(f);
                    f.set_google_ricollega(true);
                },
                "Ricollega",
            ),
        ];
        for (prepara, atteso) in stati {
            let g = scheda_google(grande, |f| {
                prepara(f);
                f.set_campo_chiesto(PUNTO_GOOGLE.campo.into());
            });
            slint::platform::update_timers_and_animations();
            let _ = pulsante(&g, atteso);
            slint::platform::update_timers_and_animations();
            assert_eq!(etichetta_col_fuoco(&g), atteso);
            // Come gli altri punti (`impostazioni_di_apre_il_punto_giusto`): la richiesta si dimentica.
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(6000));
            assert_eq!(g.get_campo_chiesto().as_str(), "", "{atteso}: la richiesta si dimentica");
        }

        // La colonna con dieci voci sta nella finestra più bassa.
        let bassa = scheda_google((600.0, 470.0), collegata);
        let ultima = di_ruolo(&bassa, "Informazioni", AccessibleRole::Tab).expect("l'ultima voce");
        let fine = ultima.absolute_position().y + ultima.size().height;
        assert!(fine <= 470.0, "l'ultima voce finisce a {fine}");

        // Fuori da Windows la voce non c'è e la sezione nemmeno.
        let g = scheda_avvisi(false);
        assert_eq!(schede_mostrate(&g).len(), 8);
        g.set_sezione(SEZIONE_GOOGLE);
        assert!(pulsante(&g, "Collega Google").is_none());
    }

    /// Esito e avvisi si annunciano da soli: i loro testi ci sono sempre, vuoti, e non lasciano buchi.
    #[test]
    fn esiti_di_google_annunciati() {
        use i_slint_backend_testing::AccessibleLiveness;
        let y = |f: &FinestraImpostazioni| di_ruolo(f, "Quando avvisarti di un impegno", AccessibleRole::Combobox).expect("la scelta dei minuti").absolute_position().y;
        let vivi = |f: &FinestraImpostazioni| -> Vec<(String, f32)> {
            i_slint_backend_testing::ElementQuery::from_root(f)
                .match_descendants()
                .match_accessible_role(AccessibleRole::Text)
                .find_all()
                .into_iter()
                .filter(|e| e.accessible_live_region() == Some(AccessibleLiveness::Polite))
                .map(|e| (e.accessible_label().unwrap_or_default().to_string(), e.size().height))
                .collect()
        };
        let f = scheda_google((600.0, 900.0), collegata);
        let vuoti = vivi(&f);
        // La ricerca rende più volte lo stesso elemento: il numero serve solo a vedere che non cambia.
        assert!(vuoti.len() >= 3);
        assert!(vuoti.iter().all(|(t, h)| t.is_empty() && *h == 0.0), "{vuoti:?}");
        let card = di_ruolo(&f, "paolo@example.com · Agenda ✓ · Mail ✓", AccessibleRole::Text).unwrap();
        assert!(y(&f) - (card.absolute_position().y + card.size().height) < 60.0, "nessun buco dove non si dice nulla");
        let prima = y(&f);
        f.set_google_esito("Collegato.".into());
        f.set_google_rimasto("Rimasto.".into());
        f.set_google_forse("Forse.".into());
        let mut detti = vivi(&f);
        assert_eq!(detti.len(), vuoti.len(), "sono gli stessi testi, non nuovi");
        detti.truncate(3);
        assert_eq!(detti.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["Collegato.", "Rimasto.", "Forse."]);
        assert!(detti.iter().all(|(_, h)| *h > 10.0) && y(&f) > prima + 30.0, "{detti:?}");
    }

    /// Da ricollegare si dice perché, al posto delle spiegazioni del primo collegamento.
    #[test]
    fn google_scaduto_dice_perche() {
        let scaduto = "isola non riesce più a usare l'accesso a Google. Se l'app su Google Cloud è «in prova», scade ogni 7 giorni: pubblicala, poi ricollega.";
        let spiega = "Si apre il browser: scegli l'account e consenti. isola non legge le tue mail: solo quante sono da leggere.";
        for (e_scaduto, ce, non_ce) in [(true, scaduto, spiega), (false, spiega, scaduto)] {
            let f = scheda_google((600.0, 900.0), |f| {
                collegata(f);
                f.set_google_ricollega(true);
                f.set_google_scaduto(e_scaduto);
            });
            assert!(di_ruolo(&f, ce, AccessibleRole::Text).is_some() && di_ruolo(&f, non_ce, AccessibleRole::Text).is_none(), "{e_scaduto}");
        }
    }

    /// Le immagini di Impostazioni › Account Google, una per stato, alla larghezza minima. Non gira nella
    /// suite: `FOTO_GOOGLE=<cartella> cargo test foto_dell_account_google -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "scrive le foto del rapporto: si lancia a mano con FOTO_GOOGLE"]
    fn foto_dell_account_google() {
        let Some(cartella) = std::env::var_os("FOTO_GOOGLE") else { return };
        super::piattaforma_che_disegna();
        type Prepara = fn(&FinestraImpostazioni);
        let stati: [(&str, Prepara); 9] = [
            ("senza-file", |f| {
                f.set_google_client("Nessuno. È il file JSON che scarichi da Google Cloud.".into());
                f.set_google_account("Prima scegli il file del client.".into());
            }),
            ("pronta", |f| {
                f.set_google_con_client(true);
                f.set_google_client("Scelto".into());
                f.set_google_account("Non collegato".into());
            }),
            ("in-attesa", |f| {
                f.set_google_con_client(true);
                f.set_google_client("Scelto".into());
                f.set_google_attesa(true);
                f.set_google_account("In attesa del browser… Se Google mostra un errore, premi Annulla.".into());
            }),
            ("collegata", |f| {
                collegata(f);
                f.set_google_client("Scelto. Se ne scegli un altro, l'account si scollega.".into());
                f.set_google_esito("Collegato.".into());
            }),
            ("permesso-mancante", |f| {
                collegata(f);
                f.set_google_account("paolo@example.com · Agenda ✓ · Mail non autorizzata".into());
                f.set_google_ricollega(true);
                f.set_google_esito("Manca il permesso per la Mail. Per averlo, ricollega e lascia spuntata la sua casella.".into());
            }),
            ("da-ricollegare", |f| {
                collegata(f);
                f.set_google_account("paolo@example.com · da ricollegare".into());
                f.set_google_ricollega(true);
                f.set_google_scaduto(true);
            }),
            ("google-rifiuta", |f| {
                collegata(f);
                f.set_google_client("Scelto. Se ne scegli un altro, l'account si scollega.".into());
                f.set_google_esito(format!("{} {}", crate::ponte::con_google::AGENDA_RIFIUTATA, crate::ponte::con_google::MAIL_RIFIUTATA).into());
            }),
            ("avviso-di-revoca", |f| {
                f.set_google_con_client(true);
                f.set_google_client("Scelto".into());
                f.set_google_account("Non collegato".into());
                f.set_google_rimasto("Scollegato da isola, ma l'accesso su Google può essere rimasto. Toglilo dalla pagina del tuo account Google, fra le app collegate.".into());
                f.set_google_forse("Se hai usato un altro account Google, il suo accesso può essere rimasto. Toglilo dalla pagina del tuo account Google, fra le app collegate.".into());
            }),
            ("conferma", |f| {
                collegata(f);
                f.set_google_conferma(true);
            }),
        ];
        for (nome, prepara) in stati {
            let f = scheda_google((600.0, 640.0), prepara);
            slint::platform::update_timers_and_animations();
            // La sezione appena scelta chiude le conferme: si riapre dopo.
            prepara(&f);
            slint::platform::update_timers_and_animations();
            let foto = f.window().take_snapshot().expect("il disegno delle Impostazioni");
            let byte: Vec<u8> = foto.as_slice().iter().flat_map(|px| [px.r, px.g, px.b, px.a]).collect();
            let dove = std::path::Path::new(&cartella).join(format!("google-{nome}.png"));
            image::save_buffer(dove, &byte, foto.width(), foto.height(), image::ExtendedColorType::Rgba8).expect("foto scritta");
        }
    }

    /// La conferma di «Scollega»: il fuoco nasce su «Annulla»; Esc e «Annulla» la chiudono e il fuoco torna
    /// su «Scollega»; cambiando sezione non resta in sospeso; se la chiude isola la tastiera non si perde.
    #[test]
    fn conferma_di_scollega_google() {
        use slint::platform::Key;
        let gira = |f: &FinestraImpostazioni| {
            for _ in 0..3 {
                slint::platform::update_timers_and_animations();
                let _ = di_ruolo(f, "Scollega", AccessibleRole::Button);
            }
        };
        let gruppo = |f: &FinestraImpostazioni| di_ruolo(f, "Conferma: scollegare Google", AccessibleRole::Groupbox);
        let f = scheda_google((600.0, 900.0), collegata);
        let detti = std::rc::Rc::new(std::cell::RefCell::new(Vec::<&str>::new()));
        let (d, w) = (detti.clone(), f.as_weak());
        f.on_google_chiedi_scollega(move || {
            d.borrow_mut().push("chiedi");
            w.unwrap().set_google_conferma(true);
        });
        let (d, w) = (detti.clone(), f.as_weak());
        f.on_google_scollega(move || {
            d.borrow_mut().push("scollega");
            w.unwrap().set_google_conferma(false);
            w.unwrap().set_google_collegato(false);
        });
        let d = detti.clone();
        f.on_chiudi(move || d.borrow_mut().push("chiudi"));
        for _ in 0..3 {
            tasto(&f, Key::Tab);
        }
        for chiude in [Key::Escape, Key::Return] {
            assert_eq!(etichetta_col_fuoco(&f), "Scollega");
            tasto(&f, Key::Return);
            gira(&f);
            assert!(gruppo(&f).is_some());
            for testo in ["Scollegare Google?", "Agenda e Mail si svuotano e isola toglie l'accesso anche da Google."] {
                assert!(di_ruolo(&f, testo, AccessibleRole::Text).is_some(), "{testo}");
            }
            assert_eq!(etichetta_col_fuoco(&f), "Annulla");
            assert!(super::accessibilita::pulsanti_tagliati(&f, 600.0).is_empty());
            tasto(&f, chiude);
            gira(&f);
            assert!(gruppo(&f).is_none());
        }
        assert_eq!(etichetta_col_fuoco(&f), "Scollega");
        assert_eq!(std::mem::take(&mut *detti.borrow_mut()), ["chiedi", "chiedi"], "Esc non chiude la finestra");

        // Cambiando sezione si chiude.
        tasto(&f, Key::Return);
        gira(&f);
        f.set_sezione(0);
        gira(&f);
        assert!(!f.get_google_conferma());
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_GOOGLE);
        gira(&f);

        // La chiude isola (un file nuovo): Esc arriva ancora alla finestra.
        f.set_google_conferma(true);
        gira(&f);
        assert_eq!(etichetta_col_fuoco(&f), "Annulla");
        f.set_google_conferma(false);
        gira(&f);
        detti.borrow_mut().clear();
        tasto(&f, Key::Escape);
        assert_eq!(std::mem::take(&mut *detti.borrow_mut()), ["chiudi"]);

        // Confermato: scollega, e la tastiera non si perde.
        f.set_google_conferma(true);
        gira(&f);
        tasto(&f, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&f), "Scollega");
        tasto(&f, Key::Return);
        gira(&f);
        tasto(&f, Key::Escape);
        assert_eq!(*detti.borrow(), ["scollega", "chiudi"]);
    }

    /// H2, D18: Invio sul «›» apre la riga sul posto e Tab ci entra (Dove, Per quanto, Suono,
    /// Anche durante il Focus, Testo nella notifica); Esc chiude la riga, il fuoco torna sul «›» e
    /// la finestra resta; aprendone un'altra la prima si chiude.
    #[test]
    fn riga_si_apre_e_tab_ci_entra() {
        use slint::platform::Key;
        let f = scheda_avvisi(true);
        let chiusure = std::rc::Rc::new(std::cell::Cell::new(0));
        let c = chiusure.clone();
        f.on_chiudi(move || c.set(c.get() + 1));
        assert!(di_ruolo(&f, "Dove", AccessibleRole::Combobox).is_none(), "di serie nessuna riga aperta");
        let apri = "Apri le regole di Claude ti aspetta";
        for _ in 0..30 {
            if etichetta_col_fuoco(&f) == apri {
                break;
            }
            tasto(&f, Key::Tab);
        }
        assert_eq!(etichetta_col_fuoco(&f), apri, "Tab arriva al «›»");
        tasto(&f, Key::Return);
        assert_eq!(f.get_avviso_aperto().as_str(), "claude-aspetta");
        assert!(di_ruolo(&f, "Chiudi le regole di Claude ti aspetta", AccessibleRole::Button).is_some(), "il «›» dice che chiude");
        let mut tappe = Vec::new();
        for _ in 0..5 {
            tasto(&f, Key::Tab);
            tappe.push(etichetta_col_fuoco(&f));
        }
        assert_eq!(tappe, ["Dove", "Per quanto", "Suono", "Anche durante il Focus", "Testo nella notifica"]);
        let dove = di_ruolo(&f, "Dove", AccessibleRole::Combobox).expect("Dove");
        assert_eq!(dove.accessible_value().as_deref(), Some("Pillola e Windows"));
        assert_eq!(di_ruolo(&f, "Per quanto", AccessibleRole::Combobox).and_then(|e| e.accessible_value()).as_deref(), Some("20 s"));
        assert_eq!(di_ruolo(&f, "Testo nella notifica", AccessibleRole::Combobox).and_then(|e| e.accessible_value()).as_deref(), Some("Completo"));
        assert_eq!(di_ruolo(&f, "Suono", AccessibleRole::Switch).and_then(|e| e.accessible_checked()), Some(false));
        // Le scelte vanno a Rust col campo e l'indice.
        let cambi = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let c = cambi.clone();
        f.on_cambia_avviso(move |tipo, campo, i| c.borrow_mut().push(format!("{tipo} {campo} {i}")));
        di_ruolo(&f, "Suono", AccessibleRole::Switch).expect("Suono").invoke_accessible_default_action();
        di_ruolo(&f, "Anche durante il Focus", AccessibleRole::Switch).expect("Focus").invoke_accessible_default_action();
        dove.invoke_accessible_default_action();
        di_ruolo(&f, "Solo Windows", AccessibleRole::ListItem).expect("Solo Windows").invoke_accessible_default_action();
        assert_eq!(*cambi.borrow(), ["claude-aspetta suono 1", "claude-aspetta focus 1", "claude-aspetta dove 2"]);
        // Esc: la riga si chiude, la finestra resta, il fuoco torna sul «›».
        tasto(&f, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&f), "Per quanto");
        tasto(&f, Key::Escape);
        assert_eq!(chiusure.get(), 0, "la finestra resta");
        assert_eq!(f.get_avviso_aperto().as_str(), "");
        assert!(di_ruolo(&f, "Dove", AccessibleRole::Combobox).is_none(), "riga chiusa");
        assert_eq!(etichetta_col_fuoco(&f), apri, "il fuoco sul «›»");
        // Un secondo Esc chiude la finestra.
        tasto(&f, Key::Escape);
        assert_eq!(chiusure.get(), 1);
        // Una riga alla volta.
        di_ruolo(&f, apri, AccessibleRole::Button).expect("›").invoke_accessible_default_action();
        di_ruolo(&f, "Apri le regole di Errore di Claude", AccessibleRole::Button).expect("› di Errore").invoke_accessible_default_action();
        assert!(di_ruolo(&f, apri, AccessibleRole::Button).is_some(), "la prima si è chiusa");
        assert!(di_ruolo(&f, "Chiudi le regole di Errore di Claude", AccessibleRole::Button).is_some());
        assert_eq!(ElementHandle::find_by_accessible_label(&f, "Dove").count(), 1, "un solo «Dove»");
    }

    /// H2-1, D12: la riga aperta del Permesso non ha il selettore «Dove» (dice «Pillola, sempre»,
    /// con la nota), né «Per quanto» né «Anche durante il Focus»; «Suono» e «Testo nella notifica» sì.
    #[test]
    fn permesso_dove_fisso_con_la_nota() {
        let f = scheda_avvisi(true);
        di_ruolo(&f, "Apri le regole di Permesso di Claude", AccessibleRole::Button).expect("›").invoke_accessible_default_action();
        assert_eq!(f.get_avviso_aperto().as_str(), "permesso");
        assert!(di_ruolo(&f, "Dove", AccessibleRole::Combobox).is_none(), "nessun selettore «Dove»");
        assert!(di_ruolo(&f, "Per quanto", AccessibleRole::Combobox).is_none());
        assert!(di_ruolo(&f, "Anche durante il Focus", AccessibleRole::Switch).is_none());
        assert!(di_ruolo(&f, "Pillola, sempre", AccessibleRole::Text).is_some(), "il testo fisso");
        assert!(di_ruolo(&f, "I permessi si vedono sempre: è una regola di sicurezza.", AccessibleRole::Text).is_some(), "la nota");
        assert!(di_ruolo(&f, "Suono", AccessibleRole::Switch).is_some());
        assert!(di_ruolo(&f, "Testo nella notifica", AccessibleRole::Combobox).is_some());
    }

    /// I due interruttori generali, dal ponte alla configurazione salvata: «Notifiche di Windows»
    /// spento → `avvisi.notificheWindows` falso; «Suoni» acceso → vero.
    #[test]
    fn interruttori_generali_degli_avvisi() {
        let (_s, p, _pillola, _d) = crate::ponte::test::ponte_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        p.collega_avvisi_di_prova(&f);
        f.set_sezione(crate::finestra_impostazioni::SEZIONE_AVVISI);
        f.show().expect("mostrate");
        f.window().set_size(slint::LogicalSize::new(720.0, 2600.0));
        let salvato = |chiave: &str| p.casa().con_config(|c| serde_json::to_value(&c.avvisi).expect("json")[chiave].clone());
        assert_eq!(salvato("notificheWindows"), serde_json::json!(true));
        assert_eq!(salvato("suoni"), serde_json::json!(false));
        let windows = di_ruolo(&f, "Notifiche di Windows", AccessibleRole::Switch).expect("Notifiche di Windows");
        windows.invoke_accessible_default_action();
        assert_eq!(salvato("notificheWindows"), serde_json::json!(false));
        assert_eq!(windows.accessible_checked(), Some(false));
        let suoni = di_ruolo(&f, "Suoni", AccessibleRole::Switch).expect("Suoni");
        suoni.invoke_accessible_default_action();
        assert_eq!(salvato("suoni"), serde_json::json!(true));
        assert_eq!(suoni.accessible_checked(), Some(true));
    }

    /// H2, Task 6: Tab arriva a «Prova» di «Casa irraggiungibile», che Narrator chiama «Prova: Casa
    /// irraggiungibile»; Invio chiama `prova-avviso` con l'id del tipo.
    #[test]
    fn pulsante_prova() {
        use slint::platform::Key;
        let f = scheda_avvisi(true);
        let prove = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let c = prove.clone();
        f.on_prova_avviso(move |id| c.borrow_mut().push(id.to_string()));
        let nome = "Prova: Casa irraggiungibile";
        assert!(di_ruolo(&f, nome, AccessibleRole::Button).is_some(), "il nome per Narrator");
        for _ in 0..80 {
            if etichetta_col_fuoco(&f) == nome {
                break;
            }
            tasto(&f, Key::Tab);
        }
        assert_eq!(etichetta_col_fuoco(&f), nome, "Tab arriva a «Prova»");
        tasto(&f, Key::Return);
        assert_eq!(*prove.borrow(), ["casa-irraggiungibile"]);
    }
}

/// La pagina Agenda (H3, Task 6).
mod agenda {
    use super::{etichetta_col_fuoco, tasto};
    use crate::moduli::agenda::test::{giorni, letti, ore, roma, utc};
    use crate::moduli::agenda::{eventi_da, Evento};
    use crate::moduli::pagina_agenda;
    use crate::moduli::registro::Registro;
    use crate::moduli::{AGENDA, AGENTI, CASA, COLLEGAMENTI, FOCUS, PC};
    use crate::ponte::con_google::StatoGoogle;
    use crate::{Pannello, RigaAgendaUi};
    use api_google::{ErroreGoogle, EventoLetto};
    use i_slint_backend_testing::{AccessibleRole, ElementHandle};
    use slint::platform::Key;
    use slint::{ComponentHandle, Model, ModelRc, VecModel};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Giovedì 17/12/2026, ore 15:05 a Roma.
    fn adesso() -> i64 {
        utc(2026, 12, 17, 14, 5)
    }

    fn buono() -> StatoGoogle {
        StatoGoogle::Buono { alle: adesso(), saltati: 0 }
    }

    const LUNGO: &str = "Riunione trimestrale di allineamento fra progettazione, produzione e assistenza, con la revisione dei tempi di consegna";

    /// Lo schizzo di §4.7, con un titolo lungo in più e un impegno senza link.
    fn schizzo() -> Vec<Evento> {
        let l = |nome, v| letti(nome, v).remove(0);
        eventi_da(
            vec![
                l("Lavoro", vec![ore("sal", "Riunione SAL", utc(2026, 12, 17, 14, 0), 60), ore("marco", "Chiamata con Marco", utc(2026, 12, 17, 16, 30), 30)]),
                l("Famiglia", vec![giorni("viola", "Compleanno di Viola", (2026, 12, 17), 1)]),
                l("Calendario delle riunioni di progetto", vec![ore("lungo", LUNGO, utc(2026, 12, 18, 8, 0), 30)]),
            ],
            &roma,
        )
    }

    /// 60 impegni, uno ogni due ore: 65 righe con le intestazioni.
    fn sessanta() -> Vec<Evento> {
        eventi_da(letti("Lavoro", (0..60).map(|i| ore(&format!("{i}"), &format!("Impegno {i}"), adesso() + 60 + i * 7200, 45)).collect::<Vec<EventoLetto>>()), &roma)
    }

    /// Scrive la pagina come farebbe il ponte.
    fn scrivi(p: &Pannello, stato: &StatoGoogle, e: &[Evento]) {
        p.set_agenda_righe(ModelRc::new(VecModel::from(pagina_agenda::righe(e, adesso(), &roma))));
        p.set_agenda_sintesi(pagina_agenda::sintesi(stato, e, adesso(), &roma));
        p.set_agenda_stato(pagina_agenda::stato(stato, e, adesso(), &roma));
        p.set_agenda_nota(pagina_agenda::nota(stato).into());
    }

    fn registro() -> Registro {
        Registro::con_moduli(&[], &[&AGENTI, &FOCUS, &CASA, &PC, &COLLEGAMENTI, &AGENDA])
    }

    fn pagina(stato: &StatoGoogle, e: &[Evento]) -> (Pannello, Rc<RefCell<Vec<String>>>) {
        let (p, eventi) = super::pannello_comandi("agenda", vec![], vec![], vec![]);
        p.set_schede(ModelRc::new(VecModel::from(crate::pannello::schede_ui(&registro(), "agenda"))));
        let ev = eventi.clone();
        p.on_azione_pagina(move |m, a, r| ev.borrow_mut().push(format!("{m} {a} {r}")));
        scrivi(&p, stato, e);
        slint::platform::update_timers_and_animations();
        (p, eventi)
    }

    fn passa(ms: u64) {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
    }

    fn riga(p: &Pannello, titolo: &str) -> RigaAgendaUi {
        p.get_agenda_righe().iter().find(|r| r.titolo == titolo).unwrap_or_else(|| panic!("«{titolo}»"))
    }

    /// L'elemento della riga, dal suo nome per Narrator.
    fn elemento(p: &Pannello, titolo: &str) -> ElementHandle {
        let nome = riga(p, titolo).narratore;
        let e = ElementHandle::find_by_accessible_label(p, &nome).next();
        e.unwrap_or_else(|| panic!("«{nome}»"))
    }

    fn clic(p: &Pannello, e: &ElementHandle) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let (pos, lato) = (e.absolute_position(), e.size());
        let position = slint::LogicalPosition::new(pos.x + lato.width / 2.0, pos.y + lato.height / 2.0);
        p.window().dispatch_event(WindowEvent::PointerMoved { position });
        p.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
        p.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
    }

    #[test]
    fn pagina_agenda_tastiera_e_narrator() {
        let (p, eventi) = pagina(&buono(), &schizzo());
        // Ruoli e nomi; «N di M» conta solo gli impegni.
        for (i, titolo) in ["Riunione SAL", "Chiamata con Marco", "Compleanno di Viola", LUNGO].into_iter().enumerate() {
            let e = elemento(&p, titolo);
            assert_eq!(e.accessible_role(), Some(AccessibleRole::ListItem), "{titolo}");
            assert_eq!((e.accessible_item_index(), e.accessible_item_count()), (Some(i), Some(4)), "{titolo}");
        }
        let lista = ElementHandle::find_by_accessible_label(&p, "Impegni").next().expect("l'elenco");
        assert_eq!(lista.accessible_role(), Some(AccessibleRole::List));
        for giorno in ["Oggi", "Domani"] {
            let e = ElementHandle::find_by_accessible_label(&p, giorno).next().expect(giorno);
            assert_eq!(e.accessible_role(), Some(AccessibleRole::Text), "{giorno}");
        }
        let fuoco = |p: &Pannello| p.get_agenda_righe().iter().find(|r| r.narratore == etichetta_col_fuoco(p).as_str()).map(|r| r.titolo.to_string()).unwrap_or_else(|| etichetta_col_fuoco(p));

        // ↑/↓ fra gli impegni, senza le intestazioni; ai bordi si resta.
        tasto(&p, Key::UpArrow);
        assert_eq!(fuoco(&p), "Riunione SAL");
        for atteso in ["Chiamata con Marco", "Compleanno di Viola", LUNGO, LUNGO] {
            tasto(&p, Key::DownArrow);
            assert_eq!(fuoco(&p), atteso);
        }
        // Invio (e Spazio) sulla riga giusta: il suo numero.
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), [format!("agenda agenda.impegno {}", riga(&p, LUNGO).id)]);
        eventi.borrow_mut().clear();
        // Senza link non si apre, da tastiera, col clic né da Narrator.
        tasto(&p, Key::UpArrow);
        assert_eq!(fuoco(&p), "Compleanno di Viola");
        tasto(&p, Key::Return);
        tasto(&p, Key::Space);
        clic(&p, &elemento(&p, "Compleanno di Viola"));
        elemento(&p, "Compleanno di Viola").invoke_accessible_default_action();
        assert!(eventi.borrow().is_empty(), "{:?}", eventi.borrow());
        // Col clic e da Narrator le altre sì. Il fuoco da tastiera resta dov'era.
        clic(&p, &elemento(&p, "Chiamata con Marco"));
        elemento(&p, "Riunione SAL").invoke_accessible_default_action();
        let apre = |t: &str| format!("agenda agenda.impegno {}", riga(&p, t).id);
        assert_eq!(*eventi.borrow(), [apre("Chiamata con Marco"), apre("Riunione SAL")]);
        eventi.borrow_mut().clear();
        // Maiusc+Tab porta all'azione della testata, Tab ne torna; poi Tab esce verso le schede.
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::Backtab);
        assert_eq!(etichetta_col_fuoco(&p), "Apri Google Calendar");
        tasto(&p, Key::Return);
        assert_eq!(*eventi.borrow(), ["agenda agenda.calendario "]);
        eventi.borrow_mut().clear();
        tasto(&p, Key::Tab);
        assert_eq!(fuoco(&p), "Chiamata con Marco");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Panoramica, scheda 1 di 7");
        tasto(&p, Key::Backtab);
        assert_eq!(fuoco(&p), "Chiamata con Marco");
        tasto(&p, Key::Escape);
        assert_eq!(*eventi.borrow(), ["chiudi pannello"]);

        // Un titolo lungo finisce prima del calendario, e questo prima della freccia.
        let parti = |id: &str| ElementHandle::find_by_element_id(&p, id).map(|e| (e.absolute_position(), e.size())).collect::<Vec<_>>();
        let (titoli, calendari) = (parti("RigaImpegno::titolo-el"), parti("RigaImpegno::calendario-el"));
        assert_eq!((titoli.len(), calendari.len()), (4, 4));
        let destra = lista.absolute_position().x + lista.size().width;
        for ((tp, ts), (cp, cs)) in titoli.iter().zip(&calendari) {
            assert!(ts.width > 100.0 && tp.x + ts.width <= cp.x - 8.0, "il titolo copre il calendario: {tp:?} {ts:?} {cp:?}");
            assert!(cp.x + cs.width <= destra - 24.0, "il calendario copre la freccia");
        }
        assert!(titoli.iter().all(|(_, s)| s.width == titoli[0].1.width), "il titolo lungo non sposta le colonne");
        let sorgente = include_str!("../ui/impianti/agenda.slint");
        let inizio = sorgente.find("titolo-el := Text").expect("il titolo");
        assert!(sorgente[inizio..inizio + 400].contains("overflow: elide"), "il titolo lungo finisce con l'ellissi");
    }

    /// I1: lo stato a pagina e gli impegni non si vedono mai insieme, neanche se Rust li desse entrambi;
    /// con impegni la tastiera li raggiunge.
    #[test]
    fn pagina_agenda_mai_stato_e_righe_insieme() {
        let fuori = |alle| StatoGoogle::Fuori { alle, errore: ErroreGoogle::Rete };
        let vede = |p: &Pannello| {
            let nome = |n: &str| ElementHandle::find_by_accessible_label(p, n).next().is_some();
            (nome("Impegni"), nome("PROVA DELLO STATO"))
        };
        for stato in [
            StatoGoogle::DaCollegare,
            StatoGoogle::NonAutorizzato,
            StatoGoogle::DaRicollegare,
            StatoGoogle::PrimaLettura,
            buono(),
            fuori(None),
            fuori(Some(adesso())),
        ] {
            for e in [schizzo(), vec![]] {
                let (p, _) = pagina(&stato, &e);
                // Uno stato qualunque, anche contrario alle righe.
                let mut s = p.get_agenda_stato();
                (s.tipo, s.frase) = (crate::TipoStatoPaginaUi::FuoriServizio, "PROVA DELLO STATO".into());
                p.set_agenda_stato(s);
                slint::platform::update_timers_and_animations();
                assert_eq!(vede(&p), (!e.is_empty(), e.is_empty()), "{stato:?}, {} impegni", e.len());
                if !e.is_empty() {
                    tasto(&p, Key::UpArrow);
                    assert_eq!(etichetta_col_fuoco(&p), riga(&p, "Riunione SAL").narratore.as_str(), "{stato:?}");
                }
            }
        }
    }

    /// M4: dalla testata e dalle schede si torna sulla riga lasciata.
    #[test]
    fn pagina_agenda_torna_alla_riga_lasciata() {
        let (p, _) = pagina(&buono(), &schizzo());
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::DownArrow);
        let lasciata = riga(&p, "Compleanno di Viola").narratore;
        assert_eq!(etichetta_col_fuoco(&p), lasciata.as_str());
        for ritorno in [Key::Tab, Key::DownArrow] {
            tasto(&p, Key::Backtab);
            assert_eq!(etichetta_col_fuoco(&p), "Apri Google Calendar");
            tasto(&p, ritorno);
            assert_eq!(etichetta_col_fuoco(&p), lasciata.as_str());
        }
        tasto(&p, Key::Tab);
        assert!(etichetta_col_fuoco(&p).contains("scheda"));
        tasto(&p, Key::Backtab);
        assert_eq!(etichetta_col_fuoco(&p), lasciata.as_str());
        // Una pagina riaperta riparte dal primo.
        for vista in ["pc", "agenda"] {
            p.invoke_vai_alla_vista(vista.into());
            passa(400);
        }
        tasto(&p, Key::UpArrow);
        assert_eq!(etichetta_col_fuoco(&p), riga(&p, "Riunione SAL").narratore.as_str());
    }

    /// M2: chi scorre col mouse resta dov'è quando un impegno finisce; coi tasti si torna alla riga scelta.
    #[test]
    fn pagina_agenda_il_mouse_non_si_perde() {
        use slint::platform::WindowEvent;
        // Chi non ha ancora toccato i tasti, e chi si è mosso coi tasti prima di scorrere (N1).
        for frecce in [0, 2] {
            let (p, _) = pagina(&buono(), &sessanta());
            for _ in 0..frecce {
                tasto(&p, Key::DownArrow);
            }
            passa(500);
            let lista = ElementHandle::find_by_accessible_label(&p, "Impegni").next().unwrap();
            let pos = lista.absolute_position();
            let position = slint::LogicalPosition::new(pos.x + 200.0, pos.y + 60.0);
            p.window().dispatch_event(WindowEvent::PointerMoved { position });
            p.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -600.0 });
            passa(500);
            // La prima riga che si vede tutta, e dove.
            let in_cima = |p: &Pannello| {
                let righe = p.get_agenda_righe();
                let trovata = righe.iter().filter(|r| r.genere == 1).find_map(|r| {
                    let y = ElementHandle::find_by_accessible_label(p, &r.narratore).next()?.absolute_position().y;
                    (y >= pos.y - 0.5).then(|| (r.titolo.to_string(), y))
                });
                trovata.expect("una riga in vista")
            };
            let prima = in_cima(&p);
            assert_ne!(prima.0, "Impegno 0", "ha scorso");
            // L'ultimo impegno sparisce: sotto gli occhi non cambia nulla.
            scrivi(&p, &buono(), &sessanta()[..59]);
            passa(500);
            assert_eq!(in_cima(&p), prima);
            // Il primo tasto riporta alla riga col fuoco.
            tasto(&p, Key::UpArrow);
            passa(500);
            let scelta = format!("Impegno {}", if frecce == 0 { 0 } else { frecce - 1 });
            assert_eq!(etichetta_col_fuoco(&p), riga(&p, &scelta).narratore.as_str());
            assert_eq!(in_cima(&p).0, scelta);
        }
    }

    /// Senza righe: il pulsante dello stato, quello della testata, o nessuno.
    #[test]
    fn pagina_agenda_senza_righe() {
        let fuori = StatoGoogle::Fuori { alle: None, errore: ErroreGoogle::Rete };
        for (stato, frase, azione, evento) in [
            (StatoGoogle::DaCollegare, "Collega Google nelle Impostazioni", "Collega", "agenda agenda.collega "),
            (StatoGoogle::DaRicollegare, "Ricollega Google nelle Impostazioni", "Ricollega", "agenda agenda.collega "),
            (fuori, "Non raggiungo Google", "Riprova", "agenda agenda.riprova "),
            (buono(), "Nessun impegno nei prossimi giorni", "Apri Google Calendar", "agenda agenda.calendario "),
        ] {
            let (p, eventi) = pagina(&stato, &[]);
            assert!(ElementHandle::find_by_accessible_label(&p, frase).next().is_some(), "{frase}");
            tasto(&p, Key::DownArrow);
            assert_eq!(etichetta_col_fuoco(&p), azione, "{stato:?}");
            tasto(&p, Key::Return);
            assert_eq!(*eventi.borrow(), [evento], "{stato:?}");
            assert_eq!(ElementHandle::find_by_accessible_label(&p, azione).count(), 1, "un pulsante solo: {stato:?}");
        }
        // Nulla da premere: Tab va alle schede.
        let (p, _) = pagina(&StatoGoogle::PrimaLettura, &[]);
        tasto(&p, Key::Tab);
        assert!(etichetta_col_fuoco(&p).contains("scheda"), "{}", etichetta_col_fuoco(&p));
    }

    /// I calendari saltati: una riga in fondo, letta da Narrator, che non copre le righe.
    #[test]
    fn pagina_agenda_nota_in_fondo() {
        for (saltati, nota) in [(1, "Un calendario non si legge"), (3, "3 calendari non si leggono")] {
            for e in [sessanta(), vec![]] {
                let (p, _) = pagina(&StatoGoogle::Buono { alle: adesso(), saltati }, &e);
                let n = ElementHandle::find_by_accessible_label(&p, nota).next().expect(nota);
                assert_eq!(n.accessible_role(), Some(AccessibleRole::Text));
                if !e.is_empty() {
                    let lista = ElementHandle::find_by_accessible_label(&p, "Impegni").next().unwrap();
                    assert!(lista.absolute_position().y + lista.size().height <= n.absolute_position().y + 0.5);
                }
            }
        }
        let (p, _) = pagina(&buono(), &sessanta());
        assert!(ElementHandle::find_by_element_id(&p, "ImpiantoAgenda::nota-el").next().is_none());
    }

    #[test]
    fn pagina_agenda_si_scorre() {
        let (p, _) = pagina(&buono(), &sessanta());
        let lista = ElementHandle::find_by_accessible_label(&p, "Impegni").next().expect("l'elenco");
        let (cima, fondo) = (lista.absolute_position().y, lista.absolute_position().y + lista.size().height);
        let in_vista = |p: &Pannello, atteso: &str| {
            passa(20);
            assert_eq!(etichetta_col_fuoco(p), riga(p, atteso).narratore.as_str());
            let e = elemento(p, atteso);
            let y = e.absolute_position().y;
            // La sfumatura (36 px) c'è finché sotto c'è altro (in fondo, con le ultime due, no): la riga col fuoco non ci sta mai sotto.
            let fondo = if ["Impegno 58", "Impegno 59"].contains(&atteso) { fondo } else { fondo - 36.0 };
            assert!(y >= cima - 0.5 && y + e.size().height <= fondo + 0.5, "{atteso} fuori vista: {y} fra {cima} e {fondo}");
        };
        tasto(&p, Key::UpArrow);
        in_vista(&p, "Impegno 0");
        for i in 1..60 {
            tasto(&p, Key::DownArrow);
            in_vista(&p, &format!("Impegno {i}"));
        }
        for i in (0..59).rev() {
            tasto(&p, Key::UpArrow);
            in_vista(&p, &format!("Impegno {i}"));
        }
        // Tornati in cima si rivede anche l'intestazione del giorno.
        let oggi = ElementHandle::find_by_accessible_label(&p, "Oggi").next().unwrap();
        assert!(oggi.absolute_position().y >= cima - 0.5);
        // In fondo, col fuoco nella testata, l'elenco si accorcia: le righe rimaste si vedono.
        for _ in 0..59 {
            tasto(&p, Key::DownArrow);
        }
        tasto(&p, Key::Backtab);
        scrivi(&p, &buono(), &schizzo());
        passa(20);
        assert_eq!(etichetta_col_fuoco(&p), "Apri Google Calendar");
        let y = elemento(&p, "Riunione SAL").absolute_position().y;
        assert!(y >= cima - 0.5 && y < fondo, "l'elenco accorciato è vuoto: {y} fra {cima} e {fondo}");
    }

    /// Nota F6: sette schede, ognuna attiva a turno, fra ricerca e volume.
    #[test]
    fn dock_con_agenda_nella_barra() {
        let (p, _) = pagina(&buono(), &[]);
        p.set_volume_disponibile(true);
        p.set_volume(1.0);
        let registro = registro();
        let schede = crate::pannello::schede_ui(&registro, "agenda");
        assert_eq!(schede.len(), 7);
        assert_eq!(schede[6].nome, "AGENDA");
        for s in &schede {
            p.set_schede(ModelRc::new(VecModel::from(crate::pannello::schede_ui(&registro, &s.id))));
            p.set_vista(s.id.clone());
            passa(400);
            let bordi = |nome: &str| {
                let e = ElementHandle::find_by_accessible_label(&p, nome).next().unwrap_or_else(|| panic!("{nome}"));
                (e.absolute_position().x, e.absolute_position().x + e.size().width)
            };
            let (cerca, volume) = (bordi("Cerca, Ctrl K"), bordi("Volume 100 %"));
            let posti: Vec<(f32, f32)> = schede.iter().map(|s| bordi(&s.narratore)).collect();
            assert!(cerca.1 + 8.0 <= posti[0].0, "{}: {cerca:?} {posti:?}", s.id);
            assert!(posti[6].1 + 8.0 <= volume.0, "{}: {posti:?} {volume:?}", s.id);
            assert!(posti.windows(2).all(|c| c[0].1 <= c[1].0 + 0.5), "{}: schede sovrapposte {posti:?}", s.id);
        }
    }

    /// Le immagini del rapporto, una per stato. Non gira nella suite:
    /// `FOTO_AGENDA=<cartella> cargo test foto_della_pagina_agenda -- --ignored`.
    // `image` è una dipendenza solo di Windows (icona della tray).
    #[cfg(windows)]
    #[test]
    #[ignore = "scrive le foto del rapporto: si lancia a mano con FOTO_AGENDA"]
    fn foto_della_pagina_agenda() {
        let Some(cartella) = std::env::var_os("FOTO_AGENDA") else { return };
        super::piattaforma_che_disegna();
        let (p, _) = pagina(&buono(), &schizzo());
        let scatta = |nome: &str| {
            // Il timer dell'arrivo della vista, poi il suo scorrimento.
            passa(20);
            passa(1000);
            let foto = p.window().take_snapshot().expect("il disegno del pannello");
            let byte: Vec<u8> = foto.as_slice().iter().flat_map(|px| [px.r, px.g, px.b, px.a]).collect();
            image::save_buffer(std::path::Path::new(&cartella).join(nome), &byte, foto.width(), foto.height(), image::ExtendedColorType::Rgba8).expect("foto scritta");
        };
        scatta("agenda-in-corso-e-titolo-lungo.png");
        tasto(&p, Key::DownArrow);
        scatta("agenda-fuoco.png");
        scrivi(&p, &StatoGoogle::Buono { alle: adesso(), saltati: 2 }, &sessanta());
        scatta("agenda-60-righe-nota.png");
        for _ in 0..30 {
            tasto(&p, Key::DownArrow);
        }
        scatta("agenda-60-righe-a-meta.png");
        let fuori = |alle| StatoGoogle::Fuori { alle, errore: ErroreGoogle::Rete };
        for (stato, e, nome) in [
            (buono(), vec![], "agenda-vuota.png"),
            (fuori(Some(adesso() - 720)), schizzo(), "agenda-fuori-servizio-con-dati.png"),
            (fuori(None), vec![], "agenda-fuori-servizio.png"),
            (StatoGoogle::Fuori { alle: None, errore: ErroreGoogle::Negato }, vec![], "agenda-google-rifiuta.png"),
            (StatoGoogle::DaRicollegare, schizzo(), "agenda-da-ricollegare-con-dati.png"),
            // Dopo «Ricollega», prima lettura fallita: l'ora è quella degli impegni di prima. Poi lo stesso
            // senza un'ora, come lo dava il ponte prima della correzione (I1).
            (fuori(Some(adesso() - 1080)), schizzo(), "agenda-ricollegato-lettura-fallita.png"),
            (fuori(None), schizzo(), "agenda-ricollegato-lettura-fallita-senza-ora.png"),
            (StatoGoogle::DaCollegare, vec![], "agenda-da-collegare.png"),
            (StatoGoogle::PrimaLettura, vec![], "agenda-prima-lettura.png"),
        ] {
            scrivi(&p, &stato, &e);
            scatta(nome);
        }
    }

    /// Le immagini della carta Mail (Task 7), una per stato, nella Panoramica con gli otto moduli. Non gira
    /// nella suite: `FOTO_MAIL=<cartella> cargo test foto_della_carta_mail -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "scrive le foto del rapporto: si lancia a mano con FOTO_MAIL"]
    fn foto_della_carta_mail() {
        use crate::moduli::mail::{self, test::numeri};
        use crate::moduli::{MAIL, MUSICA};
        use i_slint_core::api::LogicalPosition;
        use slint::platform::WindowEvent;
        let Some(cartella) = std::env::var_os("FOTO_MAIL") else { return };
        super::piattaforma_che_disegna();
        let (p, _) = super::pannello_comandi("panoramica", vec![], vec![], vec![]);
        let mut registro = Registro::con_moduli(&[], &[&AGENTI, &FOCUS, &MUSICA, &CASA, &PC, &COLLEGAMENTI, &AGENDA, &MAIL]);
        registro.aggiorna("agenda", crate::moduli::agenda::riassunto(&buono(), &schizzo(), adesso(), &roma)).unwrap();
        let pieno = numeri(Some(4), Some(2), Some(2), Some(0));
        let fuori = |alle| StatoGoogle::Fuori { alle, errore: ErroreGoogle::Rete };
        for (stato, n, nome) in [
            (buono(), pieno, "da-leggere"),
            (buono(), numeri(Some(5), Some(2), Some(2), Some(1)), "tre-categorie"),
            (buono(), numeri(Some(99_999), Some(99_999), Some(99_999), None), "numeri-grandi"),
            (buono(), numeri(Some(3), Some(512), Some(1), None), "categoria-oltre-il-totale"),
            (buono(), numeri(Some(3), None, None, None), "senza-categorie"),
            (buono(), pieno, "browser-non-parte"),
            (buono(), numeri(Some(0), Some(0), None, None), "nessuna"),
            (buono(), numeri(None, None, None, None), "non-si-sa"),
            (fuori(Some(adesso() - 720)), pieno, "fuori-servizio-con-numeri"),
            (fuori(None), pieno, "fuori-servizio"),
            (StatoGoogle::Fuori { alle: None, errore: ErroreGoogle::Negato }, pieno, "google-rifiuta"),
            (StatoGoogle::PrimaLettura, pieno, "prima-lettura"),
            (StatoGoogle::DaCollegare, pieno, "da-collegare"),
            (StatoGoogle::NonAutorizzato, pieno, "da-autorizzare"),
            (StatoGoogle::DaRicollegare, pieno, "da-ricollegare"),
        ] {
            let r = mail::riassunto(&stato, &n);
            let r = if nome == "browser-non-parte" { mail::con_nota(r, "Il browser non si apre") } else { r };
            registro.aggiorna("mail", r).unwrap();
            p.set_moduli(ModelRc::new(VecModel::from(registro.moduli_ui())));
            passa(20);
            let carta = ElementHandle::find_by_accessible_label(&p, &registro.nome_narrator(7)).next().expect("la carta");
            let (posto, misure) = (carta.absolute_position(), carta.size());
            for sopra in [false, true] {
                let (x, y) = if sopra { (posto.x + misure.width / 2.0, posto.y + misure.height / 2.0) } else { (1.0, 1.0) };
                p.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) });
                passa(1000);
                let foto = p.window().take_snapshot().expect("il disegno del pannello");
                let byte: Vec<u8> = foto.as_slice().iter().flat_map(|px| [px.r, px.g, px.b, px.a]).collect();
                let nome = format!("mail-{nome}{}.png", if sopra { "-sopra" } else { "" });
                image::save_buffer(std::path::Path::new(&cartella).join(nome), &byte, foto.width(), foto.height(), image::ExtendedColorType::Rgba8).expect("foto scritta");
            }
            println!("{} {} {} {}", posto.x, posto.y, misure.width, misure.height);
        }
    }
}
