//! `docs/users/web-ui.md` lists every dashboard widget kind with the sizes it can take.
//! Its widget table is checked against [`WidgetKind::ALL`] and [`allowed_spans`].

use nidoo_core::dashboard::{Span, WidgetKind, allowed_spans};

/// The *Kind* cell of each widget table row, backticks removed, and the backticked sizes of
/// its *Sizes* cell (notes like "(wide)" beside them are skipped).
fn doc_rows() -> Vec<(String, Vec<String>)> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/users/web-ui.md");
    let text = std::fs::read_to_string(path).expect("read web-ui.md");
    let mut lines = text
        .lines()
        .skip_while(|l| !l.starts_with("| Widget | Kind |"));
    assert!(
        lines.next().is_some(),
        "web-ui.md has no `| Widget | Kind |` table"
    );
    let mut rows = Vec::new();
    for line in lines.take_while(|l| l.starts_with('|')) {
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        if cells[0].starts_with("---") {
            continue;
        }
        assert_eq!(cells.len(), 3, "a row needs three cells: {line}");
        let kind = cells[1].replace('`', "");
        let sizes = cells[2]
            .split('`')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect();
        rows.push((kind, sizes));
    }
    rows
}

/// The kind as the dashboard JSON spells it.
fn wire_name(kind: WidgetKind) -> String {
    serde_json::to_value(kind)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn docs_list_every_widget_kind_once() {
    let documented: Vec<String> = doc_rows().into_iter().map(|(kind, _)| kind).collect();
    let expected: Vec<String> = WidgetKind::ALL.iter().copied().map(wire_name).collect();
    assert_eq!(
        documented, expected,
        "the table lists the kinds in code order"
    );
}

#[test]
fn docs_give_each_kind_its_allowed_spans() {
    for (kind, sizes) in doc_rows() {
        let code = WidgetKind::ALL
            .iter()
            .copied()
            .find(|k| wire_name(*k) == kind)
            .unwrap_or_else(|| panic!("`{kind}` is not a widget kind"));
        let expected: Vec<&str> = allowed_spans(code).iter().map(Span::as_str).collect();
        assert_eq!(sizes, expected, "sizes of `{kind}`");
    }
}

#[test]
fn docs_use_every_span() {
    let documented: Vec<String> = doc_rows()
        .into_iter()
        .flat_map(|(_, sizes)| sizes)
        .collect();
    for span in Span::ALL {
        assert!(
            documented.iter().any(|s| s == span.as_str()),
            "no widget documents the {} span",
            span.as_str()
        );
    }
}
