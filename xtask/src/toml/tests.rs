use super::{Document, Value, read};

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn clean(source: &str) -> Document {
    let document = read(source);
    assert!(document.problems.is_empty(), "{:?}", document.problems);
    document
}

#[test]
fn tables_and_values_keep_their_path_and_line() {
    let document = clean("top = 1\n\n[package]\nname = \"bh-model\" # why\nlayer = 2\n");
    assert_eq!(document.get(&["top"]), Some(&Value::Number(1)));
    assert_eq!(document.get(&["package", "name"]), Some(&text("bh-model")));
    let line = document
        .leaves
        .iter()
        .find(|leaf| leaf.value == Value::Number(2))
        .map(|leaf| leaf.line);
    assert_eq!(line, Some(5));
}

#[test]
fn quoted_and_dotted_headers_are_split() {
    let document = clean("[target.'cfg(target_os = \"linux\")'.dependencies]\nfoo = '1'\n");
    let path = [
        "target",
        "cfg(target_os = \"linux\")",
        "dependencies",
        "foo",
    ];
    assert_eq!(document.get(&path), Some(&text("1")));
}

#[test]
fn a_header_without_lines_is_still_there() {
    let document = clean("[dependencies.foo]\n");
    let table = Value::Table(Vec::new());
    assert_eq!(document.get(&["dependencies", "foo"]), Some(&table));
}

#[test]
fn lists_go_over_lines_with_comments() {
    let document =
        clean("shared = [\n  \"serde\", # derive\n  # none\n  \"tokio\",\n]\nnext = 1\n");
    let list = Value::List(vec![text("serde"), text("tokio")]);
    assert_eq!(document.get(&["shared"]), Some(&list));
    assert_eq!(document.get(&["next"]), Some(&Value::Number(1)));
}

#[test]
fn inline_tables_look_like_tables() {
    let document = clean("foo = { version = \"1\", package = \"bar\", features = [\"a\"] }\n");
    assert_eq!(document.get(&["foo", "package"]), Some(&text("bar")));
}

#[test]
fn a_hash_and_escapes_inside_a_text_are_text() {
    let document = clean("a = \"x # \\\"y\\\" \\u0041\"\n");
    assert_eq!(document.get(&["a"]), Some(&text("x # \"y\" A")));
}

#[test]
fn windows_line_ends_and_a_first_mark_are_read() {
    let document = clean("\u{FEFF}[package]\r\nname = \"x\"\r\nok = true\r\n");
    assert_eq!(document.get(&["package", "name"]), Some(&text("x")));
    assert_eq!(document.get(&["package", "ok"]), Some(&Value::Other));
}

#[test]
fn what_cannot_be_read_is_a_problem_with_its_line() {
    for bad in [
        "name",
        "name =",
        "name = word",
        "name = \"open",
        "name = \"\"\"many\"\"\"",
        "name = 1 2",
        "name = { a = 1",
        "[open",
        "= 1",
    ] {
        let document = read(&format!("first = 1\n{bad}\n"));
        let lines: Vec<usize> = document.problems.iter().map(|p| p.line).collect();
        assert_eq!(lines, vec![2], "{bad}");
        assert_eq!(document.get(&["first"]), Some(&Value::Number(1)));
    }
}

#[test]
fn reading_goes_on_after_a_problem() {
    // An open text, an open text that ends in a backslash, and an open header.
    for bad in ["a = \"open", "a = \"open\\", "[open"] {
        let document = read(&format!("{bad}\nb = 2\n"));
        assert_eq!(document.problems.len(), 1, "{bad}");
        assert_eq!(document.get(&["b"]), Some(&Value::Number(2)), "{bad}");
    }
}

#[test]
fn lines_below_a_broken_header_do_not_count_for_the_table_above() {
    let document = read("[dependencies]\n[bro ken]\nfoo = \"1\"\n");
    assert_eq!(document.problems.len(), 1);
    assert_eq!(document.get(&["dependencies", "foo"]), None);
}

#[test]
fn deep_nesting_ends_in_a_problem() {
    let document = read(&format!("a = {}\n", "[".repeat(5000)));
    assert_eq!(document.problems.len(), 1);
}
