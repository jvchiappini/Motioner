//! Regression tests for the T-DSL-0005 findings (2026-12-02).

use motioner_core::NodeContent;
use motioner_dsl::{run, Limits};

fn rect_sizes(source: &str) -> Vec<(f64, f64)> {
    run(source, &Limits::default())
        .expect("the program compiles")
        .nodes()
        .map(|node| match node.content() {
            NodeContent::Rect { width, height, .. } => (width.value(), height.value()),
            other => panic!("expected a rect, got {other:?}"),
        })
        .collect()
}

#[test]
fn leading_and_trailing_dot_numbers_parse() {
    let source = "comp(name=\"N\", width=10, height=10, duration=1)\nr = rect(.5, 1.)\n";
    assert_eq!(rect_sizes(source), vec![(0.5, 1.0)]);
}

#[test]
fn a_tab_on_a_blank_or_comment_line_is_allowed() {
    let source =
        "comp(name=\"T\", width=10, height=10, duration=1)\n\t\n\t# a comment\nr = rect(1, 1)\n";
    assert_eq!(rect_sizes(source), vec![(1.0, 1.0)]);
}

#[test]
fn a_tab_before_code_is_still_rejected() {
    let source =
        "comp(name=\"T\", width=10, height=10, duration=1)\nr = rect(1, 1)\n\tr2 = rect(1, 1)\n";
    let error = run(source, &Limits::default()).expect_err("a tab before code is rejected");
    assert!(error.to_string().contains("tabs"), "{error}");
}

#[test]
fn modulo_with_an_infinite_divisor_matches_python() {
    // `1e308 * 10` overflows to +inf.
    let source =
        "comp(name=\"M\", width=10, height=10, duration=1)\nx = 5 % (1e308 * 10)\nr = rect(x, 1)\n";
    assert_eq!(rect_sizes(source), vec![(5.0, 1.0)]);
}

#[test]
fn a_plus_in_a_hex_colour_is_rejected() {
    assert!(motioner_core::Color::parse_hex("#+1+1+1").is_err());
}

#[test]
fn the_document_and_dsl_share_the_node_cap() {
    assert_eq!(motioner_core::MAX_NODES, 1_000_000);
}
