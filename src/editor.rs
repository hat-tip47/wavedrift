//! Stage 1 window: plain sliders in two columns. A designed interface comes
//! in stage 4.

use crate::params::{OscParams, PointMotion, ScanMode, Source, WdParams};
use crate::presets;
use crate::sample::{Sample, SampleSlot};
use nih_plug::prelude::*;
use nih_plug_egui::{create_egui_editor, egui, widgets::ParamSlider};
use parking_lot::RwLock;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};
use std::sync::Arc;

const SLIDER_W: f32 = 200.0;

macro_rules! rows {
    ($ui:expr, $setter:expr, $id:expr, [$($p:expr),* $(,)?]) => {
        egui::Grid::new($id).num_columns(2).spacing([10.0, 3.0]).show($ui, |ui| {
            $(
                ui.label($p.name());
                ui.add(ParamSlider::for_param($p, $setter).with_width(SLIDER_W));
                ui.end_row();
            )*
        });
    };
}

fn osc_section(ui: &mut egui::Ui, setter: &ParamSetter, title: &str, o: &OscParams) {
    ui.add_space(6.0);
    ui.strong(title);
    rows!(ui, setter, title, [&o.mode, &o.octave, &o.fine, &o.tone_window, &o.window, &o.shape, &o.position, &o.target, &o.drift, &o.level]);
}

/// A preset change in progress: each setting slides from `from` to `to`.
struct Morph {
    items: Vec<(ParamPtr, f32, f32)>,
    start: Instant,
    secs: f32,
}

#[derive(Default)]
struct UiState {
    morph: Option<Morph>,
    save_armed: bool,
}

fn finish_morph(setter: &ParamSetter, m: Morph) {
    for (ptr, _, to) in m.items {
        unsafe {
            setter.raw_context.raw_set_parameter_normalized(ptr, to);
            setter.raw_context.raw_end_set_parameter(ptr);
        }
    }
}

/// Start sliding every setting to preset `slot`.
fn recall(params: &WdParams, setter: &ParamSetter, st: &mut UiState, slot: usize) {
    if let Some(m) = st.morph.take() {
        finish_morph(setter, m);
    }
    let mut bank = params.presets.write().unwrap();
    let Some(preset) = bank.slots.get(slot).cloned() else { return };
    bank.active = slot;
    drop(bank);

    let items: Vec<_> = presets::preset_params(params)
        .into_iter()
        .filter_map(|(id, ptr)| {
            let to = *preset.values.get(&id)?;
            let from = unsafe { ptr.unmodulated_normalized_value() };
            ((from - to).abs() > 1e-6).then_some((ptr, from, to))
        })
        .collect();
    for (ptr, _, _) in &items {
        unsafe { setter.raw_context.raw_begin_set_parameter(*ptr) };
    }
    let m = Morph { items, start: Instant::now(), secs: params.morph_time.value() * 0.001 };
    if m.secs <= 0.0 {
        finish_morph(setter, m);
    } else {
        st.morph = Some(m);
    }
}

/// Move an in-progress morph along; true while it is still going.
fn step_morph(setter: &ParamSetter, st: &mut UiState) -> bool {
    let Some(m) = &st.morph else { return false };
    let t = m.start.elapsed().as_secs_f32() / m.secs;
    if t >= 1.0 {
        finish_morph(setter, st.morph.take().unwrap());
        return false;
    }
    let e = t * t * (3.0 - 2.0 * t); // ease in and out
    for (ptr, from, to) in &m.items {
        unsafe { setter.raw_context.raw_set_parameter_normalized(*ptr, from + (to - from) * e) };
    }
    true
}

fn set<P: Param>(setter: &ParamSetter, p: &P, v: P::Plain) {
    setter.begin_set_parameter(p);
    setter.set_parameter(p, v);
    setter.end_set_parameter(p);
}

fn preset_bar(ui: &mut egui::Ui, params: &WdParams, setter: &ParamSetter, st: &mut UiState) {
    ui.horizontal(|ui| {
        ui.strong("Presets");
        let (active, names): (usize, Vec<String>) = {
            let b = params.presets.read().unwrap();
            (b.active, b.slots.iter().map(|p| p.name.clone()).collect())
        };
        for (i, name) in names.iter().enumerate() {
            let label = format!("{} {}", i + 1, name);
            let btn = egui::Button::new(label).min_size(egui::vec2(104.0, 26.0)).selected(i == active);
            let r = ui.add(btn).on_hover_text("Click: switch to this sound.  Right-click: save the current sound here.");
            if (r.clicked() && st.save_armed) || r.secondary_clicked() {
                let mut b = params.presets.write().unwrap();
                b.slots[i] = presets::capture(params, name);
                b.active = i;
                st.save_armed = false;
            } else if r.clicked() {
                recall(params, setter, st, i);
            }
        }
        let save = egui::Button::new(if st.save_armed { "Pick a slot…" } else { "Save to…" }).selected(st.save_armed);
        if ui.add(save).on_hover_text("Then click a numbered slot to store the current sound there").clicked() {
            st.save_armed = !st.save_armed;
        }
    });
    ui.horizontal(|ui| {
        ui.label("Morph Time");
        ui.add(ParamSlider::for_param(&params.morph_time, setter).with_width(160.0));
        ui.add_space(16.0);
        ui.label("Name");
        let mut b = params.presets.write().unwrap();
        let a = b.active;
        if let Some(p) = b.slots.get_mut(a) {
            ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(140.0));
        }
        drop(b);
        ui.add_space(16.0);
        if ui.button("Restore factory presets").clicked() {
            *params.presets.write().unwrap() = presets::factory(params);
        }
    });
}

/// The Scan Points dial: the sound split into slices round a circle. Click a
/// slice to jump there; the lit slice is the one playing now.
fn point_dial(ui: &mut egui::Ui, params: &WdParams, setter: &ParamSetter, playing: i32) {
    let size = 190.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let painter = ui.painter_at(rect);
    let c = rect.center();
    let (r_out, r_in) = (size * 0.48, size * 0.24);
    let n = params.points.value();
    let chosen = params.point.value().min(n);
    let angle = |i: f32| -std::f32::consts::FRAC_PI_2 + i / n as f32 * std::f32::consts::TAU;
    let at = |a: f32, r: f32| c + egui::vec2(a.cos(), a.sin()) * r;

    for i in 0..n {
        let (a0, a1) = (angle(i as f32), angle(i as f32 + 1.0));
        let steps = 12;
        let mut pts = Vec::with_capacity(steps * 2 + 2);
        for k in 0..=steps {
            pts.push(at(a0 + (a1 - a0) * k as f32 / steps as f32, r_out));
        }
        for k in (0..=steps).rev() {
            pts.push(at(a0 + (a1 - a0) * k as f32 / steps as f32, r_in));
        }
        let fill = if i + 1 == playing {
            egui::Color32::from_rgb(90, 190, 255)
        } else if i + 1 == chosen {
            egui::Color32::from_rgb(55, 85, 120)
        } else {
            egui::Color32::from_gray(if i % 2 == 0 { 48 } else { 58 })
        };
        painter.add(egui::Shape::convex_polygon(pts, fill, egui::Stroke::new(1.0, egui::Color32::from_gray(20))));
        let mid = at((a0 + a1) * 0.5, (r_out + r_in) * 0.5);
        let text_col = if i + 1 == playing { egui::Color32::BLACK } else { egui::Color32::from_gray(210) };
        painter.text(mid, egui::Align2::CENTER_CENTER, format!("{}", i + 1), egui::FontId::proportional(13.0), text_col);
    }
    let centre = if playing > 0 { format!("{playing}") } else { "off".into() };
    painter.text(c, egui::Align2::CENTER_CENTER, centre, egui::FontId::proportional(24.0), egui::Color32::WHITE);

    if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let d = pos - c;
            if d.length() > r_in * 0.8 {
                let a = (d.y.atan2(d.x) + std::f32::consts::FRAC_PI_2).rem_euclid(std::f32::consts::TAU);
                let i = (a / std::f32::consts::TAU * n as f32) as i32 % n + 1;
                if params.scan_mode.value() != ScanMode::Points {
                    set(setter, &params.scan_mode, ScanMode::Points);
                }
                if params.point_motion.value() != PointMotion::Manual {
                    set(setter, &params.point_motion, PointMotion::Manual);
                }
                set(setter, &params.point, i);
            }
        }
    }
}

pub fn create(
    params: Arc<WdParams>,
    slot: Arc<SampleSlot>,
    sample_name: Arc<RwLock<String>>,
    loaded_flag: Arc<AtomicBool>,
    shown_point: Arc<AtomicI32>,
) -> Option<Box<dyn Editor>> {
    let dialog_open = Arc::new(AtomicBool::new(false));

    create_egui_editor(
        params.editor_state.clone(),
        UiState::default(),
        |_, _| {},
        move |ctx, setter, st| {
            if step_morph(setter, st) {
                ctx.request_repaint();
            }
            let playing = shown_point.load(Ordering::Relaxed);
            if playing > 0 {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
            // A file finished loading: switch the source to it.
            if loaded_flag.swap(false, Ordering::Relaxed) {
                setter.begin_set_parameter(&params.source);
                setter.set_parameter(&params.source, Source::User);
                setter.end_set_parameter(&params.source);
            }

            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Wavedrift");
                    ui.add_space(20.0);
                    ui.label("Source");
                    ui.add(ParamSlider::for_param(&params.source, setter).with_width(140.0));
                    let busy = dialog_open.load(Ordering::Relaxed);
                    if ui.add_enabled(!busy, egui::Button::new("Load sample…")).clicked() {
                        open_file_dialog(&params, &slot, &sample_name, &dialog_open, &loaded_flag);
                    }
                });
                let name = sample_name.read();
                if !name.is_empty() {
                    ui.label(format!("Your sample: {name}"));
                }
                drop(name);
                ui.separator();
                preset_bar(ui, &params, setter, st);
                ui.separator();

                egui::ScrollArea::vertical().show(ui, |ui| {
                    let p = &params;
                    ui.columns(3, |cols| {
                        osc_section(&mut cols[0], setter, "Oscillator A", &p.osc_a);
                        osc_section(&mut cols[0], setter, "Oscillator B", &p.osc_b);
                        cols[0].add_space(6.0);
                        cols[0].strong("Interaction");
                        rows!(&mut cols[0], setter, "mix", [&p.ring, &p.feedback, &p.width]);
                        cols[0].add_space(6.0);
                        cols[0].strong("Voice");
                        rows!(&mut cols[0], setter, "voice", [&p.voice_mode, &p.glide]);
                        cols[0].add_space(6.0);
                        cols[0].strong("Amp Envelope");
                        rows!(&mut cols[0], setter, "aenv", [&p.attack, &p.decay, &p.sustain, &p.release]);

                        let c = &mut cols[1];
                        c.add_space(6.0);
                        c.strong("Scan Points");
                        point_dial(c, p, setter, playing);
                        rows!(c, setter, "points", [
                            &p.scan_mode, &p.point_motion, &p.point_rate, &p.points, &p.point, &p.point_glide
                        ]);
                        c.add_space(6.0);
                        c.strong("Grain & Motion");
                        rows!(c, setter, "grain", [
                            &p.heads, &p.spray, &p.jitter, &p.jitter_rate, &p.scan_glide, &p.scan_curve
                        ]);
                        c.add_space(6.0);
                        c.strong("Filter");
                        rows!(c, setter, "filter", [
                            &p.poles, &p.cutoff, &p.resonance, &p.filter_env, &p.filter_key, &p.filter_vel
                        ]);
                        c.add_space(6.0);
                        c.strong("Filter Envelope");
                        rows!(c, setter, "fenv", [&p.f_attack, &p.f_decay, &p.f_sustain, &p.f_release]);

                        let c = &mut cols[2];
                        c.add_space(6.0);
                        c.strong("Drive");
                        rows!(c, setter, "drive", [&p.drive, &p.drive_tone, &p.drive_mix]);
                        c.add_space(6.0);
                        c.strong("Flanger");
                        rows!(c, setter, "flg", [&p.flg_rate, &p.flg_depth, &p.flg_fb, &p.flg_mix]);
                        c.add_space(6.0);
                        c.strong("Delay");
                        rows!(c, setter, "delay", [
                            &p.echo_sync, &p.echo_ms, &p.echo_fb, &p.echo_damp, &p.echo_pingpong, &p.echo_mix
                        ]);
                        c.add_space(6.0);
                        c.strong("Reverb");
                        rows!(c, setter, "rev", [&p.rev_size, &p.rev_decay, &p.rev_damp, &p.rev_mix]);
                        c.add_space(6.0);
                        c.strong("Output");
                        rows!(c, setter, "out", [&p.gain]);
                    });
                });
            });
        },
    )
}

/// Opens the desktop's file picker on a background thread, loads the WAV
/// there, then hands it to the audio thread.
fn open_file_dialog(
    params: &Arc<WdParams>,
    slot: &Arc<SampleSlot>,
    sample_name: &Arc<RwLock<String>>,
    dialog_open: &Arc<AtomicBool>,
    loaded_flag: &Arc<AtomicBool>,
) {
    dialog_open.store(true, Ordering::Relaxed);
    let (slot, name, path_store, open, loaded) = (
        slot.clone(),
        sample_name.clone(),
        params.sample_path.clone(),
        dialog_open.clone(),
        loaded_flag.clone(),
    );

    std::thread::spawn(move || {
        // Re-enable the button when this thread ends, even if it fails.
        struct Reopen(Arc<AtomicBool>);
        impl Drop for Reopen {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Relaxed);
            }
        }
        let _reopen = Reopen(open);

        let mut dialog = rfd::FileDialog::new().set_title("Load sample").add_filter("WAV audio", &["wav", "WAV"]);
        if let Ok(home) = std::env::var("HOME") {
            let lib = std::path::Path::new(&home).join(".BitwigStudio/installed-packages");
            if lib.is_dir() {
                dialog = dialog.set_directory(lib);
            }
        }

        if let Some(file) = dialog.pick_file() {
            match Sample::load(&file) {
                Ok(s) => {
                    *name.write() = s.name.clone();
                    if let Ok(mut p) = path_store.write() {
                        *p = s.path.clone();
                    }
                    slot.publish(s);
                    loaded.store(true, Ordering::Relaxed);
                }
                Err(e) => *name.write() = format!("Couldn't load that file: {e}"),
            }
        }
    });
}
