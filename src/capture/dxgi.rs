//! Screen capture through DXGI Desktop Duplication, writing into the same
//! top-down BGRX layout `BgraSnapshot` holds after a GDI BitBlt.
//!
//! Every output attached to the desktop, on every adapter, is duplicated with
//! a D3D11 device created on that output's own adapter (hybrid laptops expose
//! outputs on the integrated GPU). The first frame of each duplication is
//! copied to a CPU-readable staging texture, only for the part that overlaps
//! the requested rectangle, and its rows are copied to the destination at the
//! output's virtual-desktop position (negative origins included). Nothing is
//! kept alive between captures: the devices and duplications are released
//! before this returns.
//!
//! Anything this path cannot reproduce exactly is an error, and the caller
//! falls back to GDI: no duplication (secure desktop, RDP, E_ACCESSDENIED,
//! DXGI_ERROR_UNSUPPORTED from HDR/FP16 outputs), rotated outputs, a format
//! other than 8-bit BGRA, a mode change, a timeout, a first frame with no
//! desktop image, or monitors no DXGI output covers. The desktop image never
//! contains the cursor, the same as GDI.
use super::ScreenRect;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput, IDXGIOutput1, IDXGIResource,
    DXGI_OUTDUPL_FRAME_INFO,
};

/// Longest wait for each output's first frame before GDI takes over.
const FRAME_TIMEOUT_MS: u32 = 100;

/// Which path captures the screen. `SNIPPING_TOOL_UL_CAPTURE_BACKEND` (hidden,
/// for CI and diagnostics) forces one: `gdi`, `dxgi` (GDI if DXGI fails) or
/// `dxgi-strict` (fail instead of falling back).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Gdi,
    Dxgi,
    DxgiStrict,
}

/// GDI stays the default. `examples/dxgi_device_cost.rs` measured, on one
/// desktop GPU, 160 to 220 ms for `D3D11CreateDevice` alone (GDI copies a 4K
/// desktop in about 36 ms), about 54 MB private bytes while a device is
/// alive, and about 20 MB that stays after release (the driver stays
/// loaded). Neither a cold device per snip nor a kept-alive one fits this
/// app's latency and footprint; the path stays available for CI comparison.
const DEFAULT_BACKEND: Backend = Backend::Gdi;

pub fn backend() -> Backend {
    static BACKEND: std::sync::OnceLock<Backend> = std::sync::OnceLock::new();
    *BACKEND.get_or_init(|| {
        parse_backend(
            std::env::var("SNIPPING_TOOL_UL_CAPTURE_BACKEND")
                .ok()
                .as_deref(),
        )
    })
}

fn parse_backend(value: Option<&str>) -> Backend {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("gdi") => Backend::Gdi,
        Some("dxgi") => Backend::Dxgi,
        Some("dxgi-strict") => Backend::DxgiStrict,
        _ => DEFAULT_BACKEND,
    }
}

/// One piece of an output to copy: `area` in virtual-desktop coordinates,
/// inside both the output and the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub output: usize,
    pub area: ScreenRect,
}

/// Which outputs to read for `target`. `None` when some monitor pixel inside
/// `target` lies on no output (an output DXGI does not enumerate) or two
/// different outputs overlap; GDI handles those. Identical rectangles
/// (cloned displays) are read once.
pub fn plan(
    target: ScreenRect,
    outputs: &[ScreenRect],
    monitors: &[ScreenRect],
) -> Option<Vec<Piece>> {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut taken: Vec<ScreenRect> = Vec::new();
    for (i, &output) in outputs.iter().enumerate() {
        if taken.contains(&output) {
            continue;
        }
        if taken.iter().any(|t| t.intersect(output).is_some()) {
            return None;
        }
        taken.push(output);
        if let Some(area) = target.intersect(output) {
            pieces.push(Piece { output: i, area });
        }
    }
    let covered = monitors
        .iter()
        .filter_map(|m| target.intersect(*m))
        .all(|part| part.covered_by(&taken));
    (covered && !pieces.is_empty()).then_some(pieces)
}

/// Copy `height` rows of `width` BGRA pixels from a mapped texture (rows
/// `src_pitch` bytes apart, starting at the top-left of the copied box) to
/// `dst` at (`dst_x`, `dst_y`) with rows `dst_stride` bytes apart.
#[allow(clippy::too_many_arguments)]
pub fn copy_rows(
    src: &[u8],
    src_pitch: usize,
    dst: &mut [u8],
    dst_stride: usize,
    dst_x: usize,
    dst_y: usize,
    width: usize,
    height: usize,
) {
    let row = width * 4;
    for y in 0..height {
        let s = y * src_pitch;
        let d = (dst_y + y) * dst_stride + dst_x * 4;
        dst[d..d + row].copy_from_slice(&src[s..s + row]);
    }
}

#[derive(Debug)]
pub struct DxgiError(pub String);

impl std::fmt::Display for DxgiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn err(context: &str) -> impl Fn(windows::core::Error) -> DxgiError + '_ {
    move |e| DxgiError(format!("{context}: {e}"))
}

struct Output {
    adapter: usize,
    output: IDXGIOutput,
    rect: ScreenRect,
}

/// Fill `dst` (top-down BGRX, `target.width * 4` bytes per row) with the
/// desktop pixels inside `target`. Pixels on no monitor are left untouched.
pub fn capture_into(
    target: ScreenRect,
    monitors: &[ScreenRect],
    dst: &mut [u8],
) -> Result<(), DxgiError> {
    let stride = target.width as usize * 4;
    if dst.len() != stride * target.height as usize {
        return Err(DxgiError("destination size mismatch".into()));
    }
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(err("CreateDXGIFactory1"))?;
    let mut adapters: Vec<IDXGIAdapter1> = Vec::new();
    let mut outputs: Vec<Output> = Vec::new();
    for a in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(a) }) else {
            break;
        };
        for o in 0.. {
            let Ok(output) = (unsafe { adapter.EnumOutputs(o) }) else {
                break;
            };
            let desc = unsafe { output.GetDesc() }.map_err(err("IDXGIOutput::GetDesc"))?;
            if !desc.AttachedToDesktop.as_bool() {
                continue;
            }
            if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
                && desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED
            {
                return Err(DxgiError("rotated output".into()));
            }
            let r = desc.DesktopCoordinates;
            outputs.push(Output {
                adapter: adapters.len(),
                output,
                rect: ScreenRect::between((r.left, r.top), (r.right, r.bottom)),
            });
        }
        adapters.push(adapter);
    }
    let rects: Vec<ScreenRect> = outputs.iter().map(|o| o.rect).collect();
    let pieces = plan(target, &rects, monitors)
        .ok_or_else(|| DxgiError("DXGI outputs do not cover the monitors".into()))?;

    let mut devices: Vec<Option<(ID3D11Device, ID3D11DeviceContext)>> = vec![None; adapters.len()];
    for piece in pieces {
        let out = &outputs[piece.output];
        if devices[out.adapter].is_none() {
            devices[out.adapter] = Some(create_device(&adapters[out.adapter])?);
        }
        let (device, context) = devices[out.adapter].as_ref().expect("device created");
        copy_output(device, context, out, piece.area, target, dst, stride)?;
    }
    Ok(())
}

fn create_device(
    adapter: &IDXGIAdapter1,
) -> Result<(ID3D11Device, ID3D11DeviceContext), DxgiError> {
    let mut device = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            None,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .map_err(err("D3D11CreateDevice"))?;
    match (device, context) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err(DxgiError("D3D11CreateDevice returned no device".into())),
    }
}

fn copy_output(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    out: &Output,
    area: ScreenRect,
    target: ScreenRect,
    dst: &mut [u8],
    stride: usize,
) -> Result<(), DxgiError> {
    let output1: IDXGIOutput1 = out.output.cast().map_err(err("IDXGIOutput1"))?;
    let dup = unsafe { output1.DuplicateOutput(device) }.map_err(err("DuplicateOutput"))?;
    let desc = unsafe { dup.GetDesc() };
    if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
        && desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED
    {
        return Err(DxgiError("rotated duplication".into()));
    }
    if desc.ModeDesc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
        || desc.ModeDesc.Width != out.rect.width
        || desc.ModeDesc.Height != out.rect.height
    {
        return Err(DxgiError(format!(
            "unsupported duplication mode {:?} {}x{}",
            desc.ModeDesc.Format, desc.ModeDesc.Width, desc.ModeDesc.Height
        )));
    }

    let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
    let mut resource: Option<IDXGIResource> = None;
    unsafe { dup.AcquireNextFrame(FRAME_TIMEOUT_MS, &mut info, &mut resource) }
        .map_err(err("AcquireNextFrame"))?;
    // From here the frame must be released, whatever happens.
    let copied = (|| {
        if info.LastPresentTime == 0 {
            return Err(DxgiError("first frame has no desktop image".into()));
        }
        let texture: ID3D11Texture2D = resource
            .as_ref()
            .ok_or_else(|| DxgiError("frame without a texture".into()))?
            .cast()
            .map_err(err("desktop texture"))?;
        let mut tex_desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut tex_desc) };
        if tex_desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
            || tex_desc.Width != out.rect.width
            || tex_desc.Height != out.rect.height
        {
            return Err(DxgiError(
                "desktop texture does not match the output".into(),
            ));
        }
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: area.width,
            Height: area.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging = None;
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging)) }
            .map_err(err("CreateTexture2D"))?;
        let staging = staging.ok_or_else(|| DxgiError("no staging texture".into()))?;
        let left = (i64::from(area.x) - i64::from(out.rect.x)) as u32;
        let top = (i64::from(area.y) - i64::from(out.rect.y)) as u32;
        let source_box = D3D11_BOX {
            left,
            top,
            front: 0,
            right: left + area.width,
            bottom: top + area.height,
            back: 1,
        };
        unsafe {
            context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&source_box));
        }
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
            .map_err(err("Map"))?;
        let pitch = mapped.RowPitch as usize;
        let rows = area.height as usize;
        let len = pitch * (rows - 1) + area.width as usize * 4;
        // SAFETY: a mapped 2D staging texture holds `RowPitch` bytes per row
        // for `Height` rows (the last row at least `Width * 4`), valid until Unmap.
        let src = unsafe { std::slice::from_raw_parts(mapped.pData as *const u8, len) };
        copy_rows(
            src,
            pitch,
            dst,
            stride,
            (i64::from(area.x) - i64::from(target.x)) as usize,
            (i64::from(area.y) - i64::from(target.y)) as usize,
            area.width as usize,
            rows,
        );
        unsafe { context.Unmap(&staging, 0) };
        Ok(())
    })();
    drop(resource);
    let released = unsafe { dup.ReleaseFrame() }.map_err(err("ReleaseFrame"));
    copied.and(released)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: u32, h: u32) -> ScreenRect {
        ScreenRect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn backend_override_is_hidden_and_defaults_to_gdi() {
        assert_eq!(parse_backend(None), Backend::Gdi);
        assert_eq!(parse_backend(Some("")), Backend::Gdi);
        assert_eq!(parse_backend(Some("GDI")), Backend::Gdi);
        assert_eq!(parse_backend(Some(" dxgi ")), Backend::Dxgi);
        assert_eq!(parse_backend(Some("dxgi-strict")), Backend::DxgiStrict);
        assert_eq!(parse_backend(Some("vulkan")), DEFAULT_BACKEND);
    }

    #[test]
    fn plan_places_every_monitor_including_negative_origins() {
        // Left monitor at negative x, a taller one above and right, a gap below.
        let left = r(-1920, 200, 1920, 1080);
        let main = r(0, 0, 2560, 1440);
        let top = r(2560, -600, 1080, 1920);
        let monitors = [left, main, top];
        let virtual_box = r(-1920, -600, 1920 + 2560 + 1080, 2040);
        let pieces = plan(virtual_box, &[main, top, left], &monitors).unwrap();
        assert_eq!(
            pieces,
            vec![
                Piece {
                    output: 0,
                    area: main
                },
                Piece {
                    output: 1,
                    area: top
                },
                Piece {
                    output: 2,
                    area: left
                },
            ]
        );
        // A region across the seam reads only the overlapping parts.
        let region = r(-100, 300, 300, 50);
        assert_eq!(
            plan(region, &[main, top, left], &monitors).unwrap(),
            vec![
                Piece {
                    output: 0,
                    area: r(0, 300, 200, 50)
                },
                Piece {
                    output: 2,
                    area: r(-100, 300, 100, 50)
                },
            ]
        );
    }

    #[test]
    fn plan_falls_back_when_a_monitor_has_no_output_or_outputs_overlap() {
        let a = r(0, 0, 1920, 1080);
        let b = r(1920, 0, 1920, 1080);
        // Monitor b is attached (EnumDisplayMonitors) but DXGI shows no output.
        assert_eq!(plan(r(0, 0, 3840, 1080), &[a], &[a, b]), None);
        // But a region only on monitor a is still fine.
        assert!(plan(r(10, 10, 100, 100), &[a], &[a, b]).is_some());
        // Overlapping, non-identical outputs.
        assert_eq!(plan(a, &[a, r(100, 0, 1920, 1080)], &[a]), None);
        // Cloned displays share a rectangle and are read once.
        assert_eq!(plan(a, &[a, a], &[a]).unwrap().len(), 1);
        // No outputs at all.
        assert_eq!(plan(a, &[], &[a]), None);
    }

    #[test]
    fn copy_rows_honours_pitch_and_destination_offset() {
        // 3x2 source with a padded pitch of 16 bytes.
        let mut src = vec![0xEEu8; 16 * 2];
        for y in 0..2 {
            for x in 0..3 {
                let i = y * 16 + x * 4;
                src[i..i + 4].copy_from_slice(&[x as u8, y as u8, 7, 255]);
            }
        }
        let (dw, dh) = (5usize, 4usize);
        let mut dst = vec![0u8; dw * dh * 4];
        copy_rows(&src, 16, &mut dst, dw * 4, 2, 1, 3, 2);
        for y in 0..dh {
            for x in 0..dw {
                let p = &dst[(y * dw + x) * 4..][..4];
                if (2..5).contains(&x) && (1..3).contains(&y) {
                    assert_eq!(p, [(x - 2) as u8, (y - 1) as u8, 7, 255]);
                } else {
                    assert_eq!(p, [0, 0, 0, 0], "untouched at {x},{y}");
                }
            }
        }
    }
}
