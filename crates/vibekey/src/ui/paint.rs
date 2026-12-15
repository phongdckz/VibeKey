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

/// Focus ring around a control, drawn outside its box.
fn ring(cv: &Canvas, th: &Theme, x: f32, y: f32, w: f32, h: f32, r: f32) {
    cv.stroke_round(x - 2.0, y - 2.0, w + 4.0, h + 4.0, r + 2.0, 2.0, th.accent);
}

impl Ui {
    /// The About card: logo, name, tagline, then version, author and license
    /// read from the build (`Cargo.toml`), so they cannot drift from the binary.
    pub(super) fn draw_about(&self, cv: Option<&Canvas>, hits: &mut Vec<Hit>, hover_id: Option<(Id, Option<usize>)>, s: f32, y: f32, scroll: f32) {
        let t = self.strs;
        let state = app().update_state();
        if let Some(cv) = cv {
            self.paint_about(cv, s, y, scroll, &state);
        }
        // The button comes last so the card does not paint over it. It is also
        // called when only measuring, which is what adds its hit rectangle.
        let right = CARD_X + CARD_W - PAD;
        let uy = y + ABOUT_HERO_H + ABOUT_ROW_H * ABOUT_ROWS as f32;
        let label = match state {
            UpdateState::Available(_) => t.btn_install,
            UpdateState::ReadyToRestart(_) => t.menu_restart,
            _ => t.btn_check,
        };
        self.draw_button(cv, hits, s, right - 108.0, uy + (ABOUT_UPDATE_H - 30.0) / 2.0, 108.0, 30.0, label, Btn::Update, hover_id, scroll);
    }

    fn paint_about(&self, cv: &Canvas, s: f32, y: f32, scroll: f32, state: &UpdateState) {
        let th = self.theme;
        let t = self.strs;
        let sy = |v: f32| (v - scroll / s) * s;
        let (left, right) = (CARD_X + PAD, CARD_X + CARD_W - PAD);
        let uy = y + ABOUT_HERO_H + ABOUT_ROW_H * ABOUT_ROWS as f32;

        cv.fill_round(CARD_X * s, sy(y), CARD_W * s, ABOUT_CARD_H * s, 12.0 * s, th.card);
        cv.stroke_round(CARD_X * s, sy(y), CARD_W * s, ABOUT_CARD_H * s, 12.0 * s, 1.0, th.hair);

        let logo = 52.0;
        cv.logo((WIDTH - logo) / 2.0 * s, sy(y + 12.0), logo * s, true);
        cv.text("VibeKey", CARD_X * s, sy(y + 68.0), CARD_W * s, 26.0 * s, 20.0 * s, Face::Semibold, th.text, Align::Center);
        cv.text(t.about_tagline, CARD_X * s, sy(y + 94.0), CARD_W * s, 18.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Center);

        let authors = env!("CARGO_PKG_AUTHORS").replace(':', ", ");
        let rows: [(&str, &str); ABOUT_ROWS] = [
            (t.about_version, env!("CARGO_PKG_VERSION")),
            (t.about_author, authors.as_str()),
            (t.about_contributor, CONTRIBUTOR),
        ];
        for (i, (label, value)) in rows.iter().enumerate() {
            let ry = y + ABOUT_HERO_H + ABOUT_ROW_H * i as f32;
            cv.line(left * s, sy(ry), right * s, sy(ry), 1.0, th.hair);
            cv.text(label, left * s, sy(ry), 140.0 * s, ABOUT_ROW_H * s, 14.0 * s, Face::Regular, th.text, Align::Left);
            cv.text(value, (left + 150.0) * s, sy(ry), (right - left - 150.0) * s, ABOUT_ROW_H * s, 14.0 * s, Face::Regular, th.sub, Align::Right);
        }

        cv.line(left * s, sy(uy), right * s, sy(uy), 1.0, th.hair);
        cv.text(t.about_updates, left * s, sy(uy + 10.0), 140.0 * s, 22.0 * s, 14.0 * s, Face::Regular, th.text, Align::Left);
        let status = t.update_status(state);
        cv.text(&status, left * s, sy(uy + 34.0), (right - left - 120.0) * s, 20.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Left);

        let copyright = format!("\u{a9} {COPYRIGHT_YEAR} {authors}. {} License.", env!("CARGO_PKG_LICENSE"));
        cv.text(&copyright, CARD_X * s, sy(y + ABOUT_CARD_H + 14.0), CARD_W * s, 18.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Center);
    }

    // -- layout and painting (one code path; `cv` is None when only measuring)

    pub(super) fn layout(&self, cv: Option<&Canvas>, s: f32, tab: usize) -> (f32, Vec<Hit>) {
        let th = self.theme;
        let t = self.strs;
        let mut hits: Vec<Hit> = Vec::new();
        let scroll = self.scroll;
        let hover_id = self.hover.and_then(|i| self.hits.get(i)).map(|h| (h.id, h.seg));
        let sy = |v: f32| (v - scroll / s) * s;
        let kb = |id: Id| self.kb_nav && self.focus == Some(id);
        let hit = |hits: &mut Vec<Hit>, x: f32, y: f32, w: f32, h: f32, id: Id, seg: Option<usize>| {
            hits.push(Hit { x: x * s, y: y * s, w: w * s, h: h * s, id, seg });
        };

        // -- header: logo, title, status line, Vi / En switch
        let vi = hook::is_vietnamese();
        if let Some(cv) = cv {
            cv.logo(20.0 * s, sy(17.0), 46.0 * s, vi);
            cv.text("VibeKey", 80.0 * s, sy(16.0), 280.0 * s, 26.0 * s, 18.0 * s, Face::Semibold, th.text, Align::Left);
            let state = if vi { t.state_vi } else { t.state_en };
            let method = self.segments(Field::Method)[self.seg_get(Field::Method)];
            let line = if self.s.hotkey == Hotkey::None {
                format!("{state}, {method}")
            } else {
                format!("{state}, {method}, {}", self.segments(Field::Hotkey)[self.seg_get(Field::Hotkey)])
            };
            cv.text(&line, 80.0 * s, sy(42.0), 280.0 * s, 20.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Left);
        }
        {
            let (sw, sh) = (56.0f32, 34.0f32);
            let x0 = WIDTH - 20.0 - sw * 2.0;
            let y0 = 23.0;
            if let Some(cv) = cv {
                cv.fill_round(x0 * s, sy(y0), sw * 2.0 * s, sh * s, sh / 2.0 * s, th.seg_bg);
                for (i, label) in ["Vi", "En"].iter().enumerate() {
                    let on = (i == 0) == vi;
                    let sx = x0 + sw * i as f32;
                    if on {
                        cv.fill_round((sx + 3.0) * s, sy(y0 + 3.0), (sw - 6.0) * s, (sh - 6.0) * s, (sh - 6.0) / 2.0 * s, th.accent);
                    } else if hover_id == Some((Id::Mode, Some(i))) {
                        cv.fill_round((sx + 3.0) * s, sy(y0 + 3.0), (sw - 6.0) * s, (sh - 6.0) * s, (sh - 6.0) / 2.0 * s, th.hover);
                    }
                    let (color, face) = if on { (th.on_accent, Face::Semibold) } else { (th.sub, Face::Regular) };
                    cv.text(label, sx * s, sy(y0), sw * s, sh * s, 13.0 * s, face, color, Align::Center);
                }
                if kb(Id::Mode) {
                    ring(cv, &th, x0 * s, sy(y0), sw * 2.0 * s, sh * s, sh / 2.0 * s);
                }
            }
            for i in 0..2 {
                hit(&mut hits, x0 + sw * i as f32, y0, sw, sh, Id::Mode, Some(i));
            }
        }

        // -- tab strip
        let tab_top = HEADER_H;
        if let Some(cv) = cv {
            cv.line(0.0, sy(tab_top + TAB_H), WIDTH * s, sy(tab_top + TAB_H), 1.0, th.hair);
        }
        for (i, label) in self.tab_labels().iter().enumerate() {
            let x = CARD_X + TAB_W * i as f32;
            if let Some(cv) = cv {
                let on = i == tab;
                let hov = hover_id.is_some_and(|(id, _)| id == Id::T(i));
                let (color, face) = if on {
                    (th.text, Face::Semibold)
                } else if hov {
                    (th.text, Face::Regular)
                } else {
                    (th.sub, Face::Regular)
                };
                cv.text(label, x * s, sy(tab_top), TAB_W * s, (TAB_H - 2.0) * s, 14.0 * s, face, color, Align::Center);
                if on {
                    cv.fill_round((x + 14.0) * s, sy(tab_top + TAB_H - 2.0), (TAB_W - 28.0) * s, 2.0 * s, 1.0 * s, th.accent);
                }
                if kb(Id::T(i)) {
                    ring(cv, &th, (x + 4.0) * s, sy(tab_top + 4.0), (TAB_W - 8.0) * s, (TAB_H - 8.0) * s, 6.0 * s);
                }
            }
            hit(&mut hits, x, tab_top, TAB_W, TAB_H, Id::T(i), None);
        }

        // -- card with the rows of this tab
        let mut y = tab_top + TAB_H + 16.0;
        if tab == TAB_ABOUT {
            self.draw_about(cv, &mut hits, hover_id, s, y, scroll);
            return (y + ABOUT_CARD_H + ABOUT_FOOT_H + 16.0, hits);
        }
        let rows = self.rows_for(tab);
        let total: f32 = rows.iter().map(|r| if r.2.is_empty() { ROW_H } else { ROW_HINT_H }).sum();
        if let Some(cv) = cv {
            cv.fill_round(CARD_X * s, sy(y), CARD_W * s, total * s, 12.0 * s, th.card);
            cv.stroke_round(CARD_X * s, sy(y), CARD_W * s, total * s, 12.0 * s, 1.0, th.hair);
        }
        for (i, (field, label, hint)) in rows.iter().enumerate() {
            let rh = if hint.is_empty() { ROW_H } else { ROW_HINT_H };
            if i > 0 {
                if let Some(cv) = cv {
                    cv.line((CARD_X + PAD) * s, sy(y), (CARD_X + CARD_W - PAD) * s, sy(y), 1.0, th.hair);
                }
            }
            self.draw_row(cv, &mut hits, s, y, rh, *field, label, hint, hover_id, scroll);
            y += rh;
        }
        y += 16.0;

        // -- footer (General tab): where the files live, and a button to open them
        if tab == TAB_GENERAL {
            if let Some(cv) = cv {
                let note = if app().paths.portable { t.footer_portable } else { t.footer_appdata };
                cv.text(note, (CARD_X + 4.0) * s, sy(y), 330.0 * s, 32.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Left);
            }
            self.draw_button(cv, &mut hits, s, CARD_X + CARD_W - 120.0, y + 1.0, 120.0, 30.0, t.open_folder, Btn::OpenFolder, hover_id, scroll);
            y += 32.0 + 16.0;
        }
        (y, hits)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_row(
        &self,
        cv: Option<&Canvas>,
        hits: &mut Vec<Hit>,
        s: f32,
        y: f32,
        rh: f32,
        field: Field,
        label: &str,
        hint: &str,
        hover_id: Option<(Id, Option<usize>)>,
        scroll: f32,
    ) {
        let th = self.theme;
        let sy = |v: f32| (v - scroll / s) * s;
        let left = CARD_X + PAD;
        let right = CARD_X + CARD_W - PAD;
        let is_toggle = !Self::is_choice(field);

        if let Some(cv) = cv {
            // Text may run up to the control; toggles are narrow so they allow more room.
            let max_w = if !is_toggle {
                right - CTRL_W - 12.0 - left
            } else if field == Field::Macros {
                right - 40.0 - 12.0 - 72.0 - 12.0 - left
            } else {
                right - 40.0 - 12.0 - left
            };
            let (ly, lh) = if hint.is_empty() { (y, rh) } else { (y + 9.0, 22.0) };
            cv.text(label, left * s, sy(ly), max_w * s, lh * s, 14.0 * s, Face::Regular, th.text, Align::Left);
            if !hint.is_empty() {
                cv.text(hint, left * s, sy(y + 31.0), max_w * s, 18.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Left);
            }
        }

        if Self::is_dropdown(field) {
            let x0 = right - CTRL_W;
            let cy = y + (rh - CTRL_H) / 2.0;
            let id = Id::F(field);
            if let Some(cv) = cv {
                let hov = hover_id.is_some_and(|(i, _)| i == id);
                cv.fill_round(x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, th.card);
                if hov {
                    cv.fill_round(x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, th.hover);
                }
                cv.stroke_round(x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, 1.0, th.field);
                let cur = self.segments(field)[self.seg_get(field)];
                cv.text(cur, (x0 + 12.0) * s, sy(cy), (CTRL_W - 40.0) * s, CTRL_H * s, 14.0 * s, Face::Regular, th.text, Align::Left);
                let (ax, ay) = (x0 + CTRL_W - 20.0, cy + CTRL_H / 2.0);
                cv.polyline(&[((ax - 4.0) * s, sy(ay - 2.0)), (ax * s, sy(ay + 2.0)), ((ax + 4.0) * s, sy(ay - 2.0))], 1.6 * s, th.sub);
                if self.kb_nav && self.focus == Some(id) {
                    ring(cv, &th, x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s);
                }
            }
            hits.push(Hit { x: x0 * s, y: cy * s, w: CTRL_W * s, h: CTRL_H * s, id, seg: None });
        } else if Self::is_segmented(field) {
            let labels = self.segments(field);
            let n = labels.len();
            let seg_w = CTRL_W / n as f32;
            let x0 = right - CTRL_W;
            let cy = y + (rh - CTRL_H) / 2.0;
            let cur = self.seg_get(field);
            if let Some(cv) = cv {
                cv.fill_round(x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, th.seg_bg);
            }
            for (i, label) in labels.iter().enumerate() {
                let sx = x0 + seg_w * i as f32;
                if let Some(cv) = cv {
                    let hov = hover_id == Some((Id::F(field), Some(i)));
                    if i == cur {
                        cv.fill_round((sx + 3.0) * s, sy(cy + 3.0), (seg_w - 6.0) * s, (CTRL_H - 6.0) * s, 6.0 * s, th.accent);
                    } else if hov {
                        cv.fill_round((sx + 3.0) * s, sy(cy + 3.0), (seg_w - 6.0) * s, (CTRL_H - 6.0) * s, 6.0 * s, th.hover);
                    }
                    let (color, face) = if i == cur { (th.on_accent, Face::Semibold) } else { (th.sub, Face::Regular) };
                    cv.text(label, sx * s, sy(cy), seg_w * s, CTRL_H * s, 14.0 * s, face, color, Align::Center);
                }
                hits.push(Hit { x: sx * s, y: cy * s, w: seg_w * s, h: CTRL_H * s, id: Id::F(field), seg: Some(i) });
            }
            if let Some(cv) = cv {
                if self.kb_nav && self.focus == Some(Id::F(field)) {
                    ring(cv, &th, x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s);
                }
            }
        } else {
            // Toggle switch, 40 x 22.
            let (tw, tht) = (40.0f32, 22.0f32);
            let tx = right - tw;
            let ty = y + (rh - tht) / 2.0;
            let on = self.toggle_get(field);
            if let Some(cv) = cv {
                let hov = hover_id.is_some_and(|(id, _)| id == Id::F(field));
                cv.fill_round(tx * s, sy(ty), tw * s, tht * s, tht / 2.0 * s, if on { th.accent } else { th.off_track });
                let kr = if hov { 8.0 } else { 7.0 };
                let kx = if on { tx + tw - 11.0 } else { tx + 11.0 };
                cv.fill_circle(kx * s, sy(ty + tht / 2.0), kr * s, if on { th.on_accent } else { th.knob_off });
                if self.kb_nav && self.focus == Some(Id::F(field)) {
                    ring(cv, &th, tx * s, sy(ty), tw * s, tht * s, tht / 2.0 * s);
                }
            }
            hits.push(Hit { x: tx * s, y: ty * s, w: tw * s, h: tht * s, id: Id::F(field), seg: None });
            // The whole row label area also toggles.
            hits.push(Hit { x: left * s, y: y * s, w: (tx - left - 8.0) * s, h: rh * s, id: Id::F(field), seg: None });
            if field == Field::Macros {
                self.draw_button(cv, hits, s, tx - 12.0 - 72.0, y + (rh - 30.0) / 2.0, 72.0, 30.0, self.strs.edit_macros, Btn::EditMacros, hover_id, scroll);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_button(
        &self,
        cv: Option<&Canvas>,
        hits: &mut Vec<Hit>,
        s: f32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        id: Btn,
        hover_id: Option<(Id, Option<usize>)>,
        scroll: f32,
    ) {
        let th = self.theme;
        let sy = |v: f32| (v - scroll / s) * s;
        if let Some(cv) = cv {
            let hov = hover_id.is_some_and(|(i, _)| i == Id::B(id));
            cv.fill_round(x * s, sy(y), w * s, h * s, 8.0 * s, th.card);
            if hov {
                cv.fill_round(x * s, sy(y), w * s, h * s, 8.0 * s, th.hover);
            }
            cv.stroke_round(x * s, sy(y), w * s, h * s, 8.0 * s, 1.0, th.field);
            cv.text(label, x * s, sy(y), w * s, h * s, 13.0 * s, Face::Regular, th.text, Align::Center);
            if self.kb_nav && self.focus == Some(Id::B(id)) {
                ring(cv, &th, x * s, sy(y), w * s, h * s, 8.0 * s);
            }
        }
        hits.push(Hit { x: x * s, y: y * s, w: w * s, h: h * s, id: Id::B(id), seg: None });
    }
}
