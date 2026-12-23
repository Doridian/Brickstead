//! The system's clipboard, for text. In the browser it's only reached
//! asynchronously, so what's pasted arrives a little after it's asked for;
//! natively it's there at once.

#[cfg(not(target_arch = "wasm32"))]
mod sys {
    /// Kept open: on X11 what's copied is only there while we are.
    #[derive(Default)]
    pub struct Clipboard {
        open: Option<arboard::Clipboard>,
        pasted: Option<String>,
    }

    impl Clipboard {
        fn open(&mut self) -> Option<&mut arboard::Clipboard> {
            if self.open.is_none() {
                self.open = arboard::Clipboard::new()
                    .inspect_err(|err| log::warn!("no clipboard: {err}"))
                    .ok();
            }
            self.open.as_mut()
        }

        pub fn copy(&mut self, text: String) {
            if let Some(Err(err)) = self.open().map(|c| c.set_text(text)) {
                log::warn!("couldn't copy: {err}");
            }
        }

        pub fn ask(&mut self) {
            // (Nothing, or no text, in it is no trouble.)
            self.pasted = self.open().and_then(|c| c.get_text().ok());
        }

        /// What was asked for, once it's there.
        pub fn pasted(&mut self) -> Option<String> {
            self.pasted.take()
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod sys {
    use std::cell::RefCell;
    use std::rc::Rc;

    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = r#"
export async function clip_write(text) { await navigator.clipboard.writeText(text); }
export async function clip_read() { return navigator.clipboard.readText(); }
"#)]
    extern "C" {
        #[wasm_bindgen(catch)]
        async fn clip_write(text: &str) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        async fn clip_read() -> Result<JsValue, JsValue>;
    }

    #[derive(Default)]
    pub struct Clipboard {
        pasted: Rc<RefCell<Option<String>>>,
    }

    impl Clipboard {
        pub fn copy(&mut self, text: String) {
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(err) = clip_write(&text).await {
                    log::warn!("couldn't copy: {err:?}");
                }
            });
        }

        pub fn ask(&mut self) {
            let pasted = self.pasted.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match clip_read().await {
                    Ok(text) => *pasted.borrow_mut() = text.as_string(),
                    Err(err) => log::warn!("couldn't paste: {err:?}"),
                }
            });
        }

        pub fn pasted(&mut self) -> Option<String> {
            self.pasted.borrow_mut().take()
        }
    }
}

pub use sys::Clipboard;
