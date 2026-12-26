//! Prove contro il server finto: nessuna rete vera, nessun segreto vero.

use crate::server_finto::{Richiesta, Risposta, ServerFinto};
use crate::{
    finto, google, CalendarioLetto, Chiamata, Client, ClientGoogle, ErroreGoogle, Etichetta, EventoLetto,
    IdCalendario, QuandoLetto, RispostaToken, Segreto,
};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};

const ACCESSO: &str = "finto-accesso-7q9z";
const KB64: usize = 64 * 1024;
const MB2: usize = 2 * 1024 * 1024;

fn s(v: &str) -> Segreto {
    Segreto::nuovo(v.as_bytes().to_vec())
}

fn rete(server: &ServerFinto) -> ClientGoogle {
    finto(&server.base()).unwrap()
}

fn ora(h: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 26, h, 30, 0).unwrap()
}

fn primario() -> IdCalendario {
    IdCalendario::nuovo("primary").unwrap()
}

fn eventi(server: &ServerFinto) -> Result<Vec<EventoLetto>, ErroreGoogle> {
    rete(server).eventi(&s(ACCESSO), &primario(), ora(10), ora(20))
}

fn non_lette(server: &ServerFinto) -> Result<Option<u32>, ErroreGoogle> {
    rete(server).non_lette(&s(ACCESSO), Etichetta::Inbox)
}

fn rinnova(server: &ServerFinto) -> Result<RispostaToken, ErroreGoogle> {
    let client = Client { id: "id-finto".into(), segreto: None };
    rete(server).token(&Chiamata::Rinnovo { client: &client, refresh: &s("finto-refresh") })
}

/// Un server che risponde sempre così.
fn fisso(codice: u16, corpo: impl Into<String>) -> ServerFinto {
    let corpo = corpo.into();
    ServerFinto::avvia(move |_| Risposta::nuova(codice, corpo.clone()))
}

fn coppie(v: &[(String, String)]) -> Vec<(&str, &str)> {
    v.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
}

fn id(e: &[EventoLetto]) -> Vec<&str> {
    e.iter().map(|e| e.id.as_str()).collect()
}

/// Un evento con ora valido, con altri campi in coda (`,"campo":…`).
fn evento(id: &str, altro: &str) -> String {
    format!(
        r#"{{"id":"{id}","summary":"Titolo {id}","start":{{"dateTime":"2026-12-26T15:00:00+01:00"}},"end":{{"dateTime":"2026-12-26T16:00:00+01:00"}}{altro}}}"#
    )
}

fn elenco(elementi: &[String]) -> String {
    format!(r#"{{"items":[{}]}}"#, elementi.join(","))
}

#[test]
fn richieste_esatte() {
    let server = ServerFinto::avvia(|r: &Richiesta| {
        Risposta::ok(match r.percorso.as_str() {
            "/token" => r#"{"access_token":"nuovo"}"#,
            _ => "{}",
        })
    });
    let g = rete(&server);
    let accesso = s(ACCESSO);
    g.eventi(&accesso, &IdCalendario::nuovo("a/b?c#d%2F..@e\u{202E}").unwrap(), ora(10), ora(20)).unwrap();
    g.calendari(&accesso).unwrap();
    g.non_lette(&accesso, Etichetta::Updates).unwrap();
    let client = Client { id: "id-finto".into(), segreto: Some(s("segreto finto&=+è")) };
    g.token(&Chiamata::Scambio { client: &client, codice: &s("4/codice+finto"), verifier: &s("verifier-finto"), porta: 51234 })
        .unwrap();
    g.token(&Chiamata::Rinnovo { client: &client, refresh: &s("1//refresh-finto") }).unwrap();
    g.revoca(&s("1//da-revocare")).unwrap();
    let r = server.richieste();
    assert_eq!(r.len(), 6);

    assert_eq!(r[0].percorso, "/calendar/v3/calendars/a%2Fb%3Fc%23d%252F..@e%E2%80%AE/events", "grezzo, come è partito");
    assert_eq!(
        coppie(&r[0].query),
        [
            ("timeMin", "2026-12-26T10:30:00Z"),
            ("timeMax", "2026-12-26T20:30:00Z"),
            ("singleEvents", "true"),
            ("orderBy", "startTime"),
            ("maxResults", "50"),
            ("maxAttendees", "1"),
            (
                "fields",
                "nextPageToken,items(id,summary,start,end,status,eventType,htmlLink,attendees(self,responseStatus))"
            ),
        ]
    );
    assert_eq!(r[1].percorso, "/calendar/v3/users/me/calendarList");
    assert_eq!(
        coppie(&r[1].query),
        [("minAccessRole", "reader"), ("fields", "nextPageToken,items(id,summary,summaryOverride,selected,primary)")]
    );
    assert_eq!(r[2].percorso, "/gmail/v1/users/me/labels/CATEGORY_UPDATES");
    assert_eq!(coppie(&r[2].query), [("fields", "threadsUnread")]);
    for lettura in &r[..3] {
        assert_eq!(lettura.metodo, "GET");
        assert_eq!(lettura.intestazione("authorization"), Some("Bearer finto-accesso-7q9z"));
        assert_eq!(lettura.corpo, "");
        assert!(!lettura.bersaglio.contains(ACCESSO), "il token non sta nell'indirizzo");
    }

    assert_eq!(r[3].bersaglio, "/token");
    assert_eq!(
        coppie(&r[3].modulo()),
        [
            ("grant_type", "authorization_code"),
            ("code", "4/codice+finto"),
            ("code_verifier", "verifier-finto"),
            ("redirect_uri", "http://127.0.0.1:51234"),
            ("client_id", "id-finto"),
            ("client_secret", "segreto finto&=+è"),
        ]
    );
    assert_eq!(r[4].bersaglio, "/token");
    assert_eq!(
        coppie(&r[4].modulo()),
        [
            ("grant_type", "refresh_token"),
            ("refresh_token", "1//refresh-finto"),
            ("client_id", "id-finto"),
            ("client_secret", "segreto finto&=+è"),
        ]
    );
    assert_eq!(r[5].bersaglio, "/revoke");
    assert_eq!(coppie(&r[5].modulo()), [("token", "1//da-revocare")]);
    for scrittura in &r[3..] {
        assert_eq!(scrittura.metodo, "POST");
        assert_eq!(scrittura.intestazione("content-type"), Some("application/x-www-form-urlencoded"));
        assert_eq!(scrittura.intestazione("authorization"), None);
    }
    for q in &r {
        assert_eq!(q.intestazione("host"), Some(format!("127.0.0.1:{}", server.porta).as_str()));
        assert_eq!(q.intestazione("user-agent"), Some("ItsyHome-Assistente"));
    }
}

/// D2.
#[test]
fn senza_client_secret_il_campo_non_parte() {
    let server = fisso(200, r#"{"access_token":"nuovo"}"#);
    let client = Client { id: "id-finto".into(), segreto: None };
    let g = rete(&server);
    g.token(&Chiamata::Scambio { client: &client, codice: &s("c"), verifier: &s("v"), porta: 1 }).unwrap();
    g.token(&Chiamata::Rinnovo { client: &client, refresh: &s("r") }).unwrap();
    assert_eq!(server.richieste().len(), 2);
    for r in server.richieste() {
        assert!(r.corpo.contains("client_id=id-finto"));
        assert!(!r.corpo.contains("client_secret"), "nemmeno vuoto");
    }
}

/// `token` accetta solo scambio e rinnovo; un token che non può stare in un'intestazione non parte.
#[test]
fn niente_parte_se_non_torna() {
    let server = fisso(200, r#"{"access_token":"nuovo","threadsUnread":1}"#);
    let g = rete(&server);
    let t = s(ACCESSO);
    let altre = [
        Chiamata::Revoca { token: &t },
        Chiamata::Calendari { accesso: &t, pagina: None },
        Chiamata::Eventi { accesso: &t, calendario: &primario(), da: ora(1), a: ora(2), pagina: None },
        Chiamata::Etichetta { accesso: &t, quale: Etichetta::Inbox },
    ];
    for c in &altre {
        assert_eq!(g.token(c).err(), Some(ErroreGoogle::Formato), "{c:?}");
    }
    for cattivo in ["", "a b", "a\r\nx: y", "è"] {
        assert_eq!(g.non_lette(&s(cattivo), Etichetta::Inbox), Err(ErroreGoogle::Formato));
    }
    assert_eq!(g.revoca(&Segreto::nuovo(vec![0xFF])), Err(ErroreGoogle::Formato));
    assert_eq!(server.richieste().len(), 0);
}

/// H3-8.
#[test]
fn redirect_non_seguito() {
    let secondo = fisso(200, r#"{"threadsUnread":9,"access_token":"rubato"}"#);
    let dove = format!("{}/altrove", secondo.base());
    let primo = ServerFinto::avvia(move |_| Risposta {
        intestazioni: vec![("location".into(), dove.clone())],
        ..Risposta::nuova(302, "")
    });
    assert_eq!(non_lette(&primo), Err(ErroreGoogle::Servizio(302)));
    assert_eq!(rinnova(&primo).err(), Some(ErroreGoogle::Servizio(302)));
    assert_eq!(rete(&primo).revoca(&s("t")), Err(ErroreGoogle::Servizio(302)));
    assert_eq!(primo.richieste().len(), 3);
    assert_eq!(secondo.richieste().len(), 0);
}

/// Un corpo valido lungo esattamente `n`, riempito con un campo che nessuno legge.
fn lungo(inizio: &str, n: usize) -> String {
    let vuoto = format!(r#"{{{inizio},"x":""}}"#).len();
    let corpo = format!(r#"{{{inizio},"x":"{}"}}"#, "a".repeat(n - vuoto));
    assert_eq!(corpo.len(), n);
    corpo
}

fn con_e_senza_lunghezza(corpo: String) -> [ServerFinto; 2] {
    let senza = corpo.clone();
    [
        fisso(200, corpo),
        ServerFinto::avvia(move |_| Risposta { lunghezza: None, ..Risposta::ok(senza.clone()) }),
    ]
}

/// H3-8: i corpi sono validi, li ferma solo il tetto; esattamente al tetto passano.
#[test]
fn risposta_oltre_il_tetto() {
    let uno = format!(r#""items":[{}]"#, evento("a", ""));
    for server in con_e_senza_lunghezza(lungo(r#""threadsUnread":5"#, KB64)) {
        assert_eq!(non_lette(&server), Ok(Some(5)));
    }
    for n in [KB64 + 1, 65 * 1024] {
        for server in con_e_senza_lunghezza(lungo(r#""threadsUnread":5"#, n)) {
            assert_eq!(non_lette(&server), Err(ErroreGoogle::Formato), "{n}");
        }
    }
    for server in con_e_senza_lunghezza(lungo(&uno, MB2)) {
        assert_eq!(eventi(&server).map(|e| e.len()), Ok(1));
    }
    for server in con_e_senza_lunghezza(lungo(&uno, MB2 + 1)) {
        assert_eq!(eventi(&server), Err(ErroreGoogle::Formato));
    }
    // Gli altri: il tetto piccolo vale anche per token e calendari. Alla revoca basta il codice.
    for server in con_e_senza_lunghezza(lungo(r#""access_token":"nuovo""#, KB64 + 1)) {
        assert_eq!(rinnova(&server).err(), Some(ErroreGoogle::Formato));
        assert_eq!(rete(&server).calendari(&s(ACCESSO)), Err(ErroreGoogle::Formato));
        assert_eq!(rete(&server).revoca(&s("t")), Ok(()));
    }
    // Un errore dal corpo enorme resta l'errore del suo codice.
    let server = fisso(403, lungo(r#""error":{"errors":[{"reason":"rateLimitExceeded"}]}"#, KB64 + 1));
    assert_eq!(non_lette(&server), Err(ErroreGoogle::Negato));
}

/// Una connessione che cade a metà è un guasto di rete, non un formato sbagliato.
#[test]
fn risposta_interrotta() {
    let server = ServerFinto::avvia(|_| Risposta { lunghezza: Some(100), ..Risposta::ok(r#"{"threadsUnread":5}"#) });
    assert_eq!(non_lette(&server), Err(ErroreGoogle::Rete));
    assert_eq!(rete(&server).revoca(&s("t")), Ok(()), "già revocato: il corpo non conta");
    // Chi risponde chiude subito. La porta resta occupata: nessun'altra prova può prenderla.
    let ascolto = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let porta = ascolto.local_addr().unwrap().port();
    std::thread::spawn(move || ascolto.incoming().for_each(drop));
    let g = finto(&format!("http://127.0.0.1:{porta}")).unwrap();
    assert_eq!(g.non_lette(&s(ACCESSO), Etichetta::Inbox), Err(ErroreGoogle::Rete));
}

/// H3-8.
#[test]
fn json_ostile_senza_panico() {
    let annidato = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
    let oggetti = format!("{}1{}", r#"{"a":"#.repeat(10_000), "}".repeat(10_000));
    // Sbagliati per tutti.
    let per_tutti = [
        "", " ", "null", "[]", "5", "\"x\"", "{", r#"{"items":["#, "\u{0}", "non json",
        r#"{"threadsUnread":"5","items":5,"access_token":5}"#,
        r#"{"threadsUnread":-1,"items":5,"access_token":""}"#,
        r#"{"threadsUnread":4294967296,"items":5,"access_token":"a b"}"#,
        r#"{"threadsUnread":1.5,"items":5,"access_token":null}"#,
        &annidato, &oggetti, &format!(r#"{{"items":{annidato}}}"#),
    ];
    // Sbagliati solo come elenchi: delle etichette dicono soltanto che il numero manca.
    let solo_elenchi =
        [r#"{"items":{}}"#, r#"{"items":"x"}"#, r#"{"items":null}"#, r#"{"items":[],"nextPageToken":7}"#];
    let casi = per_tutti.map(|c| (c, Err(ErroreGoogle::Formato))).into_iter().chain(solo_elenchi.map(|c| (c, Ok(None))));
    for (corpo, etichette) in casi {
        let server = fisso(200, corpo);
        let inizio: String = corpo.chars().take(40).collect();
        assert_eq!(eventi(&server), Err(ErroreGoogle::Formato), "{inizio}");
        assert_eq!(rete(&server).calendari(&s(ACCESSO)), Err(ErroreGoogle::Formato), "{inizio}");
        assert_eq!(rinnova(&server).err(), Some(ErroreGoogle::Formato), "{inizio}");
        assert_eq!(non_lette(&server), etichette, "{inizio}");
    }
    // Il resto della risposta del token, sbagliato: nessun accesso a metà.
    for campo in [r#""expires_in":"3600""#, r#""expires_in":-1"#, r#""refresh_token":7"#, r#""refresh_token":"""#, r#""scope":[]"#, r#""id_token":{}"#] {
        let server = fisso(200, format!(r#"{{"access_token":"nuovo",{campo}}}"#));
        assert_eq!(rinnova(&server).err(), Some(ErroreGoogle::Formato), "{campo}");
    }

    // Gli elementi rotti si scartano uno a uno, gli altri restano.
    let ore = |i: &str, f: &str| format!(r#"{{"id":"no","start":{{"dateTime":"{i}"}},"end":{{"dateTime":"{f}"}}}}"#);
    let giorni = |i: &str, f: &str| format!(r#"{{"id":"no","start":{{"date":"{i}"}},"end":{{"date":"{f}"}}}}"#);
    let server = fisso(
        200,
        elenco(&[
            evento("primo", ""),
            "null".into(),
            "7".into(),
            "[]".into(),
            "{}".into(),
            r#"{"id":"no"}"#.into(),
            evento("", ""),
            evento("no", "").replace(r#""id":"no""#, r#""id":7"#),
            evento("no", "").replace(r#""id":"no","#, ""),
            evento("no", "").replace(r#""Titolo no""#, "[]"),
            evento("no", r#","htmlLink":7"#),
            evento("no", r#","status":7"#),
            evento("no", r#","eventType":{}"#),
            evento("no", r#","attendees":{}"#),
            evento("no", r#","attendees":[7]"#),
            evento("no", r#","attendees":[{"self":"true"}]"#),
            r#"{"id":"no","start":"2026-12-26","end":7}"#.into(),
            giorni("9999-99-99", "9999-99-99"),
            giorni("2026-12-26", "9999-99-99"),
            giorni("2026-12-27", "2026-12-26"),
            giorni("2026-12-26", "2026-12-26"),
            giorni("+12026-12-26", "+12026-12-27"),
            ore("2026-12-26T16:00:00Z", "2026-12-26T15:59:59Z"),
            // La fine è prima solo contando il fuso.
            ore("2026-12-26T16:00:00Z", "2026-12-26T16:30:00+01:00"),
            ore("9999-99-99T00:00:00Z", "9999-99-99T00:00:00Z"),
            ore("2026-12-26T16:00:00", "2026-12-26T17:00:00"),
            r#"{"id":"no","start":{"date":"2026-12-26"},"end":{"dateTime":"2026-12-26T16:00:00Z"}}"#.into(),
            r#"{"id":"no","start":{"date":"2026-12-26"}}"#.into(),
            evento("ultimo", ""),
        ]),
    );
    assert_eq!(id(&eventi(&server).unwrap()), ["primo", "ultimo"]);

    let server = fisso(
        200,
        r#"{"items":[null,7,{"selected":true},{"id":"","selected":true},{"id":"a\nb","selected":true},{"id":7,"selected":true},
            {"id":"no","selected":"true"},{"id":"no","selected":1},{"id":"no","summary":7,"selected":true},{"id":"si","summary":"Casa","selected":true}]}"#,
    );
    assert_eq!(rete(&server).calendari(&s(ACCESSO)), Ok(vec![calendario("si", "Casa")]));
}

fn calendario(id: &str, nome: &str) -> CalendarioLetto {
    CalendarioLetto { id: IdCalendario::nuovo(id).unwrap(), nome: nome.into() }
}

/// Review 5.
#[test]
fn campo_assente_non_e_zero() {
    for corpo in ["{}", r#"{"threadsTotal":9}"#, r#"{"threadsUnread":null}"#] {
        assert_eq!(non_lette(&fisso(200, corpo)), Ok(None), "{corpo}");
    }
    assert_eq!(non_lette(&fisso(200, r#"{"threadsUnread":0}"#)), Ok(Some(0)), "lo zero detto da Google è zero");
    assert_eq!(non_lette(&fisso(200, r#"{"threadsUnread":4294967295}"#)), Ok(Some(u32::MAX)));

    let server = fisso(200, r#"{"items":[{"id":"a"},{"id":"b","selected":false},{"id":"c","selected":true}]}"#);
    assert_eq!(rete(&server).calendari(&s(ACCESSO)), Ok(vec![calendario("c", "")]));

    let t = rinnova(&fisso(200, r#"{"access_token":"nuovo"}"#)).unwrap();
    assert_eq!(t.accesso.testo(), Some("nuovo"));
    assert!(t.scope.is_none() && t.refresh.is_none() && t.id_token.is_none() && t.scade_fra.is_none());
    assert_eq!(t.vale_per(), 300, "senza scadenza, 5 minuti");
}

#[test]
fn token_letto_per_intero() {
    let t = rinnova(&fisso(
        200,
        r#"{"access_token":"ya29.finto","expires_in":3599,"refresh_token":"1\/\/finto","scope":"openid email","token_type":"Bearer","id_token":"a.b.c"}"#,
    ))
    .unwrap();
    assert_eq!(t.accesso.testo(), Some("ya29.finto"));
    assert_eq!((t.scade_fra, t.vale_per()), (Some(3599), 3599));
    assert_eq!(t.refresh.unwrap().testo(), Some("1//finto"));
    assert_eq!(t.scope.as_deref(), Some("openid email"));
    assert_eq!(t.id_token.unwrap().testo(), Some("a.b.c"));
}

/// Nomi, ordine e tetto: il calendario principale non resta mai fuori dai 10.
#[test]
fn calendari_scelti() {
    let mut voci: Vec<String> = (0..12).map(|i| format!(r#"{{"id":"c{i}","summary":"n{i}","selected":true}}"#)).collect();
    voci.push(r#"{"id":"io","summary":"io@example.com","summaryOverride":"Lavoro","selected":true,"primary":true}"#.into());
    let server = fisso(200, elenco(&voci));
    let letti = rete(&server).calendari(&s(ACCESSO)).unwrap();
    assert_eq!(letti.len(), 10);
    assert_eq!(letti[0], calendario("io", "Lavoro"), "summaryOverride vince");
    assert_eq!(letti[1], calendario("c0", "n0"));
    assert_eq!(letti[9], calendario("c8", "n8"));
}

/// D13: esclusi annullati, rifiutati da Paolo e luoghi di lavoro; il resto con ore e giorni giusti.
#[test]
fn eventi_letti() {
    let server = fisso(
        200,
        elenco(&[
            evento("ore", r#","htmlLink":"https://www.google.com/calendar/event?eid=x","status":"confirmed","eventType":"default""#),
            evento("no", r#","status":"cancelled""#),
            evento("no", r#","eventType":"workingLocation""#),
            evento("no", r#","attendees":[{"self":true,"responseStatus":"declined"}]"#),
            evento("altri", r#","attendees":[{"responseStatus":"declined"},{"self":false,"responseStatus":"declined"}]"#),
            evento("accettato", r#","attendees":[{"self":true,"responseStatus":"accepted"}]"#),
            r#"{"id":"giorni","start":{"date":"2026-12-31"},"end":{"date":"2027-01-02"}}"#.into(),
            r#"{"id":"istante","start":{"dateTime":"2026-12-26T14:00:00Z"},"end":{"dateTime":"2026-12-26T14:00:00Z"}}"#.into(),
        ]),
    );
    let e = eventi(&server).unwrap();
    assert_eq!(id(&e), ["ore", "altri", "accettato", "giorni", "istante"]);
    assert_eq!(e[0].titolo, "Titolo ore");
    assert_eq!(e[0].link.as_deref(), Some("https://www.google.com/calendar/event?eid=x"));
    // 26/12/2026 14:00 e 15:00 UTC.
    assert!(e[0].quando == QuandoLetto::Ore { inizio: 1_798_293_600, fine: 1_798_297_200 });
    assert_eq!((e[3].titolo.as_str(), e[3].link.as_deref()), ("", None), "senza titolo resta un impegno");
    let giorno = |a, m, g| NaiveDate::from_ymd_opt(a, m, g).unwrap();
    assert!(e[3].quando == QuandoLetto::Giorni { dal: giorno(2026, 12, 31), al: giorno(2027, 1, 2) });
}

/// D13. Il token della pagina ha caratteri da codificare.
#[test]
fn pagine_seguite_con_un_tetto() {
    let server = ServerFinto::avvia(|r: &Richiesta| {
        let (id, poi) = match r.parametro("pageToken") {
            None => ("a", r#","nextPageToken":"due&+=/""#),
            Some("due&+=/") => ("b", r#","nextPageToken":"tre""#),
            Some("tre") => ("c", ""),
            _ => return Risposta::nuova(400, "{}"),
        };
        if r.percorso.ends_with("/events") {
            Risposta::ok(format!(r#"{{"items":[{}]{poi}}}"#, evento(id, "")))
        } else {
            Risposta::ok(format!(r#"{{"items":[{{"id":"{id}","selected":true}}]{poi}}}"#))
        }
    });
    assert_eq!(id(&eventi(&server).unwrap()), ["a", "b", "c"]);
    let calendari = rete(&server).calendari(&s(ACCESSO)).unwrap();
    assert_eq!(calendari, ["a", "b", "c"].map(|i| calendario(i, "")));
    let r = server.richieste();
    assert_eq!(r.len(), 6);
    assert_eq!(r[1].parametro("timeMin"), r[0].parametro("timeMin"), "gli altri parametri restano");

    let infinito = fisso(200, format!(r#"{{"items":[{}],"nextPageToken":"ancora"}}"#, evento("a", "")));
    assert_eq!(eventi(&infinito).unwrap().len(), 4);
    assert_eq!(infinito.richieste().len(), 4);
    rete(&infinito).calendari(&s(ACCESSO)).unwrap();
    assert_eq!(infinito.richieste().len(), 8);

    // Una pagina che fallisce fa fallire la lettura: mai un elenco a metà preso per intero.
    let rotta = ServerFinto::avvia(|r: &Richiesta| match r.parametro("pageToken") {
        None => Risposta::ok(format!(r#"{{"items":[{}],"nextPageToken":"due"}}"#, evento("a", ""))),
        Some(_) => Risposta::nuova(500, ""),
    });
    assert_eq!(eventi(&rotta), Err(ErroreGoogle::Servizio(500)));
}

#[test]
fn errori_tradotti() {
    use ErroreGoogle::*;
    let oauth = |e: &str| format!(r#"{{"error":"{e}","error_description":"dettaglio riservato"}}"#);
    let api = |r: &str| format!(r#"{{"error":{{"code":403,"message":"dettaglio riservato","errors":[{{"domain":"x"}},{{"reason":"{r}"}}]}}}}"#);
    for (codice, corpo, atteso) in [
        (400, oauth("invalid_grant"), ConcessioneScaduta),
        (400, oauth("invalid_client"), ClientRifiutato),
        (401, oauth("invalid_client"), ClientRifiutato),
        (400, oauth("unauthorized_client"), ClientRifiutato),
        (401, oauth("unauthorized_client"), ClientRifiutato),
        (400, oauth("invalid_request"), Servizio(400)),
        (400, String::new(), Servizio(400)),
        (401, String::new(), AccessoScaduto),
        (429, String::new(), TroppeRichieste),
        (503, oauth("invalid_grant"), Servizio(503)),
    ] {
        assert_eq!(rinnova(&fisso(codice, corpo.clone())).err(), Some(atteso), "{codice} {corpo}");
        assert_eq!(rete(&fisso(codice, corpo.clone())).revoca(&s("t")), Err(atteso), "revoca {codice} {corpo}");
    }
    for (codice, corpo, atteso) in [
        (401, api("authError"), AccessoScaduto),
        (403, api("rateLimitExceeded"), TroppeRichieste),
        (403, api("userRateLimitExceeded"), TroppeRichieste),
        (403, api("quotaExceeded"), TroppeRichieste),
        (403, api("dailyLimitExceeded"), TroppeRichieste),
        (403, api("forbidden"), Negato),
        (403, api("nonrateLimitExceededdavvero"), Negato),
        (403, "[".repeat(10_000), Negato),
        (403, r#"{"error":{"errors":{"reason":"rateLimitExceeded"}}}"#.into(), Negato),
        (429, String::new(), TroppeRichieste),
        (404, String::new(), Servizio(404)),
        (500, api("rateLimitExceeded"), Servizio(500)),
        // Gli errori dell'accesso valgono solo per le richieste dell'accesso.
        (400, oauth("invalid_grant"), Servizio(400)),
    ] {
        assert_eq!(non_lette(&fisso(codice, corpo.clone())), Err(atteso), "{codice} {corpo:.60}");
    }
    let frasi = [ConcessioneScaduta, ClientRifiutato, AccessoScaduto, Negato, TroppeRichieste, Rete, Servizio(503), Formato]
        .map(|e| e.to_string());
    for (i, f) in frasi.iter().enumerate() {
        assert!(!f.is_empty() && !f.contains("http") && !f.contains("127.0.0.1") && !f.contains("riservato"), "{f}");
        assert!(!frasi[..i].contains(f), "due errori con la stessa frase: {f}");
    }
    assert_eq!(frasi[3], "Google ha rifiutato la lettura: controlla che le API Calendar e Gmail siano attive nel progetto.");
    assert!(frasi[6].contains("503"));
}

/// H3-5 e §1.5.
#[test]
fn debug_senza_segreti() {
    let segreto = || s("RISERVATO");
    let client = Client { id: "RISERVATO".into(), segreto: Some(segreto()) };
    let (t, cal) = (segreto(), IdCalendario::nuovo("RISERVATO").unwrap());
    let quando = QuandoLetto::Ore { inizio: 1_798_293_600, fine: 1_798_297_200 };
    let chiamate = [
        Chiamata::Scambio { client: &client, codice: &t, verifier: &t, porta: 51234 },
        Chiamata::Rinnovo { client: &client, refresh: &t },
        Chiamata::Revoca { token: &t },
        Chiamata::Calendari { accesso: &t, pagina: Some("RISERVATO") },
        Chiamata::Eventi { accesso: &t, calendario: &cal, da: ora(1), a: ora(2), pagina: Some("RISERVATO") },
        Chiamata::Etichetta { accesso: &t, quale: Etichetta::Inbox },
    ];
    let token = RispostaToken {
        accesso: segreto(),
        scade_fra: Some(3599),
        refresh: Some(segreto()),
        scope: Some("RISERVATO".into()),
        id_token: Some(segreto()),
    };
    let evento = EventoLetto { id: "RISERVATO".into(), titolo: "RISERVATO".into(), quando, link: Some("RISERVATO".into()) };
    let calendario = calendario("RISERVATO", "RISERVATO");
    let testi = [
        format!("{chiamate:?}"),
        format!("{token:?}"),
        format!("{client:?}"),
        format!("{evento:?}"),
        format!("{calendario:?}"),
        format!("{cal:?}"),
        format!("{:?}", google()),
    ];
    let byte = format!("{:?}", b"RISERVATO");
    for (testo, nome) in
        testi.iter().zip(["Scambio", "RispostaToken", "Client", "EventoLetto", "CalendarioLetto", "IdCalendario", "ClientGoogle"])
    {
        assert!(testo.contains(nome), "{testo}");
        for no in ["RISERVATO", byte.trim_matches(['[', ']']), "17982", "2026", "51234"] {
            assert!(!testo.contains(no), "{testo}");
        }
    }
    assert!(testi[0].contains("Etichetta(Inbox)") && testi[1].contains("3599") && testi[3].contains("Ore"));
}

#[test]
fn finto_solo_in_locale() {
    for no in [
        "https://www.googleapis.com", "https://127.0.0.1:1", "http://localhost", "http://localhost:1", "http://127.0.0.1.evil.it:1",
        "http://127.0.0.1", "http://127.0.0.1:", "http://127.0.0.1:0", "http://127.0.0.1:99999", "http://127.0.0.1:+1",
        "http://127.0.0.1:1@evil.it", "http://127.0.0.1:1/x", "http://127.0.0.1:1?x", "",
    ] {
        assert!(finto(no).is_err(), "{no}");
    }
    for si in ["http://127.0.0.1:1", " http://127.0.0.1:65535/ "] {
        assert!(finto(si).is_ok(), "{si}");
    }
}
