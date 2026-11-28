//! End to end: toy log → example converter → AIR JSONL → the real store
//! import. Totals must equal the hand-computed values.

#[path = "../examples/toy_adapter.rs"]
#[allow(dead_code)]
mod toy;

use token_autopsy_air::Provider;
use token_autopsy_sdk::{AirWriter, check, convert};
use token_autopsy_store::{Filter, Store};

const TOY: &str = "# timestamp,session,model,input,cached_input,output
2026-11-05T10:00:00Z,toy-1,toy-model,1200,1000,80
2026-11-05T10:01:00Z,toy-1,toy-model,300,,20
2026-11-05T10:05:00Z,toy-2,toy-model,50,0,
not,a,valid,line
";

#[test]
fn toy_log_imports_with_hand_computed_totals() {
    let mut w = AirWriter::new(Vec::new());
    let (lines, records, failed) = convert(&mut toy::ToyConverter::default(), TOY, &mut w).unwrap();
    assert_eq!(
        (lines, failed),
        (5, 1),
        "the comment line is read and skipped; one bad line"
    );
    assert_eq!(records, 2 + 3, "two session starts, three requests");
    let text = String::from_utf8(w.into_inner()).unwrap();

    let r = check(&text);
    assert_eq!((r.events, r.usage, r.diagnostics.corrupt_lines), (2, 3, 0));

    let dir = std::env::temp_dir().join(format!("token-autopsy-sdk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("toy.air.jsonl");
    std::fs::write(&file, &text).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    store.ingest_file(Provider::Other, &file).unwrap();
    let t = store
        .usage_totals(&Filter {
            provider: Some(Provider::Other),
            ..Default::default()
        })
        .unwrap();
    // Request 1: uncached 200, cache read 1000, write 0, output 80 → 1280.
    // Request 2: cached not reported → uncached and input total unknown.
    // Request 3: uncached 50, read 0, write 0, output not reported → total unknown.
    assert_eq!(t.requests, 3);
    assert_eq!(
        (t.input_uncached.known, t.input_uncached.unknown_count),
        (250, 1)
    );
    assert_eq!(
        (t.input_cache_read.known, t.input_cache_read.unknown_count),
        (1000, 1)
    );
    assert_eq!(
        (t.output_total.known, t.output_total.unknown_count),
        (100, 1)
    );
    assert_eq!((t.total.known, t.total.unknown_count), (1280, 2));
    assert_eq!(store.sessions(&Filter::default()).unwrap().len(), 2);
    // Importing the same file again adds nothing.
    store.ingest_file(Provider::Other, &file).unwrap();
    assert_eq!(store.usage_totals(&Filter::default()).unwrap().requests, 3);
    std::fs::remove_dir_all(dir).unwrap();
}
