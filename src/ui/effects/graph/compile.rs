//! A composed material shader made into WGSL: HLSL through glslang to SPIR-V, read by naga and written out as WGSL,
//! with what each resource is bound as.

use glslang::{Compiler, CompilerOptions, ShaderInput, ShaderOptions, ShaderSource, ShaderStage, SourceLanguage, Target};

/// One shader of a material, as WGSL.
#[derive(Debug, Clone)]
pub struct Compiled {
    pub wgsl: String,
    /// Each resource the entry point uses: its name, group and binding.
    pub bindings: Vec<Binding>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub name: String,
    pub group: u32,
    pub binding: u32,
    pub kind: BindingKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BindingKind {
    Uniform,
    Storage { read_only: bool },
    Texture { cube: bool, depth: bool, uint: bool },
    Sampler { comparison: bool },
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Vertex,
    Pixel,
    Compute,
}

/// Compiles `hlsl` as one stage, entry point `entry`, with `STAGE_VERTEX`, `STAGE_PIXEL` or `STAGE_COMPUTE` defined.
pub fn compile(hlsl: &str, stage: Stage, entry: &str) -> Result<Compiled, String> {
    let compiler = Compiler::acquire().ok_or("glslang is not available")?;
    let options = CompilerOptions {
        source_language: SourceLanguage::HLSL,
        target: Target::Vulkan { version: glslang::VulkanVersion::Vulkan1_1, spirv_version: glslang::SpirvVersion::SPIRV1_3 },
        ..Default::default()
    };
    let (kind, define) = match stage {
        Stage::Vertex => (ShaderStage::Vertex, "STAGE_VERTEX"),
        Stage::Pixel => (ShaderStage::Fragment, "STAGE_PIXEL"),
        Stage::Compute => (ShaderStage::Compute, "STAGE_COMPUTE"),
    };
    let source = ShaderSource::from(format!("#define {define} 1\n{hlsl}"));
    let input = ShaderInput::new(&source, kind, &options, None::<&[(&str, Option<&str>)]>, None).map_err(|e| format!("{e:?}"))?;
    let mut builder = glslang::Shader::new(&compiler, input);
    builder.entry_point("main");
    builder.source_entry_point(entry);
    builder.options(ShaderOptions::AUTO_MAP_BINDINGS | ShaderOptions::AUTO_MAP_LOCATIONS);
    let shader = builder.parse().map_err(|e| format!("{e}"))?;
    let spirv = shader.compile().map_err(|e| format!("{e}"))?;
    from_spirv(&spirv)
}

/// SPIR-V read by naga, checked and written as WGSL.
pub fn from_spirv(words: &[u32]) -> Result<Compiled, String> {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    // The template's clip space is already wgpu's, y up, as the program's own shaders have it: naga is not to flip it as
    // it would Vulkan's.
    let options = naga::front::spv::Options { adjust_coordinate_space: false, ..Default::default() };
    let module = naga::front::spv::parse_u8_slice(&bytes, &options).map_err(|e| format!("SPIR-V: {e}"))?;
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .map_err(|e| format!("naga: {}", e.emit_to_string("")))?;
    let wgsl = naga::back::wgsl::write_string(&module, &info, naga::back::wgsl::WriterFlags::empty()).map_err(|e| format!("WGSL: {e}"))?;
    let mut bindings = Vec::new();
    let entry = info.get_entry_point(0);
    for (handle, var) in module.global_variables.iter() {
        let Some(at) = &var.binding else { continue };
        if entry[handle].is_empty() {
            continue;
        }
        let kind = match var.space {
            naga::AddressSpace::Uniform => BindingKind::Uniform,
            naga::AddressSpace::Storage { access } => BindingKind::Storage { read_only: !access.contains(naga::StorageAccess::STORE) },
            naga::AddressSpace::Handle => match &module.types[var.ty].inner {
                naga::TypeInner::Image { dim, class, .. } => BindingKind::Texture {
                    cube: *dim == naga::ImageDimension::Cube,
                    depth: matches!(class, naga::ImageClass::Depth { .. }),
                    uint: matches!(class, naga::ImageClass::Sampled { kind: naga::ScalarKind::Uint, .. }),
                },
                naga::TypeInner::Sampler { comparison } => BindingKind::Sampler { comparison: *comparison },
                _ => BindingKind::Other,
            },
            _ => BindingKind::Other,
        };
        // A constant buffer's block is known by its type's name.
        let name = var.name.clone().filter(|n| !n.is_empty()).or_else(|| module.types[var.ty].name.clone()).unwrap_or_default();
        bindings.push(Binding { name, group: at.group, binding: at.binding, kind });
    }
    bindings.sort_by_key(|b| (b.group, b.binding));
    Ok(Compiled { wgsl, bindings })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hlsl_shader_comes_out_as_wgsl_with_its_bindings() {
        let hlsl = r#"
            [[vk::binding(3, 2)]] cbuffer Slots { float4 slots[2]; };
            [[vk::binding(4, 2)]] Texture2D tex;
            [[vk::binding(5, 2)]] SamplerState samp;
            static float4 kept;
            struct PsIn { float4 position : SV_Position; [[vk::location(0)]] float2 uv : TEXCOORD0; };
            float4 ps_main(PsIn i) : SV_Target0
            {
                kept = slots[1];
                return tex.Sample(samp, i.uv) * kept + ddx(i.uv.x);
            }
        "#;
        let out = compile(hlsl, Stage::Pixel, "ps_main").unwrap();
        assert!(out.wgsl.contains("@fragment"), "{}", out.wgsl);
        let names: Vec<(&str, u32, u32)> = out.bindings.iter().map(|b| (b.name.as_str(), b.group, b.binding)).collect();
        assert!(names.contains(&("tex", 2, 4)), "{names:?}");
        assert!(names.contains(&("samp", 2, 5)), "{names:?}");
        assert!(out.bindings.iter().any(|b| b.group == 2 && b.binding == 3 && b.kind == BindingKind::Uniform), "{:?}", out.bindings);
    }

    #[test]
    fn a_bad_shader_says_why() {
        let err = compile("float4 ps_main() : SV_Target0 { return undefined_thing; }", Stage::Pixel, "ps_main").unwrap_err();
        assert!(err.contains("undefined_thing"), "{err}");
    }
}
