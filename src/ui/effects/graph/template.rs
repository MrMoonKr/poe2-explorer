//! The shader around a material's graphs when it draws particles: this program's own code, standing in for the
//! engine's particle draw. It reads each particle as the pool lays it out, fills the extension points the engine fills
//! (`ParticlesRender::VertexParticlePhase` and the rest), runs the graphs' stages in order with the card built between
//! them, and writes the pixel's colour from the surface the graphs leave.
//!
//! Spaces, as the graphs use them: `VertexPosition` starts as the card's corner in the particle's own space, in
//! centimetres (the corner times the particle's scale), so `LocalTransform` offsets are in centimetres too. After
//! `LocalTransform` the template turns it to face the camera and moves it to the particle, and from `WorldTransform` on
//! it is in the world. `VertexProjectedPosition` is in clip space from `ProjectionTransform` on.
//!
//! A model particle compiled with the engine's placing graphs (`PE_ENGINE_PLACES`, see `build_model`) is not placed
//! here: its vertex stays in the model's own space through `LocalTransform`, and the face's graph and
//! `render_transform` turn, size and move it at `WorldTransform` by the particle's rotation, scale and position, as the
//! engine's own draw does.
//!
//! Groups: 0 the picture's frame (as `frame.wgsl`), 1 the particles, 2 the material (bound by name, as compiled), 3 what
//! is behind and its depth.

/// Floats one particle takes in `pe_render`, as `RenderParticle` reads them.
pub const RENDER_PARTICLE: usize = 36;

pub const RENDER: &str = r#"
struct PeFrame
{
	float4 clip[4];
	float4 light_clip[4];
	float4 eye;
	float4 key;
	float4 fill;
	float4 up;
	float4 flat_light;
	float4 ray;
	float4 across;
	float4 rise;
	float4 grid_line;
	float4 backdrop_top;
	float4 backdrop_bottom;
	float4 wire;
	float4 unclip[4];
	float4 key_light;
	float4 fill_light;
	float4 environment;
	float4 cube_turn;
	float4 occlusion;
};
[[vk::binding(0, 0)]] cbuffer PeFrameBlock { PeFrame pe_frame; };

// One particle as the pool leaves it for drawing.
struct RenderParticle
{
	// xyz where it is, w its share of its life gone.
	float4 position_phase;
	// xyz its scale (the card's half width, half height and depth), w its life in seconds.
	float4 scale_duration;
	// Its turn as a quaternion.
	float4 rotation;
	// xyz how fast it goes, w its seed.
	float4 velocity_seed;
	float4 colour;
	// x its roll, y how it faces (0 the camera, 1 along its motion, 2 the ground), z its emitter's share of its life,
	// w its run.
	float4 card;
	// x its atlas cell, y its custom data, z its inverse mass, w its size.
	float4 extra;
	// xyz the way it goes along its emitter's shape (`ParticleAlongDirection`).
	float4 along;
	// xyz its scale as a model's, a multiple of the model's own size, with its emitter's locks laid on.
	float4 model;
};
[[vk::binding(0, 1)]] StructuredBuffer<RenderParticle> pe_render;
[[vk::binding(1, 1)]] StructuredBuffer<uint> pe_order;

// Settings of the draw: x the time now, y its blend (0 alpha, 1 additive, 2 premultiplied, as `effect.wgsl`), z what
// to show instead of the colour, to look into it (see `ps_main`), w a model draw's first particle in drawing order.
struct PeDraw { float4 now; };
[[vk::binding(2, 1)]] cbuffer PeDrawBlock { PeDraw pe_draw; };

static const float2 PE_CORNERS[6] = { float2(-1, -1), float2(1, -1), float2(1, 1), float2(-1, -1), float2(1, 1), float2(-1, 1) };

float4x4 PeRows(float4 c0, float4 c1, float4 c2, float4 c3)
{
	// A WGSL matrix's columns are the rows of the matrix HLSL multiplies a row vector by.
	return float4x4(c0, c1, c2, c3);
}

float3 PeRotate(float4 q, float3 v)
{
	float3 t = 2.0f * cross(q.xyz, v);
	return v + q.w * t + cross(q.xyz, t);
}

// One of the scene's lights as the engine hands it over: a directional light (type 0) shining along `towards`
// reversed, of colour `colour`, with no shadow. ComputeDirectionalLightParams takes the light's way to the surface
// as `-light_direction`.
void PeDirectionalLight(uint index, float3 towards, float3 colour)
{
	LightInfo l = (LightInfo)0;
	l.light_matrix = float4x4(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1);
	l.light_direction = float4(-normalize(towards), 0.0f);
	l.light_color = float4(colour, 0.0f);
	l.light_type = float4(0, 0, 0, 0);
	dynamic_light_infos[index] = l;
}

void PeEngineValues()
{
	// The preview's key and fill lights as the scene's dynamic lights, which DynamicLighting goes through.
	PeDirectionalLight(0, pe_frame.key.xyz, pe_frame.key_light.rgb);
	PeDirectionalLight(1, pe_frame.fill.xyz, pe_frame.fill_light.rgb);
	num_dynamic_lights = PE_LIGHTS;
	dynamic_light_indices = int4(0, 1, 0, 0);
	// The environment as the area's .env gives it (`pe_frame.environment`: its brightness, its direct light ratio, the
	// specular cube's last mip, whether there is an area), its cubes in the frame's group. With no area the cubes are
	// the preview's sky and ground, as bright as they are.
	bool area = pe_frame.environment.w > 0.5f;
	diffuse_cube_enabled = true;
	specular_cube_enabled = true;
	// cube_brightness: env_brightness, solid and water specular attenuation, and gi_additional_env_light (the engine's
	// 0.3, used only under GI), as the engine lays it (immo-poe's SceneLight).
	cube_brightness = float4(area ? pe_frame.environment.x : 1.0f, 1.0f, 1.0f, 0.3f);
	direct_light_env_ratio = area ? pe_frame.environment.y : 0.0f;
	gi_env_occlusion = 0.0f;
	// env_map_rotation takes a world direction to the cube's, as `cube_dir` in scene_light.wgsl does: the room's up
	// (-z) is the cube's +y, turned about it by the environment's angle.
	float c = pe_frame.cube_turn.x;
	float s = pe_frame.cube_turn.y;
	env_map_rotation = float4x4(c, 0, s, 0, -s, 0, c, 0, 0, -1, 0, 0, 0, 0, 0, 1);
	time = pe_draw.now.x;
	current_time = pe_draw.now.x;
	scene_view_projection_transform = PeRows(pe_frame.clip[0], pe_frame.clip[1], pe_frame.clip[2], pe_frame.clip[3]);
	scene_view_projection_transform_inv = PeRows(pe_frame.unclip[0], pe_frame.unclip[1], pe_frame.unclip[2], pe_frame.unclip[3]);
	scene_view_projection_transform_nopost = scene_view_projection_transform;
	last_view_projection_transform = scene_view_projection_transform;
	scene_camera_position = pe_frame.eye.xyz;
	scene_camera_right_vector = normalize(pe_frame.across.xyz);
	scene_camera_up_vector = normalize(pe_frame.rise.xyz);
	scene_camera_forward_vector = normalize(cross(scene_camera_up_vector, scene_camera_right_vector));
	world_transform = float4x4(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1);
	prev_world_transform = world_transform;
	frame_delta_time = float4(1.0f / 60.0f, 0, 1, 0);
	exposure = 1.0f;
	// The scene's depth is read as the engine reads it (`depth_sampler`, which stands in for nothing behind), at the
	// picture's own resolution: a soft particle fades only against what is there.
	depth_sampler_type = 1.0f;
	frame_resolution = float4(1024.0f, 1024.0f, 1.0f / 1024.0f, 1.0f / 1024.0f);
	frame_to_dynamic_scale = float4(1, 1, 1, 1);
	pass_downscale = 1;
}

struct PeVaryings
{
	float4 position : SV_Position;
	[[vk::location(0)]] float4 world_pos : TEXCOORD0;
	[[vk::location(1)]] float4 uv : TEXCOORD1;
	[[vk::location(2)]] float4 color0 : COLOR0;
	[[vk::location(3)]] float4 normal : TEXCOORD5;
	[[vk::location(4)]] float4 tangent : TEXCOORD6;
	[[vk::location(5)]] float4 binormal : TEXCOORD7;
	// x its share of its life gone, y its life, z its emitter's share, w its custom data.
	[[vk::location(6)]] nointerpolation float4 particle : TEXCOORD2;
	// x its seed, y its id.
	[[vk::location(7)]] nointerpolation float4 identity : TEXCOORD3;
	VARYINGS
};

#ifdef STAGE_VERTEX
// What the graphs read of a particle before its vertex stages run.
void PeStartVertex(RenderParticle p, uint index, uint vertex_id)
{
	PeEngineValues();
	InitSemanticsData(g_semantics_data);
	g_random_seed = p.velocity_seed.w;
	g_particle_id = index;
	g_particle_local_id = index;
	g_sv_vertexid = vertex_id;
	graph_start_vertex();
	ep_ParticlesRender__VertexParticlePosition = p.position_phase.xyz;
	ep_ParticlesRender__VertexParticlePhase = p.position_phase.w;
	ep_ParticlesRender__VertexParticleScale = p.scale_duration.xyz;
	ep_ParticlesRender__VertexParticleDuration = p.scale_duration.w;
	ep_ParticlesRender__VertexParticleRotation = p.rotation;
	ep_ParticlesRender__VertexParticleVelocity = p.velocity_seed.xyz;
	ep_ParticlesRender__VertexParticleSize = p.extra.w;
	ep_ParticlesRender__VertexEmitterPhase = p.card.z;
	ep_ParticlesRender__VertexCustomData = p.extra.y;
	ep_ParticlesRender__VertexParticleInverseMass = p.extra.z;
	ep_ParticlesRender__VertexParticleAlongDirection = p.along.xyz;
	ep_VertexColor = p.colour;
}

// The vertex as the pixel shader takes it, once its stages after the world have run.
PeVaryings PeFinishVertex(RenderParticle p, uint index)
{
	graph_world();
	ep_VertexProjectedPosition = mul(float4(ep_VertexPosition.xyz, 1), scene_view_projection_transform);
	graph_projection();
	graph_vertex_output();
	PeVaryings o;
	o.position = ep_VertexProjectedPosition;
	o.world_pos = float4(ep_VertexPosition.xyz, 1);
	o.uv = float4(ep_VertexUV, ep_VertexUV2);
	o.color0 = ep_VertexColor;
	o.normal = float4(ep_VertexNormal, 0);
	o.tangent = ep_VertexTangent;
	o.binormal = float4(ep_VertexBinormal, 0);
	o.particle = float4(ep_ParticlesRender__VertexParticlePhase, ep_ParticlesRender__VertexParticleDuration, ep_ParticlesRender__VertexEmitterPhase, ep_ParticlesRender__VertexCustomData);
	o.identity = float4(p.velocity_seed.w, asfloat(index), 0, 0);
	WRITE_VARYINGS(o)
	return o;
}

// A card: six corners a particle, in drawing order.
PeVaryings vs_main(uint vertex_id : SV_VertexID)
{
	uint index = pe_order[vertex_id / 6u];
	RenderParticle p = pe_render[index];
	float2 corner = PE_CORNERS[vertex_id % 6u];
	PeStartVertex(p, index, vertex_id);
	ep_VertexUV = float2(0.5f + 0.5f * corner.x, 0.5f - 0.5f * corner.y);
	ep_VertexUV2 = ep_VertexUV;
	ep_VertexNormal = float3(0, 0, 1);
	ep_VertexTangent = float4(1, 0, 0, 1);
	ep_VertexBinormal = float3(0, 1, 0);
	graph_vertex_init();
	// The corner in the particle's own space, in centimetres.
	ep_VertexPosition = float4(corner * ep_ParticlesRender__VertexParticleScale.xy, 0, 1);
	graph_local();
	// Turned to face the way the particle faces, and moved to it.
	float roll = p.card.x;
	float c = cos(roll);
	float s = sin(roll);
	float3 right = scene_camera_right_vector;
	float3 up = scene_camera_up_vector;
	float3 x = right * c + up * s;
	float3 y = up * c - right * s;
	int face = int(p.card.y + 0.5f);
	float3 centre = ep_ParticlesRender__VertexParticlePosition;
	if (face == 2)
	{
		x = float3(c, s, 0);
		y = float3(-s, c, 0);
	}
	else if (face == 1)
	{
		float3 fwd = normalize(centre - scene_camera_position);
		float3 v = ep_ParticlesRender__VertexParticleVelocity;
		float3 flat_v = v - fwd * dot(v, fwd);
		if (length(flat_v) > 1e-3f)
		{
			y = normalize(flat_v);
			x = normalize(cross(fwd, y));
		}
	}
	float3 z = cross(x, y);
	float3 local = ep_VertexPosition.xyz;
	ep_VertexPosition = float4(centre + x * local.x + y * local.y + z * local.z, 1);
	ep_VertexNormal = normalize(x * ep_VertexNormal.x + y * ep_VertexNormal.y + z * ep_VertexNormal.z);
	ep_VertexTangent = float4(normalize(x * ep_VertexTangent.x + y * ep_VertexTangent.y + z * ep_VertexTangent.z), ep_VertexTangent.w);
	ep_VertexBinormal = normalize(x * ep_VertexBinormal.x + y * ep_VertexBinormal.y + z * ep_VertexBinormal.z);
	return PeFinishVertex(p, index);
}

// A corner of a particle's model, as the preview lays the models out: the model's corners, and for each particle in
// drawing order from the draw's first (`pe_draw.now.w`) its centre and the axes it is turned and sized by.
struct PeMeshCorner
{
	[[vk::location(0)]] float3 position : POSITION0;
	[[vk::location(1)]] float2 uv : TEXCOORD0;
	[[vk::location(8)]] float3 normal : NORMAL0;
	[[vk::location(2)]] float4 colour : COLOR0;
	[[vk::location(3)]] float3 extra : TEXCOORD1;
	[[vk::location(4)]] float3 centre : TEXCOORD2;
	[[vk::location(5)]] float3 axis_x : TEXCOORD3;
	[[vk::location(6)]] float3 axis_y : TEXCOORD4;
	[[vk::location(7)]] float3 axis_z : TEXCOORD5;
};

PeVaryings vs_mesh(PeMeshCorner c, uint vertex_id : SV_VertexID, uint instance_id : SV_InstanceID)
{
	uint index = pe_order[uint(pe_draw.now.w + 0.5f) + instance_id];
	RenderParticle p = pe_render[index];
	PeStartVertex(p, index, vertex_id);
	ep_VertexUV = c.uv;
	ep_VertexUV2 = c.uv;
	ep_VertexNormal = c.normal;
	float3 side = abs(c.normal.z) < 0.99f ? float3(0, 0, 1) : float3(1, 0, 0);
	ep_VertexTangent = float4(normalize(cross(side, c.normal)), 1);
	ep_VertexBinormal = cross(c.normal, ep_VertexTangent.xyz);
#ifdef PE_ENGINE_PLACES
	ep_ParticlesRender__VertexParticleScale = p.model.xyz;
	// The corner in the model's own space, in centimetres, left there for the engine's graphs to place.
	ep_VertexPosition = float4(c.position, 1);
	graph_vertex_init();
	graph_local();
	return PeFinishVertex(p, index);
#else
	graph_vertex_init();
	// The corner in the model's own space, in centimetres.
	ep_VertexPosition = float4(c.position, 1);
	graph_local();
	// Turned, sized and moved as the particle is.
	float3 local = ep_VertexPosition.xyz;
	ep_VertexPosition = float4(c.centre + c.axis_x * local.x + c.axis_y * local.y + c.axis_z * local.z, 1);
	float3 n = ep_VertexNormal;
	ep_VertexNormal = normalize(c.axis_x * n.x + c.axis_y * n.y + c.axis_z * n.z);
	float3 t = ep_VertexTangent.xyz;
	ep_VertexTangent = float4(normalize(c.axis_x * t.x + c.axis_y * t.y + c.axis_z * t.z), ep_VertexTangent.w);
	float3 b = ep_VertexBinormal;
	ep_VertexBinormal = normalize(c.axis_x * b.x + c.axis_y * b.y + c.axis_z * b.z);
	return PeFinishVertex(p, index);
#endif
}
#endif

#ifdef STAGE_PIXEL
float4 ps_main(PeVaryings i) : SV_Target0
{
	PeEngineValues();
	InitSemanticsData(g_semantics_data);
	g_semantics_data.world_pos = i.world_pos;
	g_semantics_data.uv1 = i.uv.xy;
	g_semantics_data.uv_set_2 = i.uv.zw;
	g_semantics_data.color0 = i.color0;
	g_semantics_data.normal = i.normal.xyz;
	g_semantics_data.tangent = i.tangent.xyz;
	g_semantics_data.binormal = i.binormal.xyz;
	g_semantics_data.seed = i.identity.x;
	g_random_seed = i.identity.x;
	g_particle_id = asuint(i.identity.y);
	g_particle_local_id = g_particle_id;
	g_sv_position = i.position;
	InitSurface(g_surface_data);
	InitEmission(g_emission_data);
	g_surface_data.world_pos = i.world_pos.xyz;
	g_surface_data.uv = i.uv.xy;
	g_surface_data.world_normal = normalize(i.normal.xyz);
	g_surface_data.view_dir = normalize(i.world_pos.xyz - scene_camera_position);
	g_surface_data.material.albedo_color = i.color0;
	READ_VARYINGS(i)
	graph_start_pixel();
	ep_ParticlesRender__ParticlePhase = i.particle.x;
	ep_ParticlesRender__ParticleDuration = i.particle.y;
	ep_ParticlesRender__EmitterPhase = i.particle.z;
	ep_ParticlesRender__CustomData = i.particle.w;
	ep_WorldPos = i.world_pos.xyz;
	ep_UV = i.uv.xy;
	float4 pe_before = g_surface_data.material.albedo_color;
	graph_pixel();
	float4 pe_textured = g_surface_data.material.albedo_color;
	// The engine's base.fxgraph, first of the graphs, lights the surface from BeginLighting to EndLighting, or gives
	// its colour and emission as they are at FullBrightDirectLight where the pass has no lighting.
	graph_lighting();
	graph_fog();
	// Linear light, kept as it is past 1; the blends as the other effect draws give them.
	float4 c = g_emission_data.pixel_color;
	float3 lit = max(c.rgb, 0.0f);
	float alpha = saturate(c.a);
	int blend = int(pe_draw.now.y + 0.5f);
	// z asks for a look at what is drawn: 1 each card flat, 2 its colour as it is, 3 its alpha, 4 its vertex colour,
	// 5 its albedo before the pixel stages, 6 after them, 7 its alpha after them, 8 its emission after lighting, 9 its
	// subsurface colour, 10 the specular light the engine's lighting gave it, 11 its ambient light, 12 its emission and
	// 13 its colour as they are, both over 64 so that light far past 1 can be read off the picture, 14 its particle's
	// phase in red and its duration over 64 in green.
	int debug = int(pe_draw.now.z + 0.5f);
	if (debug == 4)
		return float4(i.color0.rgb, 1.0f);
	if (debug == 5)
		return float4(pe_before.rgb, 1.0f);
	if (debug == 6)
		return float4(pe_textured.rgb, 1.0f);
	if (debug == 7)
		return float4(pe_textured.aaa, 1.0f);
	if (debug == 8)
		return float4(g_surface_data.material.emissive_color, 1.0f);
	if (debug == 9)
		return float4(g_surface_data.material.subsurface_color, 1.0f);
	if (debug == 10)
		return float4(g_emission_data.specular, 1.0f);
	if (debug == 11)
		return float4(g_emission_data.ambient, 1.0f);
	if (debug == 12)
		return float4(g_surface_data.material.emissive_color / 64.0f, 1.0f);
	if (debug == 13)
		return float4(c.rgb / 64.0f, 1.0f);
	if (debug == 14)
		return float4(i.particle.x, i.particle.y / 64.0f, 0.0f, 1.0f);
	if (debug == 1)
		return float4(0.25f, 0.0f, 0.25f, 0.25f);
	if (debug == 2)
		return float4(c.rgb, 1.0f);
	if (debug == 3)
		return float4(c.aaa, 1.0f);
	if (blend == 0)
		return float4(lit, alpha);
	if (blend == 1)
		return float4(lit * alpha, 0.0f);
	return float4(lit * alpha, alpha * 0.4f);
}
#endif
"#;
