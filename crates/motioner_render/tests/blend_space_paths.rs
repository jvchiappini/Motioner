//! The headless renderer and the editor-preview path produce the same bytes.
//!
//! Both go through the same "render plan item -> engine draw" code and the
//! same `Pure2D` root/present pipeline, so a frame rendered by `FrameRenderer`
//! (used by `still`/`render`) must equal the pixels a `LivePainter` paints into
//! an engine target (used by the editor). Prompt 20 P0 makes this a property
//! of the blend-space implementation: the preview does not get a different
//! colour path from the export.
//!
//! The tests skip cleanly when no GPU adapter is available.

#![cfg(feature = "live")]

use ferrous_renderer::headless::{Pure2dHarness, DEFAULT_FORMAT};
use motioner_core::{
    BlendSpace, Color, Composition, Document, FrameRate, NodeContent, Paint, Vec2,
};
use motioner_eval::{Evaluator, RenderPlan};
use motioner_render::{FrameRenderer, LivePainter, ViewFit};

const WIDTH: u32 = 128;
const HEIGHT: u32 = 128;

fn document(space: BlendSpace) -> Document {
    let rate = FrameRate::new(60, 1).unwrap();
    let composition =
        Composition::new("Blend space", WIDTH, HEIGHT, rate, 10, Color::WHITE).unwrap();
    let mut document = Document::new(composition.with_blend_space(space));
    // A dark shape on the light background: exactly the case whose edge is
    // eroded by linear blending and correct in sRGB.
    document
        .add_node(NodeContent::rect(
            60.0,
            60.0,
            0.0,
            Paint {
                fill: Some(Color::BLACK),
                stroke: None,
            },
        ))
        .unwrap();
    // A translucent square makes a non-trivial composite too.
    let half = document
        .add_node(NodeContent::rect(
            30.0,
            30.0,
            6.0,
            Paint {
                fill: Some(Color::rgba(255, 0, 0, 128)),
                stroke: None,
            },
        ))
        .unwrap();
    document
        .set_property(
            half,
            motioner_core::Property::Position,
            motioner_core::PropertyValue::Vec2(Vec2::new(20.0, 20.0)),
        )
        .unwrap();
    document
}

fn plan(document: &Document) -> RenderPlan {
    let mut evaluator = Evaluator::new();
    let mut plan = RenderPlan::new();
    evaluator.evaluate(document, 0, &mut plan);
    plan
}

fn headless_pixels(document: &Document) -> Vec<u8> {
    let mut renderer = FrameRenderer::new(WIDTH, HEIGHT).expect("headless renderer");
    let mut out = Vec::new();
    renderer
        .render_frame(document, 0, &mut out)
        .expect("the frame renders");
    out
}

fn preview_pixels(document: &Document) -> Vec<u8> {
    let mut harness = Pure2dHarness::new(WIDTH, HEIGHT, DEFAULT_FORMAT).expect("harness");
    // The editor sets the clear colour from the composition background before
    // painting; the harness does not, so mirror it here.
    let background = document.composition().background();
    harness.set_clear_color(wgpu::Color {
        r: f64::from(motioner_render::srgb_to_linear(background.r)),
        g: f64::from(motioner_render::srgb_to_linear(background.g)),
        b: f64::from(motioner_render::srgb_to_linear(background.b)),
        a: f64::from(background.a) / 255.0,
    });
    let mut painter =
        LivePainter::lazy(harness.renderer_mut(), motioner_render::FontSet::bundled())
            .expect("painter");
    harness.begin_frame();
    painter
        .paint(
            harness.renderer_mut(),
            document,
            &plan(document),
            ViewFit::IDENTITY,
        )
        .expect("the preview paints");
    harness.render_frame();
    harness.read_pixels()
}

fn assert_same(document: &Document, space: BlendSpace) {
    let _guard = motioner_testkit::gpu::lock();
    let headless = headless_pixels(document);
    let preview = preview_pixels(document);
    let differing = headless
        .iter()
        .zip(&preview)
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        differing,
        0,
        "{space:?}: {differing} of {} bytes differ between headless and preview",
        headless.len()
    );
}

#[test]
fn the_srgb_preview_and_export_produce_the_same_bytes() {
    assert_same(&document(BlendSpace::Srgb), BlendSpace::Srgb);
}

#[test]
fn the_linear_preview_and_export_produce_the_same_bytes() {
    assert_same(&document(BlendSpace::Linear), BlendSpace::Linear);
}
