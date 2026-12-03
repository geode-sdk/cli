#[cfg(not(target_os = "android"))]
mod notandroid {
    use std::{error::Error, fmt};

    use clipboard_rs::Clipboard as _;

    type BoxedErr = Box<dyn Error + Send + Sync + 'static>;

    pub struct ClipboardError(BoxedErr);

    impl fmt::Debug for ClipboardError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt::Debug::fmt(&self.0, f)
        }
    }

    impl fmt::Display for ClipboardError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt::Debug::fmt(&self.0, f)
        }
    }

    impl Error for ClipboardError {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            Some(self.0.as_ref())
        }
    }

    impl From<BoxedErr> for ClipboardError {
        fn from(e: BoxedErr) -> Self {
            Self(e)
        }
    }

    pub fn copy_to<T: Into<String>>(text: T) -> Result<(), ClipboardError> {
        let ctx = clipboard_rs::ClipboardContext::new()?;
        ctx.set_text(text.into())?;
        Ok(())
    }
}

#[cfg(target_os = "android")]
mod android {
    use std::{error::Error, fmt};

    type InnerErr = terminal_clipboard::ClipboardError;

    pub struct ClipboardError(InnerErr);

    impl fmt::Debug for ClipboardError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt::Debug::fmt(&self.0, f)
        }
    }

    impl fmt::Display for ClipboardError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt::Debug::fmt(&self.0, f)
        }
    }

    impl Error for ClipboardError {}

    impl From<InnerErr> for ClipboardError {
        fn from(e: InnerErr) -> Self {
            Self(e)
        }
    }

    // `termux_clipboard::ClipboardError` not impl `std::error::Error`
    pub fn copy_to<T: Into<String>>(text: T) -> Result<(), ClipboardError> {
        let owned = text.into();
        terminal_clipboard::set_string(owned.as_str())?;
        Ok(())
    }
}

std::cfg_select! {
    target_os = "android" => {
        pub use android::*;
    }
    _ => {
        pub use notandroid::*;
    }
}