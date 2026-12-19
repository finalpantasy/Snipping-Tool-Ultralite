use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "snipping-tool-ul",
    version,
    about = "Screenshot capture and annotation tool"
)]
pub struct Cli {
    /// Start quietly in the tray, without opening the home window
    #[arg(long)]
    pub background: bool,
    #[command(subcommand)]
    pub command: Option<Commands>,
}

impl Cli {
    /// Parses `args`, calling `on_error` before returning any clap error,
    /// including `--help` and `--version`. The GUI-subsystem binary has no
    /// console, so it attaches the parent's there before clap prints.
    pub fn parse_from_or_else<I, T>(args: I, on_error: impl FnOnce()) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        Self::try_parse_from(args).inspect_err(|_| on_error())
    }
}

#[derive(Subcommand)]
pub enum Commands {
    /// Capture a screenshot
    Capture {
        /// Copy full screen to clipboard (non-interactive)
        #[arg(long)]
        clipboard: bool,

        /// Save full screen to file path (non-interactive)
        #[arg(long)]
        save: Option<String>,

        /// Delay in seconds before capturing
        #[arg(long, default_value_t = 0)]
        delay: u64,

        /// Physical desktop x,y,width,height; negative origins are supported
        #[arg(long, allow_hyphen_values = true)]
        region: Option<crate::capture::ScreenRect>,

        /// Capture one monitor, numbered from 0 as `monitors` lists them
        #[arg(long, conflicts_with_all = ["region", "window", "foreground"])]
        monitor: Option<usize>,

        /// Capture the front-most window whose title contains this text
        #[arg(long, conflicts_with_all = ["region", "foreground"])]
        window: Option<String>,

        /// Capture the focused window
        #[arg(long, conflicts_with = "region")]
        foreground: bool,

        /// Print the result as one line of JSON
        #[arg(long)]
        json: bool,
    },

    /// Read the text in an image file with the built-in OCR
    Ocr {
        /// Image file (PNG, JPEG or WebP)
        path: std::path::PathBuf,
        /// Print each word with its box, as JSON
        #[arg(long)]
        words: bool,
    },

    /// Put a file on the clipboard: images as pictures, other files as files
    Copy { path: std::path::PathBuf },

    /// List monitors as JSON, with physical desktop rectangles
    Monitors,

    /// List visible windows as JSON, front to back
    Windows,

    /// Record a voice note for a set time and copy the file to the clipboard
    VoiceNote {
        /// Seconds to record (0.5 to 600)
        #[arg(long)]
        seconds: f64,
        /// Leave the microphone out
        #[arg(long)]
        no_microphone: bool,
        /// Also record what the PC plays
        #[arg(long)]
        pc_sound: bool,
        /// Where to save the .m4a file
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },

    /// Serve screenshot, OCR, clipboard and voice-note tools to AI agents (MCP over stdio)
    Mcp,

    /// Install for the current user; preview unless --apply is given
    Install {
        /// Install UL in a permanent current-user folder
        #[arg(long)]
        apply: bool,
        /// Replace Microsoft's Snipping Tool in Start search for this account
        #[arg(long)]
        replace_windows_snipping_tool: bool,
        /// Show installer with optional replacement checkbox; requires --apply
        #[arg(long, requires = "apply")]
        interactive: bool,
    },

    /// Disabled in this portable build
    Uninstall,
}
