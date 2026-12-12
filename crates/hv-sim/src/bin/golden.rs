//! `hv-sim-golden [artifact] [out]` — regenerate the golden-state file
//! (`just golden`). Review the diff: it is every engine output that changed.

use std::path::PathBuf;
use std::sync::Arc;

use hv_universe::Universe;

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut args = std::env::args().skip(1);
    let db = args
        .next()
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HVSIM_UNIVERSE_DB").map(PathBuf::from))
        .unwrap_or_else(|| root.join("build/universe.db"));
    let out = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("crates/hv-sim/tests/golden/parity.json"));
    let u = match Universe::load(&db) {
        Ok(u) => Arc::new(u),
        Err(e) => {
            eprintln!("hv-sim-golden: {}: {e}", db.display());
            std::process::exit(1);
        }
    };
    let doc = hv_sim::golden::build(&u);
    let mut text = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut text, fmt);
    serde::Serialize::serialize(&doc, &mut ser).expect("serialise the golden document");
    text.push(b'\n');
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).expect("create the golden directory");
    }
    std::fs::write(&out, text).expect("write the golden file");
    println!(
        "wrote {} ({} routes, {} ephemeris rows)",
        out.display(),
        doc["routes"].as_array().map_or(0, Vec::len),
        doc["ephemeris"].as_array().map_or(0, Vec::len)
    );
}
