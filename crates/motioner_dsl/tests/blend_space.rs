//! `comp(blend_space=...)` parsing (prompt 20 P0, D-0065).

use motioner_core::BlendSpace;
use motioner_dsl::{run, Limits};

fn blend_space(source: &str) -> BlendSpace {
    run(source, &Limits::default())
        .expect("the program compiles")
        .composition()
        .blend_space()
}

#[test]
fn blend_space_defaults_to_srgb() {
    assert_eq!(
        blend_space("comp(name=\"D\", duration=1.0)"),
        BlendSpace::Srgb
    );
}

#[test]
fn blend_space_accepts_srgb_and_linear() {
    assert_eq!(
        blend_space("comp(name=\"D\", duration=1.0, blend_space=\"srgb\")"),
        BlendSpace::Srgb
    );
    assert_eq!(
        blend_space("comp(name=\"D\", duration=1.0, blend_space=\"linear\")"),
        BlendSpace::Linear
    );
}

#[test]
fn an_unknown_blend_space_is_a_value_error() {
    let error = run(
        "comp(name=\"D\", duration=1.0, blend_space=\"oklab\")",
        &Limits::default(),
    )
    .expect_err("oklab is not a Motioner blend space");
    let text = error.to_string();
    assert!(text.contains("blend_space"), "{text}");
}

#[test]
fn a_non_string_blend_space_is_a_type_error() {
    let error = run(
        "comp(name=\"D\", duration=1.0, blend_space=1)",
        &Limits::default(),
    )
    .expect_err("a number is not a blend-space name");
    let text = error.to_string();
    assert!(text.contains("blend_space"), "{text}");
}
