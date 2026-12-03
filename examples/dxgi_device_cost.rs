//! What the DXGI capture path costs before it reads a single pixel: factory
//! and output enumeration, then a D3D11 device per adapter, timed cold and
//! warm, with private bytes and working set while a device is alive and after
//! it is released. Never duplicates an output, captures, or opens a window,
//! so it is safe to run on a desktop in use.
//!
//! Run with `cargo run --release --example dxgi_device_cost`.
#[cfg(windows)]
fn main() {
    use std::time::Instant;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    };
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;

    fn memory() -> (f64, f64) {
        let mut c = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
                c.cb,
            )
            .unwrap();
        }
        let mb = |b: usize| b as f64 / (1024.0 * 1024.0);
        (mb(c.PrivateUsage), mb(c.WorkingSetSize))
    }
    let show = |label: &str| {
        let (private, ws) = memory();
        println!("{label:<34} private {private:7.2} MB  working set {ws:7.2} MB");
    };

    show("start");
    let t = Instant::now();
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.unwrap();
    let mut adapters = Vec::new();
    let mut outputs = 0;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(adapters.len() as u32) } {
        while let Ok(output) = unsafe { adapter.EnumOutputs(outputs) } {
            let desc = unsafe { output.GetDesc() }.unwrap();
            let r = desc.DesktopCoordinates;
            println!(
                "adapter {} output: ({}, {}) {}x{} attached {}",
                adapters.len(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                desc.AttachedToDesktop.as_bool()
            );
            outputs += 1;
        }
        outputs = 0;
        adapters.push(adapter);
    }
    println!(
        "factory + enumeration: {:.2} ms, {} adapters",
        t.elapsed().as_secs_f64() * 1e3,
        adapters.len()
    );
    show("after enumeration");

    for round in ["cold", "warm", "warm"] {
        let t = Instant::now();
        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                &adapters[0],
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
        .unwrap();
        println!(
            "D3D11CreateDevice ({round}): {:.2} ms",
            t.elapsed().as_secs_f64() * 1e3
        );
        show("  device alive");
        drop(context);
        drop(device);
        show("  device released");
    }
    drop(adapters);
    drop(factory);
    show("everything released");
}

#[cfg(not(windows))]
fn main() {
    println!("Windows only");
}
