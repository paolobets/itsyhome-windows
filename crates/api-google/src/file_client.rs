//! Il file JSON del client «Desktop app», quello che la Console di Google fa scaricare.
//!
//! Dal file si prendono solo id e segreto. I suoi indirizzi si confrontano con quelli di Google per
//! riconoscere un file sbagliato, poi si buttano: isola usa sempre i propri (H3-11).

use crate::chiamate::Client;
use crate::segreto::Segreto;
use serde_json::{Map, Value};

const TETTO_FILE: usize = 64 * 1024;
const FINE_ID: &str = ".apps.googleusercontent.com";
// Gli indirizzi ammessi nel file, esatti. Fonte, letta il 26/12/2026:
// https://googleapis.github.io/google-api-python-client/docs/client-secrets.html (esempi
// «installed»). Nessuna pagina letta mostra un file scaricato davvero: si controlla nel test finale.

/// Il primo è nella pagina; il secondo è quello che usa isola.
const CONSENSO: [&str; 2] =
    ["https://accounts.google.com/o/oauth2/auth", "https://accounts.google.com/o/oauth2/v2/auth"];
/// Il primo è quello che usa isola; il secondo è nella pagina; il terzo non è verificato su una pagina.
const TOKEN: [&str; 3] = [
    "https://oauth2.googleapis.com/token",
    "https://accounts.google.com/o/oauth2/token",
    "https://www.googleapis.com/oauth2/v3/token",
];

/// Perché il file non va bene. Frasi fisse: mai il contenuto del file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroreFile {
    TroppoGrande,
    NonJson,
    /// Manca `installed`, o i suoi campi sono di un altro tipo.
    NonDesktop,
    IdNonValido,
    NonDiGoogle,
}

impl ErroreFile {
    pub fn frase(self) -> &'static str {
        match self {
            ErroreFile::TroppoGrande => "Il file è troppo grande per essere quello del client.",
            ErroreFile::NonJson => "Il file non è un JSON leggibile.",
            ErroreFile::NonDesktop => "Non è il file di un client «App desktop»: creane uno di quel tipo nella Console di Google.",
            ErroreFile::IdNonValido | ErroreFile::NonDiGoogle => {
                "Non sembra il file del client di Google: scaricalo di nuovo da Google Cloud."
            }
        }
    }
}

impl std::fmt::Display for ErroreFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.frase())
    }
}

impl std::error::Error for ErroreFile {}

/// Legge il file del client. Senza `client_secret` è valido (D2).
pub fn leggi_file_client(byte: &[u8]) -> Result<Client, ErroreFile> {
    if byte.len() > TETTO_FILE {
        return Err(ErroreFile::TroppoGrande);
    }
    let mut radice: Value = serde_json::from_slice(byte).map_err(|_| ErroreFile::NonJson)?;
    let app = radice.get_mut("installed").and_then(Value::as_object_mut).ok_or(ErroreFile::NonDesktop)?;
    let id = app.get("client_id").and_then(Value::as_str).filter(|id| id_valido(id)).ok_or(ErroreFile::IdNonValido)?.to_owned();
    let ammesso = |campo: &str, elenco: &[&str]| testo(app, campo).is_some_and(|u| elenco.contains(&u));
    if !ammesso("auth_uri", &CONSENSO) || !ammesso("token_uri", &TOKEN) {
        return Err(ErroreFile::NonDiGoogle);
    }
    // Spostato, non copiato.
    let segreto = match app.remove("client_secret") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(Segreto::nuovo(s.into_bytes())).filter(|s| !s.byte().is_empty()),
        Some(_) => return Err(ErroreFile::NonDesktop),
    };
    Ok(Client { id, segreto })
}

fn testo<'o>(o: &'o Map<String, Value>, nome: &str) -> Option<&'o str> {
    o.get(nome)?.as_str()
}

/// Un nome solo (lettere, cifre, `-`, `_`) davanti a `.apps.googleusercontent.com`.
fn id_valido(id: &str) -> bool {
    id.strip_suffix(FINE_ID)
        .is_some_and(|nome| (1..=200).contains(&nome.len()) && nome.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)))
}

#[cfg(test)]
mod test {
    use super::*;

    const ID: &str = "123-finto_a.apps.googleusercontent.com";

    /// Un file buono, com'è quello della Console, con un campo di `installed` cambiato (`null` lo toglie).
    fn file(campo: &str, valore: Value) -> Vec<u8> {
        let mut app = serde_json::json!({
            "client_id": ID, "project_id": "finto", "auth_uri": "https://accounts.google.com/o/oauth2/auth",
            "token_uri": "https://oauth2.googleapis.com/token", "client_secret": "finto-segreto",
            "redirect_uris": ["http://localhost"],
        });
        let app_mappa = app.as_object_mut().unwrap();
        if valore.is_null() {
            app_mappa.remove(campo);
        } else {
            app_mappa.insert(campo.to_owned(), valore);
        }
        serde_json::json!({ "installed": app }).to_string().into_bytes()
    }

    fn errore(byte: &[u8]) -> Option<ErroreFile> {
        leggi_file_client(byte).err()
    }

    /// H3-11.
    #[test]
    fn file_del_client_manomesso() {
        use ErroreFile::*;
        let buono = leggi_file_client(&file("x", 1.into())).unwrap();
        assert_eq!(buono.id, ID);
        assert_eq!(buono.segreto.as_ref().and_then(Segreto::testo), Some("finto-segreto"));

        let web = String::from_utf8(file("x", 1.into())).unwrap().replace("\"installed\"", "\"web\"");
        assert_eq!(errore(web.as_bytes()), Some(NonDesktop));
        for (no, atteso) in [
            ("", NonJson),
            ("non json", NonJson),
            ("{\"installed\":", NonJson),
            ("{}", NonDesktop),
            ("[]", NonDesktop),
            ("{\"installed\":7}", NonDesktop),
            ("{\"installed\":{}}", IdNonValido),
        ] {
            assert_eq!(errore(no.as_bytes()), Some(atteso), "{no}");
        }
        for id in [
            "x.apps.googleusercontent.com.evil.it", ".apps.googleusercontent.com", "apps.googleusercontent.com",
            "xapps.googleusercontent.com", "a.b.apps.googleusercontent.com", "a/b.apps.googleusercontent.com",
            "a b.apps.googleusercontent.com", "è.apps.googleusercontent.com", " x.apps.googleusercontent.com", "",
            &format!("{}{FINE_ID}", "a".repeat(201)),
        ] {
            assert_eq!(errore(&file("client_id", id.into())), Some(IdNonValido), "{id}");
        }
        for v in [Value::Null, 7.into()] {
            assert_eq!(errore(&file("client_id", v)), Some(IdNonValido));
        }
        for campo in ["auth_uri", "token_uri"] {
            for v in [
                Value::Null, 7.into(), "".into(), "https://evil.it/token".into(),
                "https://accounts.google.com.evil.it/o/oauth2/auth".into(), "http://oauth2.googleapis.com/token".into(),
                "https://oauth2.googleapis.com/token/".into(), "https://accounts.google.com/o/oauth2/auth?x".into(),
            ] {
                assert_eq!(errore(&file(campo, v.clone())), Some(NonDiGoogle), "{campo} {v}");
            }
        }
        // Gli indirizzi ammessi, tutti e soli.
        let token = [
            "https://oauth2.googleapis.com/token",
            "https://accounts.google.com/o/oauth2/token",
            "https://www.googleapis.com/oauth2/v3/token",
        ];
        let consenso = ["https://accounts.google.com/o/oauth2/auth", "https://accounts.google.com/o/oauth2/v2/auth"];
        for (campo, ammessi) in [("token_uri", &token[..]), ("auth_uri", &consenso[..])] {
            for si in ammessi {
                assert_eq!(errore(&file(campo, (*si).into())), None, "{campo} {si}");
                for no in [
                    si.replace("https://", "http://"), format!("{si}/"), format!("{si}?x=1"), format!("{si}#x"), format!(" {si}"),
                    si.replace(".com/", ".com.evil.it/"), si.replace("https://", "https://evil.it/"), si.replace("https://", "https://x@"),
                    si.to_uppercase(),
                ] {
                    assert_eq!(errore(&file(campo, no.clone().into())), Some(NonDiGoogle), "{campo} {no}");
                }
            }
        }
        for (campo, altro) in [("auth_uri", token[1]), ("token_uri", consenso[0])] {
            assert_eq!(errore(&file(campo, altro.into())), Some(NonDiGoogle), "scambiati: {campo}");
        }

        // Il segreto è facoltativo (D2), ma se c'è è un testo.
        for v in [Value::Null, "".into()] {
            assert!(leggi_file_client(&file("client_secret", v)).unwrap().segreto.is_none());
        }
        assert_eq!(errore(&file("client_secret", 7.into())), Some(NonDesktop));

        // Il tetto è l'unica differenza fra i due.
        let mut lungo = file("x", 1.into());
        lungo.resize(TETTO_FILE, b' ');
        assert_eq!(errore(&lungo), None);
        lungo.push(b' ');
        assert_eq!(errore(&lungo), Some(TroppoGrande));
        assert_eq!(errore(&[b' '; 65 * 1024]), Some(TroppoGrande));
    }

    #[test]
    fn frasi_degli_errori_del_file() {
        use ErroreFile::*;
        let frasi = [TroppoGrande, NonJson, NonDesktop, IdNonValido, NonDiGoogle].map(|e| e.to_string());
        for (i, f) in frasi.iter().enumerate() {
            assert!(!f.is_empty() && (i == 4 || !frasi[..i].contains(f)), "{f}");
        }
        assert_eq!((frasi[3].as_str(), &frasi[4]), ("Non sembra il file del client di Google: scaricalo di nuovo da Google Cloud.", &frasi[3]));
    }
}
