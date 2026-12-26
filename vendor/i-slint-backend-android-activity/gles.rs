// SPDX-License-Identifier: GPL-3.0-only
//! EGL surface for 32-bit Android TV. The Android lifecycle stays in the upstream adapter.

use crate::ndk::native_window::NativeWindow;
use glutin::{
    config::{Api, ConfigTemplateBuilder},
    context::{ContextApi, ContextAttributesBuilder, PossiblyCurrentContext, Version},
    display::{Display, DisplayApiPreference, GetGlDisplay},
    prelude::*,
    surface::{Surface, SurfaceAttributesBuilder, WindowSurface},
};
use i_slint_core::api::PhysicalSize;
use i_slint_renderer_femtovg::opengl::OpenGLInterface;
use raw_window_handle::{DisplayHandle, HasWindowHandle};
use std::{
    error::Error,
    ffi::{CStr, c_void},
    num::NonZeroU32,
};

type GlError = Box<dyn Error + Send + Sync>;

pub(crate) struct AndroidGles {
    context: PossiblyCurrentContext,
    surface: Surface<WindowSurface>,
    // Dropped after the surface. EGL borrows this window until TerminateWindow.
    _window: NativeWindow,
}

impl AndroidGles {
    pub(crate) fn new(window: NativeWindow, size: PhysicalSize) -> Result<Self, GlError> {
        let handle = window
            .window_handle()
            .map_err(|e| format!("Android native window: {e}"))?
            .as_raw();
        // SAFETY: the default Android display is valid for the lifetime of this process.
        let display =
            unsafe { Display::new(DisplayHandle::android().as_raw(), DisplayApiPreference::Egl)? };
        let template = ConfigTemplateBuilder::new()
            .with_api(Api::GLES3)
            .with_alpha_size(8)
            .with_stencil_size(8)
            .compatible_with_native_window(handle)
            .build();
        let attrs = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::Gles(Some(Version::new(3, 0))))
            .build(Some(handle));
        let surface_attrs = SurfaceAttributesBuilder::<WindowSurface>::new().build(
            handle,
            NonZeroU32::new(size.width).unwrap_or(NonZeroU32::MIN),
            NonZeroU32::new(size.height).unwrap_or(NonZeroU32::MIN),
        );
        // SAFETY: display, config and context use the same Android native window.
        // This struct keeps its NDK reference alive until both GL objects are gone.
        let (context, surface) = unsafe {
            let config = display
                .find_configs(template)?
                .min_by_key(|config| config.num_samples())
                .ok_or("no GLES 3 config with a stencil buffer")?;
            let context = display.create_context(&config, &attrs)?;
            let surface = display.create_window_surface(&config, &surface_attrs)?;
            (context.make_current(&surface)?, surface)
        };
        Ok(Self {
            context,
            surface,
            _window: window,
        })
    }
}

impl Drop for AndroidGles {
    fn drop(&mut self) {
        if self.context.is_current() {
            let _ = self.context.make_not_current_in_place();
        }
    }
}

// SAFETY: all entry points come from the EGL display owning the current context.
// FemtoVG invokes these on the thread where Android delivers native window events.
unsafe impl OpenGLInterface for AndroidGles {
    fn ensure_current(&self) -> Result<(), GlError> {
        if !self.context.is_current() {
            self.context.make_current(&self.surface)?;
        }
        Ok(())
    }

    fn swap_buffers(&self) -> Result<(), GlError> {
        self.surface.swap_buffers(&self.context)?;
        Ok(())
    }

    fn resize(&self, width: NonZeroU32, height: NonZeroU32) -> Result<(), GlError> {
        self.surface.resize(&self.context, width, height);
        Ok(())
    }

    fn get_proc_address(&self, name: &CStr) -> *const c_void {
        self.context.display().get_proc_address(name)
    }
}
