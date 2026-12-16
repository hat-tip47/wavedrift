//! Stage 1 window: plain sliders in two columns. A designed interface comes
//! in stage 4.

use crate::params::{OscParams, ScanMode, Source, WdParams};
use crate::sample::{Sample, SampleSlot};
use nih_plug::prelude::*;
use nih_plug_egui::{create_egui_editor, egui, widgets::ParamSlider};
use parking_lot::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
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

pub fn create(
    params: Arc<WdParams>,
    slot: Arc<SampleSlot>,
    sample_name: Arc<RwLock<String>>,
    loaded_flag: Arc<AtomicBool>,
) -> Option<Box<dyn Editor>> {
    let dialog_open = Arc::new(AtomicBool::new(false));

    create_egui_editor(
        params.editor_state.clone(),
        (),
        |_, _| {},
        move |ctx, setter, _| {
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

                egui::ScrollArea::vertical().show(ui, |ui| {
                    let p = &params;
                    ui.columns(3, |cols| {
                        osc_section(&mut cols[0], setter, "Oscillator A", &p.osc_a);
                        osc_section(&mut cols[0], setter, "Oscillator B", &p.osc_b);
                        cols[0].add_space(6.0);
                        cols[0].strong("Interaction");
                        rows!(&mut cols[0], setter, "mix", [&p.ring, &p.feedback, &p.width]);

                        let c = &mut cols[1];
                        c.add_space(6.0);
                        c.strong("Scan Points");
                        rows!(c, setter, "points", [&p.scan_mode, &p.points, &p.point, &p.point_glide]);
                        // One button per point: click to jump there.
                        let n = p.points.value();
                        let current = p.point.value();
                        egui::Grid::new("ptbtns").spacing([3.0, 3.0]).show(c, |ui| {
                            for i in 1..=n {
                                let on = i == current && p.scan_mode.value() == ScanMode::Points;
                                let b = egui::Button::new(format!("{i}")).min_size(egui::vec2(28.0, 22.0)).selected(on);
                                if ui.add(b).clicked() {
                                    if p.scan_mode.value() != ScanMode::Points {
                                        setter.begin_set_parameter(&p.scan_mode);
                                        setter.set_parameter(&p.scan_mode, ScanMode::Points);
                                        setter.end_set_parameter(&p.scan_mode);
                                    }
                                    setter.begin_set_parameter(&p.point);
                                    setter.set_parameter(&p.point, i);
                                    setter.end_set_parameter(&p.point);
                                }
                                if i % 8 == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                        c.add_space(6.0);
                        c.strong("Grain & Motion");
                        rows!(c, setter, "grain", [
                            &p.heads, &p.spray, &p.jitter, &p.jitter_rate, &p.scan_glide, &p.scan_curve
                        ]);
                        c.add_space(6.0);
                        c.strong("Voice");
                        rows!(c, setter, "voice", [&p.voice_mode, &p.glide]);
                        c.add_space(6.0);
                        c.strong("Filter");
                        rows!(c, setter, "filter", [
                            &p.poles, &p.cutoff, &p.resonance, &p.filter_env, &p.filter_key, &p.filter_vel
                        ]);
                        c.add_space(6.0);
                        c.strong("Filter Envelope");
                        rows!(c, setter, "fenv", [&p.f_attack, &p.f_decay, &p.f_sustain, &p.f_release]);
                        c.add_space(6.0);
                        c.strong("Amp Envelope");
                        rows!(c, setter, "aenv", [&p.attack, &p.decay, &p.sustain, &p.release]);

                        let c = &mut cols[2];
                        c.add_space(6.0);
                        c.strong("Drive");
                        rows!(c, setter, "drive", [&p.drive, &p.drive_tone, &p.drive_mix]);
                        c.add_space(6.0);
                        c.strong("Flanger");
                        rows!(c, setter, "flg", [&p.flg_rate, &p.flg_depth, &p.flg_fb, &p.flg_mix]);
                        c.add_space(6.0);
                        c.strong("Echo");
                        rows!(c, setter, "echo", [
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
