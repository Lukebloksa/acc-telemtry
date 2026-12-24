//! Kreslení scény přes wgpu do vlastního obrázku.

use std::{num::NonZeroU64, ops::Range, sync::Arc};

use acc_telemetrie_core::compare::SEGMENTS;
use bytemuck::{Pod, Zeroable, bytes_of, cast_slice};
use eframe::{
    egui::{Color32, TextureId, epaint::mutex::RwLock},
    egui_wgpu::{RenderState, Renderer, wgpu},
};
use glam::{Mat4, Vec3, Vec4, vec3};
use wgpu::util::DeviceExt as _;

use super::{
    camera::Camera,
    models::{self, CAR_VERTEX_BYTES, TreeVertex, WHEELS},
    motion::{CarPath, Pose},
    world::{MAX_TREES, SUN, Tree, World, WorldVertex},
};

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const SHADOW_SIZE: u32 = 2048;
/// Větší obrázek by na notebooku zbytečně brzdil, roztažení není poznat.
const MAX_PIXELS: f32 = 2_800_000.0;
/// Do jaké dálky mají stromy podrobný model.
const NEAR_TREES_M: f32 = 170.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CarUniform {
    position: [f32; 4],
    forward: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_projection: Mat4,
    from_screen: Mat4,
    light: [Mat4; 2],
    eye: [f32; 4],
    size: [f32; 4],
    ribbon: [f32; 4],
    cars: [CarUniform; 2],
    mine: [f32; 4],
    reference: [f32; 4],
    loss: [f32; 4],
    gain: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CarInstance {
    rows: [[f32; 4]; 3],
    color: [f32; 4],
    extra: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RibbonVertex {
    position: [f32; 3],
    across: f32,
    station: f32,
    value: f32,
    kind: f32,
}

/// Jedno auto na snímku.
#[derive(Clone, Copy)]
pub struct CarFrame {
    pub pose: Pose,
    pub at: f32,
    pub color: Color32,
    pub number: i32,
    pub brake: f32,
    /// Kolik metrů ujelo, podle toho se točí kola.
    pub metres: f32,
    pub alpha: f32,
}

pub struct SceneFrame {
    pub camera: Camera,
    /// Moje a srovnávací auto.
    pub cars: [CarFrame; 2],
    /// Barvy stop na silnici, stejné jako v grafech.
    pub lines: [Color32; 2],
    pub loss: Color32,
    pub gain: Color32,
    /// Obarvit celou trať podle ztráty?
    pub heat: bool,
}

struct Target {
    size: [u32; 2],
    color: wgpu::TextureView,
    resolved: wgpu::TextureView,
    depth: wgpu::TextureView,
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

struct GpuWorld {
    land: GpuMesh,
    objects: GpuMesh,
    trees: Vec<Tree>,
    length_m: f32,
}

struct Ribbons {
    vertices: wgpu::Buffer,
    count: u32,
}

struct Pipelines {
    sky: wgpu::RenderPipeline,
    land: wgpu::RenderPipeline,
    tree: wgpu::RenderPipeline,
    car: wgpu::RenderPipeline,
    ghost_depth: wgpu::RenderPipeline,
    ghost: wgpu::RenderPipeline,
    glow: wgpu::RenderPipeline,
    ribbon: wgpu::RenderPipeline,
    shadow_land: wgpu::RenderPipeline,
    shadow_tree: wgpu::RenderPipeline,
    shadow_car: wgpu::RenderPipeline,
}

pub struct SceneRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    egui: Arc<RwLock<Renderer>>,
    pipelines: Pipelines,
    globals: wgpu::Buffer,
    lights: [wgpu::Buffer; 2],
    bind: wgpu::BindGroup,
    light_binds: [wgpu::BindGroup; 2],
    shadow_layers: [wgpu::TextureView; 2],
    car: [GpuMesh; 3],
    cars: wgpu::Buffer,
    tree_meshes: [GpuMesh; 4],
    trees: wgpu::Buffer,
    world: Option<GpuWorld>,
    ribbons: Option<Ribbons>,
    target: Option<Target>,
    texture: Option<TextureId>,
}

impl SceneRenderer {
    pub fn new(state: &RenderState) -> Self {
        let device = state.device.clone();
        let queue = state.queue.clone();
        let uniform = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let globals = uniform("scéna", size_of::<Globals>() as u64);
        let lights = [uniform("slunce blízko", 64), uniform("slunce daleko", 64)];

        let shadow = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("stíny"),
            size: wgpu::Extent3d { width: SHADOW_SIZE, height: SHADOW_SIZE, depth_or_array_layers: 2 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_layers = [0, 1].map(|layer| {
            shadow.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            })
        });
        let digits = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("číslice"),
                size: wgpu::Extent3d { width: 48, height: 640, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            include_bytes!("../../assets/digits.bin"),
        );
        let linear = wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        };
        let sampler = device.create_sampler(&linear);
        let shadow_sampler = device
            .create_sampler(&wgpu::SamplerDescriptor { compare: Some(wgpu::CompareFunction::LessEqual), ..linear });

        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let uniform_type = |size: usize| wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: NonZeroU64::new(size as u64),
        };
        let texture_type = |sample_type, view_dimension| wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        };
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scéna"),
            entries: &[
                entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, uniform_type(size_of::<Globals>())),
                entry(1, fragment, texture_type(wgpu::TextureSampleType::Depth, wgpu::TextureViewDimension::D2Array)),
                entry(2, fragment, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)),
                entry(
                    3,
                    fragment,
                    texture_type(wgpu::TextureSampleType::Float { filterable: true }, wgpu::TextureViewDimension::D2),
                ),
                entry(4, fragment, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let light_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("slunce"),
            entries: &[entry(0, wgpu::ShaderStages::VERTEX, uniform_type(64))],
        });
        let resource = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let shadow_view = shadow.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let digits_view = digits.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scéna"),
            layout: &layout,
            entries: &[
                resource(0, globals.as_entire_binding()),
                resource(1, wgpu::BindingResource::TextureView(&shadow_view)),
                resource(2, wgpu::BindingResource::Sampler(&shadow_sampler)),
                resource(3, wgpu::BindingResource::TextureView(&digits_view)),
                resource(4, wgpu::BindingResource::Sampler(&sampler)),
            ],
        });
        let light_binds = [&lights[0], &lights[1]].map(|buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("slunce"),
                layout: &light_layout,
                entries: &[resource(0, buffer.as_entire_binding())],
            })
        });

        let instances = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            pipelines: Pipelines::new(&device, &layout, &light_layout),
            globals,
            lights,
            bind,
            light_binds,
            shadow_layers,
            car: models::car().map(|part| mesh(&device, part.vertices, &part.indices)),
            cars: instances("auta", 10 * size_of::<CarInstance>()),
            tree_meshes: models::trees().map(|t| mesh(&device, cast_slice(&t.vertices), &t.indices)),
            trees: instances("stromy", MAX_TREES * size_of::<Tree>()),
            world: None,
            ribbons: None,
            target: None,
            texture: None,
            egui: state.renderer.clone(),
            device,
            queue,
        }
    }

    pub fn set_world(&mut self, world: &World) {
        self.world = Some(GpuWorld {
            land: mesh(&self.device, cast_slice(&world.land.vertices), &world.land.indices),
            objects: mesh(&self.device, cast_slice(&world.objects.vertices), &world.objects.indices),
            trees: world.trees.clone(),
            length_m: world.length_m,
        });
        self.ribbons = None;
    }

    /// Stopy obou aut a barvy ztráty na silnici. `brakes` a `local_loss` mají hodnotu pro každý bod trati.
    pub fn set_ribbons(&mut self, world: &World, paths: [&CarPath; 2], brakes: [&[f32]; 2], local_loss: &[f32]) {
        let n = SEGMENTS;
        let mut vertices = Vec::with_capacity(n * 6 * 4);
        let mut ribbon =
            |kind: f32, half: f32, up: f32, point: &dyn Fn(usize) -> Vec3, value: &dyn Fn(usize) -> f32| {
                let pair = |i: usize| {
                    let left = world.stations[i % n].left;
                    [1.0, -1.0].map(|across| RibbonVertex {
                        position: (point(i) + left * across * half + Vec3::Y * up).into(),
                        across,
                        station: i as f32,
                        value: value(i),
                        kind,
                    })
                };
                let mut last = pair(0);
                for i in 1..=n {
                    let next = pair(i);
                    vertices.extend([last[0], last[1], next[0], last[1], next[1], next[0]]);
                    last = next;
                }
            };
        // Sytost ztráty: plná barva od 1,2 ms na metr.
        let heat = |i: usize| (local_loss[i] / 1.2).clamp(-1.0, 1.0);
        ribbon(2.0, 15.0, 3.0, &|i| world.stations[i % n].centre, &heat);
        for (kind, half, up) in [(1, 0.34, 0.035), (0, 0.34, 0.045)] {
            let brake = |i: usize| brakes[kind][i.min(n)];
            ribbon(kind as f32, half, up, &|i| paths[kind].point(i as f32), &brake);
        }
        ribbon(3.0, 0.8, 0.055, &|i| paths[1].point(i as f32), &|_| 0.0);
        self.ribbons = Some(Ribbons {
            count: vertices.len() as u32,
            vertices: self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("stopy"),
                contents: cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        });
    }

    /// Nakreslí snímek velký `size` pixelů a vrátí obrázek pro egui.
    pub fn render(&mut self, size: [f32; 2], frame: &SceneFrame) -> Option<TextureId> {
        let shrink = (MAX_PIXELS / (size[0] * size[1])).sqrt().min(1.0);
        let size = size.map(|v| ((v * shrink).round() as u32).clamp(16, 8192));
        self.resize(size);
        let (world, target) = (self.world.as_ref()?, self.target.as_ref()?);

        let light = frame.camera.shadow_reach.map(|reach| light_matrix(frame.camera.focus, reach));
        for (buffer, matrix) in self.lights.iter().zip(&light) {
            self.queue.write_buffer(buffer, 0, bytes_of(matrix));
        }
        let color = |c: Color32| [c.r(), c.g(), c.b(), 255].map(|v| f32::from(v) / 255.0);
        let car_uniform = |car: &CarFrame| CarUniform {
            position: car.pose.position.extend(car.alpha).into(),
            forward: car.pose.forward.extend(car.brake).into(),
        };
        let [mine, reference] = &frame.cars;
        let on = |value: bool| if value { 1.0 } else { 0.0 };
        self.queue.write_buffer(
            &self.globals,
            0,
            bytes_of(&Globals {
                view_projection: frame.camera.view_projection,
                from_screen: frame.camera.view_projection.inverse(),
                light,
                eye: frame.camera.eye.extend(0.0).into(),
                size: [size[0] as f32, size[1] as f32, on(frame.heat), world.length_m],
                ribbon: [mine.at, reference.at, SEGMENTS as f32, on(!frame.heat)],
                cars: [car_uniform(mine), car_uniform(reference)],
                mine: color(frame.lines[0]),
                reference: color(frame.lines[1]),
                loss: color(frame.loss),
                gain: color(frame.gain),
            }),
        );
        let instances: Vec<CarInstance> = frame.cars.iter().flat_map(car_instances).collect();
        self.queue.write_buffer(&self.cars, 0, cast_slice(&instances));

        // Stromy: blízké podrobně, ostatní zjednodušeně. V jednom poli za sebou, skupina má svůj rozsah.
        let mut groups: [Vec<Tree>; 4] = Default::default();
        for tree in &world.trees {
            let far = Vec3::from(tree.position).distance(frame.camera.eye) > NEAR_TREES_M;
            groups[usize::from(tree.kind > 0.5) + 2 * usize::from(far)].push(*tree);
        }
        let mut ranges: [Range<u32>; 4] = Default::default();
        let mut start = 0;
        for (range, group) in ranges.iter_mut().zip(&groups) {
            let end = start + group.len() as u32;
            *range = start..end;
            self.queue.write_buffer(&self.trees, u64::from(start) * size_of::<Tree>() as u64, cast_slice(group));
            start = end;
        }

        let mut encoder = self.device.create_command_encoder(&Default::default());
        for (layer, bind) in self.shadow_layers.iter().zip(&self.light_binds) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stíny"),
                depth_stencil_attachment: Some(depth_attachment(layer, 1.0, wgpu::StoreOp::Store)),
                ..Default::default()
            });
            pass.set_bind_group(0, bind, &[]);
            pass.set_pipeline(&self.pipelines.shadow_land);
            world.land.draw(&mut pass, 0..1);
            world.objects.draw(&mut pass, 0..1);
            pass.set_pipeline(&self.pipelines.shadow_tree);
            self.draw_trees(&mut pass, &ranges);
            pass.set_pipeline(&self.pipelines.shadow_car);
            for (car, shown) in (0..).zip(&frame.cars) {
                // Skoro neviditelné auto nemá vrhat plný stín.
                if shown.alpha > 0.6 {
                    self.draw_car(&mut pass, car);
                }
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scéna"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.color,
                    depth_slice: None,
                    resolve_target: Some(&target.resolved),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(depth_attachment(&target.depth, 0.0, wgpu::StoreOp::Discard)),
                ..Default::default()
            });
            let p = &self.pipelines;
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_pipeline(&p.car);
            for (car, shown) in (0..).zip(&frame.cars) {
                if shown.alpha > 0.99 {
                    self.draw_car(&mut pass, car);
                }
            }
            pass.set_pipeline(&p.tree);
            self.draw_trees(&mut pass, &ranges);
            pass.set_pipeline(&p.land);
            world.objects.draw(&mut pass, 0..1);
            world.land.draw(&mut pass, 0..1);
            pass.set_pipeline(&p.sky);
            pass.draw(0..3, 0..1);
            if let Some(ribbons) = &self.ribbons {
                pass.set_pipeline(&p.ribbon);
                pass.set_vertex_buffer(0, ribbons.vertices.slice(..));
                pass.draw(0..ribbons.count, 0..1);
            }
            for (car, shown) in (0..).zip(&frame.cars) {
                if (0.01..=0.99).contains(&shown.alpha) {
                    pass.set_pipeline(&p.ghost_depth);
                    self.draw_car(&mut pass, car);
                    pass.set_pipeline(&p.ghost);
                    self.draw_car(&mut pass, car);
                }
            }
            pass.set_pipeline(&p.glow);
            pass.draw(0..4, 0..4);
        }
        self.queue.submit([encoder.finish()]);
        self.texture
    }

    fn draw_car(&self, pass: &mut wgpu::RenderPass<'_>, car: u32) {
        pass.set_vertex_buffer(1, self.cars.slice(..));
        let first = car * 5;
        self.car[0].draw(pass, first..first + 1);
        self.car[1].draw(pass, first + 1..first + 3);
        self.car[2].draw(pass, first + 3..first + 5);
    }

    fn draw_trees(&self, pass: &mut wgpu::RenderPass<'_>, ranges: &[Range<u32>; 4]) {
        pass.set_vertex_buffer(1, self.trees.slice(..));
        for (mesh, range) in self.tree_meshes.iter().zip(ranges) {
            mesh.draw(pass, range.clone());
        }
    }

    fn resize(&mut self, size: [u32; 2]) {
        if self.target.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let texture = |label, format, sample_count, usage| {
            self.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let target = Target {
            size,
            color: texture("scéna vyhlazená", COLOR, SAMPLES, attachment),
            resolved: texture("scéna", COLOR, 1, attachment | wgpu::TextureUsages::TEXTURE_BINDING),
            depth: texture("hloubka", DEPTH, SAMPLES, attachment),
        };
        let mut egui = self.egui.write();
        let filter = wgpu::FilterMode::Linear;
        match self.texture {
            Some(id) => egui.update_egui_texture_from_wgpu_texture(&self.device, &target.resolved, filter, id),
            None => self.texture = Some(egui.register_native_texture(&self.device, &target.resolved, filter)),
        }
        self.target = Some(target);
    }
}

impl GpuMesh {
    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, instances: Range<u32>) {
        if instances.is_empty() || self.count == 0 {
            return;
        }
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.count, 0, instances);
    }
}

fn mesh(device: &wgpu::Device, vertices: &[u8], indices: &[u32]) -> GpuMesh {
    let buffer = |contents, usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("síť"), contents, usage })
    };
    GpuMesh {
        vertices: buffer(vertices, wgpu::BufferUsages::VERTEX),
        indices: buffer(cast_slice(indices), wgpu::BufferUsages::INDEX),
        count: indices.len() as u32,
    }
}

fn depth_attachment(
    view: &wgpu::TextureView,
    clear: f32,
    store: wgpu::StoreOp,
) -> wgpu::RenderPassDepthStencilAttachment<'_> {
    wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store }),
        stencil_ops: None,
    }
}

/// Pohled ze slunce na čtverec kolem `focus`. Posouvá se po celých bodech stínu, jinak by se stíny za jízdy třepaly.
fn light_matrix(focus: Vec3, reach: f32) -> Mat4 {
    let looking = Mat4::look_at_rh(Vec3::ZERO, -SUN, Vec3::Y);
    let center = looking.transform_point3(focus);
    let texel = 2.0 * reach / SHADOW_SIZE as f32;
    let snap = |v: f32| (v / texel).round() * texel;
    let (x, y) = (snap(center.x), snap(center.y));
    let depth = 260.0 + reach * 1.2;
    let near = -center.z - depth;
    Mat4::orthographic_rh(x - reach, x + reach, y - reach, y + reach, near, near + 2.0 * depth) * looking
}

/// Karoserie a čtyři kola.
fn car_instances(car: &CarFrame) -> [CarInstance; 5] {
    // Barvy okna jsou světlejší, než jaký by měl být lak na slunci.
    let linear = |v: u8| (f32::from(v) / 255.0).powf(2.9) * 0.52;
    let c = car.color;
    let color = [linear(c.r()), linear(c.g()), linear(c.b()), car.alpha];
    let instance = |matrix: Mat4, wheel: f32| {
        let rows: [Vec4; 3] = [matrix.row(0), matrix.row(1), matrix.row(2)];
        CarInstance { rows: rows.map(Into::into), color, extra: [car.brake, car.number as f32, wheel, 0.0] }
    };
    std::array::from_fn(|i| {
        let Some(wheel) = i.checked_sub(1) else { return instance(car.pose.body, 0.0) };
        let (center, radius) = WHEELS[wheel];
        let steer = if wheel < 2 { car.pose.steer } else { 0.0 };
        // Model kola má venkovní stranu vlevo, pravá kola jsou otočená o půl kruhu a točí se opačně.
        let right = center.y < 0.0;
        let spin = (car.metres / radius) % std::f32::consts::TAU;
        let (turn, spin) = if right { (std::f32::consts::PI, -spin) } else { (0.0, spin) };
        let matrix = car.pose.chassis
            * Mat4::from_translation(vec3(center.x, center.y, center.z))
            * Mat4::from_rotation_z(steer + turn)
            * Mat4::from_rotation_y(spin);
        instance(matrix, 1.0)
    })
}

impl Pipelines {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, light_layout: &wgpu::BindGroupLayout) -> Self {
        use wgpu::VertexFormat::{Float32, Float32x2, Float32x3, Float32x4, Snorm8x4, Snorm16x4, Uint32};
        let module = |label, source: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let scene = module("scéna", include_str!("scene.wgsl"));
        let shadow = module("stíny", include_str!("shadow.wgsl"));
        let pipeline_layout = |bind| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(bind)],
                immediate_size: 0,
            })
        };
        let (scene_layout, shadow_layout) = (pipeline_layout(layout), pipeline_layout(light_layout));

        let attribute = |shader_location, offset, format| wgpu::VertexAttribute { format, offset, shader_location };
        let land = [
            attribute(0, 0, Float32x3),
            attribute(1, 12, Float32x3),
            attribute(2, 24, Float32x4),
            attribute(3, 40, Float32),
            attribute(4, 44, Float32x2),
        ];
        let tree = [
            attribute(0, 0, Float32x3),
            attribute(1, 12, Float32x3),
            attribute(2, 24, Float32),
            attribute(3, 28, Float32),
        ];
        let tree_place = [
            attribute(4, 0, Float32x3),
            attribute(5, 12, Float32),
            attribute(6, 16, Float32),
            attribute(7, 20, Float32),
            attribute(8, 24, Float32),
        ];
        let car = [attribute(0, 0, Snorm16x4), attribute(1, 8, Snorm8x4), attribute(7, 8, Uint32)];
        let car_place = [
            attribute(2, 0, Float32x4),
            attribute(3, 16, Float32x4),
            attribute(4, 32, Float32x4),
            attribute(5, 48, Float32x4),
            attribute(6, 64, Float32x4),
        ];
        let ribbon = [
            attribute(0, 0, Float32x3),
            attribute(1, 12, Float32),
            attribute(2, 16, Float32),
            attribute(3, 20, Float32),
            attribute(4, 24, Float32),
        ];
        let buffer = |stride: usize, step_mode, attributes| {
            Some(wgpu::VertexBufferLayout { array_stride: stride as u64, step_mode, attributes })
        };
        let (vertex, instance) = (wgpu::VertexStepMode::Vertex, wgpu::VertexStepMode::Instance);
        let land = [buffer(size_of::<WorldVertex>(), vertex, &land[..])];
        let tree =
            [buffer(size_of::<TreeVertex>(), vertex, &tree[..]), buffer(size_of::<Tree>(), instance, &tree_place[..])];
        let car =
            [buffer(CAR_VERTEX_BYTES, vertex, &car[..]), buffer(size_of::<CarInstance>(), instance, &car_place[..])];
        let ribbon = [buffer(size_of::<RibbonVertex>(), vertex, &ribbon[..])];

        let scene_pipeline = |spec: Spec<'_>| {
            let targets = [Some(wgpu::ColorTargetState { format: COLOR, blend: spec.blend, write_mask: spec.write })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(spec.vertex),
                layout: Some(&scene_layout),
                vertex: wgpu::VertexState {
                    module: &scene,
                    entry_point: Some(spec.vertex),
                    compilation_options: Default::default(),
                    buffers: spec.buffers,
                },
                primitive: wgpu::PrimitiveState { topology: spec.topology, cull_mode: spec.cull, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(spec.depth_write),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &scene,
                    entry_point: Some(spec.fragment),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let shadow_pipeline = |entry: &str, buffers: &[Option<wgpu::VertexBufferLayout<'_>>], slope| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&shadow_layout),
                vertex: wgpu::VertexState {
                    module: &shadow,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState { constant: 1, slope_scale: slope, clamp: 0.0 },
                }),
                multisample: Default::default(),
                fragment: None,
                multiview_mask: None,
                cache: None,
            })
        };

        let solid = Spec {
            vertex: "land_vertex",
            fragment: "land_fragment",
            buffers: &land,
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull: None,
            blend: None,
            write: wgpu::ColorWrites::ALL,
            depth_write: true,
        };
        let car_solid = Spec {
            vertex: "car_vertex",
            fragment: "car_fragment",
            buffers: &car,
            cull: Some(wgpu::Face::Back),
            ..solid
        };
        let over = Some(wgpu::BlendState {
            color: wgpu::BlendState::ALPHA_BLENDING.color,
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        });
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        Self {
            sky: scene_pipeline(Spec {
                vertex: "sky_vertex",
                fragment: "sky_fragment",
                buffers: &[],
                depth_write: false,
                ..solid
            }),
            land: scene_pipeline(solid),
            tree: scene_pipeline(Spec { vertex: "tree_vertex", fragment: "tree_fragment", buffers: &tree, ..solid }),
            car: scene_pipeline(car_solid),
            ghost_depth: scene_pipeline(Spec {
                fragment: "car_depth_only",
                write: wgpu::ColorWrites::empty(),
                ..car_solid
            }),
            ghost: scene_pipeline(Spec { blend: over, ..car_solid }),
            glow: scene_pipeline(Spec {
                vertex: "glow_vertex",
                fragment: "glow_fragment",
                buffers: &[],
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                blend: Some(wgpu::BlendState { color: add, alpha: add }),
                depth_write: false,
                ..solid
            }),
            ribbon: scene_pipeline(Spec {
                vertex: "ribbon_vertex",
                fragment: "ribbon_fragment",
                buffers: &ribbon,
                blend: over,
                depth_write: false,
                ..solid
            }),
            shadow_land: shadow_pipeline("land", &land, 2.0),
            shadow_tree: shadow_pipeline("tree", &tree, 2.0),
            shadow_car: shadow_pipeline("car", &car, 1.5),
        }
    }
}

#[derive(Clone, Copy)]
struct Spec<'a> {
    vertex: &'a str,
    fragment: &'a str,
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    topology: wgpu::PrimitiveTopology,
    cull: Option<wgpu::Face>,
    blend: Option<wgpu::BlendState>,
    write: wgpu::ColorWrites,
    depth_write: bool,
}
