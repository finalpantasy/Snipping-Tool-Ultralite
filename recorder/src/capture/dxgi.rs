//! Optional, single-output Windows Desktop Duplication reader. Only the
//! selected crop of the accumulated changed area crosses back to the CPU.
use crate::{
    args::Region,
    capture::{damage_rect, pack_mapped, union},
    Result,
};
use std::mem::{size_of, size_of_val};
use ul_record::Rect;
use windows::{
    core::Interface,
    Win32::{
        Foundation::{HMODULE, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
};

pub struct Duplication {
    output: IDXGIOutputDuplication,
    context: ID3D11DeviceContext,
    staging: ID3D11Texture2D,
    local: Region,
    dirty: Vec<RECT>,
    moves: Vec<DXGI_OUTDUPL_MOVE_RECT>,
}

impl Duplication {
    pub fn open(region: Region) -> Result<Self> {
        // SAFETY: The factory, adapters and outputs are owned COM references.
        // Only the capture thread uses these objects or the immediate context.
        unsafe {
            let factory = CreateDXGIFactory1::<IDXGIFactory1>()?;
            for i in 0.. {
                let adapter = match factory.EnumAdapters1(i) {
                    Ok(a) => a,
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    Err(e) => return Err(e.into()),
                };
                for j in 0.. {
                    let output = match adapter.EnumOutputs(j) {
                        Ok(o) => o,
                        Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                        Err(e) => return Err(e.into()),
                    };
                    let desc = output.GetDesc()?;
                    let r = desc.DesktopCoordinates;
                    if !desc.AttachedToDesktop.as_bool() || r.right <= r.left || r.bottom <= r.top {
                        continue;
                    }
                    let bounds = Region {
                        x: r.left,
                        y: r.top,
                        w: r.right.abs_diff(r.left) as usize,
                        h: r.bottom.abs_diff(r.top) as usize,
                    };
                    if !bounds.contains(region) {
                        continue;
                    }
                    if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY {
                        return Err("rotated output".into());
                    }
                    let local = Region {
                        x: region.x - r.left,
                        y: region.y - r.top,
                        ..region
                    };
                    return Self::create(adapter, output.cast()?, local);
                }
            }
        }
        Err("choose a region inside a single active display".into())
    }

    fn create(adapter: IDXGIAdapter1, display: IDXGIOutput1, local: Region) -> Result<Self> {
        let mut device = None;
        let mut context = None;
        let mut staging = None;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: local.w as u32,
            Height: local.h as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        // SAFETY: input references are live, the display belongs to this
        // adapter and all output slots are initialized and checked on return.
        let output = unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let d = device.ok_or("missing D3D11 device")?;
            d.CreateTexture2D(&desc, None, Some(&mut staging))?;
            display.DuplicateOutput(&d)?
        };
        Ok(Self {
            output,
            context: context.ok_or("missing D3D11 context")?,
            staging: staging.ok_or("missing staging texture")?,
            local,
            dirty: vec![RECT::default(); 1024],
            moves: vec![DXGI_OUTDUPL_MOVE_RECT::default(); 512],
        })
    }

    pub fn read(&mut self, dest: &mut [u8], first: bool) -> Result<Rect> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // SAFETY: each successful acquisition is paired with ReleaseFrame,
        // including when reading the metadata or mapping the staging copy fails.
        unsafe {
            match self.output.AcquireNextFrame(
                if first { 250 } else { 0 },
                &mut info,
                &mut resource,
            ) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT && !first => {
                    return Ok(Rect::screen(0, 0));
                }
                Err(e) => {
                    return Err(
                        format!("DXGI frame unavailable ({e}). Retry without --dxgi.").into(),
                    )
                }
                Ok(()) => {}
            }
            let result = self.copy(resource, info, dest, first);
            self.output.ReleaseFrame()?;
            result
        }
    }

    // Move destinations and dirty rectangles both contain current pixels in
    // the acquired texture. If a list is too large or unavailable, read the
    // entire crop. Missing metadata can never suppress a screen update.
    fn changed(&mut self) -> Option<Rect> {
        let mut dirty = 0;
        let mut moves = 0;
        // SAFETY: DXGI receives byte capacities for the exact typed arrays.
        // The valid lengths returned by the driver are checked again below.
        unsafe {
            self.output
                .GetFrameDirtyRects(
                    size_of_val(self.dirty.as_slice()) as u32,
                    self.dirty.as_mut_ptr(),
                    &mut dirty,
                )
                .ok()?;
            self.output
                .GetFrameMoveRects(
                    size_of_val(self.moves.as_slice()) as u32,
                    self.moves.as_mut_ptr(),
                    &mut moves,
                )
                .ok()?;
        }
        if (dirty | moves) == 0
            || !(dirty as usize).is_multiple_of(size_of::<RECT>())
            || !(moves as usize).is_multiple_of(size_of::<DXGI_OUTDUPL_MOVE_RECT>())
        {
            return None;
        }
        let cells = self.dirty.get(..dirty as usize / size_of::<RECT>())?;
        let moved = self
            .moves
            .get(..moves as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>())?;
        let mut area = Rect::screen(0, 0);
        for r in cells.iter().chain(moved.iter().map(|m| &m.DestinationRect)) {
            area = union(
                area,
                damage_rect(self.local, r.left, r.top, r.right, r.bottom),
            );
        }
        Some(area)
    }

    fn copy(
        &mut self,
        resource: Option<IDXGIResource>,
        info: DXGI_OUTDUPL_FRAME_INFO,
        dest: &mut [u8],
        first: bool,
    ) -> Result<Rect> {
        if info.ProtectedContentMaskedOut.as_bool() {
            return Err("Desktop contains protected pixels masked by Windows".into());
        }
        if !first && info.LastPresentTime == 0 {
            return Ok(Rect::screen(0, 0)); // pointer-only update
        }
        let full = Rect::screen(self.local.w, self.local.h);
        let area = if first {
            full
        } else {
            self.changed().unwrap_or(full)
        };
        if area.w == 0 {
            return Ok(area);
        }
        let texture: ID3D11Texture2D = resource.ok_or("missing desktop image")?.cast()?;
        let left = self.local.x as u32 + area.x as u32;
        let top = self.local.y as u32 + area.y as u32;
        let crop = D3D11_BOX {
            left,
            top,
            front: 0,
            back: 1,
            right: left + area.w as u32,
            bottom: top + area.h as u32,
        };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: source bounds and format are checked before the copy. The
        // staging texture fits the entire crop. Map synchronizes the GPU and
        // only active rows are read before the matching Unmap.
        unsafe {
            texture.GetDesc(&mut desc);
            if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
                || crop.right > desc.Width
                || crop.bottom > desc.Height
                || desc.SampleDesc.Count != 1
            {
                return Err("desktop format or bounds changed during recording".into());
            }
            self.context
                .CopySubresourceRegion(&self.staging, 0, 0, 0, 0, &texture, 0, Some(&crop));
            self.context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let result = pack_mapped(
                mapped.pData.cast(),
                mapped.RowPitch as usize,
                Rect::screen(area.w, area.h),
                dest,
            );
            self.context.Unmap(&self.staging, 0);
            result?;
        }
        Ok(area)
    }
}
