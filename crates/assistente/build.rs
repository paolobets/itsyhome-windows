fn main() {
    // Nelle build di sviluppo (anche `cargo test`) il codice generato porta le informazioni che
    // servono ai test sull'accessibilità (ElementHandle del backend di prova); in release no.
    let sviluppo = std::env::var("PROFILE").is_ok_and(|p| p == "debug");
    let config = slint_build::CompilerConfiguration::new().with_debug_info(sviluppo);
    slint_build::compile_with_config("ui/interfaccia.slint", config).expect("compilazione dell'interfaccia Slint");

    // La data della costruzione (gg/mm/aaaa), per «Informazioni». Ricalcolata quando cambiano i
    // sorgenti; `SOURCE_DATE_EPOCH` (se c'è) la rende riproducibile.
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let secondi = std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|s| s.parse::<i64>().ok()).unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
    });
    let (a, m, g) = data_civile(secondi.div_euclid(86_400));
    println!("cargo:rustc-env=ISOLA_DATA_COSTRUZIONE={g:02}/{m:02}/{a:04}");
}

/// Giorni dal 1970-01-01 a (anno, mese, giorno) del calendario civile (algoritmo di Howard Hinnant).
fn data_civile(giorni: i64) -> (i64, i64, i64) {
    let z = giorni + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let g = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let a = yoe + era * 400 + i64::from(m <= 2);
    (a, m, g)
}
