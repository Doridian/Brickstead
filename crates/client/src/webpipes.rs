//! Render pipelines compiled ahead, many at once. wgpu only asks the browser
//! for them one at a time (`createRenderPipeline`), and it compiles each in
//! turn when it's first drawn with, during which nothing else on the page is
//! drawn either: seconds, the first time. Asked with
//! `createRenderPipelineAsync` it compiles them side by side, out of the way.
//!
//! So for a while the device only notes what's asked of it, and gives out
//! stand-ins; and once all of those are ready it gives them out in the same
//! order.

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
export function pipes_note(device) {
  const asked = [];
  device.createRenderPipeline = (desc) => {
    asked.push(device.createRenderPipelineAsync(desc));
    return {};
  };
  return asked;
}
export async function pipes_ready(device, asked) {
  let ready = [];
  // (One that's no good fails again below, where wgpu hears of it.)
  try { ready = await Promise.all(asked); } catch {}
  delete device.createRenderPipeline;
  if (!ready.length) return;
  device.createRenderPipeline = (desc) => {
    const next = ready.shift();
    if (!ready.length) delete device.createRenderPipeline;
    return next;
  };
}
"#)]
extern "C" {
    fn pipes_note(device: &JsValue) -> JsValue;
    async fn pipes_ready(device: &JsValue, asked: &JsValue);
}

/// Pipelines asked for but not to be used.
pub struct Ahead {
    device: JsValue,
    asked: JsValue,
}

impl Ahead {
    /// From now on, `device` compiles them ahead.
    pub fn new(device: &wgpu::Device) -> Self {
        let device = JsValue::from(device.as_webgpu().expect("it's the browser's").clone());
        let asked = pipes_note(&device);
        Self { device, asked }
    }

    /// Once they're ready: the same ones, asked for again in the same order,
    /// are there at once.
    pub async fn ready(self) {
        pipes_ready(&self.device, &self.asked).await;
    }
}
