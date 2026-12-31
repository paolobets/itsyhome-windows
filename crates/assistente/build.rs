fn main() {
    // Nelle build di sviluppo (anche `cargo test`) il codice generato porta le informazioni che
    // servono ai test sull'accessibilità (ElementHandle del backend di prova); in release no.
    let sviluppo = std::env::var("PROFILE").is_ok_and(|p| p == "debug");
    let config = slint_build::CompilerConfiguration::new().with_debug_info(sviluppo);
    slint_build::compile_with_config("ui/interfaccia.slint", config).expect("compilazione dell'interfaccia Slint");

    // La data della costruzione (gg/mm/aaaa, ora locale), per «Informazioni». Lo script riparte
    // solo quando cambiano l'interfaccia (lo dice già `slint_build`), lo script stesso o
    // `SOURCE_DATE_EPOCH`: una modifica al codice Rust non rifà la compilazione di Slint; la data
    // è quindi quella dell'ultima costruzione dell'interfaccia (una costruzione da zero, quella di
    // un rilascio, la rifà sempre).
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let data = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
        .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map_or_else(|| chrono::Local::now().format("%d/%m/%Y").to_string(), |d| d.with_timezone(&chrono::Local).format("%d/%m/%Y").to_string());
    println!("cargo:rustc-env=ISOLA_DATA_COSTRUZIONE={data}");

    // `cldapi.dll` serve solo all'agente disco: così si carica alla prima domanda sul cloud, del motore o di isola quando
    // controlla la cartella dei dati, e chi non usa Disco non la porta con sé. `/DELAYLOAD`
    // (https://learn.microsoft.com/en-us/cpp/build/reference/delayload-delay-load-import, letta il 30/12/2026): la libreria
    // si carica «only on the first call by the program to a function in that DLL», e «you must use Delayimp.lib». Se manca,
    // la prima domanda fa cadere chi la fa: serve Windows 10 1709.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        for opzione in ["/DELAYLOAD:cldapi.dll", "delayimp.lib"] {
            println!("cargo:rustc-link-arg-bin=assistente={opzione}");
        }
    }
}
