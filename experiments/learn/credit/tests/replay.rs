use learn_credit::{compare, decompose, Contrast, Plan, Receipt};
use serde_json::{from_value, json, Value};

#[test]
fn archived_receipts_recompute_without_source_files() {
    fn unpack(v: &Value) -> (Plan, Vec<Receipt>) {
        (
            from_value(v["plan"].clone()).unwrap(),
            from_value(v["receipts"].clone()).unwrap(),
        )
    }
    let v: Value = serde_json::from_slice(include_bytes!("../results/credit.json")).unwrap();
    let invent = &v["invent004"];
    for (item, contrast) in [
        (&v["continuation"], Contrast::Continuation),
        (&v["acquisition"], Contrast::Acquisition),
        (&v["computational"], Contrast::Computational),
        (&invent["acquisition"], Contrast::Acquisition),
        (&invent["feasibility"], Contrast::Computational),
        (&invent["conditional_accuracy"], Contrast::Computational),
        (&invent["work"], Contrast::Computational),
    ] {
        let (p, r) = unpack(item);
        assert_eq!(
            json!(compare(&p, contrast, &r[0], &r[1]).unwrap()),
            item["measured"]
        );
    }
    let ex = &v["execution"];
    let (p, r) = unpack(ex);
    assert_eq!(
        json!(decompose(&p, &r[0], &r[1], &r[2]).unwrap()),
        ex["credit"]
    );
    for (key, index, contrast) in [
        ("shuffled", 3, Contrast::ShuffledControl),
        ("rival", 4, Contrast::RivalControl),
    ] {
        assert_eq!(
            json!(compare(&p, contrast, &r[index], &r[0]).unwrap()),
            ex[key]
        );
    }
}
