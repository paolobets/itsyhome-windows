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
}
