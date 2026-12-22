//! Develops and stacks frames on the graphics card. The work itself is in `graphics_card.wgsl`.
//!
//! Nothing here may end the program: a card can run out of memory, or stop at any moment because of its
//! driver. Every step then ends with [`Trouble`], and the processor can start over.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytemuck::{Pod, Zeroable};
use libraw::Layout;
use wgpu::util::DeviceExt;

use crate::cut_off::{BLOCK, DEPTHS};
use crate::photo::Frame;
use crate::raw::{RawFrame, colour_at};
use crate::stack::{Stacker, Trouble};
use crate::{Picture, demosaic, srgb};

/// The rows in one strip. More need more memory on the card, and fewer more work for the margins.
const ROWS: usize = 512;

/// The planes that developing a RAW frame needs.
const PLANES: usize = 5;

/// The bytes from one strip's [`Settings`] to the next. Every card can start reading there.
const SETTINGS_APART: usize = 512;

/// No step takes nearly as long, even on a stand-in made of software.
const LONGEST_STEP: Duration = Duration::from_secs(120);

const FLOAT: usize = size_of::<f32>();

pub(crate) struct GraphicsCard {
    name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    programs: Programs,
    /// The first thing that went wrong.
    trouble: Arc<Mutex<Option<String>>>,
    settings: Room,
    values: Room,
    levels: Room,
    cut_off: Room,
    srgb_light: wgpu::Buffer,
    planes: Room,
    strips: Vec<Strip>,
    width: usize,
    height: usize,
    /// Whether the stack holds a frame yet.
    has_stack: bool,
}

/// Some rows of the picture, and where the card keeps them.
struct Strip {
    top: usize,
    rows: usize,
    developed: wgpu::Buffer,
    stack: wgpu::Buffer,
}

/// What the programs have to know about a frame and a strip. `graphics_card.wgsl` has the same `Settings`
/// and says what each of them is.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Settings {
    width: u32,
    height: u32,
    values_per_point: u32,
    level_rows: u32,
    level_columns: u32,
    left: u32,
    top: u32,
    columns: u32,
    rows: u32,
    /// WGSL starts what follows at a multiple of 16 bytes.
    unused: [u32; 3],
    pattern: [[u32; 4]; 9],
    zeros: [[u32; 4]; 4],
    to_srgb: [[f32; 4]; 3],
}

/// Memory on the card that grows if something larger has to fit.
struct Room {
    buffer: wgpu::Buffer,
}

struct Programs {
    develop_finished: wgpu::ComputePipeline,
    develop_all_colours: wgpu::ComputePipeline,
    bayer: [wgpu::ComputePipeline; 6],
    x_trans: [wgpu::ComputePipeline; 4],
    keep_brightest: wgpu::ComputePipeline,
}

impl GraphicsCard {
    /// Starts the fastest graphics card. A stand-in made of software gives the right picture too, but the
    /// processor is much faster without it, so it only counts if `software_too`.
    pub fn start(software_too: bool) -> Result<Option<Self>, Trouble> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let wanted = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        };
        let Ok(card) = pollster::block_on(instance.request_adapter(&wanted)) else {
            return Ok(None);
        };
        let about = card.get_info();
        if about.device_type == wgpu::DeviceType::Cpu && !software_too {
            return Ok(None);
        }
        let most = card.limits();
        let limits = wgpu::Limits {
            max_buffer_size: most.max_buffer_size,
            max_storage_buffer_binding_size: most.max_storage_buffer_binding_size,
            ..Default::default()
        };
        if !limits.check_limits(&most) {
            return Err(Trouble(format!(
                "{} is too old or too small for this",
                about.name
            )));
        }
        let (device, queue) = pollster::block_on(card.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .map_err(|reason| Trouble(format!("it can't be started ({reason})")))?;

        let trouble = Arc::new(Mutex::new(None));
        let remember = {
            let trouble = trouble.clone();
            move |reason: String| {
                let mut trouble = trouble.lock().expect("nothing panics while it is locked");
                trouble.get_or_insert(reason);
            }
        };
        let also_remember = remember.clone();
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            remember(in_plain_words(&error));
        }));
        device.set_device_lost_callback(move |_, message| {
            also_remember(format!("it stopped working ({message})"));
        });

        let layout = layout(&device);
        let card = Self {
            name: about.name,
            programs: Programs::new(&device, &layout),
            layout,
            trouble,
            settings: Room::new(&device, wgpu::BufferUsages::UNIFORM),
            values: Room::new(&device, wgpu::BufferUsages::STORAGE),
            levels: Room::new(&device, wgpu::BufferUsages::STORAGE),
            cut_off: Room::new(&device, wgpu::BufferUsages::STORAGE),
            srgb_light: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("sRGB light"),
                contents: bytemuck::cast_slice(&srgb::LIGHT),
                usage: wgpu::BufferUsages::STORAGE,
            }),
            planes: Room::new(&device, wgpu::BufferUsages::STORAGE),
            strips: Vec::new(),
            width: 0,
            height: 0,
            has_stack: false,
            device,
            queue,
        };
        card.check()?;
        Ok(Some(card))
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether everything has gone well so far.
    fn check(&self) -> Result<(), Trouble> {
        let trouble = self
            .trouble
            .lock()
            .expect("nothing panics while it is locked");
        match &*trouble {
            None => Ok(()),
            Some(reason) => Err(Trouble(reason.clone())),
        }
    }

    /// Makes room for a picture of this size.
    fn make_strips(&mut self, width: usize, height: usize) {
        (self.width, self.height) = (width, height);
        let strip = |top: usize| {
            let rows = ROWS.min(height - top);
            let buffer = |label| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: (width * rows * 3 * FLOAT) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                })
            };
            Strip {
                top,
                rows,
                developed: buffer("developed"),
                stack: buffer("stack"),
            }
        };
        self.strips = (0..height).step_by(ROWS).map(strip).collect();
    }

    /// Runs programs on every strip, and waits until they are done.
    fn run(&self, programs: &[&wgpu::ComputePipeline]) -> Result<(), Trouble> {
        let mut commands = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = commands.begin_compute_pass(&Default::default());
            for (number, strip) in self.strips.iter().enumerate() {
                let resources = self.resources(number, strip);
                pass.set_bind_group(0, &resources, &[]);
                // Programs that don't work on the margin skip what is left over.
                let across = (self.width + 2 * demosaic::MARGIN).div_ceil(8) as u32;
                let down = (strip.rows + 2 * demosaic::MARGIN).div_ceil(8) as u32;
                for program in programs {
                    pass.set_pipeline(program);
                    pass.dispatch_workgroups(across, down, 1);
                }
            }
        }
        self.submit(commands)
    }

    fn submit(&self, commands: wgpu::CommandEncoder) -> Result<(), Trouble> {
        let submission_index = self.queue.submit([commands.finish()]);
        self.check()?;
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index,
                timeout: Some(LONGEST_STEP),
            })
            .map_err(|_| Trouble("it didn't answer in time".to_owned()))?;
        self.check()
    }

    fn resources(&self, number: usize, strip: &Strip) -> wgpu::BindGroup {
        let settings = wgpu::BufferBinding {
            buffer: &self.settings.buffer,
            offset: (number * SETTINGS_APART) as u64,
            size: wgpu::BufferSize::new(size_of::<Settings>() as u64),
        };
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(settings),
        }];
        let buffers = [
            &self.values.buffer,
            &self.levels.buffer,
            &self.cut_off.buffer,
            &self.srgb_light,
            &self.planes.buffer,
            &strip.developed,
            &strip.stack,
        ];
        entries.extend(
            (1..)
                .zip(buffers)
                .map(|(binding, buffer)| wgpu::BindGroupEntry {
                    binding,
                    resource: buffer.as_entire_binding(),
                }),
        );
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &entries,
        })
    }
}

impl Stacker for GraphicsCard {
    fn develop(&mut self, frame: &Frame) -> Result<(), Trouble> {
        let (width, height) = frame.size();
        if self.strips.is_empty() {
            self.make_strips(width, height);
        }
        let (device, queue) = (&self.device, &self.queue);
        let mut settings = Vec::new();
        for strip in &self.strips {
            settings.extend_from_slice(bytemuck::bytes_of(&Settings::new(frame, strip)));
            settings.resize(settings.len().next_multiple_of(SETTINGS_APART), 0);
        }
        self.settings.fill(device, queue, &settings);
        self.values
            .fill(device, queue, bytemuck::cast_slice(frame.values()));

        let programs: Vec<_> = match frame {
            Frame::Finished(_) => vec![&self.programs.develop_finished],
            Frame::Raw(frame) => {
                let levels = &frame.levels.black_and_strength;
                self.levels
                    .fill(device, queue, bytemuck::cast_slice(levels));
                let mut cut_off = DEPTHS.clone();
                for zeros in frame.cut_off.iter().flat_map(|cut_off| cut_off.zeros()) {
                    cut_off.extend(&zeros.shares);
                }
                self.cut_off
                    .fill(device, queue, bytemuck::cast_slice(&cut_off));
                if frame.layout != Layout::AllColours {
                    let points = (width + 2 * demosaic::MARGIN) * (ROWS + 2 * demosaic::MARGIN);
                    self.planes.make(device, points * PLANES * FLOAT);
                }
                match frame.layout {
                    Layout::Bayer(_) => self.programs.bayer.iter().collect(),
                    Layout::XTrans(_) => self.programs.x_trans.iter().collect(),
                    Layout::AllColours => vec![&self.programs.develop_all_colours],
                    Layout::Other => unreachable!("such a file is refused when it is opened"),
                }
            }
        };
        self.run(&programs)
    }

    fn keep_brightest(&mut self) -> Result<(), Trouble> {
        if self.has_stack {
            return self.run(&[&self.programs.keep_brightest]);
        }
        self.has_stack = true;
        for strip in &mut self.strips {
            std::mem::swap(&mut strip.developed, &mut strip.stack);
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<Picture, Trouble> {
        let mut picture = Picture::black(self.width as u32, self.height as u32);
        for strip in &self.strips {
            let copy = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("copy"),
                size: strip.stack.size(),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut commands = self.device.create_command_encoder(&Default::default());
            commands.copy_buffer_to_buffer(&strip.stack, 0, &copy, 0, None);
            commands.map_buffer_on_submit(&copy, wgpu::MapMode::Read, .., |_| {});
            self.submit(commands)?;
            let light = copy.get_mapped_range(..).map_err(|reason| {
                Trouble(format!("the picture can't be fetched from it ({reason})"))
            })?;
            picture.light[strip.top * self.width..][..strip.rows * self.width]
                .copy_from_slice(bytemuck::cast_slice(&light));
        }
        Ok(picture)
    }
}

/// What a card reported, in plain words. The rest is for whoever has to find out why.
fn in_plain_words(reason: &wgpu::Error) -> String {
    match reason {
        wgpu::Error::OutOfMemory { .. } => "it ran out of memory".to_owned(),
        reason => {
            // It can have several lines, which don't fit into a sentence.
            let reason = reason.to_string();
            let words: Vec<_> = reason.split_whitespace().collect();
            format!("it reported a mistake ({})", words.join(" "))
        }
    }
}

impl Settings {
    fn new(frame: &Frame, strip: &Strip) -> Self {
        let (columns, _) = frame.size();
        let mut settings = Self {
            values_per_point: frame.values_per_point() as u32,
            top: strip.top as u32,
            columns: columns as u32,
            rows: strip.rows as u32,
            ..Self::zeroed()
        };
        match frame {
            Frame::Finished(frame) => {
                (settings.width, settings.height) = (frame.width as u32, frame.height as u32);
            }
            Frame::Raw(frame) => settings.add_raw(frame),
        }
        settings
    }

    fn add_raw(&mut self, frame: &RawFrame) {
        (self.width, self.height) = (frame.width as u32, frame.height as u32);
        self.level_rows = frame.levels.rows as u32;
        self.level_columns = frame.levels.columns as u32;
        self.left = frame.crop.left as u32;
        self.top += frame.crop.top as u32;
        if frame.layout != Layout::AllColours {
            for (place, colour) in self.pattern.as_flattened_mut().iter_mut().enumerate() {
                *colour = colour_at(frame.layout, place / 6, place % 6) as u32;
            }
        }
        if let Some(cut_off) = &frame.cut_off {
            // `GraphicsCard::develop` writes the shares one after the other, behind the depths.
            let mut first = DEPTHS.len();
            for (place, zeros) in self.zeros.iter_mut().zip(cut_off.zeros()) {
                let [first_share, across, down] =
                    [first, zeros.blocks_across, zeros.blocks_down].map(|number| number as u32);
                *place = [
                    first_share,
                    across,
                    down,
                    zeros.noise.unwrap_or(0.0).to_bits(),
                ];
                first += zeros.shares.len();
            }
        }
        self.to_srgb = frame
            .to_srgb
            .map(|[red, green, blue]| [red, green, blue, 0.0]);
    }
}

impl Room {
    fn new(device: &wgpu::Device, usage: wgpu::BufferUsages) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        Self {
            buffer: Self::buffer(device, usage, SETTINGS_APART),
        }
    }

    fn buffer(device: &wgpu::Device, usage: wgpu::BufferUsages, size: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size.next_multiple_of(4) as u64,
            usage,
            mapped_at_creation: false,
        })
    }

    fn make(&mut self, device: &wgpu::Device, size: usize) {
        if (self.buffer.size() as usize) < size {
            // The old one goes first, so that both are never there together.
            self.buffer.destroy();
            self.buffer = Self::buffer(device, self.buffer.usage(), size);
        }
    }

    fn fill(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, content: &[u8]) {
        self.make(device, content.len());
        // The card only takes a multiple of four bytes.
        let (whole, rest) = content.split_at(content.len() / 4 * 4);
        queue.write_buffer(&self.buffer, 0, whole);
        if !rest.is_empty() {
            let mut last = [0; 4];
            last[..rest.len()].copy_from_slice(rest);
            queue.write_buffer(&self.buffer, whole.len() as u64, &last);
        }
    }
}

fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let read = wgpu::BufferBindingType::Storage { read_only: true };
    let write = wgpu::BufferBindingType::Storage { read_only: false };
    let kinds = [
        wgpu::BufferBindingType::Uniform,
        read,
        read,
        read,
        read,
        write,
        write,
        write,
    ];
    let entries: Vec<_> = (0..)
        .zip(kinds)
        .map(|(binding, ty)| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    })
}

impl Programs {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let module = device.create_shader_module(wgpu::include_wgsl!("graphics_card.wgsl"));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(layout)],
            ..Default::default()
        });
        let constants = [
            ("MARGIN", demosaic::MARGIN as f64),
            ("DEPTHS", DEPTHS.len() as f64),
            ("BLOCK", BLOCK as f64),
            ("NOISE", demosaic::NOISE.into()),
            ("DARK", demosaic::DARK.into()),
        ];
        let program = |name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    ..Default::default()
                },
                cache: None,
            })
        };
        Self {
            develop_finished: program("develop_finished"),
            develop_all_colours: program("develop_all_colours"),
            bayer: [
                "take_off_black",
                "find_directions",
                "add_green",
                "add_red_and_blue_from_corners",
                "add_red_and_blue_from_sides",
                "finish",
            ]
            .map(program),
            x_trans: [
                "take_off_black",
                "add_x_trans_green",
                "add_x_trans_red_and_blue",
                "finish",
            ]
            .map(program),
            keep_brightest: program("keep_brightest"),
        }
    }
}
