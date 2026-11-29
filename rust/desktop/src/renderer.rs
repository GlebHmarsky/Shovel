//! Graphics start-up with one fallback attempt.
//!
//! Shovel draws with wgpu. Its default setup lets wgpu pick DX12, Vulkan or OpenGL.
//! When that fails before the app is created (a broken driver, a VM or Remote Desktop
//! without a usable GPU, or a bad `WGPU_BACKEND` value), Shovel starts once more with
//! explicit DX12 and OpenGL backends and prefers WARP, the Windows software renderer.
use eframe::egui_wgpu::{
    self, WgpuSetup, WgpuSetupCreateNew,
    wgpu::{self, Backend, Backends, DeviceType},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Which start-up attempt this is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Attempt {
    Default,
    /// The default renderer failed with this error.
    Fallback(String),
}

static CREATED: AtomicBool = AtomicBool::new(false);

/// Call from the app creator: after this, a wgpu error is a runtime failure, not a start-up one.
pub(crate) fn created() {
    CREATED.store(true, Ordering::SeqCst);
}

/// Runs `start` with the default renderer and, after a start-up wgpu failure, once with the fallback.
pub(crate) fn run(mut start: impl FnMut(&Attempt) -> eframe::Result) -> eframe::Result {
    CREATED.store(false, Ordering::SeqCst);
    match start(&Attempt::Default) {
        Err(eframe::Error::Wgpu(error)) if !CREATED.load(Ordering::SeqCst) => {
            start(&Attempt::Fallback(error.to_string()))
        }
        result => result,
    }
}

/// Applies the fallback wgpu setup to `options`; the default attempt keeps eframe's setup.
pub(crate) fn configure(options: &mut eframe::NativeOptions, attempt: &Attempt) {
    if matches!(attempt, Attempt::Default) {
        return;
    }
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    // Explicit backends: a bad WGPU_BACKEND environment value cannot block the fallback.
    setup.instance_descriptor.backends = Backends::DX12 | Backends::GL;
    setup.power_preference = wgpu::PowerPreference::None;
    let selector: egui_wgpu::NativeAdapterSelectorMethod = Arc::new(|adapters, surface| {
        adapters
            .iter()
            .filter(|adapter| surface.is_none_or(|surface| adapter.is_surface_supported(surface)))
            .min_by_key(|adapter| {
                let info = adapter.get_info();
                rank(info.backend, info.device_type)
            })
            .cloned()
            .ok_or_else(|| "no DX12 or OpenGL adapter can draw to this window".to_owned())
    });
    setup.native_adapter_selector = Some(selector);
    options.wgpu_options.wgpu_setup = WgpuSetup::CreateNew(setup);
}

/// Fallback preference: WARP first (no GPU driver involved), then OpenGL, then any other adapter.
fn rank(backend: Backend, device: DeviceType) -> u8 {
    match (backend, device) {
        (Backend::Dx12, DeviceType::Cpu) => 0,
        (Backend::Gl, _) => 1,
        _ => 2,
    }
}

/// Activity status and details for the renderer that started.
pub(crate) fn describe(state: Option<&egui_wgpu::RenderState>, attempt: &Attempt) -> (String, String) {
    let (name, backend) = state.map_or_else(
        || (crate::strings::text("CountUnavailable"), String::new()),
        |state| {
            let info = state.adapter.get_info();
            (info.name, info.backend.to_string())
        },
    );
    match attempt {
        Attempt::Default => (crate::strings::format("GraphicsStarted", &[&name, &backend]), String::new()),
        Attempt::Fallback(reason) => (crate::strings::format("GraphicsFallback", &[&name, &backend]), reason.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `run` keeps a process-wide start flag; tests that drive it take turns.
    static RUN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        RUN.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn startup_failure() -> eframe::Error {
        eframe::Error::Wgpu(egui_wgpu::WgpuError::CustomNativeAdapterSelectionError("no adapter".into()))
    }

    #[test]
    fn a_startup_wgpu_failure_retries_once_with_the_fallback_and_its_reason() {
        let _serial = serial();
        let mut attempts = vec![];
        let result = run(|attempt| {
            attempts.push(attempt.clone());
            if *attempt == Attempt::Default { Err(startup_failure()) } else { Ok(()) }
        });
        assert!(result.is_ok());
        assert_eq!(attempts.len(), 2);
        assert!(matches!(&attempts[1], Attempt::Fallback(reason) if reason.contains("no adapter")));
        let mut options = eframe::NativeOptions::default();
        configure(&mut options, &attempts[1]);
        let WgpuSetup::CreateNew(setup) = &options.wgpu_options.wgpu_setup else { panic!("fallback creates its own setup") };
        assert_eq!(setup.instance_descriptor.backends, Backends::DX12 | Backends::GL);
        assert!(setup.native_adapter_selector.is_some());
    }

    #[test]
    fn other_errors_and_failures_after_creation_are_returned_without_retrying() {
        let _serial = serial();
        let mut count = 0;
        let result = run(|_| {
            count += 1;
            created();
            Err(startup_failure())
        });
        assert!(matches!(result, Err(eframe::Error::Wgpu(_))));
        assert_eq!(count, 1, "a failure after the app was created is not a start-up failure");
        count = 0;
        let result = run(|_| {
            count += 1;
            Err(eframe::Error::AppCreation("profile".into()))
        });
        assert!(result.is_err());
        assert_eq!(count, 1);
    }

    /// Real start-up with a forced wgpu failure. The window is never shown: eframe shows it
    /// after the first frame, and the creator stops before one, once the fallback renderer is up.
    #[test]
    #[ignore = "creates a native window and a real wgpu device; run alone with --ignored --exact"]
    fn a_forced_wgpu_failure_still_starts_the_fallback_renderer() {
        let _serial = serial();
        use winit::platform::windows::EventLoopBuilderExtWindows;
        // SAFETY: this opt-in test runs alone; no other thread reads the environment meanwhile.
        // Windows builds have no Metal backend, so the default attempt cannot find an adapter.
        unsafe { std::env::set_var("WGPU_BACKEND", "metal") };
        let mut started = vec![];
        let result = run(|attempt| {
            let mut options = crate::native_options(attempt);
            options.viewport = options.viewport.with_visible(false).with_active(false);
            options.event_loop_builder = Some(Box::new(|builder| {
                builder.with_any_thread(true);
            }));
            let attempt = attempt.clone();
            let started = &mut started;
            eframe::run_native(
                "Shovel renderer check",
                options,
                Box::new(move |context| {
                    started.push((attempt, describe(context.wgpu_render_state.as_ref(), &Attempt::Default).0));
                    Err("renderer verified".into())
                }),
            )
        });
        unsafe { std::env::remove_var("WGPU_BACKEND") };
        assert!(matches!(result, Err(eframe::Error::AppCreation(_))), "{result:?}");
        assert_eq!(started.len(), 1, "only the fallback attempt reaches the app");
        assert!(matches!(started[0].0, Attempt::Fallback(_)));
        println!("RENDERER {}", started[0].1);
    }

    #[test]
    fn fallback_prefers_warp_then_opengl() {
        let mut adapters = [
            (Backend::Vulkan, DeviceType::DiscreteGpu),
            (Backend::Gl, DeviceType::Other),
            (Backend::Dx12, DeviceType::IntegratedGpu),
            (Backend::Dx12, DeviceType::Cpu),
        ];
        adapters.sort_by_key(|(backend, device)| rank(*backend, *device));
        assert_eq!(adapters[0], (Backend::Dx12, DeviceType::Cpu));
        assert_eq!(adapters[1], (Backend::Gl, DeviceType::Other));
    }
}
