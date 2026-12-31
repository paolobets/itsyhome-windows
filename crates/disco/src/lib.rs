//! Motore dell'agente disco, in sola lettura (I1): cerca doppioni e versioni nelle cartelle indicate.
//!
//! - [`perimetro`]: quali cartelle si possono leggere;
//! - [`scorri`]: la visita delle cartelle;
//! - [`impronte`]: l'unico posto che apre e legge i file dell'utente;
//! - [`indice`]: le impronte già calcolate, l'unica scrittura;
//! - [`doppioni`]: i gruppi di file identici, e i tetti dell'esito;
//! - [`versioni`]: le versioni dello stesso file, riconosciute dal nome;
//! - [`scaricati`]: i file scaricati, da dove vengono e che cosa installano;
//! - [`motore`]: il ciclo che riceve i comandi e riferisce;
//! - [`sistema`]: ciò che si chiede a Windows (attributi, tag, unità, cartelle sincronizzate, identità, priorità).

pub mod doppioni;
pub mod impronte;
pub mod indice;
pub mod motore;
pub mod perimetro;
pub mod scaricati;
pub mod scorri;
pub mod sistema;
pub mod versioni;

#[cfg(test)]
mod prove {
    use std::cell::Cell;
    use std::fs::File;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    use crate::scorri::{Controllo, Trovato};

    /// Chiama la funzione col numero della domanda, da 1; il primo campo dice quante sono state.
    pub struct Domande<F>(pub Cell<u32>, pub F);

    impl<F: Fn(u32) -> bool> Controllo for Domande<F> {
        fn prosegui(&self) -> bool {
            self.0.set(self.0.get() + 1);
            (self.1)(self.0.get())
        }
    }

    pub fn domande<F: Fn(u32) -> bool>(f: F) -> Domande<F> {
        Domande(Cell::new(0), f)
    }

    /// In pausa alla domanda `quando`; la funzione è ciò che succede mentre si aspetta, e dice se si riprende.
    pub struct InPausa<F> {
        pub domande: Cell<u32>,
        pub quando: u32,
        pub intanto: F,
    }

    impl<F: Fn() -> bool> Controllo for InPausa<F> {
        fn prosegui(&self) -> bool {
            (self.intanto)()
        }

        fn subito(&self) -> Option<bool> {
            self.domande.set(self.domande.get() + 1);
            (self.domande.get() != self.quando).then_some(true)
        }
    }

    pub fn in_pausa<F: Fn() -> bool>(quando: u32, intanto: F) -> InPausa<F> {
        InPausa { domande: Cell::new(0), quando, intanto }
    }

    /// Aspetta che l'orologio dei file system, che va a scatti di qualche millisecondo, sia andato avanti.
    pub fn scatta() {
        std::thread::sleep(Duration::from_millis(60));
    }

    /// Il `ChangeTime` di adesso.
    pub fn cambio(p: &Path) -> Option<i64> {
        crate::sistema::cambio_della(&File::open(p).unwrap())
    }

    /// La cartella temporanea nella forma che danno le radici del perimetro.
    pub fn vera(t: &Path) -> PathBuf {
        crate::perimetro::risolto(crate::sistema::percorso_risolto(t).unwrap()).unwrap().0
    }

    /// Una data fissa, vecchia e con le frazioni che ogni file system sa tenere.
    pub fn data() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
    }

    /// Cambia la data anche mentre il file è aperto da chi non condivide la scrittura: gli attributi non
    /// dipendono dalla condivisione.
    pub fn cambia_data(p: &Path, a: SystemTime) {
        let mut come = File::options();
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::access_mode(&mut come, windows_sys::Win32::Storage::FileSystem::FILE_WRITE_ATTRIBUTES);
        #[cfg(not(windows))]
        come.write(true);
        come.open(p).unwrap().set_modified(a).unwrap();
    }

    /// Scrive il file con la data di [`data`] e lo dà come l'avrebbe trovato la visita.
    pub fn crea(p: &Path, contenuto: &[u8]) -> Trovato {
        std::fs::write(p, contenuto).unwrap();
        cambia_data(p, data());
        trovato(p)
    }

    pub fn trovato(p: &Path) -> Trovato {
        let m = std::fs::metadata(p).unwrap();
        Trovato { percorso: p.to_path_buf(), byte: m.len(), modificato: m.modified().unwrap(), nuvola: disco_protocollo::Nuvola::No, nascosto: false }
    }

    /// Cambia gli attributi di un file di prova: nascosto, di sistema.
    #[cfg(windows)]
    pub fn con_attributi(p: &Path, attributi: u32) {
        use std::os::windows::ffi::OsStrExt;
        let percorso: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `percorso` finisce con uno zero e vive per tutta la chiamata.
        assert_ne!(unsafe { windows_sys::Win32::Storage::FileSystem::SetFileAttributesW(percorso.as_ptr(), attributi) }, 0);
    }

    /// Una giunzione vera, solo fra cartelle temporanee: `mklink /J` non chiede permessi speciali.
    #[cfg(windows)]
    pub fn giunzione(da: &Path, a: &Path) {
        let esito = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(da).arg(a).output().unwrap();
        assert!(esito.status.success(), "mklink: {}", String::from_utf8_lossy(&esito.stderr));
    }

    /// Una cartella che porta a un'altra: giunzione su Windows, collegamento simbolico altrove.
    pub fn collega(da: &Path, a: &Path) {
        #[cfg(windows)]
        giunzione(da, a);
        #[cfg(not(windows))]
        std::os::unix::fs::symlink(a, da).unwrap();
    }

    /// Toglie ciò che ha fatto [`collega`], senza toccare la destinazione.
    pub fn scollega(da: &Path) {
        #[cfg(windows)]
        std::fs::remove_dir(da).unwrap();
        #[cfg(not(windows))]
        std::fs::remove_file(da).unwrap();
    }

    /// Il file system di ogni cartella di prova.
    pub fn ntfs(_: &Path) -> Option<String> {
        Some("NTFS".into())
    }

    /// `sistema::esiste`, ma solo dentro la cartella temporanea: sopra non si guarda.
    pub fn esiste_sotto(t: &Path) -> impl Fn(&Path) -> io::Result<bool> {
        let base = crate::perimetro::risolto(crate::sistema::percorso_risolto(t).unwrap()).unwrap().0;
        move |p| if p.starts_with(&base) { crate::sistema::esiste(p) } else { Ok(false) }
    }
}

/// Il motore non scrive niente fuori dall'indice, e non usa la rete: lo si controlla sul suo sorgente.
#[cfg(test)]
mod sorgente {
    use std::fs;
    use std::path::{Path, PathBuf};

    /// Vietato ovunque: rete, tubi, altri programmi, e codice o funzioni che da qui non si vedrebbero.
    const MAI: &[&str] = &[
        "TcpStream", "TcpListener", "UdpSocket", "UnixStream", "UnixListener", "UnixDatagram", "std::net", "ureq", "reqwest", "Command", "CreateProcess*",
        "ShellExecute*", "WinExec", "include!", "path = \"", "GetProcAddress", "NtCreateFile", "NtSetInformationFile",
        // I tubi: il motore parla solo con chi l'ha avviato.
        "CreateNamedPipe*", "CallNamedPipe*", "WaitNamedPipe*", "ConnectNamedPipe", "TransactNamedPipe", "CreatePipe", "io::pipe",
        // Le funzioni dei file nel cloud che scaricano, svuotano o cambiano qualcosa: si può solo chiedere.
        "CfClose*", "CfConnect*", "CfConvert*", "CfCreate*", "CfDehydrate*", "CfDisconnect*", "CfExecute", "CfHydrate*", "CfOpen*", "CfRegister*", "CfReport*",
        "CfRevert*", "CfSet*", "CfUnregister*", "CfUpdate*",
        // La libreria dei pacchetti installa, e anche solo per leggerne uno può usare centinaia di MB.
        "Msi*", "MSIDBOPEN_*",
    ];

    /// Vietato fuori da `indice.rs`: tutto ciò che crea, cambia, sposta o toglie un file. Con `*` vale ogni nome
    /// che comincia così.
    const SOLO_INDICE: &[&str] = &[
        "::write", "{write", ",write", ".write(", ".append(", "::append", ".truncate(true", "create*", "remove_*", "rename", "copy", "hard_link",
        "soft_link", "symlink", "symlink_file", "symlink_dir", "junction_point", "set_len", "set_permissions", "set_times", "set_modified", "set_accessed",
        "set_readonly", "access_mode", "custom_flags", "CreateFile*", "CreateDirectory*", "CreateHardLink*", "CreateSymbolicLink*", "DeleteFile*", "RemoveDirectory*",
        "MoveFile*", "CopyFile*", "ReplaceFile*", "WriteFile*", "SHFileOperation*", "IFileOperation", "SetFile*", "SetEndOfFile", "DeviceIoControl",
        // Il Cestino intero, e i file visti da WinRT.
        "SHEmptyRecycleBin*", "DeleteAsync*", "MoveAsync*", "MoveOverload*", "MoveAndReplaceAsync*", "RenameAsync*", "CopyAsync*", "CopyOverload*",
        "CopyAndReplaceAsync*",
        "GENERIC_WRITE", "GENERIC_ALL", "FILE_WRITE_*", "FILE_APPEND_DATA", "FILE_FLAG_DELETE_ON_CLOSE",
    ];

    /// Le sole forme ammesse di due parole vietate: con accesso zero si leggono solo i metadati, e queste opzioni di
    /// apertura non scrivono.
    const AMMESSE: &[(&str, &str)] = &[
        ("access_mode", "(0)"),
        ("custom_flags", "(FILE_FLAG_OPEN_NO_RECALL)"),
        ("custom_flags", "(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)"),
    ];

    /// Un `use` con la stella, vietato fuori da `indice.rs`: dopo, `write(p, b)` non direbbe più da dove viene.
    const STELLA: &str = "use *";

    /// I pezzi del sorgente senza commenti: nomi, segni, e `"` al posto di ogni testo o carattere.
    fn pezzi(s: &str) -> Vec<String> {
        let c: Vec<char> = s.chars().collect();
        let nel_nome = |i: usize| c.get(i).is_some_and(|c| c.is_alphanumeric() || *c == '_');
        let sono = |i: usize, t: &str| t.chars().enumerate().all(|(n, t)| c.get(i + n) == Some(&t));
        let (mut fatti, mut i) = (Vec::new(), 0);
        while i < c.len() {
            if sono(i, "//") {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            } else if sono(i, "/*") {
                let mut dentro = 0;
                loop {
                    if sono(i, "/*") {
                        (dentro, i) = (dentro + 1, i + 2);
                    } else if sono(i, "*/") {
                        (dentro, i) = (dentro - 1, i + 2);
                    } else {
                        i += 1;
                    }
                    if dentro == 0 || i >= c.len() {
                        break;
                    }
                }
            } else if c[i] == '"' {
                i += 1;
                while i < c.len() && c[i] != '"' {
                    i += if c[i] == '\\' { 2 } else { 1 };
                }
                i += 1;
                fatti.push("\"".into());
            } else if c[i] == '\'' {
                // Un carattere, o il nome di una durata.
                if c.get(i + 1) == Some(&'\\') {
                    i += 3;
                    while i < c.len() && c[i] != '\'' {
                        i += 1;
                    }
                    i += 1;
                    fatti.push("\"".into());
                } else if c.get(i + 2) == Some(&'\'') {
                    i += 3;
                    fatti.push("\"".into());
                } else {
                    i += 1;
                }
            } else if nel_nome(i) {
                let da = i;
                while nel_nome(i) {
                    i += 1;
                }
                let nome: String = c[da..i].iter().collect();
                let cancelletti = c[i..].iter().take_while(|c| **c == '#').count();
                if nome.ends_with('r') && nome.len() <= 2 && c.get(i + cancelletti) == Some(&'"') {
                    let fine = format!("\"{}", "#".repeat(cancelletti));
                    i += cancelletti + 1;
                    while i < c.len() && !sono(i, &fine) {
                        i += 1;
                    }
                    i += fine.len();
                    fatti.push("\"".into());
                } else {
                    fatti.push(nome);
                }
            } else {
                if !c[i].is_whitespace() {
                    fatti.push(c[i].into());
                }
                i += 1;
            }
        }
        fatti
    }

    /// Dove finisce ciò che si apre in `da`, compreso.
    fn chiusa(p: &[String], da: usize) -> usize {
        let mut dentro = 0;
        for (i, pezzo) in p.iter().enumerate().skip(da) {
            match pezzo.as_str() {
                "(" | "[" | "{" => dentro += 1,
                ")" | "]" | "}" => dentro -= 1,
                _ => {}
            }
            if dentro == 0 {
                return i;
            }
        }
        p.len() - 1
    }

    /// Se una condizione di `cfg` è vera solo nelle prove.
    fn solo_nelle_prove(p: &[String]) -> bool {
        if p.len() == 1 {
            return p[0] == "test";
        }
        let ogni = p.first().is_some_and(|n| n == "any");
        if !ogni && p.first().is_none_or(|n| n != "all") || p.get(1).is_none_or(|a| a != "(") {
            return false;
        }
        let (mut dentro, mut da, mut casi) = (0, 2, Vec::new());
        for i in 2..p.len() {
            match p[i].as_str() {
                "(" => dentro += 1,
                ")" if dentro > 0 => dentro -= 1,
                "," | ")" if dentro == 0 => {
                    if da < i {
                        casi.push(solo_nelle_prove(&p[da..i]));
                    }
                    da = i + 1;
                }
                _ => {}
            }
        }
        if ogni { !casi.is_empty() && casi.iter().all(|c| *c) } else { casi.contains(&true) }
    }

    /// Toglie ciò che si compila solo nelle prove. Nel dubbio non toglie: al più si vieta qualcosa di troppo.
    fn senza_prove(p: &[String]) -> Vec<String> {
        let attributo = |i: usize| p.get(i).is_some_and(|c| c == "#") && p.get(i + 1).is_some_and(|c| c == "[");
        let (mut resta, mut i) = (Vec::new(), 0);
        while i < p.len() {
            let fine = if attributo(i) { chiusa(p, i + 1) } else { i };
            let dentro = p.get(i + 2..fine).unwrap_or_default();
            let di_prova = dentro == ["test"] || dentro.len() > 3 && dentro[0] == "cfg" && solo_nelle_prove(&dentro[2..dentro.len() - 1]);
            if !di_prova {
                resta.extend_from_slice(&p[i..=fine]);
                i = fine + 1;
                continue;
            }
            i = fine + 1;
            while attributo(i) {
                i = chiusa(p, i + 1) + 1;
            }
            // Fino alla fine di ciò che l'attributo riguarda.
            while i < p.len() && !matches!(p[i].as_str(), ")" | "]" | "}") {
                let da = i;
                i = if matches!(p[i].as_str(), "(" | "[" | "{") { chiusa(p, i) } else { i } + 1;
                if matches!(p[da].as_str(), "{" | ";" | ",") {
                    break;
                }
            }
        }
        resta
    }

    /// Quante volte c'è una regola nei pezzi di un sorgente, senza le forme ammesse.
    fn volte(p: &[String], regola: &str) -> usize {
        let cercati = pezzi(regola.trim_end_matches('*'));
        let ultimo = cercati.len() - 1;
        let trovata = |(dove, w): &(usize, &[String])| {
            let uguali = w[..ultimo] == cercati[..ultimo]
                && if regola.ends_with('*') { w[ultimo].starts_with(&cercati[ultimo]) } else { w[ultimo] == cercati[ultimo] };
            uguali && !AMMESSE.iter().any(|(parola, seguito)| *parola == regola && p[dove + 1..].starts_with(&pezzi(seguito)))
        };
        p.windows(cercati.len()).enumerate().filter(trovata).count()
    }

    fn stella(p: &[String]) -> bool {
        p.iter().enumerate().any(|(i, pezzo)| pezzo == "use" && p[i..].iter().take_while(|p| *p != ";").any(|p| p == "*"))
    }

    /// Ciò che di vietato c'è in un sorgente, prove escluse.
    fn vietati(sorgente: &str, indice: bool) -> Vec<&'static str> {
        let p = senza_prove(&pezzi(sorgente));
        let regole = MAI.iter().chain(if indice { &[] } else { SOLO_INDICE });
        regole.copied().filter(|regola| volte(&p, regola) > 0).chain((stella(&p) && !indice).then_some(STELLA)).collect()
    }

    fn crates() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
    }

    /// I sorgenti di una cartella, sottocartelle comprese; il percorso è relativo a `crates`, con `/`.
    fn sorgenti(cartella: &str) -> Vec<(String, String)> {
        let mut trovati = Vec::new();
        let Ok(voci) = fs::read_dir(crates().join(cartella)) else { return trovati };
        for voce in voci.map(Result::unwrap) {
            let nome = format!("{cartella}/{}", voce.file_name().to_str().unwrap());
            if voce.file_type().unwrap().is_dir() {
                trovati.extend(sorgenti(&nome));
            } else if nome.ends_with(".rs") {
                trovati.push((nome, fs::read_to_string(voce.path()).unwrap()));
            }
        }
        trovati
    }

    #[test]
    fn sorgente_in_sola_lettura() {
        let tutti: Vec<_> = ["disco/src", "disco/examples", "disco-protocollo/src"].into_iter().flat_map(sorgenti).collect();
        for atteso in ["disco/src/motore.rs", "disco/src/indice.rs", "disco/src/impronte.rs", "disco/src/scaricati.rs", "disco/examples/motore.rs", "disco-protocollo/src/lib.rs"] {
            assert!(tutti.iter().any(|(nome, _)| nome == atteso), "{atteso} non c'è: si controllerebbe altro");
        }
        for (nome, testo) in &tutti {
            assert_eq!(vietati(testo, nome == "disco/src/indice.rs"), Vec::<&str>::new(), "{nome}");
        }
        // Il controllo vede davvero: l'indice scrive.
        let indice = &tutti.iter().find(|(nome, _)| nome == "disco/src/indice.rs").unwrap().1;
        for scrittura in [".append(", "remove_*", "rename", "create*"] {
            assert!(vietati(indice, false).contains(&scrittura), "{scrittura}");
        }
        // Uno script di compilazione sfuggirebbe.
        assert!(!crates().join("disco/build.rs").exists() && !crates().join("disco-protocollo/build.rs").exists());
    }

    /// Nella parte di isola sono vietate anche le funzioni di altri crate che scrivono o toccano i file.
    const DI_ALTRI: &[&str] = &["scrivi_atomico", "esegui"];

    /// Quante volte un file della parte di isola può usare una cosa vietata, `use` compresi. Una in più va scritta qui.
    const IN_ISOLA: &[(&str, &[(&str, usize)])] = &[
        // La cartella dei dati.
        ("assistente/src/agente_disco/mod.rs", &[("create*", 1)]),
        // `disco.json`, la confermata e le loro copie, mai sopra un altro file; il file di prova, che si toglie da solo.
        (
            "assistente/src/agente_disco/config.rs",
            &[("scrivi_atomico", 4), (".write(", 1), ("create*", 1), ("access_mode", 1), ("GENERIC_WRITE", 2), ("custom_flags", 1), ("FILE_FLAG_DELETE_ON_CLOSE", 1)],
        ),
        // Le risposte già date.
        ("assistente/src/agente_disco/proposte.rs", &[("scrivi_atomico", 2)]),
        // Questo stesso programma, col primo argomento del motore o delle azioni.
        ("assistente/src/agente_disco/processi.rs", &[("Command", 3)]),
        // Quando si sono fatti gli ultimi giri: solo numeri.
        ("assistente/src/agente_disco/quando.rs", &[("scrivi_atomico", 2)]),
        // Una riga in fondo, e la pulizia dei dodici mesi; la ricevuta delle azioni, tolta quando il registro ha tutto.
        ("assistente/src/agente_disco/registro.rs", &[("scrivi_atomico", 2), (".append(", 1), ("create*", 1), ("remove_*", 1)]),
    ];

    /// Ciò che un file della parte di isola usa in modo diverso da [`IN_ISOLA`]: regola, volte trovate, volte ammesse.
    fn fuori_regola(nome: &str, testo: &str) -> Vec<(&'static str, usize, usize)> {
        let p = senza_prove(&pezzi(testo));
        let ammesse = IN_ISOLA.iter().find(|(file, _)| *file == nome).map_or(&[][..], |(_, a)| a);
        let regole = MAI.iter().chain(SOLO_INDICE).chain(DI_ALTRI).map(|r| (*r, volte(&p, r)));
        regole
            .chain([(STELLA, stella(&p).into())])
            .map(|(r, trovate)| (r, trovate, ammesse.iter().find(|(a, _)| *a == r).map_or(0, |(_, n)| *n)))
            .filter(|(_, trovate, ammesse)| trovate != ammesse)
            .collect()
    }

    /// I2, R4: isola decide e ordina, ma i file della persona li tocca solo `disco-azioni`. Vale anche per i file che
    /// nasceranno in quella cartella, e per il ponte dell'agente disco.
    #[test]
    fn fuori_da_disco_azioni_nessuna_eliminazione() {
        let mut tutti = sorgenti("assistente/src/agente_disco");
        tutti.extend(sorgenti("assistente/src/ponte").into_iter().filter(|(nome, _)| nome.starts_with("assistente/src/ponte/con_disco")));
        for (atteso, _) in IN_ISOLA {
            assert!(tutti.iter().any(|(nome, _)| nome == atteso), "{atteso} non c'è: si controllerebbe altro");
        }
        for (nome, testo) in &tutti {
            assert_eq!(fuori_regola(nome, testo), [], "{nome}");
        }
        // Il controllo vede davvero, anche in un file nuovo e anche dove qualcosa è ammesso.
        for vietata in ["std::fs::remove_file(p)", "fs::rename(a, b)", "fs::copy(a, b)", "scrivi_atomico(p, b)", "disco_azioni::esegui(a, b)", "Command::new(a)", "std::process::Command::new(a)", "SHEmptyRecycleBinW(a, b, c)", "f.DeleteAsync()", "f.DeleteAsyncOverloadDefaultOptions()", "f.MoveAsync(c)", "f.MoveAndReplaceAsync(c)"] {
            assert_eq!(fuori_regola("assistente/src/agente_disco/nuovo.rs", &format!("fn f() {{ {vietata} }}")).len(), 1, "{vietata}");
            for (nome, testo) in &tutti {
                assert_eq!(fuori_regola(nome, &format!("fn f() {{ {vietata} }}\n{testo}")).len(), 1, "{nome}: {vietata}");
            }
        }
    }

    #[test]
    fn il_controllo_vede_ogni_scrittura() {
        for (riga, regola) in [
            ("std::fs::write(p, b)", "::write"),
            ("use std::fs::{self, write};", ",write"),
            ("use std::fs::{write, File};", "{write"),
            ("use std::fs::{write, File}; write(p, b)", "{write"),
            ("use std::fs::*; write(p, b)", "use *"),
            ("use std::{io, fs::{self, *}}; write(p, b)", "use *"),
            ("use std::fs as f; use f::*; write(p, b)", "use *"),
            ("fs::remove_file(p)", "remove_*"),
            ("fs::remove_dir_all(p)", "remove_*"),
            ("fs::rename(a, b)", "rename"),
            ("fs :: rename (a, b)", "rename"),
            ("use std::fs::rename as sposta;", "rename"),
            ("File::create(p)", "create*"),
            ("File::create_new(p)", "create*"),
            ("fs::create_dir_all(p)", "create*"),
            ("come.create(true)", "create*"),
            ("come.create_new(true)", "create*"),
            ("fs::copy(a, b)", "copy"),
            ("fs::hard_link(a, b)", "hard_link"),
            ("std::os::unix::fs::symlink(a, b)", "symlink"),
            ("symlink_dir(a, b)", "symlink_dir"),
            ("f.set_len(0)", "set_len"),
            ("fs::set_permissions(p, x)", "set_permissions"),
            ("f.set_times(x)", "set_times"),
            ("f.set_modified(x)", "set_modified"),
            ("File::options().write(true).open(p)", ".write("),
            ("File::options().write(si).open(p)", ".write("),
            ("File::options()\n    .append(true)", ".append("),
            ("OpenOptions::append(&mut o, true).open(p)", "::append"),
            ("<std::fs::OpenOptions>::append(&mut o, true)", "::append"),
            ("OpenOptions::write(&mut o, true).open(p)", "::write"),
            ("come.custom_flags(0x0400_0000)", "custom_flags"),
            ("come.custom_flags(FILE_FLAG_OPEN_NO_RECALL | 0x0400_0000)", "custom_flags"),
            ("come.custom_flags(altri)", "custom_flags"),
            ("OpenOptionsExt::custom_flags(&mut come, FILE_FLAG_OPEN_NO_RECALL)", "custom_flags"),
            ("OpenOptions::new().truncate(true)", ".truncate(true"),
            ("come.access_mode(x)", "access_mode"),
            ("unsafe { CreateFileW(a) }", "CreateFile*"),
            ("DeleteFileW(a)", "DeleteFile*"),
            ("MoveFileExW(a)", "MoveFile*"),
            ("ReplaceFileW(a)", "ReplaceFile*"),
            ("SHFileOperationW(a)", "SHFileOperation*"),
            ("SetFileInformationByHandle(a)", "SetFile*"),
            ("SetFileTime(a)", "SetFile*"),
        ] {
            for sorgente in [
                format!("fn f() {{ {riga} }}"),
                // Dopo ciò che si salta: una prova, un testo che confonde, un commento.
                format!("#[cfg(test)]\nmod prove {{ fn f<'a>() {{ \"}}\"; '}}'; '\\''; r#\"}}\"#; /* }} */ }} }}\nfn f() {{ {riga} }}"),
                format!("struct S {{ #[cfg(test)] a: u8, b: u8 }} #[cfg(test)] use x::y; fn f() {{ {riga} }}"),
                format!("impl A {{ #[cfg(test)] fn g(a: u8, b: u8) -> [u8; 2] {{ x }} fn f() {{ {riga} }} }}"),
                // Non sono prove, o non solo.
                format!("#[cfg(any(windows, test))] fn f() {{ {riga} }}"),
                format!("#[cfg(not(test))] fn f() {{ {riga} }}"),
                format!("#[cfg(all(windows, not(test)))] fn f() {{ {riga} }}"),
                format!("#[cfg(feature = \"test\")] fn f() {{ {riga} }}"),
                format!("mod prove {{ fn f() {{ {riga} }} }}"),
            ] {
                assert_eq!(vietati(&sorgente, false), [regola], "{sorgente}");
                assert!(vietati(&sorgente, true).is_empty(), "nell'indice si può: {sorgente}");
            }
            for sorgente in [
                format!("#[cfg(test)] mod prove {{ fn f() {{ {riga} }} }}"),
                format!("#[cfg(all(test, windows))] #[allow(x)] mod prove {{ fn f() {{ {riga} }} }}"),
                format!("#[cfg(all(unix, any(test, all(test, windows))))] fn f() {{ {riga} }}"),
                format!("#[test] fn f() {{ {riga} }}"),
                format!("// {riga}\n/* /* a */ {riga} */ fn f() {{}}").replace("\n    ", ""),
                format!("const A: &str = r#\"{riga}\"#;"),
            ] {
                assert!(vietati(&sorgente, false).is_empty(), "{sorgente}");
            }
        }
    }

    #[test]
    fn il_controllo_vede_rete_e_programmi() {
        for (riga, regola) in [
            ("TcpStream::connect(a)", "TcpStream"),
            ("ureq::get(a)", "ureq"),
            ("use std::net::ToSocketAddrs;", "std::net"),
            ("std::process::Command::new(a)", "Command"),
            ("CreateProcessW(a)", "CreateProcess*"),
            ("CreateProcessAsUserW(a)", "CreateProcess*"),
            ("ShellExecuteExW(a)", "ShellExecute*"),
            ("WinExec(a, 0)", "WinExec"),
            // Codice o funzioni che da qui non si vedono.
            ("include!(\"../altro.rs\");", "include!"),
            ("#[path = \"../altro.rs\"] mod altro;", "path = \""),
            ("#[cfg_attr(windows, path = \"../altro.rs\")] mod altro;", "path = \""),
            ("GetProcAddress(a, b)", "GetProcAddress"),
            // Con un tubo si può comandare un altro programma.
            ("CreateNamedPipeW(a)", "CreateNamedPipe*"),
            ("use x::CreateNamedPipeA as tubo;", "CreateNamedPipe*"),
            ("CallNamedPipeW(a)", "CallNamedPipe*"),
            ("WaitNamedPipeW(a, 0)", "WaitNamedPipe*"),
            ("ConnectNamedPipe(a, b)", "ConnectNamedPipe"),
            ("TransactNamedPipe(a)", "TransactNamedPipe"),
            ("CreatePipe(a, b)", "CreatePipe"),
            ("io::pipe()", "io::pipe"),
            ("NtSetInformationFile(a)", "NtSetInformationFile"),
            ("NtCreateFile(a)", "NtCreateFile"),
            ("CfHydratePlaceholder(a)", "CfHydrate*"),
            ("CfDehydratePlaceholder(a)", "CfDehydrate*"),
            ("CfSetPinState(a)", "CfSet*"),
            ("MsiInstallProductW(a, b)", "Msi*"),
            ("MsiOpenDatabaseW(a, b, c)", "Msi*"),
            ("use x::MsiOpenDatabaseA as apri;", "Msi*"),
            ("f(a, MSIDBOPEN_READONLY)", "MSIDBOPEN_*"),
        ] {
            for indice in [false, true] {
                assert_eq!(vietati(&format!("fn f() {{ {riga} }}"), indice), [regola]);
            }
        }
    }

    /// Ciò che si usa già e non scrive.
    #[test]
    fn il_controllo_non_vieta_le_letture() {
        let sorgente = "fs::symlink_metadata(p); m.is_symlink(); m.is_symlink_file(); v.truncate(3); come.access_mode(0).read(true); \
            come.custom_flags(FILE_FLAG_OPEN_NO_RECALL); come.custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(p); \
            u.write_all(b); writeln!(u); #[derive(Clone, Copy)] struct A; process::exit(0); Comando::Avvia; io::Write; CfGetSyncRootInfoByHandle(a); use std::fs::{self, File}; f(a, *b);";
        assert_eq!(vietati(sorgente, false), Vec::<&str>::new());
    }

    /// Una dipendenza può scrivere o usare la rete senza che il sorgente lo dica. L'elenco è chiuso, versioni e
    /// funzioni accese comprese: se questa prova fallisce, prima di aggiornarlo si guarda cosa può fare la nuova.
    #[test]
    fn dipendenze_note() {
        for (nome, attese) in [
            (
                "disco",
                r#"
                [dependencies]
                disco-protocollo = { path = "../disco-protocollo" }
                ring = "0.17"
                serde = { version = "1", features = ["derive"] }
                serde_json = "1"
                [target.'cfg(windows)'.dependencies]
                windows-sys = { version = "0.52", features = [
                "Win32_Foundation",
                "Win32_Storage_CloudFilters",
                "Win32_Storage_FileSystem",
                "Win32_System_Threading",
                ] }
                [dev-dependencies]
                tempfile = "3"
                [target.'cfg(windows)'.dev-dependencies]
                windows-sys = { version = "0.52", features = ["Win32_System_ProcessStatus"] }
                "#,
            ),
            (
                "disco-protocollo",
                r#"
                [dependencies]
                serde = { version = "1", features = ["derive"] }
                serde_json = "1"
                "#,
            ),
        ] {
            let testo = fs::read_to_string(crates().join(nome).join("Cargo.toml")).unwrap();
            let righe = |t: &str| -> Vec<String> { t.lines().map(str::trim).filter(|r| !r.is_empty() && !r.starts_with('#')).map(str::to_owned).collect() };
            let attese = format!("[package]\nname = \"{nome}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{attese}");
            assert_eq!(righe(&testo), righe(&attese), "{nome}");
        }
    }

    /// Il motore e le azioni senza cartelle di sistema da evitare non devono poter partire da isola né da altri.
    #[test]
    fn modo_di_prova_solo_nell_esempio() {
        let mut chi: Vec<String> = fs::read_dir(crates())
            .unwrap()
            .flat_map(|c| sorgenti(c.unwrap().file_name().to_str().unwrap()))
            .filter(|(_, testo)| pezzi(testo).iter().any(|p| p == "esegui_in_prova"))
            .map(|(nome, _)| nome)
            .collect();
        chi.sort();
        assert_eq!(chi, ["disco-azioni/examples/azioni.rs", "disco-azioni/src/ciclo.rs", "disco/examples/motore.rs", "disco/src/motore.rs"]);
    }
}
