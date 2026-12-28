use std::collections::HashMap;
use std::sync::Arc;

use fc_wire::{Failure, Size};
use podbag_ui::winit::window::Window;
use wgpu::util::DeviceExt;
use wgpu::{CompositeAlphaMode as Alpha, CurrentSurfaceTexture, TextureFormat};

use super::picture::{Frame, STRIDE};

struct Image {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: Size,
}

pub(super) struct Gpu {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipelines: HashMap<TextureFormat, wgpu::RenderPipeline>,
    images: HashMap<u32, Image>,
    pub limit: u32,
}

pub(super) struct Surface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    configure: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Layer {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub parent: Option<u32>,
    pub crop: (i32, i32),
}

impl Gpu {
    pub fn open(
        instance: &wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
        failed: impl Fn() + Send + Sync + Clone + 'static,
    ) -> Result<Self, Failure> {
        let (adapter, device, queue) =
            podbag_ui::open_device(instance, surface).ok_or(Failure::NoScreen)?;
        let lost = failed.clone();
        device.set_device_lost_callback(move |reason, _| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                lost()
            }
        });
        device.on_uncaptured_error(Arc::new(move |_| failed()));
        let limit = device.limits().max_texture_dimension_2d;
        Ok(Self {
            adapter,
            device,
            queue,
            pipelines: HashMap::new(),
            images: HashMap::new(),
            limit,
        })
    }

    pub fn remove(&mut self, id: u32) {
        self.images.remove(&id);
    }

    pub fn update(&mut self, frame: &Frame) {
        let width = u32::from(frame.pixels.w).min(self.limit);
        let height = u32::from(frame.pixels.h).min(self.limit);
        if self
            .images
            .get(&frame.id)
            .is_some_and(|image| image.texture.width() != width || image.texture.height() != height)
        {
            self.remove(frame.id);
        }
        let image = self.images.entry(frame.id).or_insert_with(|| {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("picture"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: TextureFormat::Bgra8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            Image {
                texture,
                view,
                size: frame.size,
            }
        });
        image.size = frame.size;
        for patch in &frame.patches {
            let area = patch.area;
            let (x, y) = (area.x.into(), area.y.into());
            if x >= width || y >= height {
                continue;
            }
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    ..image.texture.as_image_copy()
                },
                patch.data(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(STRIDE),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: u32::from(area.w).min(width - x),
                    height: u32::from(area.h).min(height - y),
                    depth_or_array_layers: 1,
                },
            );
        }
        // SEEN must also advance a covered or minimized window.
        self.queue.submit([]);
    }

    fn draw(
        &mut self,
        target: &wgpu::TextureView,
        format: TextureFormat,
        alpha: Alpha,
        scale: f32,
        layers: &[Layer],
    ) {
        let pipeline = self
            .pipelines
            .entry(format)
            .or_insert_with(|| pipeline(&self.device, format));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            for (n, layer) in layers.iter().enumerate() {
                let Some(image) = self.images.get(&layer.id) else {
                    continue;
                };
                let parent = layer
                    .parent
                    .and_then(|id| self.images.get(&id))
                    .unwrap_or(image);
                let (x, y) = (layer.x as f32 * scale, layer.y as f32 * scale);
                let mode = if n > 0 {
                    2.
                } else if layer.parent.is_none() {
                    0.
                } else {
                    match alpha {
                        Alpha::PostMultiplied => 1.,
                        Alpha::PreMultiplied => 2.,
                        _ => 3.,
                    }
                };
                let params = [
                    if n > 0 {
                        x
                    } else {
                        -(layer.crop.0 as f32) * scale
                    },
                    if n > 0 {
                        y
                    } else {
                        -(layer.crop.1 as f32) * scale
                    },
                    f32::from(image.size.w) * scale,
                    f32::from(image.size.h) * scale,
                    x + layer.crop.0 as f32 * scale,
                    y + layer.crop.1 as f32 * scale,
                    f32::from(parent.size.w) * scale,
                    f32::from(parent.size.h) * scale,
                    mode,
                    f32::from(format.is_srgb()),
                    f32::from(n > 0),
                    0.,
                ];
                let bytes = params.map(f32::to_ne_bytes);
                let buffer = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: None,
                        contents: bytes.as_flattened(),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&image.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&parent.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: buffer.as_entire_binding(),
                        },
                    ],
                });
                pass.set_bind_group(0, &bind, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        self.queue.submit([encoder.finish()]);
    }
}

fn surface_pixels(width: u32, height: u32, others: usize) -> Result<usize, Failure> {
    let pixels = (width as usize).saturating_mul(height as usize);
    if pixels > fc_wire::MAX_TOTAL_PIXELS.saturating_sub(others) {
        return Err(Failure::Limit);
    }
    Ok(pixels)
}

fn acquire(
    current: CurrentSurfaceTexture,
    configure: &mut bool,
) -> Result<Option<wgpu::SurfaceTexture>, Failure> {
    match current {
        CurrentSurfaceTexture::Success(frame) => Ok(Some(frame)),
        CurrentSurfaceTexture::Suboptimal(frame) => {
            *configure = true;
            Ok(Some(frame))
        }
        CurrentSurfaceTexture::Occluded => Ok(None),
        CurrentSurfaceTexture::Timeout
        | CurrentSurfaceTexture::Outdated
        | CurrentSurfaceTexture::Lost => {
            *configure = true;
            Ok(None)
        }
        CurrentSurfaceTexture::Validation => Err(Failure::Graphics),
    }
}

impl Surface {
    pub fn new(surface: wgpu::Surface<'static>, gpu: &Gpu, popup: bool) -> Result<Self, Failure> {
        let caps = surface.get_capabilities(&gpu.adapter);
        let mut config = surface
            .get_default_config(&gpu.adapter, 1, 1)
            .ok_or(Failure::NoScreen)?;
        if let Some(format) = caps.formats.iter().find(|f| !f.is_srgb()) {
            config.format = *format;
        }
        if popup {
            config.alpha_mode = [Alpha::PreMultiplied, Alpha::PostMultiplied]
                .into_iter()
                .find(|mode| caps.alpha_modes.contains(mode))
                .unwrap_or(Alpha::Auto);
        }
        config.present_mode = [
            wgpu::PresentMode::Mailbox,
            wgpu::PresentMode::Immediate,
            wgpu::PresentMode::Fifo,
        ]
        .into_iter()
        .find(|mode| caps.present_modes.contains(mode))
        .unwrap_or(config.present_mode);
        Ok(Self {
            surface,
            config,
            configure: true,
        })
    }

    pub fn pixels(&self) -> usize {
        self.config.width as usize * self.config.height as usize
    }

    pub fn present(
        &mut self,
        gpu: &mut Gpu,
        window: &Window,
        layers: &[Layer],
        others: usize,
    ) -> Result<bool, Failure> {
        let size = window.inner_size();
        if size.width == 0
            || size.height == 0
            || !layers
                .first()
                .is_some_and(|l| gpu.images.contains_key(&l.id))
        {
            return Ok(false);
        }
        let width = size.width.min(gpu.limit);
        let height = size.height.min(gpu.limit);
        #[cfg(all(debug_assertions, target_os = "macos"))]
        let (width, height) =
            if super::preview() && std::env::var_os("FC_WINDOW_LARGE_DRAWABLE").is_some() {
                (2400, 1600)
            } else {
                (width, height)
            };
        if self.configure || self.config.width != width || self.config.height != height {
            surface_pixels(width, height, others)?;
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&gpu.device, &self.config);
            self.configure = false;
        }
        let current = self.surface.get_current_texture();
        // Metal skips covered windows. The inactive preview must stay at the
        // back, so acquire its drawable offscreen and reattach before present.
        #[cfg(all(debug_assertions, target_os = "macos"))]
        let current = if super::preview()
            && matches!(current, CurrentSurfaceTexture::Occluded)
            && let Some((parent, layer)) = super::platform::preview_layer(window)
        {
            let frame = self.surface.get_current_texture();
            parent.addSublayer(&layer);
            eprintln!("preview drawable {width}x{height}");
            frame
        } else {
            current
        };
        let Some(frame) = acquire(current, &mut self.configure)? else {
            if self.configure {
                window.request_redraw();
            }
            return Ok(false);
        };
        gpu.draw(
            &frame.texture.create_view(&Default::default()),
            self.config.format,
            self.config.alpha_mode,
            window.scale_factor() as f32,
            layers,
        );
        window.pre_present_notify();
        gpu.queue.present(frame);
        Ok(true)
    }
}

fn pipeline(device: &wgpu::Device, format: TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("window"),
        source: wgpu::ShaderSource::Wgsl(include_str!("window.wgsl").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("window"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests;
