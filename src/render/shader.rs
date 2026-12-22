//! Builds WGSL from the shader library, which WGSL itself cannot do: one file pulls in another, and switches pick variants.
//!
//! The directives, each alone on its line:
//! - `#include "name"` puts the library file `name` here, once per shader however often it is asked for.
//! - `#define NAME` turns a switch on for the rest of the shader; the caller turns switches on too.
//! - `#ifdef NAME`, `#ifndef NAME`, `#else`, `#endif` keep or drop the lines between them.
//!
//! Lines keep their place in the output, dropped ones as blanks, so an error naga reports in a file
//! points at the same line in the composed text as long as the file pulls nothing in above it.

use std::collections::BTreeSet;

/// Every WGSL file the renderer draws with, by the name `#include` and [`compose`] use.
pub const LIBRARY: &[(&str, &str)] = &[
    ("colour", include_str!("shaders/colour.wgsl")),
    ("screen", include_str!("shaders/screen.wgsl")),
    ("shadow_lookup", include_str!("shaders/shadow_lookup.wgsl")),
    ("frame", include_str!("shaders/frame.wgsl")),
    ("material", include_str!("shaders/material.wgsl")),
    ("lighting", include_str!("shaders/lighting.wgsl")),
    ("scene_light", include_str!("shaders/scene_light.wgsl")),
    ("skin", include_str!("shaders/skin.wgsl")),
    ("mesh", include_str!("shaders/mesh.wgsl")),
    ("shadow", include_str!("shaders/shadow.wgsl")),
    ("ground", include_str!("shaders/ground.wgsl")),
    ("backdrop", include_str!("shaders/backdrop.wgsl")),
    ("present", include_str!("shaders/present.wgsl")),
    ("effect_composite", include_str!("shaders/effect_composite.wgsl")),
    ("effect", include_str!("shaders/effect.wgsl")),
    ("particle", include_str!("shaders/particle.wgsl")),
    ("decal", include_str!("shaders/decal.wgsl")),
    ("occlusion", include_str!("shaders/occlusion.wgsl")),
    ("probe", include_str!("shaders/probe.wgsl")),
    ("bloom", include_str!("shaders/bloom.wgsl")),
    ("particle_flight", include_str!("shaders/particle_flight.wgsl")),
    ("particle_sim", include_str!("shaders/particle_sim.wgsl")),
    ("particle_pool", include_str!("shaders/particle_pool.wgsl")),
    ("particle_sort", include_str!("shaders/particle_sort.wgsl")),
];

/// Shaders the renderer compiles on their own, as opposed to files only ever pulled into others.
#[cfg(test)]
pub const ENTRY_POINTS: &[&str] = &["mesh", "shadow", "ground", "backdrop", "present", "effect", "effect_composite", "particle_sim", "particle_pool", "particle_sort", "decal", "occlusion", "bloom", "probe"];

fn source(name: &str) -> Option<&'static str> {
    LIBRARY.iter().find(|(n, _)| *n == name).map(|(_, text)| *text)
}

/// The WGSL for library file `name` with its includes pulled in and the switches in `defines` on.
pub fn compose(name: &str, defines: &[&str]) -> Result<String, String> {
    let mut defined: BTreeSet<String> = defines.iter().map(|d| d.to_string()).collect();
    let mut included = BTreeSet::new();
    let mut out = String::new();
    expand(name, &mut defined, &mut included, &mut out, &mut Vec::new())?;
    Ok(out)
}

fn expand(name: &str, defined: &mut BTreeSet<String>, included: &mut BTreeSet<String>, out: &mut String, chain: &mut Vec<String>) -> Result<(), String> {
    if chain.iter().any(|c| c == name) {
        return Err(format!("shader \"{}\" includes itself through {}", name, chain.join(" -> ")));
    }
    if !included.insert(name.to_string()) {
        return Ok(());
    }
    let text = source(name).ok_or_else(|| format!("no shader named \"{}\"", name))?;
    chain.push(name.to_string());
    // One entry per open #ifdef: whether its lines are kept, and whether it has passed its #else.
    let mut open: Vec<(bool, bool)> = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let at = || format!("{}:{}", name, number + 1);
        let keeping = open.iter().all(|(keep, _)| *keep);
        let trimmed = line.trim();
        let Some(directive) = trimmed.strip_prefix('#') else {
            if keeping {
                out.push_str(line);
            }
            out.push('\n');
            continue;
        };
        let (word, rest) = directive.split_once(char::is_whitespace).map_or((directive, ""), |(w, r)| (w, r.trim()));
        match word {
            "ifdef" | "ifndef" => {
                let set = defined.contains(switch_name(rest, &at)?);
                open.push((set == (word == "ifdef"), false));
            }
            "else" => {
                let top = open.last_mut().ok_or_else(|| format!("{}: #else without #ifdef", at()))?;
                if top.1 {
                    return Err(format!("{}: a second #else", at()));
                }
                *top = (!top.0, true);
            }
            "endif" => {
                open.pop().ok_or_else(|| format!("{}: #endif without #ifdef", at()))?;
            }
            "define" if keeping => {
                defined.insert(switch_name(rest, &at)?.to_string());
            }
            "include" if keeping => {
                let file = rest.strip_prefix('"').and_then(|r| r.strip_suffix('"')).ok_or_else(|| format!("{}: #include wants a \"name\"", at()))?;
                expand(file, defined, included, out, chain)?;
            }
            "define" | "include" => {}
            _ => return Err(format!("{}: unknown directive #{}", at(), word)),
        }
        if !matches!(word, "include") || !keeping {
            out.push('\n');
        }
    }
    if !open.is_empty() {
        return Err(format!("{}: {} #ifdef left open", name, open.len()));
    }
    chain.pop();
    Ok(())
}

fn switch_name<'a>(rest: &'a str, at: &dyn Fn() -> String) -> Result<&'a str, String> {
    match rest.split_whitespace().collect::<Vec<_>>()[..] {
        [one] if one.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => Ok(one),
        _ => Err(format!("{}: a switch is one name, not \"{}\"", at(), rest)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, defines: &[&str]) -> Result<(), String> {
        let text = compose(name, defines)?;
        let module = naga::front::wgsl::parse_str(&text).map_err(|e| e.emit_to_string(&text))?;
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
            .validate(&module)
            .map(|_| ())
            .map_err(|e| e.emit_to_string(&text))
    }

    /// Every shader and every variant the renderer builds parses and validates, so a mistake shows here and not as a blank preview.
    #[test]
    fn every_shader_compiles_in_every_variant() {
        for name in ENTRY_POINTS {
            check(name, &[]).unwrap_or_else(|e| panic!("{}:\n{}", name, e));
        }
        check("present", &["TARGET_SRGB"]).unwrap_or_else(|e| panic!("present (sRGB):\n{}", e));
        for name in ["mesh", "shadow"] {
            check(name, &["SKINNED"]).unwrap_or_else(|e| panic!("{} (skinned):\n{}", name, e));
        }
        for defines in [&["MODEL"][..], &["MULTISAMPLED"], &["MODEL", "MULTISAMPLED"], &["FLOWN"], &["FLOWN", "MULTISAMPLED"], &["FLOWN", "LOW_RES"], &["FLOWN", "LOW_RES", "MULTISAMPLED"]] {
            check("effect", defines).unwrap_or_else(|e| panic!("effect {:?}:\n{}", defines, e));
        }
        for defines in [&["MULTISAMPLED"][..], &["MULTIPLY"], &["MULTIPLY", "MULTISAMPLED"]] {
            check("decal", defines).unwrap_or_else(|e| panic!("decal {:?}:\n{}", defines, e));
        }
        check("effect_composite", &["MULTISAMPLED"]).unwrap_or_else(|e| panic!("effect_composite (multisampled):\n{}", e));
        check("occlusion", &["MULTISAMPLED"]).unwrap_or_else(|e| panic!("occlusion (multisampled):\n{}", e));
    }

    #[test]
    fn a_file_included_twice_appears_once() {
        let text = compose("mesh", &[]).unwrap();
        assert_eq!(text.matches("fn tonemap(").count(), 1);
    }

    #[test]
    fn switches_pick_the_lines_they_guard() {
        let plain = compose("present", &[]).unwrap();
        let srgb = compose("present", &["TARGET_SRGB"]).unwrap();
        assert!(plain.contains("encode_display(c)") && !srgb.contains("encode_display(c)"));
    }
}
