//! Assets panel: the Layers/Assets tab strip, toolbar and the virtualised
//! list or grid of project assets.

use crate::assets::{AssetKindUi, AssetSummary, AssetView};
use crate::layout::{Hit, Rect};
use crate::paint::{Painter, PanelKind, PanelRevision};
use crate::panels::View;
use crate::text::Align;
use crate::theme::{size, type_scale};

/// Everything the assets panel reads, except the theme and DPI (in the key).
fn revision(v: &View<'_>) -> u64 {
    let mut rev = PanelRevision::new()
        .u64(v.assets.view() as u64)
        .u64(v.assets.selected.map_or(u64::MAX, |index| index as u64))
        .str(v.filter)
        .f32(v.layer_scroll)
        .u64(v.pressed.map_or(u64::MAX, Hit::stable_code))
        .usize(v.assets.entries.len())
        .usize(v.assets.entries.as_ptr() as usize);
    for entry in &v.assets.entries {
        rev = rev
            .str(&entry.key)
            .str(&entry.original)
            .u64(entry.kind as u64)
            .u64(entry.size_bytes)
            .f64(entry.duration.unwrap_or(-1.0))
            .usize(entry.used_by)
            .usize(entry.peaks.len())
            .usize(entry.peak_levels.len());
        for peak in &entry.peaks {
            rev = rev.f32(*peak);
        }
        for level in &entry.peak_levels {
            rev = rev.usize(level.len());
            for peak in level {
                rev = rev.f32(*peak);
            }
        }
    }
    rev.finish()
}

/// Draws the assets panel.
pub fn draw(p: &mut Painter<'_>, v: &View<'_>) {
    let key = p.panel_key(PanelKind::Assets, revision(v), v.layout.layers.body);
    p.panel_hover(key, v.hover_key(PanelKind::Assets), |p| draw_body(p, v));
}

fn draw_body(p: &mut Painter<'_>, v: &View<'_>) {
    let t = *p.theme;
    let body = v.layout.layers.body;
    p.fill(body, t.panel);
    if v.assets.entries.is_empty() {
        let style = p.style(type_scale::BODY, t.text_muted);
        p.text_in(
            "Drop files here or press Import",
            Rect::new(
                body.x + p.m.px(12.0),
                body.y + p.m.px(16.0),
                body.w,
                p.m.px(20.0),
            ),
            Align::Left,
            &style,
        );
        return;
    }
    p.push_clip(body);
    match v.assets.view() {
        AssetView::List => draw_list(p, v, body),
        AssetView::Grid => draw_grid(p, v, body),
    }
    p.pop_clip();
}

fn draw_list(p: &mut Painter<'_>, v: &View<'_>, body: Rect) {
    let t = *p.theme;
    let row_h = v.layout.row_h;
    if row_h <= 0.0 {
        return;
    }
    let offset = (body.y - v.layout.layers.body.y - p.m.px(size::GRID) + v.layer_scroll).max(0.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let first = (offset / row_h).floor() as usize;
    let count = v.assets.visible_count(v.filter);
    for position in first..count {
        let rect = v.layout.asset_row(position, v.layer_scroll);
        if rect.y > body.bottom() {
            break;
        }
        if rect.bottom() < body.y {
            continue;
        }
        let Some(index) = v.assets.list_index(position, v.filter) else {
            continue;
        };
        let Some(entry) = v.assets.entries.get(index) else {
            continue;
        };
        let selected = v.assets.selected == Some(index);
        let state = v.interaction(Hit::AssetRow(index));
        if selected {
            p.fill_rounded(rect, t.selection, 0.0);
        } else if state.hovered {
            p.fill_rounded(rect, t.row_hover, 0.0);
        }
        let badge = Rect::new(
            rect.x + p.m.px(size::PAD),
            rect.center_y() - p.m.px(7.0),
            p.m.px(24.0),
            p.m.px(14.0),
        );
        kind_badge(p, badge, entry.kind, &t);
        let pad = p.m.px(size::PAD);
        let detail = p.style(type_scale::CAPTION, t.text_muted);
        // At the minimum panel width, size and duration go first; the name and
        // the usage token (with its tooltip) are the essential columns.
        let detail_text = if rect.w < p.m.px(300.0) {
            crate::assets::usage_label(entry)
        } else {
            v.assets.detail(index)
        };
        let detail_w = p
            .measure(detail_text, &detail)
            .min((rect.w * 0.45).max(0.0));
        let text_x = badge.right() + pad;
        let name = p.style(type_scale::BODY, t.text_body).medium();
        p.text_in(
            &entry.key,
            Rect::new(
                text_x,
                rect.y,
                (rect.right() - pad - detail_w - pad - text_x).max(0.0),
                rect.h,
            ),
            Align::Left,
            &name,
        );
        p.text_in(
            detail_text,
            Rect::new(rect.right() - pad - detail_w, rect.y, detail_w, rect.h),
            Align::Right,
            &detail,
        );
    }
}

fn draw_grid(p: &mut Painter<'_>, v: &View<'_>, body: Rect) {
    let t = *p.theme;
    let step = v.layout.asset_grid_step();
    if step <= 0.0 {
        return;
    }
    let offset = (body.y - v.layout.layers.body.y - p.m.px(size::GRID) + v.layer_scroll).max(0.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let first_row = (offset / step).floor() as usize;
    let count = v.assets.visible_count(v.filter);
    for position in first_row * 2..count {
        let rect = v.layout.asset_cell(position, v.layer_scroll);
        if rect.y > body.bottom() {
            break;
        }
        if rect.bottom() < body.y {
            continue;
        }
        let Some(index) = v.assets.list_index(position, v.filter) else {
            continue;
        };
        let Some(entry) = v.assets.entries.get(index) else {
            continue;
        };
        let state = v.interaction(Hit::AssetCell(index));
        let fill = if v.assets.selected == Some(index) {
            t.selection
        } else if state.hovered {
            t.row_hover
        } else {
            t.raised
        };
        p.fill_rounded(rect, fill, p.m.px(size::RADIUS_MD));
        let strip = Rect::new(
            rect.x + p.m.px(8.0),
            rect.y + p.m.px(8.0),
            rect.w - p.m.px(16.0),
            p.m.px(28.0),
        );
        match entry.kind {
            AssetKindUi::Audio if !entry.peak_levels.is_empty() => {
                waveform(p, strip, entry, t.accent);
            }
            kind => {
                let color = kind_color(kind, &t);
                p.fill_rounded(strip, color, p.m.px(size::RADIUS_SM));
                let label = p.style(type_scale::CAPTION, t.pasteboard);
                p.text_in(kind.label(), strip, Align::Center, &label);
            }
        }
        let name = p.style(type_scale::BODY, t.text_body).medium();
        p.text_in(
            &entry.key,
            Rect::new(
                rect.x + p.m.px(8.0),
                strip.bottom() + p.m.px(4.0),
                rect.w - p.m.px(16.0),
                p.m.px(18.0),
            ),
            Align::Left,
            &name,
        );
        let detail = p.style(type_scale::CAPTION, t.text_muted);
        p.text_in(
            v.assets.detail(index),
            Rect::new(
                rect.x + p.m.px(8.0),
                strip.bottom() + p.m.px(20.0),
                rect.w - p.m.px(16.0),
                p.m.px(14.0),
            ),
            Align::Left,
            &detail,
        );
    }
}

fn kind_badge(p: &mut Painter<'_>, rect: Rect, kind: AssetKindUi, t: &crate::theme::Theme) {
    p.fill_rounded(rect, kind_color(kind, t), p.m.px(size::RADIUS_SM));
    let style = p.style(type_scale::CAPTION, t.pasteboard);
    let label = match kind {
        AssetKindUi::Image => "IMG",
        AssetKindUi::Font => "TTF",
        AssetKindUi::Audio => "AUD",
        AssetKindUi::Video => "VID",
    };
    p.text_in(label, rect, Align::Center, &style);
}

fn kind_color(kind: AssetKindUi, t: &crate::theme::Theme) -> [f32; 4] {
    match kind {
        AssetKindUi::Image => t.accent,
        AssetKindUi::Font => t.keyframe,
        AssetKindUi::Audio => t.success,
        AssetKindUi::Video => t.warning,
    }
}

fn waveform(p: &mut Painter<'_>, rect: Rect, entry: &AssetSummary, color: [f32; 4]) {
    let columns = rect.w.max(1.0) as usize;
    let peaks = crate::assets::level_for_columns(&entry.peak_levels, columns);
    if peaks.is_empty() || rect.w <= 0.0 {
        return;
    }
    let step = (rect.w / peaks.len() as f32).max(1.0);
    let mut color = color;
    color[3] = 0.75;
    let centre = rect.center_y();
    for (index, peak) in peaks.iter().enumerate() {
        if *peak <= 0.0 {
            continue;
        }
        #[allow(clippy::cast_precision_loss)]
        let x = rect.x + index as f32 * step;
        let height = rect.h * peak.clamp(0.0, 1.0);
        p.fill(
            Rect::new(
                x,
                centre - height * 0.5,
                (step - 1.0).max(1.0),
                height.max(1.0),
            ),
            color,
        );
    }
}
