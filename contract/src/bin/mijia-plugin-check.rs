use mijia_plugin_contract::package::{Package, MAX_ZIP};
use std::{
    env,
    ffi::OsString,
    fs::File,
    io::{self, Read},
    path::PathBuf,
    process::ExitCode,
};

fn check() -> Result<(), String> {
    let usage = "Usage: mijia-plugin-check <host-version | --no-host-check> <mijia-plugin.zip | manifest.json>";
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let [version, file] = args.as_slice() else {
        return Err(usage.into());
    };
    let version_arg = version.to_str().ok_or(usage)?;
    let version = if version_arg == "--no-host-check" {
        None
    } else {
        Some(
            semver::Version::parse(version_arg)
                .map_err(|error| format!("Invalid host version: {error}"))?,
        )
    };
    let path = PathBuf::from(file);
    let read = |error: io::Error| format!("{}: {error}", path.display());
    let file = File::open(&path).map_err(read)?;
    if !file.metadata().map_err(read)?.is_file() {
        return Err("Choose a regular manifest or ZIP file.".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_ZIP as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(read)?;
    let manifest = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        Package::read_manifest(&bytes, version.as_ref())
    } else {
        Package::parse(&bytes, version.as_ref()).map(|package| package.manifest)
    }
    .map_err(|error| error.message)?;
    println!(
        "{} v{} · API v{}",
        manifest.id, manifest.version, manifest.plugin_api
    );
    if let Some(version) = version {
        println!("Desktop {version} matches {}", manifest.host);
    } else {
        println!(
            "Valid host range: {}. No target Desktop version was selected.",
            manifest.host
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    match check() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
