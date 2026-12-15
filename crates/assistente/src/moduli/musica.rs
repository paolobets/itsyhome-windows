//! Il riassunto della Musica (G1, spec Focus + Musica §5.1–5.3): cosa suona sul PC, come funzione
//! pura. Niente ponte, niente Slint, niente Windows: il servizio media (G1.3) riempie un `Brano`
//! e il ponte (G1.4) chiama queste funzioni quando cambia.
//!
//! Il tempo entra sempre come argomento (`ora`): nessuna funzione legge l'orologio, quindi i test
//! non aspettano nulla. L'avanzamento sta nella `misura` del riassunto (la linea in fondo alla
//! carta), mai in un testo che conta i secondi.

use super::misura::{accorcia, Stile, MARGINE, SPAZIO_R1};
use super::{massimo, riga, Azione, Riassunto, Tono, R1};
use crate::arbitro::Attivita;
use gestione_protocollo::testo_pulito;
use std::time::{Duration, Instant};

/// L'azione unica della carta: avvia o mette in pausa (il tasto multimediale del PC).
pub const AVVIA_PAUSA: &str = "musica.avvia_pausa";
/// Dopo quanto una musica messa in pausa sparisce dalla pillola (D5).
pub const PAUSA_SPARISCE: Duration = Duration::from_secs(5);
/// Dopo quanto senza nulla che suona la carta torna «Niente in riproduzione» (D5).
pub const DIMENTICA_DOPO: Duration = Duration::from_secs(10 * 60);

/// Lo stato della riproduzione di una sessione multimediale di Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Riproduzione {
    Suona,
    Pausa,
    Ferma,
}

/// Il brano della sessione corrente: quello che Windows dice, senza interpretazioni.
#[derive(Debug, Clone, PartialEq)]
pub struct Brano {
    pub titolo: String,
    pub artista: String,
    /// L'id dell'app di Windows (`Spotify.exe`, un AUMID…): `nome_app` ne ricava il nome.
    pub app_id: String,
    pub riproduzione: Riproduzione,
    /// L'ultimo cambio di riproduzione: da quando suona o è in pausa.
    pub dal: Instant,
    pub tempo: Option<Tempo>,
    /// C'è una copertina in memoria: la pillola la mostra al posto dell'icona (G1.5).
    pub copertina: bool,
}

/// Dove sta il brano, come l'ha letto Windows alle `letto_alle`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tempo {
    pub posizione: Duration,
    pub durata: Duration,
    pub letto_alle: Instant,
}

/// Il tetto in caratteri di titolo e artista (vengono da altre app e da qualunque sito).
pub const LUNGHEZZA_TESTO: usize = 200;
/// Il tetto in caratteri del nome dell'app.
pub const LUNGHEZZA_APP: usize = 40;

/// Un titolo o un artista come arriva da Windows (cioè da un'altra app o da un sito, con
/// `navigator.mediaSession`): su una riga, senza caratteri di controllo né invisibili (direzione
/// del testo, larghezza zero: `gestione_protocollo::testo_pulito`) e al più `LUNGHEZZA_TESTO`
/// caratteri, prima di carta, pillola e nomi per Narrator (revisione finale, I2).
pub fn testo_del_brano(testo: &str) -> String {
    al_piu_caratteri(&testo_pulito(testo), LUNGHEZZA_TESTO)
}

/// L'id di Firefox: un hash del percorso d'installazione di 16 cifre esadecimali, non un nome.
fn id_esadecimale(id: &str) -> bool {
    id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit())
}

/// Il suffisso «_<hash>» dei pacchetti: esattamente 13 caratteri `[a-z0-9]`.
fn suffisso_pacchetto(s: &str) -> bool {
    s.len() == 13 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// Il nome dell'app dall'id di Windows (D8), in ordine: un id di 16 cifre esadecimali (Firefox) non
/// ha nome (vuoto: la riga mostra solo l'artista); la parte dopo l'ultimo «!» (l'app di un AUMID,
/// non il pacchetto); via «.exe»; via il suffisso «_<hash>» dei pacchetti (solo 13 caratteri
/// `[a-z0-9]`: `my_player` resta intero); l'ultimo segmento dopo il «.»; ripulito come un testo non
/// fidato e al più `LUNGHEZZA_APP` caratteri; i nomi noti hanno la loro scrittura (`msedge` →
/// «Edge»); gli altri iniziano con la maiuscola. Il minuscolo serve solo al confronto con la
/// tabella: i tagli lavorano sul testo originale (il minuscolo di alcuni caratteri cambia la
/// lunghezza in byte).
pub fn nome_app(app_id: &str) -> String {
    if id_esadecimale(app_id.trim()) {
        return String::new();
    }
    let mut nome = app_id.rsplit('!').next().unwrap_or(app_id).trim();
    if let Some(i) = nome.len().checked_sub(4).filter(|&i| nome.is_char_boundary(i)) {
        if nome[i..].eq_ignore_ascii_case(".exe") {
            nome = &nome[..i];
        }
    }
    if let Some((prima, _)) = nome.rsplit_once('_').filter(|(prima, dopo)| !prima.is_empty() && suffisso_pacchetto(dopo)) {
        nome = prima;
    }
    if let Some((_, ultimo)) = nome.rsplit_once('.').filter(|(_, ultimo)| !ultimo.is_empty()) {
        nome = ultimo;
    }
    let nome = al_piu_caratteri(&testo_pulito(nome), LUNGHEZZA_APP);
    match nome.to_lowercase().as_str() {
        "msedge" => "Edge".into(),
        "chrome" => "Chrome".into(),
        "firefox" => "Firefox".into(),
        "spotify" => "Spotify".into(),
        "vlc" => "VLC".into(),
        _ => {
            let mut c = nome.chars();
            c.next().map(|p| p.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    }
}

/// Quanto del brano è passato, da 0 a 1: si ferma in pausa (e se Windows non dice che suona).
/// Senza durata (le dirette) non c'è nulla da misurare: `None`, mai uno zero finto.
pub fn avanzamento(t: &Tempo, suona: bool, ora: Instant) -> Option<f32> {
    if t.durata.is_zero() {
        return None;
    }
    let trascorso = if suona { ora.saturating_duration_since(t.letto_alle) } else { Duration::ZERO };
    Some(((t.posizione + trascorso).as_secs_f32() / t.durata.as_secs_f32()).clamp(0.0, 1.0))
}

/// Il brano che la carta e la pillola devono ancora mostrare: uno che suona, oppure in pausa o
/// fermo da meno di `DIMENTICA_DOPO`.
pub fn presente(brano: Option<&Brano>, ora: Instant) -> Option<&Brano> {
    brano.filter(|b| b.riproduzione == Riproduzione::Suona || ora.saturating_duration_since(b.dal) < DIMENTICA_DOPO)
}

/// Il titolo, o «Brano senza titolo» se Windows non ne dà uno.
fn titolo_intero(b: &Brano) -> &str {
    let t = b.titolo.trim();
    if t.is_empty() { "Brano senza titolo" } else { t }
}

/// «artista · app» (solo l'app senza artista); vuota se non si sa nulla di nessuno dei due.
fn riga_intera(b: &Brano) -> String {
    let artista = b.artista.trim();
    let app = nome_app(&b.app_id);
    match (artista.is_empty(), app.is_empty()) {
        (false, false) => format!("{artista} · {app}"),
        (false, true) => artista.to_owned(),
        (true, _) => app,
    }
}

/// Un testo al più di `massimo` caratteri, con «…» in fondo se è stato tagliato.
fn al_piu_caratteri(testo: &str, massimo: usize) -> String {
    if testo.chars().count() <= massimo {
        return testo.to_owned();
    }
    let taglio: String = testo.chars().take(massimo - 1).collect();
    format!("{}…", taglio.trim_end())
}

/// La carta della Musica: niente (o dimenticato) → «Niente in riproduzione»; suona → «Al lavoro»
/// con «Pausa»; in pausa → calma con «Riproduci». L'avanzamento è la `misura`, solo se Windows
/// dice dov'è il brano.
pub fn riassunto(brano: Option<&Brano>, ora: Instant) -> Riassunto {
    let Some(b) = presente(brano, ora) else { return Riassunto::primo_avvio("Niente in riproduzione") };
    let suona = b.riproduzione == Riproduzione::Suona;
    let intero = titolo_intero(b);
    // Con l'azione sempre in vista (suona, pausa, fermo): titolo e riga hanno lo spazio accanto al bottone.
    let titolo = accorcia(intero, Stile::Titolo, massimo(true));
    let riga_testo = riga_intera(b);
    let sec = riga(&riga_testo, true);
    // Per Narrator il titolo e la riga interi, se la carta li ha tagliati.
    let titolo_intero = (titolo != intero).then(|| intero.to_owned());
    let fatto = al_piu_caratteri(&accorcia(intero, Stile::Titolo, SPAZIO_R1 - MARGINE), 32);
    let azione = if suona {
        Azione { id: AVVIA_PAUSA, testo: "Pausa".into(), icona: "pause", delicata: false }
    } else {
        Azione { id: AVVIA_PAUSA, testo: "Riproduci".into(), icona: "play", delicata: false }
    };
    Riassunto {
        tono: if suona { Tono::Attivo } else { Tono::Calmo },
        titolo,
        titolo_intero,
        titolo_numerico: false,
        sec,
        sec_intera: riga_testo,
        azione: Some(azione),
        r1: R1 { fatto, valore: String::new() },
        misura: b.tempo.as_ref().and_then(|t| avanzamento(t, suona, ora)),
    }
}

/// L'attività della pillola: solo se suona o è in pausa da meno di `PAUSA_SPARISCE`. Nessun
/// cronometro (`dal: None`): la pillola mostra titolo e artista, non da quanto.
pub fn attivita(brano: Option<&Brano>, ora: Instant) -> Option<Attivita> {
    let b = brano?;
    let visibile = match b.riproduzione {
        Riproduzione::Suona => true,
        Riproduzione::Pausa => ora.saturating_duration_since(b.dal) < PAUSA_SPARISCE,
        Riproduzione::Ferma => false,
    };
    if !visibile {
        return None;
    }
    let artista = b.artista.trim();
    Some(Attivita {
        modulo: "musica",
        id: "musica".into(),
        nome: al_piu_caratteri(titolo_intero(b), 24),
        resto: if artista.is_empty() { nome_app(&b.app_id) } else { artista.to_owned() },
        dal: None,
        iniziata: b.dal,
        copertina: b.copertina,
        rovescia: None,
    })
}

/// Il nome per Narrator della copertina nella pillola (G1.5, spec §5.3): la parola dell'azione
/// della carta e il titolo intero («Pausa, Yellow» mentre suona, «Riproduci, Yellow» altrimenti).
pub fn nome_copertina(b: &Brano) -> String {
    let azione = if b.riproduzione == Riproduzione::Suona { "Pausa" } else { "Riproduci" };
    format!("{azione}, {}", titolo_intero(b))
}

/// La musica avanza da sola (suona e Windows ne dice la durata): solo allora la linea della
/// pillola va ridisegnata al passo (G1.5, D5).
pub fn scorre(b: &Brano) -> bool {
    b.riproduzione == Riproduzione::Suona && b.tempo.is_some_and(|t| !t.durata.is_zero())
}

/// Fra quanto qualcosa cambia da solo (la pillola smette di mostrare la pausa, la carta dimentica
/// il brano): chi chiama si risveglia allora e non prima. `None` se non cambia nulla.
pub fn prossimo_cambio(brano: Option<&Brano>, ora: Instant) -> Option<Duration> {
    let b = brano?;
    if b.riproduzione == Riproduzione::Suona {
        return None;
    }
    let da = ora.saturating_duration_since(b.dal);
    [PAUSA_SPARISCE, DIMENTICA_DOPO]
        .into_iter()
        // La pillola segue la pausa, non lo stato «fermo»: per quello c'è solo l'oblio.
        .filter(|&limite| b.riproduzione == Riproduzione::Pausa || limite == DIMENTICA_DOPO)
        .find(|&limite| da < limite)
        .map(|limite| limite - da)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::moduli::controlla;

    fn brano(riproduzione: Riproduzione, dal: Instant) -> Brano {
        Brano {
            titolo: "Yellow".into(),
            artista: "Queen".into(),
            app_id: "Spotify.exe".into(),
            riproduzione,
            dal,
            tempo: None,
            copertina: false,
        }
    }

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn sessione_assente_niente_in_riproduzione() {
        let t = Instant::now();
        let r = riassunto(None, t);
        assert_eq!((r.tono, r.titolo.as_str(), r.sec.as_str()), (Tono::Vuoto, "—", "Niente in riproduzione"));
        assert_eq!(r.azione, None);
        assert_eq!(r.misura, None);
        assert_eq!(controlla("musica", &r), Ok(()));
        assert_eq!(attivita(None, t), None);
        assert_eq!(prossimo_cambio(None, t), None);
    }

    #[test]
    fn suona_e_pausa() {
        let t = Instant::now();
        let r = riassunto(Some(&brano(Riproduzione::Suona, t)), t);
        assert_eq!((r.tono, r.titolo.as_str(), r.sec.as_str()), (Tono::Attivo, "Yellow", "Queen · Spotify"));
        let a = r.azione.as_ref().expect("azione");
        assert_eq!((a.id, a.testo.as_str(), a.icona, a.delicata), (AVVIA_PAUSA, "Pausa", "pause", false));
        assert_eq!(r.r1, R1 { fatto: "Yellow".into(), valore: String::new() });
        assert_eq!(controlla("musica", &r), Ok(()));

        let r = riassunto(Some(&brano(Riproduzione::Pausa, t)), t);
        assert_eq!((r.tono, r.sec.as_str()), (Tono::Calmo, "Queen · Spotify"));
        let a = r.azione.as_ref().expect("azione");
        assert_eq!((a.id, a.testo.as_str(), a.icona), (AVVIA_PAUSA, "Riproduci", "play"));
        assert_eq!(controlla("musica", &r), Ok(()));
    }

    #[test]
    fn attivita_sparisce_dopo_la_pausa() {
        let t = Instant::now();
        let b = brano(Riproduzione::Pausa, t);
        let a = attivita(Some(&b), t + s(4)).expect("a 4 s c'è");
        assert_eq!((a.modulo, a.nome.as_str(), a.resto.as_str(), a.dal), ("musica", "Yellow", "Queen", None));
        assert_eq!(attivita(Some(&b), t + s(5)), None, "a 5 s no");
        assert_eq!(prossimo_cambio(Some(&b), t + s(4)), Some(s(1)));
        // Passata la pausa, il prossimo cambio è l'oblio della carta.
        assert_eq!(prossimo_cambio(Some(&b), t + s(5)), Some(DIMENTICA_DOPO - s(5)));
        assert_eq!(prossimo_cambio(Some(&b), t + DIMENTICA_DOPO), None);
        // Chi suona ha l'attività e nessun cambio in vista; fermo non ha attività.
        let suona = brano(Riproduzione::Suona, t);
        assert!(attivita(Some(&suona), t + s(3600)).is_some());
        assert_eq!(prossimo_cambio(Some(&suona), t + s(3600)), None);
        assert_eq!(attivita(Some(&brano(Riproduzione::Ferma, t)), t), None);
    }

    /// Minore rimandato di G1.2 (da aggiungere con M1): un brano fermo (Stopped, Opened, Closed) è
    /// calmo con «Riproduci», non è un'attività della pillola, e il suo prossimo cambio è solo
    /// l'oblio della carta, mai i 5 s della pausa.
    #[test]
    fn fermo_calmo_e_solo_l_oblio() {
        let t = Instant::now();
        let b = brano(Riproduzione::Ferma, t);
        let r = riassunto(Some(&b), t);
        assert_eq!((r.tono, r.titolo.as_str()), (Tono::Calmo, "Yellow"));
        let a = r.azione.as_ref().expect("azione");
        assert_eq!((a.testo.as_str(), a.icona), ("Riproduci", "play"));
        assert_eq!(controlla("musica", &r), Ok(()));
        assert_eq!(attivita(Some(&b), t), None);
        assert_eq!(prossimo_cambio(Some(&b), t), Some(DIMENTICA_DOPO));
        assert_eq!(prossimo_cambio(Some(&b), t + s(4)), Some(DIMENTICA_DOPO - s(4)), "niente sveglia a 5 s");
        assert_eq!(prossimo_cambio(Some(&b), t + DIMENTICA_DOPO), None);
    }

    #[test]
    fn dimenticato_dopo_dieci_minuti() {
        let t = Instant::now();
        let b = brano(Riproduzione::Pausa, t);
        let r = riassunto(Some(&b), t + DIMENTICA_DOPO - s(1));
        assert_eq!(r.tono, Tono::Calmo, "a 9 min 59 s la carta c'è ancora");
        let r = riassunto(Some(&b), t + DIMENTICA_DOPO);
        assert_eq!((r.tono, r.titolo.as_str(), r.sec.as_str()), (Tono::Vuoto, "—", "Niente in riproduzione"));
        assert_eq!(r.azione, None);
        assert_eq!(attivita(Some(&b), t + DIMENTICA_DOPO), None);
        // Anche un brano fermo viene dimenticato.
        let r = riassunto(Some(&brano(Riproduzione::Ferma, t)), t + DIMENTICA_DOPO);
        assert_eq!(r.tono, Tono::Vuoto);
    }

    #[test]
    fn avanzamento_si_ferma_in_pausa() {
        let t = Instant::now();
        let tempo = Tempo { posizione: s(60), durata: s(240), letto_alle: t };
        assert_eq!(avanzamento(&tempo, true, t), Some(0.25));
        assert_eq!(avanzamento(&tempo, true, t + s(60)), Some(0.5));
        assert_eq!(avanzamento(&tempo, false, t + s(60)), Some(0.25), "in pausa non avanza");
        assert_eq!(avanzamento(&tempo, true, t + s(100_000)), Some(1.0), "oltre la durata si ferma a 1");
        let nulla = Tempo { posizione: s(5), durata: Duration::ZERO, letto_alle: t };
        assert_eq!(avanzamento(&nulla, true, t + s(5)), None, "durata zero: niente misura, niente divisioni per zero");
        // La misura della carta segue lo stesso conto, e senza `tempo` non c'è (assenza ≠ zero).
        let mut b = brano(Riproduzione::Suona, t);
        assert_eq!(riassunto(Some(&b), t).misura, None);
        b.tempo = Some(tempo);
        assert_eq!(riassunto(Some(&b), t + s(60)).misura, Some(0.5));
        b.riproduzione = Riproduzione::Pausa;
        assert_eq!(riassunto(Some(&b), t + s(60)).misura, Some(0.25));
    }

    #[test]
    fn titoli_strani() {
        let t = Instant::now();
        let mut b = brano(Riproduzione::Suona, t);
        b.titolo.clear();
        let r = riassunto(Some(&b), t);
        assert_eq!(r.r1.fatto, "Brano senza titolo");
        assert!(r.titolo.starts_with("Brano"), "{}", r.titolo);
        assert_eq!(r.titolo_intero.as_deref(), Some("Brano senza titolo"), "Narrator legge il titolo intero: {}", r.titolo);
        assert_eq!(r.sec_intera, "Queen · Spotify");
        assert_eq!(attivita(Some(&b), t).unwrap().nome, "Brano senza titolo");
        b.artista.clear();
        let r = riassunto(Some(&b), t);
        assert_eq!(r.sec, "Spotify", "senza artista solo l'app, senza « · »");
        assert_eq!(attivita(Some(&b), t).unwrap().resto, "Spotify");
        assert_eq!(controlla("musica", &r), Ok(()));

        b.titolo = "🎵 Una canzone dal titolo davvero troppo lungo ✨ ".repeat(5).chars().take(200).collect();
        b.artista = "Un artista con un nome lunghissimo, ".repeat(6);
        for riproduzione in [Riproduzione::Suona, Riproduzione::Pausa] {
            b.riproduzione = riproduzione;
            let r = riassunto(Some(&b), t);
            assert_eq!(controlla("musica", &r), Ok(()), "{r:?}");
            assert!(r.titolo.ends_with('…'), "{}", r.titolo);
            assert!(r.r1.fatto.chars().count() <= 32, "{}", r.r1.fatto);
            assert!(r.sec_intera.contains("lunghissimo"), "Narrator legge la riga intera");
            assert_eq!(r.titolo_intero.as_deref(), Some(b.titolo.trim()), "e il titolo intero");
            let nome = attivita(Some(&b), t).unwrap().nome;
            assert!(nome.chars().count() <= 24 && nome.ends_with('…'), "{nome}");
        }
    }

    #[test]
    fn nomi_delle_app() {
        for (id, nome) in [
            ("Spotify.exe", "Spotify"),
            ("MSEdge", "Edge"),
            ("chrome", "Chrome"),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"),
            ("foobar2000.exe", "Foobar2000"),
            ("firefox.exe", "Firefox"),
            ("vlc.exe", "VLC"),
            ("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic", "ZuneMusic"),
            ("Microsoft.ZuneMusic_8wekyb3d8bbwe", "ZuneMusic"),
            ("SPOTIFY.EXE", "Spotify"),
            ("", ""),
        ] {
            assert_eq!(nome_app(id), nome, "{id}");
        }
    }

    /// Revisione finale, triage: «_» toglie solo il suffisso dei pacchetti (esattamente 13
    /// caratteri `[a-z0-9]` dopo l'ultimo «_»), non taglia i nomi che hanno un «_» loro.
    #[test]
    fn trattino_basso_solo_per_il_suffisso_dei_pacchetti() {
        for (id, nome) in [
            ("my_player.exe", "My_player"),
            ("Mio_Lettore_v2.exe", "Mio_Lettore_v2"),
            ("Pacchetto_ABCDEFGHIJKLM", "Pacchetto_ABCDEFGHIJKLM"),
            ("lettore_abcdefghijkl", "Lettore_abcdefghijkl"),
            ("lettore_abcdefghijklmn", "Lettore_abcdefghijklmn"),
            ("Ditta.Lettore_abcdefghijk12", "Lettore"),
            ("Ditta.Lettore_abcdefghijk12!App", "App"),
        ] {
            assert_eq!(nome_app(id), nome, "{id}");
        }
    }

    /// Revisione finale, M2: Firefox dà come id un hash di 16 cifre esadecimali; non è un nome,
    /// quindi la riga mostra solo l'artista (o nulla), mai «Queen · 308046B0AF4A39CB».
    #[test]
    fn id_esadecimale_senza_nome() {
        assert_eq!(nome_app("308046B0AF4A39CB"), "");
        assert_eq!(nome_app("308046b0af4a39cb"), "");
        assert_eq!(nome_app("308046B0AF4A39C"), "308046B0AF4A39C", "15 cifre: un nome qualsiasi");
        assert_eq!(nome_app("308046B0AF4A39CBX"), "308046B0AF4A39CBX");
        let t = Instant::now();
        let mut b = brano(Riproduzione::Suona, t);
        b.app_id = "308046B0AF4A39CB".into();
        let r = riassunto(Some(&b), t);
        assert_eq!((r.sec.as_str(), r.sec_intera.as_str()), ("Queen", "Queen"));
        assert_eq!(attivita(Some(&b), t).unwrap().resto, "Queen");
        b.artista.clear();
        let r = riassunto(Some(&b), t);
        assert_eq!((r.sec.as_str(), r.sec_intera.as_str()), ("", ""));
        assert_eq!(controlla("musica", &r), Ok(()));
        assert_eq!(attivita(Some(&b), t).unwrap().resto, "");
    }

    /// Revisione finale, I2: anche il nome dell'app viene da fuori (`app_id`): ripulito e corto.
    #[test]
    fn nome_app_ripulito_e_corto() {
        assert_eq!(nome_app("a\u{0}b\u{202E}c\nd.exe"), "A bc d");
        assert_eq!(nome_app("\u{200B}\u{202E}"), "");
        let lungo = nome_app(&"z".repeat(10_000));
        assert!(lungo.chars().count() <= LUNGHEZZA_APP, "{}", lungo.chars().count());
    }

    /// Revisione finale, I2: titolo e artista ripuliti (niente a capo, direzione, larghezza zero) e
    /// tagliati a `LUNGHEZZA_TESTO`.
    #[test]
    fn testo_del_brano_ripulito_e_corto() {
        assert_eq!(testo_del_brano("A\nB\u{202E}C"), "A BC");
        assert_eq!(testo_del_brano("  Qu\u{200B}een\r\n"), "Queen");
        let lungo = testo_del_brano(&"x".repeat(10_000));
        assert_eq!(lungo.chars().count(), LUNGHEZZA_TESTO);
        assert!(lungo.ends_with('…'));
    }

    /// Revisione finale, punto 7: titolo tagliato senza artista né app → Narrator legge il titolo
    /// intero, senza una virgola in coda (la riga vuota non si legge).
    #[test]
    fn narrator_senza_virgola_in_coda() {
        use crate::moduli::{registro::Registro, AGENTI, CASA, COLLEGAMENTI, MUSICA, PC};
        let t = Instant::now();
        let mut b = brano(Riproduzione::Suona, t);
        b.titolo = "Una canzone dal titolo davvero troppo lungo per la carta".into();
        b.artista.clear();
        b.app_id.clear();
        let mut reg = Registro::con_moduli(&[], &[&AGENTI, &MUSICA, &CASA, &PC, &COLLEGAMENTI]);
        for app_id in ["", "308046B0AF4A39CB"] {
            b.app_id = app_id.into();
            let r = riassunto(Some(&b), t);
            assert!(r.titolo.ends_with('…'), "{}", r.titolo);
            assert_eq!((r.titolo_intero.as_deref(), r.sec_intera.as_str()), (Some(b.titolo.as_str()), ""), "«{app_id}»");
            reg.aggiorna("musica", r).unwrap();
            assert_eq!(reg.nome_narrator(1), format!("Musica, {}, al lavoro, modulo 2 di 5, azione: Pausa", b.titolo), "«{app_id}»");
        }
    }

    /// Prova automatica, punto 3: Narrator leggeva il titolo due volte, prima tagliato e poi intero
    /// («Musica, Brano di pr…, Brano di prova A, …»). Ora una volta sola, intero, nel nome composto
    /// in Rust.
    #[test]
    fn narrator_legge_il_titolo_una_volta() {
        use crate::moduli::{registro::Registro, AGENTI, CASA, COLLEGAMENTI, MUSICA, PC};
        let t = Instant::now();
        let mut b = brano(Riproduzione::Suona, t);
        b.titolo = "Brano di prova A".into();
        b.artista = "Artista Prova".into();
        b.app_id = "powershell.exe".into();
        let r = riassunto(Some(&b), t);
        assert!(r.titolo.ends_with('…'), "nella carta si taglia: {}", r.titolo);
        let mut reg = Registro::con_moduli(&[], &[&AGENTI, &MUSICA, &CASA, &PC, &COLLEGAMENTI]);
        reg.aggiorna("musica", r).unwrap();
        let nome = reg.nome_narrator(1);
        assert!(nome.starts_with("Musica, Brano di prova A, Artista Prova · Powershell, "), "{nome}");
        assert!(nome.ends_with("modulo 2 di 5, azione: Pausa"), "{nome}");
        assert_eq!(nome.matches("Brano di").count(), 1, "{nome}");
        assert!(!nome.contains('…'), "{nome}");
    }

    /// Un id che arriva da altre app non fa mai panic: il minuscolo di «İ» e del Kelvin cambia la
    /// lunghezza in byte, quindi il taglio di «.exe» non può passare dal minuscolo.
    #[test]
    fn nome_app_senza_panic_su_unicode() {
        assert_eq!(nome_app("İstanbul.exe"), "İstanbul");
        assert_eq!(nome_app("\u{212A}elvin"), "\u{212A}elvin");
        assert_eq!(nome_app("\u{212A}.EXE"), "\u{212A}");
        for id in ["İ", "İ.ex", ".exe", "!", "a!", "_", ".", "é.exe", "日本語.exe"] {
            let _ = nome_app(id);
        }
    }

    /// G1.5: l'attività dice se c'è la copertina; il nome della copertina per Narrator usa la
    /// parola dell'azione della carta; scorre solo chi suona con una durata.
    #[test]
    fn copertina_nome_e_scorre() {
        let t = Instant::now();
        let mut b = brano(Riproduzione::Suona, t);
        assert!(!attivita(Some(&b), t).unwrap().copertina);
        b.copertina = true;
        assert!(attivita(Some(&b), t).unwrap().copertina);
        assert_eq!(nome_copertina(&b), "Pausa, Yellow");
        assert!(!scorre(&b), "senza tempo non scorre");
        b.tempo = Some(Tempo { posizione: s(5), durata: s(200), letto_alle: t });
        assert!(scorre(&b));
        b.riproduzione = Riproduzione::Pausa;
        assert_eq!(nome_copertina(&b), "Riproduci, Yellow");
        assert!(!scorre(&b), "in pausa non scorre");
        b.riproduzione = Riproduzione::Suona;
        b.tempo = Some(Tempo { posizione: s(5), durata: Duration::ZERO, letto_alle: t });
        assert!(!scorre(&b), "senza durata non scorre");
        b.titolo.clear();
        assert_eq!(nome_copertina(&b), "Pausa, Brano senza titolo");
    }

    /// Assenza ≠ zero: senza durata (dirette) non c'è una linea di avanzamento.
    #[test]
    fn durata_zero_niente_misura() {
        let t = Instant::now();
        let mut b = brano(Riproduzione::Suona, t);
        b.tempo = Some(Tempo { posizione: s(5), durata: Duration::ZERO, letto_alle: t });
        assert_eq!(riassunto(Some(&b), t + s(5)).misura, None);
    }
}
