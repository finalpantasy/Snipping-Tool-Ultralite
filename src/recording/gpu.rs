//! D3D11 crop and BGRA-to-NV12 conversion. Each submitted NV12 texture is
//! owned independently by its MF sample; never recycle an in-flight surface.
use std::mem::ManuallyDrop;
use windows::core::Interface;
use windows::Win32::Foundation::{BOOL, RECT};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter1, IDXGIDevice, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows_capture::frame::Frame;

pub(crate) struct GpuConverter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext1,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    input: ID3D11Texture2D,
    input_view: ID3D11VideoProcessorInputView,
    bounds: D3D11_BOX,
    width: u32,
    height: u32,
}

fn fail(error: windows::core::Error) -> String {
    format!("D3D11 recording conversion: {error}")
}

fn texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    bind_flags: u32,
) -> Result<ID3D11Texture2D, String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind_flags,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut result = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut result)) }.map_err(fail)?;
    result.ok_or_else(|| "D3D11 did not return a recording texture".into())
}

impl GpuConverter {
    pub(crate) fn from_frame(
        frame: &Frame,
        bounds: (u32, u32, u32, u32),
        fps: u32,
    ) -> Result<Self, String> {
        // windows-capture uses windows-core 0.62, while the rest of the app
        // uses 0.58. ID3D11Device has the same COM IID and ABI in both.
        // Borrow the live interface and clone it (AddRef), never transfer
        // ownership of the capture crate's reference.
        let raw = windows_core_capture::Interface::as_raw(frame.device());
        let device = unsafe { ID3D11Device::from_raw_borrowed(&raw) }
            .ok_or("Capture device is missing")?
            .clone();
        Self::new(device, bounds, fps)
    }

    fn new(
        device: ID3D11Device,
        (left, top, right, bottom): (u32, u32, u32, u32),
        fps: u32,
    ) -> Result<Self, String> {
        let width = right.checked_sub(left).ok_or("Invalid GPU crop width")?;
        let height = bottom.checked_sub(top).ok_or("Invalid GPU crop height")?;
        if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 || fps == 0 {
            return Err("Invalid NV12 recording geometry".into());
        }
        let dxgi: IDXGIDevice = device.cast().map_err(fail)?;
        let adapter: IDXGIAdapter1 = unsafe { dxgi.GetAdapter() }
            .map_err(fail)?
            .cast()
            .map_err(fail)?;
        let desc = unsafe { adapter.GetDesc1() }.map_err(fail)?;
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            return Err("The D3D11 adapter is software-rendered".into());
        }
        let name = String::from_utf16_lossy(&desc.Description);
        tracing::info!("Recording D3D11 adapter: {}", name.trim_end_matches('\0'));

        let context = unsafe { device.GetImmediateContext() }.map_err(fail)?;
        // MF may access this device on its own threads, so protect the shared
        // immediate context before handing any texture to Media Foundation.
        let lock: ID3D11Multithread = context.cast().map_err(fail)?;
        let _ = unsafe { lock.SetMultithreadProtected(true) };
        let video_device: ID3D11VideoDevice = device.cast().map_err(fail)?;
        let video_context: ID3D11VideoContext1 = context.cast().map_err(fail)?;
        let rate = DXGI_RATIONAL {
            Numerator: fps,
            Denominator: 1,
        };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: width,
            InputHeight: height,
            OutputFrameRate: rate,
            OutputWidth: width,
            OutputHeight: height,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        let enumerator =
            unsafe { video_device.CreateVideoProcessorEnumerator(&content) }.map_err(fail)?;
        let input_support =
            unsafe { enumerator.CheckVideoProcessorFormat(DXGI_FORMAT_B8G8R8A8_UNORM) }
                .map_err(fail)?;
        let output_support =
            unsafe { enumerator.CheckVideoProcessorFormat(DXGI_FORMAT_NV12) }.map_err(fail)?;
        if input_support & D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_INPUT.0 as u32 == 0
            || output_support & D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_OUTPUT.0 as u32 == 0
        {
            return Err("D3D11 video processor does not support BGRA to NV12".into());
        }
        let processor =
            unsafe { video_device.CreateVideoProcessor(&enumerator, 0) }.map_err(fail)?;
        let input = texture(
            &device,
            width,
            height,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            D3D11_BIND_RENDER_TARGET.0 as u32,
        )?;
        let mut input_view = None;
        let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: 0,
                },
            },
        };
        unsafe {
            video_device.CreateVideoProcessorInputView(
                &input,
                &enumerator,
                &input_desc,
                Some(&mut input_view),
            )
        }
        .map_err(fail)?;
        let input_view = input_view.ok_or("D3D11 video input view is missing")?;
        let rect = RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        unsafe {
            video_context.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            video_context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            video_context.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&rect));
            video_context.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&rect));
            video_context.VideoProcessorSetOutputTargetRect(&processor, true, Some(&rect));
            video_context.VideoProcessorSetStreamColorSpace1(
                &processor,
                0,
                DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            );
            video_context.VideoProcessorSetOutputColorSpace1(
                &processor,
                DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
            );
        }
        Ok(Self {
            device,
            context,
            video_device,
            video_context,
            enumerator,
            processor,
            input,
            input_view,
            bounds: D3D11_BOX {
                left,
                top,
                front: 0,
                right,
                bottom,
                back: 1,
            },
            width,
            height,
        })
    }

    pub(crate) fn device(&self) -> &ID3D11Device {
        &self.device
    }

    pub(crate) fn convert(&self, frame: &Frame) -> Result<ID3D11Texture2D, String> {
        let raw = windows_core_capture::Interface::as_raw(frame.as_raw_texture());
        // Same ID3D11Texture2D ABI across windows-rs versions; the borrow is
        // confined to this frame's callback.
        let texture = unsafe { ID3D11Texture2D::from_raw_borrowed(&raw) }
            .ok_or("Capture texture is missing")?;
        self.convert_texture(texture)
    }

    fn convert_texture(&self, source: &ID3D11Texture2D) -> Result<ID3D11Texture2D, String> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { source.GetDesc(&mut desc) };
        if self.bounds.right > desc.Width || self.bounds.bottom > desc.Height {
            return Err("GPU crop exceeds the source texture".into());
        }
        if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
            return Err("GPU crop requires BGRA8 input".into());
        }
        // Copy only the selected rectangle into a reusable GPU input surface.
        // Output surfaces are not reused while the asynchronous encoder may
        // still reference them through MFCreateDXGISurfaceBuffer.
        let output = texture(
            &self.device,
            self.width,
            self.height,
            DXGI_FORMAT_NV12,
            D3D11_BIND_RENDER_TARGET.0 as u32,
        )?;
        let mut view = None;
        let view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
            },
        };
        unsafe {
            self.video_device.CreateVideoProcessorOutputView(
                &output,
                &self.enumerator,
                &view_desc,
                Some(&mut view),
            )
        }
        .map_err(fail)?;
        let view = view.ok_or("D3D11 video output view is missing")?;
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: BOOL(1),
            pInputSurface: ManuallyDrop::new(Some(self.input_view.clone())),
            ..Default::default()
        };
        let result = unsafe {
            self.context.CopySubresourceRegion(
                &self.input,
                0,
                0,
                0,
                0,
                source,
                0,
                Some(&self.bounds),
            );
            self.video_context.VideoProcessorBlt(
                &self.processor,
                &view,
                0,
                std::slice::from_ref(&stream),
            )
        };
        // The generated C struct has a ManuallyDrop COM field.
        unsafe { ManuallyDrop::drop(&mut stream.pInputSurface) };
        result.map_err(fail)?;
        unsafe { self.context.Flush() };
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::video::{inspect_mp4, H264Writer};

    // This runs entirely with synthetic textures. No window, capture session,
    // microphone, clipboard or desktop is used, including on a physical PC.
    #[test]
    #[ignore = "requires a physical D3D11 video-processing adapter"]
    fn gpu_surface_fixture() {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let path =
            std::env::temp_dir().join(format!("stul-gpu-fixture-{}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let _ = tracing_subscriber::fmt().with_test_writer().try_init();
        let result = (|| {
            let (device, _) =
                windows_capture::d3d11::create_d3d_device().map_err(|e| e.to_string())?;
            let raw = windows_core_capture::Interface::as_raw(&device);
            let device = unsafe { ID3D11Device::from_raw_borrowed(&raw) }
                .ok_or("D3D11 test device missing")?
                .clone();
            let converter = GpuConverter::new(device, (16, 8, 1936, 1088), 60)?;
            let source = texture(
                converter.device(),
                1952,
                1096,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                D3D11_BIND_RENDER_TARGET.0 as u32,
            )?;
            let mut writer =
                H264Writer::create_gpu(&path, 1920, 1080, 60, true, converter.device())?;
            let mut bgra = vec![0u8; 1952 * 1096 * 4];
            let mut pcm = [0i16; 800];
            let started = std::time::Instant::now();
            for n in 0..600 {
                let due = started + std::time::Duration::from_nanos(n as u64 * 1_000_000_000 / 60);
                std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
                if n % 15 == 0 {
                    let shade = if n % 30 == 0 { 48 } else { 224 };
                    for y in 8..1088 {
                        let start = (y * 1952 + 16) * 4;
                        for pixel in bgra[start..start + 1920 * 4].as_chunks_mut::<4>().0 {
                            *pixel = [shade, shade, shade, 255];
                        }
                    }
                    unsafe {
                        converter.context.UpdateSubresource(
                            &source,
                            0,
                            None,
                            bgra.as_ptr().cast(),
                            1952 * 4,
                            0,
                        );
                    }
                }
                let nv12 = converter.convert_texture(&source)?;
                writer.write_surface_at(&nv12, i64::from(n) * 10_000_000 / 60)?;
                for (i, sample) in pcm.iter_mut().enumerate() {
                    *sample = if (15..21).contains(&n) {
                        if i % 48 < 24 {
                            12_000
                        } else {
                            -12_000
                        }
                    } else {
                        0
                    };
                }
                writer.write_audio(&pcm)?;
            }
            assert_eq!(writer.frames_written(), 600);
            assert_eq!(writer.audio_seconds_written(), Some(10.0));
            assert_eq!(writer.frames_dropped(), 0);
            writer.finish()?;
            eprintln!(
                "GPU 1080p60 paced encode: 600 frames in {:.2}s",
                started.elapsed().as_secs_f64()
            );
            let metadata = inspect_mp4(&path)?;
            assert_eq!(
                (metadata.width, metadata.height, metadata.frames),
                (1920, 1080, 600)
            );
            assert_eq!((metadata.fps_numerator, metadata.fps_denominator), (60, 1));
            let decoded = crate::recording::video::tests::read_decoded_frames(&path)?;
            assert_eq!(decoded.len(), 600);
            assert!((30..90).contains(&decoded[0].2));
            assert!(decoded[20].2 > 180);
            assert!(decoded.windows(2).all(|pair| pair[0].0 < pair[1].0));
            let flash = decoded
                .iter()
                .find(|frame| frame.2 > 180)
                .ok_or("GPU flash missing")?;
            let (rate, channels, audio) = crate::recording::m4a::decode_pcm(&path)?;
            assert_eq!((rate, channels), (48_000, 1));
            assert!((audio.len() as f64 / f64::from(rate) - 10.0).abs() < 0.1);
            let pulse = audio
                .iter()
                .position(|sample| sample.unsigned_abs() > 3000)
                .ok_or("GPU AAC pulse missing")?;
            let offset = pulse as f64 / f64::from(rate) - flash.0 as f64 / 10_000_000.0;
            assert!(offset.abs() < 0.05, "GPU A/V offset: {offset}s");
            Ok::<(), String>(())
        })();
        let _ = std::fs::remove_file(&path);
        unsafe { CoUninitialize() };
        result.unwrap();
    }
}
