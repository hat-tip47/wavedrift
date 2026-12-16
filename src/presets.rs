//! The eight factory presets the numbered buttons start with, and helpers
//! for capturing and recalling them. Every sound here is original.

use crate::params::{Preset, PresetBank, WdParams, NOT_IN_PRESETS};
use nih_plug::prelude::*;
use std::collections::HashMap;

/// Every setting a preset stores, by id.
pub fn preset_params(params: &WdParams) -> Vec<(String, ParamPtr)> {
    params
        .param_map()
        .into_iter()
        .filter(|(id, _, _)| !NOT_IN_PRESETS.contains(&id.as_str()))
        .map(|(id, ptr, _)| (id, ptr))
        .collect()
}

/// The current settings as a preset.
pub fn capture(params: &WdParams, name: &str) -> Preset {
    let values = preset_params(params)
        .into_iter()
        .map(|(id, ptr)| (id, unsafe { ptr.unmodulated_normalized_value() }))
        .collect();
    Preset { name: name.to_string(), values }
}

/// Default settings with some changed, given as real values (enum choices
/// and on/off by number, counting from 0).
fn make(params: &WdParams, name: &str, changes: &[(&str, f32)]) -> Preset {
    let map: HashMap<String, ParamPtr> = preset_params(params).into_iter().collect();
    let mut values: HashMap<String, f32> =
        map.iter().map(|(id, ptr)| (id.clone(), unsafe { ptr.default_normalized_value() })).collect();
    for (id, plain) in changes {
        let ptr = map.get(*id).unwrap_or_else(|| panic!("preset {name}: no setting called {id}"));
        values.insert(id.to_string(), unsafe { ptr.preview_normalized(*plain) });
    }
    Preset { name: name.to_string(), values }
}

pub fn factory(p: &WdParams) -> PresetBank {
    let slots = vec![
        make(p, "Slow Bloom", &[
            ("atk", 1500.0), ("rel", 4000.0), ("sglide", 8000.0), ("cutoff", 3000.0),
            ("heads", 4.0), ("spray", 0.3), ("jitter", 0.2), ("revmix", 0.45), ("revdecay", 6.0),
        ]),
        make(p, "Glass Keys", &[
            ("atk", 4.0), ("dec", 900.0), ("sus", 0.3), ("rel", 1200.0),
            ("cutoff", 2500.0), ("fenv", 0.45), ("fdec", 500.0), ("fsus", 0.1),
            ("heads", 2.0), ("jitter", 0.1), ("spray", 0.1), ("b_oct", 1.0), ("revmix", 0.25),
        ]),
        make(p, "Night Drift", &[
            ("a_mode", 1.0), ("b_mode", 1.0), ("a_window", 1200.0), ("b_window", 2500.0),
            ("a_drift", 0.02), ("b_drift", -0.03), ("jitter", 0.45), ("jrate", 1.5),
            ("atk", 2000.0), ("rel", 6000.0), ("revmix", 0.55), ("revdecay", 9.0),
            ("echomix", 0.3), ("flgmix", 0.25),
        ]),
        make(p, "Deep Root", &[
            ("vmode", 1.0), ("glide", 80.0), ("a_oct", -1.0), ("b_oct", -1.0), ("b_fine", 0.0),
            ("poles", 2.0), ("cutoff", 600.0), ("reso", 0.3), ("fenv", 0.5), ("fdec", 350.0),
            ("atk", 3.0), ("rel", 200.0), ("heads", 1.0), ("jitter", 0.05), ("spray", 0.05),
            ("drv", 0.4), ("drvmix", 0.4), ("revmix", 0.08), ("echomix", 0.0),
        ]),
        make(p, "Lead Ribbon", &[
            ("vmode", 1.0), ("glide", 150.0), ("atk", 10.0), ("rel", 400.0),
            ("cutoff", 4500.0), ("reso", 0.35), ("b_oct", 1.0), ("b_fine", 0.1), ("heads", 2.0),
            ("drvmix", 0.3), ("echomix", 0.3), ("echosync", 3.0), ("revmix", 0.2),
        ]),
        make(p, "Frozen Points", &[
            ("scanmode", 1.0), ("ptmotion", 1.0), ("ptrate", 1.0), ("ptglide", 120.0),
            ("jitter", 0.35), ("atk", 400.0), ("rel", 3000.0), ("revmix", 0.4), ("echomix", 0.25),
        ]),
        make(p, "Step Machine", &[
            ("scanmode", 1.0), ("ptmotion", 2.0), ("ptrate", 0.0), ("points", 16.0),
            ("atk", 2.0), ("dec", 250.0), ("sus", 0.5), ("rel", 300.0),
            ("cutoff", 3500.0), ("fenv", 0.3), ("echomix", 0.25), ("revmix", 0.2),
        ]),
        make(p, "Key Mosaic", &[
            ("scanmode", 1.0), ("ptmotion", 3.0), ("points", 12.0), ("a_mode", 1.0), ("a_window", 300.0),
            ("ring", 0.25), ("flgmix", 0.3), ("atk", 50.0), ("rel", 1500.0), ("revmix", 0.35),
        ]),
    ];
    PresetBank { active: 0, slots }
}
