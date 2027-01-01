//! Independent pure-colour probe for the STILL presentation surface.
//!
//! It deliberately does not link GPUI. A solid texture is composited through
//! the same `still_presentation` shader and DirectComposition path used by the
//! final renderer, so edge quality can be judged before any product page is
//! touched.

use std::{
    ffi::c_void,
    mem::size_of,
    ptr::null_mut,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use still_presentation::{PresentationShape, PresentationSurface, RoundedRect};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::{
            Direct3D::{
                D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_11_1,
            },
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
                D3D11_USAGE_DEFAULT, D3D11CreateDevice,
            },
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, Common::DXGI_SAMPLE_DESC, IDXGIDevice},
            Gdi::CreateSolidBrush,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE,
            PeekMessageW, RegisterClassW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
            WNDCLASSW,
        },
    },
    core::Interface,
};

const WS_OVERLAPPED_POPUP: u32 = 0x8000_0000 | 0x1000_0000;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_NOREDIRECTIONBITMAP: u32 = 0x0020_0000;

struct Options {
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    radius: f32,
    color: [u8; 3],
    backdrop: Option<[u8; 3]>,
    duration_ms: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            width: 720,
            height: 480,
            x: 180,
            y: 140,
            radius: 48.0,
            color: [30, 96, 88],
            backdrop: None,
            duration_ms: 12_000,
        }
    }
}

fn parse_hex(value: &str) -> Result<[u8; 3]> {
    let value = value.strip_prefix('#').unwrap_or(value);
    anyhow::ensure!(value.len() == 6, "colour must be rrggbb");
    let byte = |range| u8::from_str_radix(&value[range], 16);
    Ok([byte(0..2)?, byte(2..4)?, byte(4..6)?])
}

fn parse_options() -> Result<Options> {
    let mut options = Options::default();
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        let mut value = || args.next().context(format!("missing value for {argument}"));
        match argument.as_str() {
            "--width" => options.width = value()?.parse()?,
            "--height" => options.height = value()?.parse()?,
            "--x" => options.x = value()?.parse()?,
            "--y" => options.y = value()?.parse()?,
            "--radius" => options.radius = value()?.parse()?,
            "--color" => options.color = parse_hex(&value()?)?,
            "--backdrop" => options.backdrop = Some(parse_hex(&value()?)?),
            "--duration-ms" => options.duration_ms = value()?.parse()?,
            _ => anyhow::bail!("unknown argument: {argument}"),
        }
    }
    anyhow::ensure!(
        options.width > 0 && options.height > 0,
        "empty probe window"
    );
    Ok(options)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

unsafe extern "system" fn probe_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn register_class(name: &[u16], brush: Option<[u8; 3]>, instance: HINSTANCE) -> Result<()> {
    let background = match brush {
        Some([r, g, b]) => unsafe {
            CreateSolidBrush(COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16))
        },
        None => windows::Win32::Graphics::Gdi::HBRUSH(null_mut()),
    };
    let class = WNDCLASSW {
        lpfnWndProc: Some(probe_proc),
        hInstance: instance,
        hbrBackground: background,
        lpszClassName: windows::core::PCWSTR(name.as_ptr()),
        ..Default::default()
    };
    let atom = unsafe { RegisterClassW(&class) };
    anyhow::ensure!(atom != 0, "RegisterClassW failed");
    Ok(())
}

fn pump() {
    let mut message = MSG::default();
    while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

fn run(options: &Options) -> Result<()> {
    let instance = unsafe { GetModuleHandleW(None) }
        .context("module handle")?
        .into();
    let probe_class = wide("Still::PresentationProbe");
    register_class(&probe_class, None, instance)?;

    let backdrop = if let Some(color) = options.backdrop {
        let class_name = wide("Still::PresentationProbeBackdrop");
        register_class(&class_name, Some(color), instance)?;
        let title = wide("STILL probe backdrop");
        let margin = 48;
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                windows::core::PCWSTR(class_name.as_ptr()),
                windows::core::PCWSTR(title.as_ptr()),
                WINDOW_STYLE(WS_OVERLAPPED_POPUP),
                options.x - margin,
                options.y - margin,
                options.width + margin * 2,
                options.height + margin * 2,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .context("creating solid backdrop window")?;
        Some(hwnd)
    } else {
        None
    };

    let title = wide("STILL presentation probe");
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP),
            windows::core::PCWSTR(probe_class.as_ptr()),
            windows::core::PCWSTR(title.as_ptr()),
            WINDOW_STYLE(WS_OVERLAPPED_POPUP),
            options.x,
            options.y,
            options.width,
            options.height,
            None,
            None,
            Some(instance),
            None,
        )
    }
    .context("creating probe HWND")?;
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE,
        );
    }

    let mut device = None;
    let mut context = None;
    let mut feature_level = D3D_FEATURE_LEVEL::default();
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            windows::Win32::Foundation::HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            Some(&mut feature_level),
            Some(&mut context),
        )
    }
    .context("D3D11CreateDevice")?;
    let device = device.context("missing D3D11 device")?;
    let context = context.context("missing D3D11 immediate context")?;
    let dxgi_device: IDXGIDevice = device.cast().context("IDXGIDevice")?;

    let width = options.width as u32;
    let height = options.height as u32;
    let texture_desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture = None;
    unsafe { device.CreateTexture2D(&texture_desc, None, Some(&mut texture)) }?;
    let texture = texture.context("scene texture")?;
    let mut render_target = None;
    let mut shader_resource = None;
    unsafe {
        device.CreateRenderTargetView(&texture, None, Some(&mut render_target))?;
        device.CreateShaderResourceView(&texture, None, Some(&mut shader_resource))?;
        let [r, g, b] = options.color;
        context.ClearRenderTargetView(
            render_target.as_ref().unwrap(),
            &[r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0],
        );
        context.OMSetRenderTargets(None, None);
    }

    let mut surface = PresentationSurface::new(&device, &dxgi_device, hwnd, width, height)?;
    let shape = PresentationShape::single(RoundedRect {
        left: 0.0,
        top: 0.0,
        right: width as f32,
        bottom: height as f32,
        radius: options.radius,
    });
    surface.present(&context, shader_resource.as_ref().unwrap(), &shape)?;
    println!(
        "PROBE_READY hwnd=0x{:x} x={} y={} width={} height={} radius={} color=#{:02x}{:02x}{:02x} backdrop={}",
        hwnd.0 as usize,
        options.x,
        options.y,
        width,
        height,
        options.radius,
        options.color[0],
        options.color[1],
        options.color[2],
        options
            .backdrop
            .map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]))
            .unwrap_or_else(|| "desktop".into())
    );
    use std::io::Write;
    let _ = std::io::stdout().flush();

    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(options.duration_ms) {
        pump();
        std::thread::sleep(Duration::from_millis(8));
    }

    drop(surface);
    unsafe {
        let _ = DestroyWindow(hwnd);
        if let Some(backdrop) = backdrop {
            let _ = DestroyWindow(backdrop);
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let options = parse_options()?;
    let result = run(&options);
    if let Err(error) = &result {
        eprintln!("PROBE_FAILED {error:#}");
    }
    result
}

// Silence an unused import warning on toolchains that fold size_of in cfg.
const _: usize =
    size_of::<usize>() + size_of::<c_void>() + size_of::<HINSTANCE>() + size_of::<HWND>();
