//! Layout and painting. One code path serves both: with `cv = None` it only
//! measures and collects hit rectangles, with a canvas it draws as well.

use super::{ABOUT_CARD_H, ABOUT_FOOT_H, ABOUT_HERO_H, ABOUT_ROWS, ABOUT_ROW_H, ABOUT_UPDATE_H, CARD_W, CARD_X, CONTRIBUTOR};
use super::{COPYRIGHT_YEAR, CTRL_H, CTRL_W, HEADER_H, PAD, ROW_HINT_H, ROW_H, TAB_ABOUT, TAB_GENERAL, TAB_H, TAB_W, WIDTH};
use super::{Btn, Field, Hit, Id, Theme, Ui};
use crate::app::app;
use crate::config::Hotkey;
use crate::gfx::*;
use crate::hook;
use crate::update::UpdateState;

/// What the steps of one layout pass share: the DPI scale, the scroll offset
/// (device pixels) and the control under the mouse as (id, segment).
#[derive(Clone, Copy)]
struct Frame {
    s: f32,
    scroll: f32,
    hover: Option<(Id, Option<usize>)>,
}

impl Frame {
    /// Logical y to device y, shifted by the scroll offset.
    fn sy(self, v: f32) -> f32 {
        (v - self.scroll / self.s) * self.s
    }

    fn hovers(self, id: Id) -> bool {
        self.hover.is_some_and(|(i, _)| i == id)
    }
}

/// Focus ring around a control, drawn outside its box.
fn ring(cv: &Canvas, th: &Theme, x: f32, y: f32, w: f32, h: f32, r: f32) {
    cv.stroke_round(x - 2.0, y - 2.0, w + 4.0, h + 4.0, r + 2.0, 2.0, th.accent);
}

/// Rows with a hint line are taller.
fn row_h(hint: &str) -> f32 {
    if hint.is_empty() { ROW_H } else { ROW_HINT_H }
}

impl Ui {
    /// The About card: logo, name, tagline, then version, author and license
    /// read from the build (`Cargo.toml`), so they cannot drift from the binary.
    fn draw_about(&self, cv: Option<&Canvas>, hits: &mut Vec<Hit>, f: Frame, y: f32) {
        let t = self.strs;
        let state = app().update_state();
        if let Some(cv) = cv {
            self.paint_about(cv, f, y, &state);
        }
        // The button comes last so the card does not paint over it. It is also
        // called when only measuring, which is what adds its hit rectangle.
        let right = CARD_X + CARD_W - PAD;
        let uy = y + ABOUT_HERO_H + ABOUT_ROW_H * ABOUT_ROWS as f32;
        let (label, enabled) = match state {
            UpdateState::Available(_) => (t.btn_install, true),
            UpdateState::ReadyToRestart(_) => (t.menu_restart, true),
            // "Check now" is off while a worker runs and for a short time after a check ended.
            UpdateState::Checking | UpdateState::Downloading => (t.btn_check, false),
            _ => (t.btn_check, !app().check_cooling_down()),
        };
        self.draw_button(cv, hits, f, right - 108.0, uy + (ABOUT_UPDATE_H - 30.0) / 2.0, 108.0, 30.0, label, Btn::Update, enabled);
    }

    fn paint_about(&self, cv: &Canvas, f: Frame, y: f32, state: &UpdateState) {
        let (th, t, s) = (&self.theme, self.strs, f.s);
        let (left, right) = (CARD_X + PAD, CARD_X + CARD_W - PAD);
        let uy = y + ABOUT_HERO_H + ABOUT_ROW_H * ABOUT_ROWS as f32;

        cv.fill_round(CARD_X * s, f.sy(y), CARD_W * s, ABOUT_CARD_H * s, 12.0 * s, th.card);
        cv.stroke_round(CARD_X * s, f.sy(y), CARD_W * s, ABOUT_CARD_H * s, 12.0 * s, 1.0, th.hair);

        let logo = 52.0;
        cv.logo((WIDTH - logo) / 2.0 * s, f.sy(y + 12.0), logo * s, true);
        cv.text("VibeKey", CARD_X * s, f.sy(y + 68.0), CARD_W * s, 26.0 * s, 20.0 * s, Face::Semibold, th.text, Align::Center);
        cv.text(t.about_tagline, CARD_X * s, f.sy(y + 94.0), CARD_W * s, 18.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Center);

        let authors = env!("CARGO_PKG_AUTHORS").replace(':', ", ");
        let rows: [(&str, &str); ABOUT_ROWS] = [
            (t.about_version, env!("CARGO_PKG_VERSION")),
            (t.about_author, authors.as_str()),
            (t.about_contributor, CONTRIBUTOR),
        ];
        for (i, (label, value)) in rows.iter().enumerate() {
            let ry = y + ABOUT_HERO_H + ABOUT_ROW_H * i as f32;
            cv.line(left * s, f.sy(ry), right * s, f.sy(ry), 1.0, th.hair);
            cv.text(label, left * s, f.sy(ry), 140.0 * s, ABOUT_ROW_H * s, 14.0 * s, Face::Regular, th.text, Align::Left);
            cv.text(value, (left + 150.0) * s, f.sy(ry), (right - left - 150.0) * s, ABOUT_ROW_H * s, 14.0 * s, Face::Regular, th.sub, Align::Right);
        }

        cv.line(left * s, f.sy(uy), right * s, f.sy(uy), 1.0, th.hair);
        cv.text(t.about_updates, left * s, f.sy(uy + 10.0), 140.0 * s, 22.0 * s, 14.0 * s, Face::Regular, th.text, Align::Left);
        let status = t.update_status(state);
        cv.text(&status, left * s, f.sy(uy + 34.0), (right - left - 120.0) * s, 20.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Left);

        let copyright = format!("\u{a9} {COPYRIGHT_YEAR} {authors}. {} License.", env!("CARGO_PKG_LICENSE"));
        cv.text(&copyright, CARD_X * s, f.sy(y + ABOUT_CARD_H + 14.0), CARD_W * s, 18.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Center);
    }

    // -- layout and painting (one code path; `cv` is None when only measuring)

    pub(super) fn layout(&self, cv: Option<&Canvas>, s: f32, tab: usize) -> (f32, Vec<Hit>) {
        let (th, t) = (&self.theme, self.strs);
        let hover = self.hover.and_then(|i| self.hits.get(i)).map(|h| (h.id, h.seg));
        let f = Frame { s, scroll: self.scroll, hover };
        let mut hits: Vec<Hit> = Vec::new();

        self.draw_header(cv, &mut hits, f);
        self.draw_tabs(cv, &mut hits, f, tab);

        // -- card with the rows of this tab
        let mut y = HEADER_H + TAB_H + 16.0;
        if tab == TAB_ABOUT {
            self.draw_about(cv, &mut hits, f, y);
            return (y + ABOUT_CARD_H + ABOUT_FOOT_H + 16.0, hits);
        }
        let rows = self.rows_for(tab);
        let total: f32 = rows.iter().map(|r| row_h(r.2)).sum();
        if let Some(cv) = cv {
            cv.fill_round(CARD_X * s, f.sy(y), CARD_W * s, total * s, 12.0 * s, th.card);
            cv.stroke_round(CARD_X * s, f.sy(y), CARD_W * s, total * s, 12.0 * s, 1.0, th.hair);
        }
        for (i, row) in rows.iter().enumerate() {
            if i > 0 {
                if let Some(cv) = cv {
                    cv.line((CARD_X + PAD) * s, f.sy(y), (CARD_X + CARD_W - PAD) * s, f.sy(y), 1.0, th.hair);
                }
            }
            self.draw_row(cv, &mut hits, f, y, row);
            y += row_h(row.2);
        }
        y += 16.0;

        // -- footer (General tab): where the files live, and a button to open them
        if tab == TAB_GENERAL {
            if let Some(cv) = cv {
                let note = if app().paths.portable { t.footer_portable } else { t.footer_appdata };
                cv.text(note, (CARD_X + 4.0) * s, f.sy(y), 330.0 * s, 32.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Left);
            }
            self.draw_button(cv, &mut hits, f, CARD_X + CARD_W - 120.0, y + 1.0, 120.0, 30.0, t.open_folder, Btn::OpenFolder, true);
            y += 32.0 + 16.0;
        }
        (y, hits)
    }

    /// Logo, title, status line and the Vi / En switch.
    fn draw_header(&self, cv: Option<&Canvas>, hits: &mut Vec<Hit>, f: Frame) {
        let (th, t, s) = (&self.theme, self.strs, f.s);
        let vi = hook::is_vietnamese();
        if let Some(cv) = cv {
            cv.logo(20.0 * s, f.sy(17.0), 46.0 * s, vi);
            cv.text("VibeKey", 80.0 * s, f.sy(16.0), 280.0 * s, 26.0 * s, 18.0 * s, Face::Semibold, th.text, Align::Left);
            let state = if vi { t.state_vi } else { t.state_en };
            let method = self.seg_label(Field::Method);
            let line = if self.s.hotkey == Hotkey::None {
                format!("{state}, {method}")
            } else {
                format!("{state}, {method}, {}", self.seg_label(Field::Hotkey))
            };
            cv.text(&line, 80.0 * s, f.sy(42.0), 280.0 * s, 20.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Left);
        }

        let (sw, sh) = (56.0f32, 34.0f32);
        let x0 = WIDTH - 20.0 - sw * 2.0;
        let y0 = 23.0;
        if let Some(cv) = cv {
            cv.fill_round(x0 * s, f.sy(y0), sw * 2.0 * s, sh * s, sh / 2.0 * s, th.seg_bg);
            for (i, label) in ["Vi", "En"].iter().enumerate() {
                let on = (i == 0) == vi;
                let sx = x0 + sw * i as f32;
                if on {
                    cv.fill_round((sx + 3.0) * s, f.sy(y0 + 3.0), (sw - 6.0) * s, (sh - 6.0) * s, (sh - 6.0) / 2.0 * s, th.accent);
                } else if f.hover == Some((Id::Mode, Some(i))) {
                    cv.fill_round((sx + 3.0) * s, f.sy(y0 + 3.0), (sw - 6.0) * s, (sh - 6.0) * s, (sh - 6.0) / 2.0 * s, th.hover);
                }
                let (color, face) = if on { (th.on_accent, Face::Semibold) } else { (th.sub, Face::Regular) };
                cv.text(label, sx * s, f.sy(y0), sw * s, sh * s, 13.0 * s, face, color, Align::Center);
            }
            if self.focused(Id::Mode) {
                ring(cv, th, x0 * s, f.sy(y0), sw * 2.0 * s, sh * s, sh / 2.0 * s);
            }
        }
        for i in 0..2 {
            hits.push(Hit::scaled(s, x0 + sw * i as f32, y0, sw, sh, Id::Mode, Some(i)));
        }
    }

    fn draw_tabs(&self, cv: Option<&Canvas>, hits: &mut Vec<Hit>, f: Frame, tab: usize) {
        let (th, s) = (&self.theme, f.s);
        let tab_top = HEADER_H;
        if let Some(cv) = cv {
            cv.line(0.0, f.sy(tab_top + TAB_H), WIDTH * s, f.sy(tab_top + TAB_H), 1.0, th.hair);
        }
        for (i, label) in self.tab_labels().iter().enumerate() {
            let x = CARD_X + TAB_W * i as f32;
            if let Some(cv) = cv {
                let on = i == tab;
                let (color, face) = if on {
                    (th.text, Face::Semibold)
                } else if f.hovers(Id::T(i)) {
                    (th.text, Face::Regular)
                } else {
                    (th.sub, Face::Regular)
                };
                cv.text(label, x * s, f.sy(tab_top), TAB_W * s, (TAB_H - 2.0) * s, 14.0 * s, face, color, Align::Center);
                if on {
                    cv.fill_round((x + 14.0) * s, f.sy(tab_top + TAB_H - 2.0), (TAB_W - 28.0) * s, 2.0 * s, 1.0 * s, th.accent);
                }
                if self.focused(Id::T(i)) {
                    ring(cv, th, (x + 4.0) * s, f.sy(tab_top + 4.0), (TAB_W - 8.0) * s, (TAB_H - 8.0) * s, 6.0 * s);
                }
            }
            hits.push(Hit::scaled(s, x, tab_top, TAB_W, TAB_H, Id::T(i), None));
        }
    }

    /// One row of the card starting at logical `y`: label, optional hint and the control.
    fn draw_row(&self, cv: Option<&Canvas>, hits: &mut Vec<Hit>, f: Frame, y: f32, row: &(Field, &str, &str)) {
        let &(field, label, hint) = row;
        let (th, s) = (&self.theme, f.s);
        let rh = row_h(hint);
        let left = CARD_X + PAD;
        let right = CARD_X + CARD_W - PAD;

        if let Some(cv) = cv {
            // Text may run up to the control; toggles are narrow so they allow more room.
            let max_w = if Self::is_choice(field) {
                right - CTRL_W - 12.0 - left
            } else if field == Field::Macros {
                right - 40.0 - 12.0 - 72.0 - 12.0 - left
            } else {
                right - 40.0 - 12.0 - left
            };
            let (ly, lh) = if hint.is_empty() { (y, rh) } else { (y + 9.0, 22.0) };
            cv.text(label, left * s, f.sy(ly), max_w * s, lh * s, 14.0 * s, Face::Regular, th.text, Align::Left);
            if !hint.is_empty() {
                cv.text(hint, left * s, f.sy(y + 31.0), max_w * s, 18.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Left);
            }
        }

        if Self::is_dropdown(field) {
            let x0 = right - CTRL_W;
            let cy = y + (rh - CTRL_H) / 2.0;
            let id = Id::F(field);
            if let Some(cv) = cv {
                cv.fill_round(x0 * s, f.sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, th.card);
                if f.hovers(id) {
                    cv.fill_round(x0 * s, f.sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, th.hover);
                }
                cv.stroke_round(x0 * s, f.sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, 1.0, th.field);
                let cur = self.seg_label(field);
                cv.text(cur, (x0 + 12.0) * s, f.sy(cy), (CTRL_W - 40.0) * s, CTRL_H * s, 14.0 * s, Face::Regular, th.text, Align::Left);
                let (ax, ay) = (x0 + CTRL_W - 20.0, cy + CTRL_H / 2.0);
                cv.polyline(&[((ax - 4.0) * s, f.sy(ay - 2.0)), (ax * s, f.sy(ay + 2.0)), ((ax + 4.0) * s, f.sy(ay - 2.0))], 1.6 * s, th.sub);
                if self.focused(id) {
                    ring(cv, th, x0 * s, f.sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s);
                }
            }
            hits.push(Hit::scaled(s, x0, cy, CTRL_W, CTRL_H, id, None));
        } else if Self::is_segmented(field) {
            let labels = self.segments(field);
            let seg_w = CTRL_W / labels.len() as f32;
            let x0 = right - CTRL_W;
            let cy = y + (rh - CTRL_H) / 2.0;
            let cur = self.seg_get(field);
            if let Some(cv) = cv {
                cv.fill_round(x0 * s, f.sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, th.seg_bg);
            }
            for (i, label) in labels.iter().enumerate() {
                let sx = x0 + seg_w * i as f32;
                if let Some(cv) = cv {
                    if i == cur {
                        cv.fill_round((sx + 3.0) * s, f.sy(cy + 3.0), (seg_w - 6.0) * s, (CTRL_H - 6.0) * s, 6.0 * s, th.accent);
                    } else if f.hover == Some((Id::F(field), Some(i))) {
                        cv.fill_round((sx + 3.0) * s, f.sy(cy + 3.0), (seg_w - 6.0) * s, (CTRL_H - 6.0) * s, 6.0 * s, th.hover);
                    }
                    let (color, face) = if i == cur { (th.on_accent, Face::Semibold) } else { (th.sub, Face::Regular) };
                    cv.text(label, sx * s, f.sy(cy), seg_w * s, CTRL_H * s, 14.0 * s, face, color, Align::Center);
                }
                hits.push(Hit::scaled(s, sx, cy, seg_w, CTRL_H, Id::F(field), Some(i)));
            }
            if let Some(cv) = cv {
                if self.focused(Id::F(field)) {
                    ring(cv, th, x0 * s, f.sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s);
                }
            }
        } else {
            // Toggle switch, 40 x 22.
            let (tw, tht) = (40.0f32, 22.0f32);
            let tx = right - tw;
            let ty = y + (rh - tht) / 2.0;
            let on = self.toggle_get(field);
            if let Some(cv) = cv {
                cv.fill_round(tx * s, f.sy(ty), tw * s, tht * s, tht / 2.0 * s, if on { th.accent } else { th.off_track });
                let kr = if f.hovers(Id::F(field)) { 8.0 } else { 7.0 };
                let kx = if on { tx + tw - 11.0 } else { tx + 11.0 };
                cv.fill_circle(kx * s, f.sy(ty + tht / 2.0), kr * s, if on { th.on_accent } else { th.knob_off });
                if self.focused(Id::F(field)) {
                    ring(cv, th, tx * s, f.sy(ty), tw * s, tht * s, tht / 2.0 * s);
                }
            }
            hits.push(Hit::scaled(s, tx, ty, tw, tht, Id::F(field), None));
            // The whole row label area also toggles.
            hits.push(Hit::scaled(s, left, y, tx - left - 8.0, rh, Id::F(field), None));
            if field == Field::Macros {
                self.draw_button(cv, hits, f, tx - 12.0 - 72.0, y + (rh - 30.0) / 2.0, 72.0, 30.0, self.strs.edit_macros, Btn::EditMacros, true);
            }
        }
    }

    /// A disabled button is drawn dimmed and gets no hit rectangle, so it can be
    /// neither clicked nor reached with Tab.
    #[allow(clippy::too_many_arguments)]
    fn draw_button(&self, cv: Option<&Canvas>, hits: &mut Vec<Hit>, f: Frame, x: f32, y: f32, w: f32, h: f32, label: &str, id: Btn, enabled: bool) {
        let (th, s) = (&self.theme, f.s);
        if let Some(cv) = cv {
            cv.fill_round(x * s, f.sy(y), w * s, h * s, 8.0 * s, th.card);
            if enabled && f.hovers(Id::B(id)) {
                cv.fill_round(x * s, f.sy(y), w * s, h * s, 8.0 * s, th.hover);
            }
            cv.stroke_round(x * s, f.sy(y), w * s, h * s, 8.0 * s, 1.0, if enabled { th.field } else { th.hair });
            cv.text(label, x * s, f.sy(y), w * s, h * s, 13.0 * s, Face::Regular, if enabled { th.text } else { th.sub }, Align::Center);
            if enabled && self.focused(Id::B(id)) {
                ring(cv, th, x * s, f.sy(y), w * s, h * s, 8.0 * s);
            }
        }
        if enabled {
            hits.push(Hit::scaled(s, x, y, w, h, Id::B(id), None));
        }
    }
}
