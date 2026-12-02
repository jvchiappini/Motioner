//! Springs and deterministic noise/fbm in MDF (prompt 20 P1 lane A).

use motioner_core::{Ease, Vec2};
use motioner_dsl::{run, Limits};

#[test]
fn spring_parses_and_reaches_the_target() {
    let source = r#"comp(name="Spring", width=100, height=100, fps=60, duration=1)
r = rect(10, 10)
r.key("opacity", 0.0, 0.0)
r.key("opacity", 1.0, 1.0, ease=spring(100, 10))
"#;
    let document = run(source, &Limits::default()).expect("the program compiles");
    let node = document.nodes().next().expect("one node");
    let keys = node.transform().opacity.keys();
    assert_eq!(keys.len(), 2);
    let Ease::Spring(spring) = keys[1].ease else {
        panic!("the second key must carry a spring, got {:?}", keys[1].ease);
    };
    assert_eq!(spring.values(), (100.0, 10.0, 1.0, 0.0));
    assert_eq!(spring.to_mdf(), "spring(100, 10, 1, 0)");
}

#[test]
fn noise_and_fbm_are_deterministic_builtins() {
    let source = r#"comp(name="Noise", width=100, height=100, fps=60, duration=1)
r = rect(10, 10)
r.pos = (noise(1.5, 2.5, 7) * 100, fbm(0.3, -0.7, 3, 5, 2, 0.5) * 100)
"#;
    let document = run(source, &Limits::default()).expect("the program compiles");
    let node = document.nodes().next().expect("one node");
    let Vec2 { x, y } = node.transform().position.value();
    assert_eq!(
        x.to_bits(),
        (motioner_core::noise2(1.5, 2.5, 7) * 100.0).to_bits()
    );
    assert_eq!(
        y.to_bits(),
        (motioner_core::fbm2(0.3, -0.7, 3, 5, 2.0, 0.5) * 100.0).to_bits()
    );
}

#[test]
fn an_invalid_spring_is_a_value_error() {
    let error = run(
        "comp(name=\"S\", duration=1)\nr = rect(1, 1)\nr.key(\"opacity\", 0, 0)\nr.key(\"opacity\", 1, 1, ease=spring(0, 10))",
        &Limits::default(),
    )
    .expect_err("stiffness must be positive");
    assert!(error.to_string().contains("stiffness"), "{error}");
}
