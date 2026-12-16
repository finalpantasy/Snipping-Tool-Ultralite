//! Small typed upload feedback. No timer, animation, image buffers or network work.
use crate::i18n::{tr, trf};
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UploadFeedback {
    #[default]
    None,
    Preparing,
    Busy,
    Uploading,
    Copying,
    Copied {
        url: String,
        reused: bool,
    },
    Uploaded {
        url: String,
        reason: &'static str,
    },
    Failed(String),
    Cooldown(u64),
}
impl UploadFeedback {
    pub fn busy(&self) -> bool {
        matches!(
            self,
            Self::Preparing | Self::Busy | Self::Uploading | Self::Copying
        )
    }
    pub fn visible(&self) -> bool {
        !matches!(self, Self::None)
    }
    pub fn completed(url: String, copied: Result<bool, ()>, reused: bool) -> Self {
        match copied {
            Ok(true) => Self::Copied { url, reused },
            Ok(false) => Self::Uploaded {
                url,
                reason: crate::i18n::n_("Newer clipboard content was kept."),
            },
            Err(()) => Self::Uploaded {
                url,
                reason: crate::i18n::n_("The link could not be copied."),
            },
        }
    }
    pub fn button_label(&self) -> &str {
        match self {
            Self::Preparing => tr("Preparing…"),
            Self::Uploading | Self::Busy => tr("Uploading…"),
            Self::Copying => tr("Copying…"),
            Self::Copied { .. } => tr("Link copied"),
            Self::Uploaded { .. } => tr("Copy link"),
            Self::Failed(_) => tr("Retry"),
            _ => tr("Upload"),
        }
    }
    pub fn heading(&self) -> &str {
        match self {
            Self::Preparing => tr("Preparing your image"),
            Self::Uploading => tr("Uploading your image"),
            Self::Busy => tr("An upload is already running"),
            Self::Copying => tr("Copying the saved link"),
            Self::Copied { .. } => tr("Link copied to clipboard"),
            Self::Uploaded { .. } => tr("Uploaded; link not copied"),
            Self::Failed(_) => tr("Upload failed"),
            Self::Cooldown(_) => tr("Please wait before uploading"),
            Self::None => "",
        }
    }
    pub fn detail(&self) -> &str {
        match self {
            Self::Copied { url, .. } | Self::Uploaded { url, .. } => url,
            Self::Failed(error) => error,
            Self::Preparing => tr("Your click was received. Preparing the image…"),
            Self::Uploading => tr("Creating a public image link…"),
            Self::Busy => tr("Wait for it to finish before uploading this image."),
            Self::Copying => tr("Reusing the existing upload. No duplicate upload."),
            Self::Cooldown(_) => tr("The image is still here. Try again shortly."),
            Self::None => "",
        }
    }
    pub fn hint(&self) -> &str {
        match self {
            Self::Copied { reused: true, .. } => {
                tr("Saved link reused. Ready to paste into your chat.")
            }
            Self::Copied { .. } => tr("Ready to paste into your chat."),
            Self::Uploaded { reason, .. } => tr(reason),
            Self::Failed(_) => tr("Image kept. Click Retry to try again."),
            _ => "",
        }
    }
    pub fn message(&self) -> String {
        match self {
            Self::Copied { url, reused } => format!(
                "{}: {url}",
                if *reused {
                    tr("Existing link copied")
                } else {
                    tr("Link copied")
                }
            ),
            Self::Uploaded { url, reason } => trf(
                "Uploaded: {url} {reason} Click Copy link to retry.",
                &[("url", url), ("reason", &tr(reason))],
            ),
            Self::Failed(error) => trf(
                "Upload failed: {error}. Image kept; click Retry.",
                &[("error", error)],
            ),
            Self::Cooldown(seconds) => trf(
                "Please wait {seconds}s before another upload.",
                &[("seconds", seconds)],
            ),
            _ => self.heading().into(),
        }
    }
}
