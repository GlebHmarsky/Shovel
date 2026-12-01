//! Embeds the update public keys installed copies trust, in this order:
//! `update-public.pem` (required), `update-public-next.pem` (optional, both
//! sign feeds) and any `update-public-retired-*.pem` (only re-check saved
//! records). See docs/releases.md, "Key rotation"; `updates::keys` parses them.
use std::{env, fs, path::PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"));
    let distribution = manifest.join("../../distribution");
    // A directory is rescanned, so adding or removing a key file rebuilds.
    println!("cargo:rerun-if-changed={}", distribution.display());
    let mut retired = Vec::new();
    let mut next = false;
    for entry in fs::read_dir(&distribution).expect("read distribution/") {
        let name = entry.expect("read distribution/").file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("update-public") || name == "update-public.pem" {
            continue;
        }
        if name == "update-public-next.pem" {
            next = true;
        } else if name.starts_with("update-public-retired-") && name.ends_with(".pem") {
            retired.push(name.into_owned());
        } else {
            // A misnamed rotation key would otherwise silently not ship.
            panic!("distribution/{name} is not a recognised update key file name");
        }
    }
    retired.sort();
    let mut keys = vec![("update-public.pem".to_owned(), "Feeds")];
    if next {
        keys.push(("update-public-next.pem".to_owned(), "Feeds"));
    }
    keys.extend(retired.into_iter().map(|name| (name, "RecordsOnly")));
    let mut entries = String::from("&[\n");
    for (name, role) in keys {
        let path = distribution.join(&name);
        assert!(path.is_file(), "distribution/{name} is required");
        entries += &format!(
            "    ({name:?}, KeyRole::{role}, include_str!({:?})),\n",
            path.display().to_string()
        );
    }
    entries += "]\n";
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(output.join("update_keys.rs"), entries).expect("write the embedded key list");
}
