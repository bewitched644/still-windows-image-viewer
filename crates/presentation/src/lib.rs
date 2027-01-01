//! STILL's final presentation owner.
//!
//! GPUI and its renderer only produce scene colour into an off-screen texture.
//! This crate owns the visible HWND surface from that point onward: the
//! DirectComposition target, the premultiplied-alpha swap chain, the analytic
//! rounded silhouette and the single final GPU submit. UI layers never decide
//! window alpha.

#![cfg(target_os = "windows")]

use std::{
    collections::HashMap,
    mem::size_of,
    ptr, slice,
    sync::{Mutex, OnceLock},
};

use anyhow::{Context, Result, ensure};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
        Direct3D11::{
            D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_WRITE,
            D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_FLOAT32_MAX,
            D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC,
            D3D11_SAMPLER_DESC, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP,
            D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT,
            ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader,
            ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState,
            ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
        },
        DirectComposition::{
            DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
        },
        Dxgi::{
            Common::{
                DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
            },
            DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
            DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice,
            IDXGIFactory2, IDXGISwapChain1,
        },
        Gdi::{ClientToScreen, CreateRectRgn, DeleteObject, HGDIOBJ, ScreenToClient, SetWindowRgn},
    },
    UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, GetWindowRect, HTTRANSPARENT,
        SetWindowLongPtrW, WM_NCHITTEST, WNDPROC,
    },
};

const SWAP_CHAIN_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
const SWAP_CHAIN_BUFFERS: u32 = 2;
const MAX_REGIONS: usize = 8;
const HDR_SWAP_CHAIN_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;

/// 用户显式进入的原始 HDR 预览帧；仅驻留在当前预览期间。
pub struct HdrPreviewFrame {
    pub width: u32,
    pub height: u32,
    pub rgba16f: Vec<u16>,
}

/// Paper Shaders' MeshGradient accepts at most ten weighted colour spots.
pub const WALL_MATERIAL_MAX_COLORS: usize = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WallMaterialLayout {
    /// Full exhibition wall: the Paper mesh with black family competition.
    #[default]
    Surface,
    /// Minimal rail: an isotropic horizontal slice of the same Paper mesh.
    Rail,
    /// Settings: static neutral ink-glass texture only. It deliberately ignores
    /// photograph pigments, saturation and ambient motion.
    Settings,
}

/// One GPU-evaluated exhibition material. The application supplies two vivid
/// photo-pixel pigments already faded toward black; this crate only carries
/// those calibrated stops to the final composition pass.
#[derive(Clone, Debug, PartialEq)]
pub struct WallMaterial {
    /// sRGB pigment stops; alpha is the upstream Paper Shaders colour weight.
    pub colors: [[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    pub color_count: u8,
    pub previous_colors: [[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    pub previous_color_count: u8,
    /// Eased 0..1 dissolve from the previous photograph's palette.
    pub transition: f32,
    /// `u_time` in seconds for the upstream mesh-gradient trajectories.
    pub time: f32,
    /// Physical target rectangle (left, top, right, bottom) of the material.
    /// Exhibition covers the whole window; the attached minimal rail maps the
    /// same material into the rail so its colours are sampled across its width.
    pub bounds: [f32; 4],
    pub distortion: f32,
    pub swirl: f32,
    pub grain_mixer: f32,
    pub grain_overlay: f32,
    /// STILL's smoked-glass finish, applied after the upstream shader.
    pub exposure: f32,
    pub vignette: f32,
    /// User-controlled wall spectrum: 0 is neutral grey, 1 keeps the sampled
    /// pigments unchanged, values above 1 deepen their chroma around luma.
    pub saturation: f32,
    /// User-controlled strength of the lens bend and Glassloom-style finish.
    pub glass: f32,
    /// Selects the surface or the rail-specific presentation of the same two
    /// calibrated pigments. Exhibition walls always use `Surface`.
    pub layout: WallMaterialLayout,
    /// Dark reserve RGB; w carries the user's wall saturation to the shader.
    pub absorber: [f32; 4],
}

impl WallMaterial {
    pub fn empty() -> Self {
        Self {
            colors: [[0.0; 4]; WALL_MATERIAL_MAX_COLORS],
            color_count: 0,
            previous_colors: [[0.0; 4]; WALL_MATERIAL_MAX_COLORS],
            previous_color_count: 0,
            transition: 1.0,
            time: 0.0,
            bounds: [0.0; 4],
            distortion: 0.0,
            swirl: 0.0,
            grain_mixer: 0.0,
            grain_overlay: 0.0,
            exposure: 1.0,
            vignette: 0.0,
            saturation: 1.0,
            glass: 1.0,
            layout: WallMaterialLayout::Surface,
            absorber: [0.0; 4],
        }
    }
}

struct RegisteredHdrFrame {
    generation: u64,
    frame: HdrPreviewFrame,
}

static HDR_FRAMES: OnceLock<Mutex<HashMap<isize, RegisteredHdrFrame>>> = OnceLock::new();
static HDR_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static WALL_MATERIALS: OnceLock<Mutex<HashMap<isize, WallMaterial>>> = OnceLock::new();

fn wall_materials() -> &'static Mutex<HashMap<isize, WallMaterial>> {
    WALL_MATERIALS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Publishes the material evaluated underneath transparent GPUI pixels for
/// one HWND. Passing `None` restores ordinary opaque-scene composition.
pub fn set_wall_material(hwnd: isize, material: Option<WallMaterial>) {
    let mut materials = wall_materials()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match material {
        Some(material) => {
            materials.insert(hwnd, material);
        }
        None => {
            materials.remove(&hwnd);
        }
    }
}

fn wall_material(hwnd: isize) -> Option<WallMaterial> {
    wall_materials()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&hwnd)
        .cloned()
}

pub fn set_hdr_preview(hwnd: isize, frame: Option<HdrPreviewFrame>) {
    let mut frames = HDR_FRAMES
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if let Some(frame) = frame {
        let generation = HDR_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        frames.insert(hwnd, RegisteredHdrFrame { generation, frame });
    } else {
        frames.remove(&hwnd);
    }
}

/// A rounded rectangle in physical target pixels (already multiplied by DPI).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub radius: f32,
}

/// The one and only description of visible window pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum PresentationShape {
    /// Entire client area, fully opaque. Used by maximized windows.
    Full,
    /// Union of rounded rectangles. Everything outside them is transparent.
    Rounded(Vec<RoundedRect>),
}

impl PresentationShape {
    pub fn single(rect: RoundedRect) -> Self {
        Self::Rounded(vec![rect])
    }

    fn region_count(&self) -> usize {
        match self {
            Self::Full => 0,
            Self::Rounded(regions) => regions.len(),
        }
    }
}

static SHAPES: OnceLock<Mutex<HashMap<isize, PresentationShape>>> = OnceLock::new();

fn shapes() -> &'static Mutex<HashMap<isize, PresentationShape>> {
    SHAPES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Publishes the shape for one native window. Called by the application from
/// render with logical layout data converted to physical pixels.
pub fn set_presentation_shape(hwnd: isize, shape: PresentationShape) {
    // Top-level HTTRANSPARENT alone does not route a point to windows owned
    // by other processes (WindowFromPoint still returns this HWND). Give the
    // native window a bounding region as well. It contains the complete
    // silhouette, so the final shader still owns the smooth rounded corners,
    // while the large transparent rectangular margins leave hit-testing.
    apply_native_hit_region(hwnd, &shape);
    shapes()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(hwnd, shape);
}

fn apply_native_hit_region(hwnd: isize, shape: &PresentationShape) {
    if hwnd == 0 {
        return;
    }
    let native = HWND(hwnd as *mut std::ffi::c_void);
    let PresentationShape::Rounded(regions) = shape else {
        let _ = unsafe { SetWindowRgn(native, None, true) };
        return;
    };
    let Some(first) = regions.first() else {
        return;
    };
    let mut left = first.left;
    let mut top = first.top;
    let mut right = first.right;
    let mut bottom = first.bottom;
    for region in &regions[1..] {
        left = left.min(region.left);
        top = top.min(region.top);
        right = right.max(region.right);
        bottom = bottom.max(region.bottom);
    }
    // `shape` is in client/surface coordinates (0..viewport), while
    // SetWindowRgn expects window coordinates. With a hidden caption and
    // WS_THICKFRAME the client origin sits inside the invisible resize border;
    // using surface coordinates directly clipped the right/bottom rounded
    // corners away and squared them off.
    let mut window_rect = RECT::default();
    let mut client_origin = POINT { x: 0, y: 0 };
    let _ = unsafe { GetWindowRect(native, &mut window_rect) };
    let _ = unsafe { ClientToScreen(native, &mut client_origin) };
    let offset_x = (client_origin.x - window_rect.left) as f32;
    let offset_y = (client_origin.y - window_rect.top) as f32;
    let left = (left + offset_x).floor().max(i32::MIN as f32) as i32;
    let top = (top + offset_y).floor().max(i32::MIN as f32) as i32;
    let right = (right + offset_x).ceil().min(i32::MAX as f32) as i32;
    let bottom = (bottom + offset_y).ceil().min(i32::MAX as f32) as i32;
    if right <= left || bottom <= top {
        return;
    }
    let region = unsafe { CreateRectRgn(left, top, right, bottom) };
    if region.0.is_null() {
        return;
    }
    let accepted = unsafe { SetWindowRgn(native, Some(region), true) };
    if accepted == 0 {
        // Windows owns the region only after a successful SetWindowRgn.
        let _ = unsafe { DeleteObject(HGDIOBJ(region.0)) };
    }
}

/// The GPU frame thread reads the latest committed shape. A newly created
/// window defaults to opaque until its first layout publishes a silhouette.
pub fn presentation_shape(hwnd: isize) -> PresentationShape {
    shapes()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&hwnd)
        .cloned()
        .unwrap_or(PresentationShape::Full)
}

pub fn forget_presentation_shape(hwnd: isize) {
    shapes()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&hwnd);
}

static ORIGINAL_WNDPROC: OnceLock<Mutex<HashMap<isize, isize>>> = OnceLock::new();

fn original_window_procs() -> &'static Mutex<HashMap<isize, isize>> {
    ORIGINAL_WNDPROC.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Installs input hit-testing that follows the same rounded regions as the
/// GPU silhouette. Points outside the visible union return HTTRANSPARENT so
/// the floating photo window does not swallow clicks aimed at the desktop or
/// windows underneath its transparent margins.
pub fn install_hit_test(hwnd_key: isize) -> bool {
    if hwnd_key == 0 {
        return false;
    }
    // Subclassing is one-shot per HWND: repeat calls keep the first original
    // procedure instead of replacing it with our own and recursing forever.
    if original_window_procs()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .contains_key(&hwnd_key)
    {
        return true;
    }
    let hwnd = HWND(hwnd_key as *mut std::ffi::c_void);
    let previous = unsafe {
        SetWindowLongPtrW(
            hwnd,
            GWLP_WNDPROC,
            presentation_window_proc as *const () as isize,
        )
    };
    if previous == 0 {
        return false;
    }
    original_window_procs()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(hwnd_key, previous);
    true
}

fn rounded_rect_contains(region: RoundedRect, x: f32, y: f32) -> bool {
    let half_width = (region.right - region.left) * 0.5;
    let half_height = (region.bottom - region.top) * 0.5;
    if half_width < 0.0 || half_height < 0.0 {
        return false;
    }
    let radius = region.radius.clamp(0.0, half_width.min(half_height));
    let center_x = (region.left + region.right) * 0.5;
    let center_y = (region.top + region.bottom) * 0.5;
    let qx = (x - center_x).abs() - half_width + radius;
    let qy = (y - center_y).abs() - half_height + radius;
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    outside + inside - radius <= 0.0
}

unsafe extern "system" fn presentation_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let key = hwnd.0 as isize;
    let original = original_window_procs()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&key)
        .copied();
    let Some(original) = original else {
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    };
    // SAFETY: the value was returned by SetWindowLongPtrW for this same
    // window class and remains valid for the lifetime of the HWND.
    let original: WNDPROC = unsafe { std::mem::transmute(original) };
    let result = unsafe { CallWindowProcW(original, hwnd, message, wparam, lparam) };
    if message != WM_NCHITTEST {
        return result;
    }

    let PresentationShape::Rounded(regions) = presentation_shape(key) else {
        return result;
    };
    let raw = lparam.0;
    let mut point = POINT {
        x: (raw & 0xffff) as u16 as i16 as i32,
        y: ((raw >> 16) & 0xffff) as u16 as i16 as i32,
    };
    let _ = unsafe { ScreenToClient(hwnd, &mut point) };
    if regions
        .iter()
        .any(|region| rounded_rect_contains(*region, point.x as f32, point.y as f32))
    {
        result
    } else {
        LRESULT(HTTRANSPARENT as isize)
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CompositeConstants {
    rects: [[f32; 4]; MAX_REGIONS],
    radii: [[f32; 4]; MAX_REGIONS],
    region_count: u32,
    hdr_active: u32,
    hdr_white_scale: f32,
    hdr_pad: f32,
    hdr_source_size: [f32; 2],
    hdr_target_size: [f32; 2],
}

impl CompositeConstants {
    fn new(shape: &PresentationShape) -> Self {
        let mut constants = Self {
            rects: [[0.0; 4]; MAX_REGIONS],
            radii: [[0.0; 4]; MAX_REGIONS],
            region_count: 0,
            hdr_active: 0,
            hdr_white_scale: 1.0,
            hdr_pad: 0.0,
            hdr_source_size: [1.0, 1.0],
            hdr_target_size: [1.0, 1.0],
        };
        let PresentationShape::Rounded(regions) = shape else {
            return constants;
        };
        let mut count = 0usize;
        for region in regions {
            if count == MAX_REGIONS
                || !region.left.is_finite()
                || !region.top.is_finite()
                || !region.right.is_finite()
                || !region.bottom.is_finite()
                || region.right <= region.left
                || region.bottom <= region.top
            {
                continue;
            }
            constants.rects[count] = [region.left, region.top, region.right, region.bottom];
            constants.radii[count][0] = region.radius.max(0.0);
            count += 1;
        }
        // Zero sentinel means Full. An explicitly empty Rounded shape must
        // instead evaluate every probe against degenerate rects (transparent).
        constants.region_count = if count == 0 { u32::MAX } else { count as u32 };
        constants
    }
}

/// Mirrors `MaterialConstants` in composite.hlsl. Every member is a float4
/// (or an array of float4), so Rust and HLSL have identical 16-byte packing.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct MaterialConstants {
    current_colors: [[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    previous_colors: [[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    /// time, transition, current colour count, previous colour count
    flow: [f32; 4],
    /// distortion, swirl, grain mixer, grain overlay
    optics: [f32; 4],
    /// exposure, vignette, layout, glass strength
    grade: [f32; 4],
    /// physical left, top, width, height
    viewport: [f32; 4],
    /// dark reserve RGB, wall saturation in w
    absorber: [f32; 4],
}

const _: () = assert!(size_of::<MaterialConstants>() == 400);

impl MaterialConstants {
    fn new(material: Option<&WallMaterial>) -> Self {
        let mut constants = Self {
            current_colors: [[0.0; 4]; WALL_MATERIAL_MAX_COLORS],
            previous_colors: [[0.0; 4]; WALL_MATERIAL_MAX_COLORS],
            flow: [0.0; 4],
            optics: [0.0; 4],
            grade: [1.0, 0.0, 0.0, 1.0],
            viewport: [0.0; 4],
            absorber: [0.0, 0.0, 0.0, 1.0],
        };
        let Some(material) = material else {
            return constants;
        };
        let finite = |value: f32, fallback: f32| {
            if value.is_finite() { value } else { fallback }
        };
        let sanitize = |color: [f32; 4]| -> [f32; 4] {
            [
                finite(color[0], 0.0).clamp(0.0, 1.0),
                finite(color[1], 0.0).clamp(0.0, 1.0),
                finite(color[2], 0.0).clamp(0.0, 1.0),
                finite(color[3], 0.0).clamp(0.0, 1.0),
            ]
        };
        let current_count = usize::from(material.color_count).min(WALL_MATERIAL_MAX_COLORS);
        let previous_count =
            usize::from(material.previous_color_count).min(WALL_MATERIAL_MAX_COLORS);
        for index in 0..current_count {
            constants.current_colors[index] = sanitize(material.colors[index]);
        }
        for index in 0..previous_count {
            constants.previous_colors[index] = sanitize(material.previous_colors[index]);
        }
        let [left, top, right, bottom] = material.bounds;
        let left = finite(left, 0.0);
        let top = finite(top, 0.0);
        let width = (finite(right, left) - left).max(0.0);
        let height = (finite(bottom, top) - top).max(0.0);
        let bounds_valid = width > 0.0 && height > 0.0;
        constants.flow = [
            finite(material.time, 0.0),
            finite(material.transition, 1.0).clamp(0.0, 1.0),
            if bounds_valid {
                current_count as f32
            } else {
                0.0
            },
            if bounds_valid && previous_count > 0 {
                previous_count as f32
            } else {
                0.0
            },
        ];
        constants.optics = [
            finite(material.distortion, 0.0).max(0.0),
            finite(material.swirl, 0.0).max(0.0),
            finite(material.grain_mixer, 0.0).clamp(0.0, 1.0),
            finite(material.grain_overlay, 0.0).max(0.0),
        ];
        constants.grade = [
            finite(material.exposure, 1.0).clamp(0.0, 4.0),
            finite(material.vignette, 0.0).clamp(0.0, 1.0),
            match material.layout {
                WallMaterialLayout::Surface => 0.0,
                WallMaterialLayout::Rail => 1.0,
                WallMaterialLayout::Settings => 2.0,
            },
            finite(material.glass, 1.0).clamp(0.0, 1.5),
        ];
        constants.viewport = [left, top, width, height];
        constants.absorber = [
            finite(material.absorber[0], 0.0).clamp(0.0, 1.0),
            finite(material.absorber[1], 0.0).clamp(0.0, 1.0),
            finite(material.absorber[2], 0.0).clamp(0.0, 1.0),
            finite(material.saturation, 1.0).clamp(0.4, 1.6),
        ];
        constants
    }
}

struct CompositePipeline {
    vertex: ID3D11VertexShader,
    fragment: ID3D11PixelShader,
    constants: ID3D11Buffer,
    material: ID3D11Buffer,
    rasterizer: ID3D11RasterizerState,
    hdr_sampler: ID3D11SamplerState,
}

impl CompositePipeline {
    fn new(device: &ID3D11Device) -> Result<Self> {
        let vertex_bytes = include_bytes!(concat!(env!("OUT_DIR"), "/composite_vertex.cso"));
        let fragment_bytes = include_bytes!(concat!(env!("OUT_DIR"), "/composite_fragment.cso"));
        let mut vertex = None;
        let mut fragment = None;
        unsafe {
            device.CreateVertexShader(vertex_bytes, None, Some(&mut vertex))?;
            device.CreatePixelShader(fragment_bytes, None, Some(&mut fragment))?;
        }

        let buffer_desc = windows::Win32::Graphics::Direct3D11::D3D11_BUFFER_DESC {
            ByteWidth: size_of::<CompositeConstants>() as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut constants = None;
        unsafe { device.CreateBuffer(&buffer_desc, None, Some(&mut constants))? };
        let material_buffer_desc = windows::Win32::Graphics::Direct3D11::D3D11_BUFFER_DESC {
            ByteWidth: size_of::<MaterialConstants>() as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut material = None;
        unsafe {
            device.CreateBuffer(&material_buffer_desc, None, Some(&mut material))?;
        }

        let rasterizer_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            FrontCounterClockwise: false.into(),
            DepthBias: 0,
            DepthBiasClamp: 0.0,
            SlopeScaledDepthBias: 0.0,
            DepthClipEnable: true.into(),
            ScissorEnable: false.into(),
            MultisampleEnable: false.into(),
            AntialiasedLineEnable: false.into(),
        };
        let mut rasterizer = None;
        unsafe { device.CreateRasterizerState(&rasterizer_desc, Some(&mut rasterizer))? };

        let sampler_desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: windows::Win32::Graphics::Direct3D11::D3D11_COMPARISON_ALWAYS,
            BorderColor: [0.0; 4],
            MinLOD: 0.0,
            MaxLOD: D3D11_FLOAT32_MAX,
        };
        let mut hdr_sampler = None;
        unsafe { device.CreateSamplerState(&sampler_desc, Some(&mut hdr_sampler))? };

        Ok(Self {
            vertex: vertex.context("vertex shader")?,
            fragment: fragment.context("pixel shader")?,
            constants: constants.context("composite constants")?,
            material: material.context("material constants")?,
            rasterizer: rasterizer.context("rasterizer")?,
            hdr_sampler: hdr_sampler.context("HDR sampler")?,
        })
    }
}

struct CompositionTarget {
    _device: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
}

/// Owns the final visible swap chain and composition tree for one HWND.
pub struct PresentationSurface {
    hwnd: HWND,
    width: u32,
    height: u32,
    swap_chain: IDXGISwapChain1,
    render_target_view: Option<ID3D11RenderTargetView>,
    pipeline: CompositePipeline,
    device: ID3D11Device,
    dxgi_device: IDXGIDevice,
    hdr_swap_chain: Option<IDXGISwapChain1>,
    hdr_render_target_view: Option<ID3D11RenderTargetView>,
    hdr_texture: Option<ID3D11Texture2D>,
    hdr_srv: Option<ID3D11ShaderResourceView>,
    hdr_generation: u64,
    hdr_presenting: bool,
    _composition: CompositionTarget,
}

impl PresentationSurface {
    pub fn new(
        device: &ID3D11Device,
        dxgi_device: &IDXGIDevice,
        hwnd: HWND,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        let width = width.max(1);
        let height = height.max(1);
        let adapter = unsafe { dxgi_device.GetAdapter() }.context("DXGI adapter")?;
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent() }.context("DXGI factory2")?;
        let description = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: SWAP_CHAIN_FORMAT,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: SWAP_CHAIN_BUFFERS,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let swap_chain =
            unsafe { factory.CreateSwapChainForComposition(device, &description, None) }
                .context("Creating premultiplied composition swap chain")?;
        let composition_device: IDCompositionDevice =
            unsafe { DCompositionCreateDevice(dxgi_device) }
                .context("Creating DirectComposition device")?;
        let composition_target = unsafe { composition_device.CreateTargetForHwnd(hwnd, false) }
            .context("Attaching DirectComposition to HWND")?;
        let composition_visual = unsafe { composition_device.CreateVisual() }
            .context("Creating DirectComposition visual")?;
        unsafe {
            composition_visual
                .SetContent(&swap_chain)
                .context("Binding swap chain to visual")?;
            composition_target
                .SetRoot(&composition_visual)
                .context("Setting visual root")?;
            composition_device
                .Commit()
                .context("Committing DirectComposition tree")?;
        }

        let render_target_view = create_back_buffer_view(device, &swap_chain)?;
        let pipeline = CompositePipeline::new(device)?;
        Ok(Self {
            hwnd,
            width,
            height,
            swap_chain,
            render_target_view: Some(render_target_view),
            pipeline,
            device: device.clone(),
            dxgi_device: dxgi_device.clone(),
            hdr_swap_chain: None,
            hdr_render_target_view: None,
            hdr_texture: None,
            hdr_srv: None,
            hdr_generation: 0,
            hdr_presenting: false,
            _composition: CompositionTarget {
                _device: composition_device,
                _target: composition_target,
                _visual: composition_visual,
            },
        })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn resize(&mut self, device: &ID3D11Device, width: u32, height: u32) -> Result<()> {
        let width = width.max(1);
        let height = height.max(1);
        if (width, height) == (self.width, self.height) {
            return Ok(());
        }
        self.render_target_view.take();
        unsafe {
            self.swap_chain
                .ResizeBuffers(
                    SWAP_CHAIN_BUFFERS,
                    width,
                    height,
                    SWAP_CHAIN_FORMAT,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
                .context("Resizing presentation swap chain")?;
        }
        self.render_target_view = Some(create_back_buffer_view(device, &self.swap_chain)?);
        self.width = width;
        self.height = height;
        Ok(())
    }

    /// Composites one opaque scene texture through the final analytic
    /// silhouette and submits it to DirectComposition exactly once.
    pub fn present(
        &mut self,
        context: &ID3D11DeviceContext,
        content: &ID3D11ShaderResourceView,
        shape: &PresentationShape,
    ) -> Result<()> {
        let registered_frames = HDR_FRAMES
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let preview = registered_frames
            .get(&(self.hwnd.0 as isize))
            .map(|registered| (registered.generation, &registered.frame));
        if let Some((generation, frame)) = preview {
            return self.present_hdr_preview(context, content, shape, generation, frame);
        }
        if self.hdr_presenting {
            unsafe {
                self._composition._visual.SetContent(&self.swap_chain)?;
                self._composition._device.Commit()?;
            }
            self.hdr_presenting = false;
        }
        ensure!(
            shape.region_count() <= MAX_REGIONS,
            "presentation shape exceeds {MAX_REGIONS} regions"
        );
        let mut constants = CompositeConstants::new(shape);
        constants.hdr_target_size = [self.width as f32, self.height as f32];
        let material = wall_material(self.hwnd.0 as isize);
        let material_constants = MaterialConstants::new(material.as_ref().filter(|material| {
            material.color_count > 0 || material.layout == WallMaterialLayout::Settings
        }));
        let render_target_view = self
            .render_target_view
            .as_ref()
            .context("presentation back buffer unavailable")?;
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: self.width as f32,
            Height: self.height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let unbound: [Option<ID3D11ShaderResourceView>; 2] = [None, None];
        let constants_buffer = Some(self.pipeline.constants.clone());
        let material_buffer = Some(self.pipeline.material.clone());

        unsafe {
            // The scene texture must not remain bound as a render target while
            // it is sampled as shader input.
            context.OMSetRenderTargets(None, None);
            context.OMSetRenderTargets(
                Some(slice::from_ref(&Some(render_target_view.clone()))),
                None,
            );
            context.RSSetViewports(Some(slice::from_ref(&viewport)));
            context.RSSetState(Some(&self.pipeline.rasterizer));
            context.OMSetBlendState(None, None, u32::MAX);
            context.OMSetDepthStencilState(None, 0);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.VSSetShader(&self.pipeline.vertex, None);
            context.PSSetShader(&self.pipeline.fragment, None);
            context.PSSetConstantBuffers(0, Some(slice::from_ref(&constants_buffer)));
            context.PSSetConstantBuffers(1, Some(slice::from_ref(&material_buffer)));
            context.PSSetSamplers(
                0,
                Some(slice::from_ref(&Some(self.pipeline.hdr_sampler.clone()))),
            );

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(
                &self.pipeline.constants,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )?;
            ptr::write(mapped.pData.cast::<CompositeConstants>(), constants);
            context.Unmap(&self.pipeline.constants, 0);

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(
                &self.pipeline.material,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )?;
            ptr::write(mapped.pData.cast::<MaterialConstants>(), material_constants);
            context.Unmap(&self.pipeline.material, 0);

            context.PSSetShaderResources(0, Some(slice::from_ref(&Some(content.clone()))));
            context.PSSetShaderResources(1, Some(slice::from_ref(&None)));
            context.Draw(4, 0);
            context.PSSetShaderResources(0, Some(&unbound));
        }

        let result = unsafe { self.swap_chain.Present(0, DXGI_PRESENT(0)) };
        result.ok().context("Presenting STILL composition frame")
    }

    fn present_hdr_preview(
        &mut self,
        context: &ID3D11DeviceContext,
        content: &ID3D11ShaderResourceView,
        shape: &PresentationShape,
        generation: u64,
        frame: &HdrPreviewFrame,
    ) -> Result<()> {
        ensure!(frame.width > 0 && frame.height > 0, "empty HDR preview");
        ensure!(
            frame.rgba16f.len() == frame.width as usize * frame.height as usize * 4,
            "bad HDR preview"
        );
        self.ensure_hdr_target()?;
        if self.hdr_generation != generation {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: frame.width,
                Height: frame.height,
                MipLevels: 1,
                ArraySize: 1,
                Format: HDR_SWAP_CHAIN_FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let init = D3D11_SUBRESOURCE_DATA {
                pSysMem: frame.rgba16f.as_ptr().cast(),
                SysMemPitch: frame.width * 8,
                SysMemSlicePitch: 0,
            };
            let mut texture = None;
            let mut srv = None;
            unsafe {
                self.device
                    .CreateTexture2D(&desc, Some(&init), Some(&mut texture))?;
                self.device.CreateShaderResourceView(
                    texture.as_ref().unwrap(),
                    None,
                    Some(&mut srv),
                )?;
            }
            self.hdr_texture = texture;
            self.hdr_srv = srv;
            self.hdr_generation = generation;
        }
        if !self.hdr_presenting {
            unsafe {
                self._composition
                    ._visual
                    .SetContent(self.hdr_swap_chain.as_ref().unwrap())?;
                self._composition._device.Commit()?;
            }
            self.hdr_presenting = true;
        }
        let mut constants = CompositeConstants::new(shape);
        constants.hdr_active = 1;
        constants.hdr_white_scale = 203.0 / 80.0;
        constants.hdr_source_size = [frame.width as f32, frame.height as f32];
        constants.hdr_target_size = [self.width as f32, self.height as f32];
        let rtv = self
            .hdr_render_target_view
            .as_ref()
            .context("HDR back buffer")?;
        let srv = self.hdr_srv.as_ref().context("HDR photo texture")?;
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: self.width as f32,
            Height: self.height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let unbound: [Option<ID3D11ShaderResourceView>; 2] = [None, None];
        let constants_buffer = Some(self.pipeline.constants.clone());
        let resources = [Some(content.clone()), Some(srv.clone())];
        unsafe {
            context.OMSetRenderTargets(None, None);
            context.OMSetRenderTargets(Some(slice::from_ref(&Some(rtv.clone()))), None);
            context.RSSetViewports(Some(slice::from_ref(&viewport)));
            context.RSSetState(Some(&self.pipeline.rasterizer));
            context.OMSetBlendState(None, None, u32::MAX);
            context.OMSetDepthStencilState(None, 0);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.VSSetShader(&self.pipeline.vertex, None);
            context.PSSetShader(&self.pipeline.fragment, None);
            context.PSSetConstantBuffers(0, Some(slice::from_ref(&constants_buffer)));
            context.PSSetSamplers(
                0,
                Some(slice::from_ref(&Some(self.pipeline.hdr_sampler.clone()))),
            );
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(
                &self.pipeline.constants,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )?;
            ptr::write(mapped.pData.cast::<CompositeConstants>(), constants);
            context.Unmap(&self.pipeline.constants, 0);
            context.PSSetShaderResources(0, Some(&resources));
            context.Draw(4, 0);
            context.PSSetShaderResources(0, Some(&unbound));
        }
        let result = unsafe {
            self.hdr_swap_chain
                .as_ref()
                .unwrap()
                .Present(0, DXGI_PRESENT(0))
        };
        result.ok().context("Presenting native HDR scRGB frame")
    }

    fn ensure_hdr_target(&mut self) -> Result<()> {
        if self.hdr_swap_chain.is_some() {
            return Ok(());
        }
        let adapter = unsafe { self.dxgi_device.GetAdapter() }?;
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent() }?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: self.width,
            Height: self.height,
            Format: HDR_SWAP_CHAIN_FORMAT,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: SWAP_CHAIN_BUFFERS,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let chain = unsafe { factory.CreateSwapChainForComposition(&self.device, &desc, None) }
            .context("Creating FP16 scRGB composition swap chain")?;
        let rtv = create_back_buffer_view(&self.device, &chain)?;
        self.hdr_swap_chain = Some(chain);
        self.hdr_render_target_view = Some(rtv);
        Ok(())
    }
}

fn create_back_buffer_view(
    device: &ID3D11Device,
    swap_chain: &IDXGISwapChain1,
) -> Result<ID3D11RenderTargetView> {
    let back_buffer: windows::Win32::Graphics::Direct3D11::ID3D11Texture2D =
        unsafe { swap_chain.GetBuffer(0) }.context("Getting composition back buffer")?;
    let mut view = None;
    unsafe { device.CreateRenderTargetView(&back_buffer, None, Some(&mut view)) }
        .context("Creating back-buffer render target view")?;
    view.context("Missing back-buffer render target view")
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGION: RoundedRect = RoundedRect {
        left: 10.0,
        top: 20.0,
        right: 110.0,
        bottom: 70.0,
        radius: 12.0,
    };

    #[test]
    fn hit_test_accepts_body_and_rejects_transparent_corner() {
        assert!(rounded_rect_contains(REGION, 60.0, 45.0));
        assert!(rounded_rect_contains(REGION, 10.0, 45.0));
        assert!(!rounded_rect_contains(REGION, 9.0, 45.0));
        // (11, 21) lies inside the bounding box but outside the 12px arc.
        assert!(!rounded_rect_contains(REGION, 11.0, 21.0));
        assert!(rounded_rect_contains(REGION, 20.0, 30.0));
    }

    #[test]
    fn full_shape_and_empty_rounded_shape_have_expected_mask_modes() {
        assert_eq!(PresentationShape::Full.region_count(), 0);
        assert_eq!(PresentationShape::Rounded(Vec::new()).region_count(), 0);
        assert_eq!(PresentationShape::single(REGION).region_count(), 1);
        assert_eq!(
            CompositeConstants::new(&PresentationShape::Full).region_count,
            0
        );
        assert_eq!(
            CompositeConstants::new(&PresentationShape::Rounded(Vec::new())).region_count,
            u32::MAX
        );
    }

    #[test]
    fn wall_material_packs_palettes_flow_and_grade_for_the_final_shader() {
        let mut material = WallMaterial::empty();
        material.colors[0] = [0.4, 0.1, 0.2, 1.0];
        material.colors[1] = [0.1, 0.2, 0.5, 0.8];
        material.color_count = 2;
        material.previous_colors[0] = [0.3, 0.2, 0.1, 1.0];
        material.previous_color_count = 1;
        material.time = 6.25;
        material.transition = 0.35;
        material.bounds = [8.0, 12.0, 1506.0, 900.0];
        material.distortion = 0.62;
        material.swirl = 0.16;
        material.grain_mixer = 0.14;
        material.grain_overlay = 0.085;
        material.exposure = 1.0;
        material.vignette = 0.84;
        material.absorber = [0.012, 0.016, 0.02, 0.0];

        let packed = MaterialConstants::new(Some(&material));
        assert_eq!(packed.current_colors[0], [0.4, 0.1, 0.2, 1.0]);
        assert_eq!(packed.current_colors[1], [0.1, 0.2, 0.5, 0.8]);
        assert_eq!(packed.current_colors[2], [0.0; 4]);
        assert_eq!(packed.previous_colors[0], [0.3, 0.2, 0.1, 1.0]);
        assert_eq!(packed.flow, [6.25, 0.35, 2.0, 1.0]);
        assert_eq!(packed.optics, [0.62, 0.16, 0.14, 0.085]);
        assert_eq!(packed.grade, [1.0, 0.84, 0.0, 1.0]);
        assert_eq!(packed.viewport, [8.0, 12.0, 1498.0, 888.0]);
        assert_eq!(packed.absorber, [0.012, 0.016, 0.02, 1.0]);

        material.saturation = 1.42;
        material.glass = 0.63;
        let tuned = MaterialConstants::new(Some(&material));
        assert_eq!(tuned.absorber[3], 1.42);
        assert_eq!(tuned.grade[3], 0.63);

        material.layout = WallMaterialLayout::Rail;
        assert_eq!(MaterialConstants::new(Some(&material)).grade[2], 1.0);
        material.layout = WallMaterialLayout::Settings;
        assert_eq!(MaterialConstants::new(Some(&material)).grade[2], 2.0);
    }

    #[test]
    fn invalid_wall_material_bounds_disable_the_procedural_layer() {
        let mut material = WallMaterial::empty();
        material.colors[0] = [0.5, 0.2, 0.1, 1.0];
        material.color_count = 1;
        material.bounds = [10.0, 10.0, 10.0, 40.0];
        assert_eq!(MaterialConstants::new(Some(&material)).flow[2], 0.0);
        material.bounds = [0.0, 0.0, 800.0, 600.0];
        assert_eq!(MaterialConstants::new(Some(&material)).flow[2], 1.0);
        assert_eq!(MaterialConstants::new(None).flow, [0.0; 4]);
    }
}
