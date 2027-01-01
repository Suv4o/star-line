//! Develops and stacks frames on the graphics card. The work itself is in `graphics_card.wgsl`, `straighten.wgsl`,
//! `stacking.wgsl`, `short_gaps.wgsl` and `between_points.wgsl`.
//!
//! Nothing here may end the program: a card can run out of memory, or stop at any moment because of its
//! driver. Every step then ends with [`Trouble`], and the processor can start over.

use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytemuck::{Pod, Zeroable};
use libraw::Layout;
use wgpu::util::DeviceExt;

use crate::balance::{ForegroundShare, Share};
use crate::coarse::Coarse;
use crate::cut_off::{BLOCK, DEPTHS};
use crate::photo::Frame;
use crate::processor;
use crate::raw::{RawFrame, colour_at};
use crate::short_gaps::Gap;
use crate::stack::{Layers, Stacker, Trouble};
use crate::stars::{StarPlaces, UNSEEN_NOISE};
use crate::straighten::Shifts;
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
    stacking_layout: wgpu::BindGroupLayout,
    gap_layout: wgpu::BindGroupLayout,
    straighten_layout: wgpu::BindGroupLayout,
    programs: Programs,
    /// The first thing that went wrong.
    trouble: Arc<Mutex<Option<String>>>,
    settings: Room,
    values: Room,
    levels: Room,
    cut_off: Room,
    srgb_light: wgpu::Buffer,
    planes: Room,
    stack_settings: Room,
    shares: Room,
    stars: Room,
    gap_settings: Room,
    gap: Room,
    /// The rows of the frames before and after a gap that one strip needs.
    around_gap: [Room; 2],
    straighten_settings: Room,
    shifts: Room,
    /// The rows of a frame that one strip needs before it is turned back.
    around_strip: Room,
    strips: Vec<Strip>,
    width: usize,
    height: usize,
    /// Whether there is a night sky yet.
    has_night: bool,
    /// Whether anything was added to the foreground yet.
    has_foreground: bool,
    /// Whether there are any trails yet.
    has_trails: bool,
}

/// Some rows of the picture, and where the card keeps them.
struct Strip {
    top: usize,
    rows: usize,
    developed: wgpu::Buffer,
    /// A place for the frame while it is turned back.
    straight: wgpu::Buffer,
    /// What was compared of the frame before the gap that is closed next.
    before: wgpu::Buffer,
    night: wgpu::Buffer,
    trails: wgpu::Buffer,
    /// What [`Layers`] says.
    noise: wgpu::Buffer,
    foreground: wgpu::Buffer,
}

/// One of a strip's buffers.
type BufferOf = fn(&Strip) -> &wgpu::Buffer;

/// What `stacking.wgsl` has to know about a strip. It has the same `Settings` and says what each of them is.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct StackSettings {
    top: u32,
    columns: u32,
    rows: u32,
    squares: [u32; 3],
    cells: [u32; 3],
    is_first: u32,
    /// A size that is a multiple of 16 bytes.
    unused: [u32; 2],
}

/// What `short_gaps.wgsl` has to know about a strip. It has the same `Settings` and says what each of them is.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GapSettings {
    columns: u32,
    height: u32,
    top: u32,
    rows: u32,
    first_row: u32,
    across: u32,
    /// A size that is a multiple of 16 bytes.
    unused: [u32; 2],
}

/// What `straighten.wgsl` has to know about a strip. It has the same `Settings` and says what each of them is.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct StraightenSettings {
    columns: u32,
    height: u32,
    top: u32,
    rows: u32,
    first_row: u32,
    across: u32,
    /// A size that is a multiple of 16 bytes.
    unused: [u32; 2],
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
    add_to_night: wgpu::ComputePipeline,
    add_to_foreground: wgpu::ComputePipeline,
    keep_brightest: wgpu::ComputePipeline,
    close_gap: wgpu::ComputePipeline,
    straighten: wgpu::ComputePipeline,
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

        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let write = wgpu::BufferBindingType::Storage { read_only: false };
        // The most that every card can take is eight of these.
        let layout = layout(&device, &[read, read, read, read, write, write]);
        let stacking_layout =
            self::layout(&device, &[read, read, write, write, write, write, write]);
        let gap_layout = self::layout(&device, &[read, read, read, write, read]);
        let straighten_layout = self::layout(&device, &[read, read, write]);
        let layouts = [&layout, &stacking_layout, &gap_layout, &straighten_layout];
        let card = Self {
            name: about.name,
            programs: Programs::new(&device, layouts),
            layout,
            stacking_layout,
            gap_layout,
            straighten_layout,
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
            stack_settings: Room::new(&device, wgpu::BufferUsages::UNIFORM),
            shares: Room::new(&device, wgpu::BufferUsages::STORAGE),
            stars: Room::new(&device, wgpu::BufferUsages::STORAGE),
            gap_settings: Room::new(&device, wgpu::BufferUsages::UNIFORM),
            gap: Room::new(&device, wgpu::BufferUsages::STORAGE),
            around_gap: [(); 2].map(|()| Room::new(&device, wgpu::BufferUsages::STORAGE)),
            straighten_settings: Room::new(&device, wgpu::BufferUsages::UNIFORM),
            shifts: Room::new(&device, wgpu::BufferUsages::STORAGE),
            around_strip: Room::new(&device, wgpu::BufferUsages::STORAGE),
            strips: Vec::new(),
            width: 0,
            height: 0,
            has_night: false,
            has_foreground: false,
            has_trails: false,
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
            let buffer = |label| self.part_of_picture(label, width * rows * 3);
            Strip {
                top,
                rows,
                developed: buffer("developed"),
                night: buffer("night"),
                trails: buffer("trails"),
                noise: self.part_of_picture("noise", width.div_ceil(2) * rows.div_ceil(2) * 3),
                // These get their size when something is put into them. Most plain stacks never do that.
                straight: self.part_of_picture("straight", 4),
                before: self.part_of_picture("before", 4),
                foreground: self.part_of_picture("foreground", 4),
            }
        };
        self.strips = (0..height).step_by(ROWS).map(strip).collect();
    }

    /// Memory for so many numbers of a strip, all 0 at first.
    fn part_of_picture(&self, label: &str, numbers: usize) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (numbers * FLOAT) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    }

    /// Runs programs on every strip, one after the other, and waits until they are done. In the order of the
    /// `layout`, they need the `shared` buffers, of which the first has the settings of all strips, and then the
    /// strip's `own`.
    fn run(
        &self,
        programs: &[&wgpu::ComputePipeline],
        layout: &wgpu::BindGroupLayout,
        settings_size: usize,
        margin: usize,
        shared: &[&wgpu::Buffer],
        own: fn(&Strip) -> Vec<&wgpu::Buffer>,
    ) -> Result<(), Trouble> {
        let mut commands = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = commands.begin_compute_pass(&Default::default());
            for (number, strip) in self.strips.iter().enumerate() {
                let buffers = [shared, &own(strip)].concat();
                let resources = self.resources(number, layout, settings_size, &buffers);
                pass.set_bind_group(0, &resources, &[]);
                // Programs that don't work on the margin skip what is left over.
                let across = (self.width + 2 * margin).div_ceil(8) as u32;
                let down = (strip.rows + 2 * margin).div_ceil(8) as u32;
                for program in programs {
                    pass.set_pipeline(program);
                    pass.dispatch_workgroups(across, down, 1);
                }
            }
        }
        self.submit(commands)
    }

    /// Adds a share of the developed frame to the night sky, to the foreground or to the trails.
    fn add<const N: usize>(
        &mut self,
        program: fn(&Programs) -> &wgpu::ComputePipeline,
        share: &Coarse<N>,
        stars: Option<&StarPlaces>,
    ) -> Result<(), Trouble> {
        let cells = stars.map_or([0; 3], |stars| {
            [
                stars.across,
                stars.shares.len() / stars.across,
                stars.points,
            ]
            .map(|size| size as u32)
        });
        let mut settings = Vec::new();
        for strip in &self.strips {
            let of_strip = StackSettings {
                top: strip.top as u32,
                columns: self.width as u32,
                rows: strip.rows as u32,
                squares: [share.across, share.down, share.size].map(|size| size as u32),
                cells,
                is_first: u32::from(!self.has_trails),
                unused: [0; 2],
            };
            settings.extend_from_slice(bytemuck::bytes_of(&of_strip));
            settings.resize(settings.len().next_multiple_of(SETTINGS_APART), 0);
        }
        let (device, queue) = (&self.device, &self.queue);
        self.stack_settings.fill(device, queue, &settings);
        self.shares
            .fill(device, queue, bytemuck::cast_slice(&share.values));
        if let Some(stars) = stars {
            self.stars.fill(device, queue, &stars.shares);
        }
        let shared = [&self.stack_settings, &self.shares, &self.stars];
        self.run(
            &[program(&self.programs)],
            &self.stacking_layout,
            size_of::<StackSettings>(),
            0,
            &shared.map(|room| &room.buffer),
            |strip| {
                vec![
                    &strip.developed,
                    &strip.night,
                    &strip.trails,
                    &strip.foreground,
                    &strip.noise,
                ]
            },
        )
    }

    /// Fetches a picture from the card, of which each strip has a part. It has every point of the stack, or only one in
    /// `every` to the right and down.
    fn fetch(&self, part: fn(&Strip) -> &wgpu::Buffer, every: usize) -> Result<Picture, Trouble> {
        let [width, height] = [self.width, self.height].map(|size| size.div_ceil(every));
        let mut picture = Picture::black(width as u32, height as u32);
        self.fetch_strips(part, |top, light| {
            let light = bytemuck::cast_slice(light);
            picture.light[top / every * width..][..light.len()].copy_from_slice(light);
        })?;
        Ok(picture)
    }

    /// Fetches the numbers of each strip from the card. `take` gets them with the number of the strip's first row.
    fn fetch_strips(
        &self,
        part: fn(&Strip) -> &wgpu::Buffer,
        mut take: impl FnMut(usize, &[f32]),
    ) -> Result<(), Trouble> {
        for strip in &self.strips {
            let part = part(strip);
            let copy = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("copy"),
                size: part.size(),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut commands = self.device.create_command_encoder(&Default::default());
            commands.copy_buffer_to_buffer(part, 0, &copy, 0, None);
            commands.map_buffer_on_submit(&copy, wgpu::MapMode::Read, .., |_| {});
            self.submit(commands)?;
            let light = copy.get_mapped_range(..).map_err(|reason| {
                Trouble(format!("the picture can't be fetched from it ({reason})"))
            })?;
            take(strip.top, bytemuck::cast_slice(&light));
        }
        Ok(())
    }

    /// The rows of the picture that `rows` of some strips has, copied into rooms: for each pair, from the one into the
    /// other.
    fn gather(
        &self,
        commands: &mut wgpu::CommandEncoder,
        rows: &Range<usize>,
        pairs: &[(BufferOf, &Room)],
    ) {
        let of_row = self.width * 3 * FLOAT;
        for source in &self.strips {
            let from = rows.start.max(source.top);
            let to = rows.end.min(source.top + source.rows);
            if from >= to {
                continue;
            }
            let [in_source, in_room, size] = [from - source.top, from - rows.start, to - from]
                .map(|rows| (rows * of_row) as u64);
            for (light, room) in pairs {
                let light = light(source);
                commands.copy_buffer_to_buffer(light, in_source, &room.buffer, in_room, size);
            }
        }
    }

    /// Turns the developed frame back.
    fn straighten(&mut self, shifts: &Shifts) -> Result<(), Trouble> {
        let of_row = self.width * 3 * FLOAT;
        for number in 0..self.strips.len() {
            let numbers = self.width * self.strips[number].rows * 3;
            if self.strips[number].straight.size() < (numbers * FLOAT) as u64 {
                self.strips[number].straight = self.part_of_picture("straight", numbers);
            }
        }
        let rows: Vec<_> = (self.strips.iter())
            .map(|strip| shifts.rows_for(strip.top..strip.top + strip.rows, self.height))
            .collect();
        let mut settings = Vec::new();
        for (strip, rows) in self.strips.iter().zip(&rows) {
            let of_strip = StraightenSettings {
                columns: self.width as u32,
                height: self.height as u32,
                top: strip.top as u32,
                rows: strip.rows as u32,
                first_row: rows.start as u32,
                across: shifts.across as u32,
                unused: [0; 2],
            };
            settings.extend_from_slice(bytemuck::bytes_of(&of_strip));
            settings.resize(settings.len().next_multiple_of(SETTINGS_APART), 0);
        }
        let (device, queue) = (&self.device, &self.queue);
        self.straighten_settings.fill(device, queue, &settings);
        self.shifts
            .fill(device, queue, bytemuck::cast_slice(&shifts.values));
        let most = rows.iter().map(|rows| rows.len()).max().unwrap_or(0);
        self.around_strip.make(device, most * of_row);

        let mut commands = device.create_command_encoder(&Default::default());
        for (number, (strip, rows)) in self.strips.iter().zip(&rows).enumerate() {
            let developed: (BufferOf, _) = (|strip| &strip.developed, &self.around_strip);
            self.gather(&mut commands, rows, &[developed]);
            let buffers = [
                &self.straighten_settings.buffer,
                &self.shifts.buffer,
                &self.around_strip.buffer,
                &strip.straight,
            ];
            let size = size_of::<StraightenSettings>();
            let resources = self.resources(number, &self.straighten_layout, size, &buffers);
            let mut pass = commands.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &resources, &[]);
            pass.set_pipeline(&self.programs.straighten);
            let [across, down] = [self.width, strip.rows].map(|points| points.div_ceil(8) as u32);
            pass.dispatch_workgroups(across, down, 1);
        }
        self.submit(commands)?;
        for strip in &mut self.strips {
            std::mem::swap(&mut strip.straight, &mut strip.developed);
        }
        Ok(())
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

    /// `buffers` are in the order of the layout. The first one holds the settings of all strips.
    fn resources(
        &self,
        strip: usize,
        layout: &wgpu::BindGroupLayout,
        settings_size: usize,
        buffers: &[&wgpu::Buffer],
    ) -> wgpu::BindGroup {
        let settings = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: buffers[0],
            offset: (strip * SETTINGS_APART) as u64,
            size: wgpu::BufferSize::new(settings_size as u64),
        });
        let others = buffers[1..].iter().map(|buffer| buffer.as_entire_binding());
        let entries: Vec<_> = (0..)
            .zip(std::iter::once(settings).chain(others))
            .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &entries,
        })
    }
}

impl Stacker for GraphicsCard {
    fn develop(&mut self, frame: &Frame, shifts: Option<&Shifts>) -> Result<(), Trouble> {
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
        let shared = [
            &self.settings.buffer,
            &self.values.buffer,
            &self.levels.buffer,
            &self.cut_off.buffer,
            &self.srgb_light,
            &self.planes.buffer,
        ];
        self.run(
            &programs,
            &self.layout,
            size_of::<Settings>(),
            demosaic::MARGIN,
            &shared,
            |strip| vec![&strip.developed],
        )?;
        shifts.map_or(Ok(()), |shifts| self.straighten(shifts))
    }

    fn add_to_night(&mut self, share: &Share) -> Result<(), Trouble> {
        self.has_night = true;
        self.add(|programs| &programs.add_to_night, share, None)
    }

    fn add_to_foreground(&mut self, share: &ForegroundShare) -> Result<(), Trouble> {
        if !self.has_foreground {
            let size = |strip: &Strip| self.width * strip.rows * 4;
            let buffer = |strip| self.part_of_picture("foreground", size(strip));
            let buffers: Vec<_> = self.strips.iter().map(buffer).collect();
            for (strip, buffer) in self.strips.iter_mut().zip(buffers) {
                strip.foreground = buffer;
            }
            self.has_foreground = true;
        }
        self.add(|programs| &programs.add_to_foreground, share, None)
    }

    fn keep_brightest(&mut self, share: &Share, stars: Option<&StarPlaces>) -> Result<(), Trouble> {
        self.add(|programs| &programs.keep_brightest, share, stars)?;
        self.has_trails = true;
        Ok(())
    }

    fn remember(&mut self) -> Result<(), Trouble> {
        for number in 0..self.strips.len() {
            let numbers = self.width * self.strips[number].rows * 3;
            if self.strips[number].before.size() < (numbers * FLOAT) as u64 {
                self.strips[number].before = self.part_of_picture("before", numbers);
            }
            let strip = &mut self.strips[number];
            std::mem::swap(&mut strip.before, &mut strip.developed);
        }
        self.check()
    }

    fn close_gap(&mut self, gap: &Gap) -> Result<(), Trouble> {
        let (device, queue) = (&self.device, &self.queue);
        let of_row = self.width * 3 * FLOAT;
        let rows: Vec<_> = (self.strips.iter())
            .map(|strip| gap.rows_for(strip.top..strip.top + strip.rows, self.height))
            .collect();
        let mut settings = Vec::new();
        for (strip, rows) in self.strips.iter().zip(&rows) {
            let of_strip = GapSettings {
                columns: self.width as u32,
                height: self.height as u32,
                top: strip.top as u32,
                rows: strip.rows as u32,
                first_row: rows.start as u32,
                across: gap.across as u32,
                unused: [0; 2],
            };
            settings.extend_from_slice(bytemuck::bytes_of(&of_strip));
            settings.resize(settings.len().next_multiple_of(SETTINGS_APART), 0);
        }
        self.gap_settings.fill(device, queue, &settings);
        self.gap
            .fill(device, queue, bytemuck::cast_slice(&gap.values));
        let most = rows.iter().map(|rows| rows.len()).max().unwrap_or(0);
        for room in &mut self.around_gap {
            room.make(device, most * of_row);
        }

        let mut commands = device.create_command_encoder(&Default::default());
        for (number, (strip, rows)) in self.strips.iter().zip(&rows).enumerate() {
            let [before, after] = &self.around_gap;
            let frames: [(BufferOf, &Room); 2] = [
                (|strip| &strip.before, before),
                (|strip| &strip.developed, after),
            ];
            self.gather(&mut commands, rows, &frames);
            let buffers = [
                &self.gap_settings.buffer,
                &self.gap.buffer,
                &before.buffer,
                &after.buffer,
                &strip.trails,
                &strip.night,
            ];
            let resources =
                self.resources(number, &self.gap_layout, size_of::<GapSettings>(), &buffers);
            let mut pass = commands.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &resources, &[]);
            pass.set_pipeline(&self.programs.close_gap);
            let [across, down] = [self.width, strip.rows].map(|points| points.div_ceil(8) as u32);
            pass.dispatch_workgroups(across, down, 1);
        }
        self.submit(commands)
    }

    fn finish(self: Box<Self>) -> Result<Layers, Trouble> {
        let night = if self.has_night {
            Some(self.fetch(|strip| &strip.night, 1)?)
        } else {
            None
        };
        let foreground = match night.clone().filter(|_| self.has_foreground) {
            Some(mut picture) => {
                self.fetch_strips(
                    |strip| &strip.foreground,
                    |top, sums| {
                        let (sums, _) = sums.as_chunks();
                        let light = picture.light[top * self.width..].iter_mut();
                        for (light, sums) in light.zip(sums) {
                            *light = processor::average(*sums, *light);
                        }
                    },
                )?;
                Some(picture)
            }
            None => None,
        };
        Ok(Layers {
            night,
            foreground,
            trails: self.fetch(|strip| &strip.trails, 1)?,
            noise: self.fetch(|strip| &strip.noise, 2)?,
        })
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

/// A layout for programs that need settings and some storage.
fn layout(device: &wgpu::Device, storage: &[wgpu::BufferBindingType]) -> wgpu::BindGroupLayout {
    let kinds = std::iter::once(&wgpu::BufferBindingType::Uniform).chain(storage);
    let entries: Vec<_> = (0..)
        .zip(kinds)
        .map(|(binding, &ty)| wgpu::BindGroupLayoutEntry {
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
    fn new(
        device: &wgpu::Device,
        [layout, stacking_layout, gap_layout, straighten_layout]: [&wgpu::BindGroupLayout; 4],
    ) -> Self {
        let constants = [
            ("MARGIN", demosaic::MARGIN as f64),
            ("DEPTHS", DEPTHS.len() as f64),
            ("BLOCK", BLOCK as f64),
            ("NOISE", demosaic::NOISE.into()),
            ("DARK", demosaic::DARK.into()),
        ];
        let program = |source, layout, constants| {
            let module = device.create_shader_module(source);
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts: &[Some(layout)],
                ..Default::default()
            });
            move |name| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(name),
                    layout: Some(&layout),
                    module: &module,
                    entry_point: Some(name),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants,
                        ..Default::default()
                    },
                    cache: None,
                })
            }
        };
        let with_light_between_points = |source: &str| wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(
                [include_str!("between_points.wgsl"), source]
                    .join("\n")
                    .into(),
            ),
        };
        let develop = program(
            wgpu::include_wgsl!("graphics_card.wgsl"),
            layout,
            &constants,
        );
        let stack = program(wgpu::include_wgsl!("stacking.wgsl"), stacking_layout, &[]);
        let of_gaps = [
            ("APART", Gap::APART as f64),
            ("UNSEEN_NOISE", UNSEEN_NOISE.into()),
        ];
        let short_gaps = with_light_between_points(include_str!("short_gaps.wgsl"));
        let close = program(short_gaps, gap_layout, &of_gaps);
        let of_shifts = [("APART", Shifts::APART as f64)];
        let straighten = program(
            with_light_between_points(include_str!("straighten.wgsl")),
            straighten_layout,
            &of_shifts,
        );
        Self {
            develop_finished: develop("develop_finished"),
            develop_all_colours: develop("develop_all_colours"),
            bayer: [
                "take_off_black",
                "find_directions",
                "add_green",
                "add_red_and_blue_from_corners",
                "add_red_and_blue_from_sides",
                "finish",
            ]
            .map(&develop),
            x_trans: [
                "take_off_black",
                "add_x_trans_green",
                "add_x_trans_red_and_blue",
                "finish",
            ]
            .map(&develop),
            add_to_night: stack("add_to_night"),
            add_to_foreground: stack("add_to_foreground"),
            keep_brightest: stack("keep_brightest"),
            close_gap: close("close_gap"),
            straighten: straighten("straighten"),
        }
    }
}
