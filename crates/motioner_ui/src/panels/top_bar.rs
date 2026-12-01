//! The File and View dropdowns. The top bar itself is the `GUIMaker` shell's
//! (T-GUI-0002 step 2, `crate::shell`); its menus move onto `GUIMaker` menus
//! in step 3.

use crate::layout::{MenuAction, Rect};
use crate::paint::{Painter, PanelKind, PanelRevision};
use crate::panels::View;
use crate::text::Align;
use crate::theme::type_scale;

/// The dropdown rectangle of a menu strip.
fn menu_rect(p: &Painter<'_>, first: Rect, last: Rect) -> Rect {
    Rect::new(
        first.x,
        first.y - p.m.px(4.0),
        first.w,
        last.bottom() - first.y + p.m.px(8.0),
    )
}

/// Draws the File dropdown above the editor.
pub fn draw_menu(p: &mut Painter<'_>, v: &View<'_>) {
    let items = v.layout.menu_items();
    let panel = menu_rect(p, items[0].1, items[items.len() - 1].1);
    let revision = PanelRevision::new()
        .u64(v.menu_hover.map_or(u64::MAX, |action| action as u64))
        .usize(v.override_rows.len())
        .finish();
    let key = p.panel_key(PanelKind::FileMenu, revision, panel);
    p.panel(key, |p| draw_menu_body(p, v));
}

fn draw_menu_body(p: &mut Painter<'_>, v: &View<'_>) {
    let t = *p.theme;
    let items = v.layout.menu_items();
    let first = items[0].1;
    let last = items[items.len() - 1].1;
    let panel = menu_rect(p, first, last);
    p.shadow(
        panel,
        p.m.px(6.0),
        p.m.px(16.0),
        p.m.px(4.0),
        [0.0, 0.0, 0.0, 0.6],
    );
    p.fill_rounded(panel, t.panel, p.m.px(6.0));
    p.stroke_rounded(panel, t.hairline, p.m.px(6.0), p.m.px(1.0));
    let body = p.style(type_scale::BODY, t.text);
    let key_style = p.style(type_scale::CAPTION, t.text_muted);
    for (action, rect) in items {
        if v.menu_hover == Some(action) {
            p.fill_rounded(rect, t.row_hover, p.m.px(4.0));
        }
        p.text_in(
            action.label(),
            Rect::new(rect.x + p.m.px(10.0), rect.y, rect.w - p.m.px(20.0), rect.h),
            Align::Left,
            &body,
        );
        if let Some(shortcut) = action.shortcut() {
            p.text_in(
                shortcut,
                Rect::new(rect.x, rect.y, rect.w - p.m.px(10.0), rect.h),
                Align::Right,
                &key_style,
            );
        }
        if matches!(action, MenuAction::SaveAs | MenuAction::Close) {
            let line_y = rect.bottom().round();
            p.hline(
                rect.x + p.m.px(6.0),
                rect.right() - p.m.px(6.0),
                line_y,
                t.hairline,
            );
        }
    }
}

/// Draws the View dropdown above the editor.
pub fn draw_view_menu(p: &mut Painter<'_>, v: &View<'_>) {
    let items = v.layout.view_menu_items();
    let panel = menu_rect(p, items[0].1, items[items.len() - 1].1);
    let revision = PanelRevision::new()
        .u64(v.view_menu_hover.map_or(u64::MAX, |action| action as u64))
        .finish();
    let key = p.panel_key(PanelKind::ViewMenu, revision, panel);
    p.panel(key, |p| draw_view_menu_body(p, v));
}

fn draw_view_menu_body(p: &mut Painter<'_>, v: &View<'_>) {
    let t = *p.theme;
    let items = v.layout.view_menu_items();
    let first = items[0].1;
    let last = items[items.len() - 1].1;
    let panel = menu_rect(p, first, last);
    p.shadow(
        panel,
        p.m.px(6.0),
        p.m.px(16.0),
        p.m.px(4.0),
        [0.0, 0.0, 0.0, 0.6],
    );
    p.fill_rounded(panel, t.panel, p.m.px(6.0));
    p.stroke_rounded(panel, t.hairline, p.m.px(6.0), p.m.px(1.0));
    let body = p.style(type_scale::BODY, t.text);
    let key_style = p.style(type_scale::CAPTION, t.text_muted);
    for (action, rect) in items {
        if v.view_menu_hover == Some(action) {
            p.fill_rounded(rect, t.row_hover, p.m.px(4.0));
        }
        p.text_in(
            action.label(),
            Rect::new(rect.x + p.m.px(10.0), rect.y, rect.w - p.m.px(20.0), rect.h),
            Align::Left,
            &body,
        );
        p.text_in(
            action.shortcut(),
            Rect::new(rect.x, rect.y, rect.w - p.m.px(10.0), rect.h),
            Align::Right,
            &key_style,
        );
    }
}
