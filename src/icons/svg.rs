//! Lucide-style icon sources (ISC, with Feather-derived MIT icons). The app
//! draws the paths baked from these into `paths.rs`; this file is read only by
//! `examples/bake_icons.rs` and the parity test against resvg.

/// Every icon name, in the order of `paths::ICONS`.
pub const NAMES: [&str; 36] = [
    "crop",
    "plus",
    "down",
    "right",
    "power",
    "clock",
    "gear",
    "more",
    "check",
    "close",
    "window",
    "screen",
    "preview",
    "history",
    "coffee",
    "undo",
    "redo",
    "select",
    "arrow",
    "rectangle",
    "circle",
    "line",
    "pencil",
    "highlight",
    "text",
    "pixelate",
    "step-marker",
    "eyedropper",
    "pin",
    "copy",
    "upload",
    "save",
    "rounded-rect",
    "ocr",
    "spotlight",
    "measurement",
];

/// Wrap SVG path content in a complete Lucide-style SVG document.
/// Lucide icons use a 24x24 viewBox with stroke-based rendering.
pub fn wrap_svg(inner: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
        inner
    )
}

/// Return the SVG string for a given icon name.
pub fn get_svg(name: &str) -> Option<String> {
    let inner = match name {
        "crop" => r#"<path d="M3 9V3h6M15 3h6v6M21 15v6h-6M9 21H3v-6"/>"#,
        "plus" => r#"<path d="M12 5v14M5 12h14"/>"#,
        "down" => r#"<path d="m8 10 4 4 4-4"/>"#,
        "right" => r#"<path d="m9 6 6 6-6 6"/>"#,
        "power" => r#"<path d="M12 2v10M6 5a9 9 0 1 0 12 0"/>"#,
        "clock" => r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 7v5l3 2"/>"#,
        "gear" => {
            r#"<circle cx="12" cy="12" r="3"/><path d="m9 3-.6 2.5-2.2 1.3L3.7 6l-1.5 2.6L4 10.5v3L2.2 15.4l1.5 2.6 2.5-.8 2.2 1.3L9 21h6l.6-2.5 2.2-1.3 2.5.8 1.5-2.6L20 13.5v-3l1.8-1.9L20.3 6l-2.5.8-2.2-1.3L15 3Z"/>"#
        }
        "more" => {
            r#"<circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>"#
        }
        "check" => r#"<path d="m5 13 4 4L19 7"/>"#,
        "close" => r#"<path d="M6 6l12 12M18 6 6 18"/>"#,
        "window" => r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 9h18"/>"#,
        "screen" => {
            r#"<rect x="2" y="3" width="20" height="14" rx="2"/><path d="M12 17v4M8 21h8"/>"#
        }
        "preview" => {
            r#"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="m3 16 5-5 4 4 3-3 6 6"/><circle cx="15" cy="8" r="1"/>"#
        }
        "history" => r#"<path d="M3 11a9 9 0 1 1 2 7M3 4v7h7M12 7v5l3 2"/>"#,
        "coffee" => {
            r#"<path d="M10 2v2"/><path d="M14 2v2"/><path d="M16 8a1 1 0 0 1 1 1v8a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4V9a1 1 0 0 1 1-1h14a4 4 0 1 1 0 8h-1"/><path d="M6 2v2"/>"#
        }
        // Bounds 4..20 on both axes keep the arrows centred in their box.
        "undo" => r#"<path d="M9 14 4 9l5-5M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/>"#,
        "redo" => r#"<path d="m15 14 5-5-5-5M20 9H9.5a5.5 5.5 0 0 0 0 11H13"/>"#,
        "select" => r#"<path d="M4 3v17l5-5 4 6 3-2-4-6h7L4 3Z"/>"#,
        "arrow" => r#"<path d="M5 12h14"/><path d="m12 5 7 7-7 7"/>"#,
        "rectangle" => r#"<rect width="18" height="18" x="3" y="3" rx="2"/>"#,
        "circle" => r#"<circle cx="12" cy="12" r="10"/>"#,
        "line" => r#"<path d="M4 20 L20 4"/>"#,
        "pencil" => {
            r#"<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/>"#
        }
        "highlight" => {
            r#"<path d="m9 11-6 6v3h9l3-3"/><path d="m22 12-4.6 4.6a2 2 0 0 1-2.8 0l-5.2-5.2a2 2 0 0 1 0-2.8L14 4"/>"#
        }
        "text" => {
            r#"<polyline points="4 7 4 4 20 4 20 7"/><line x1="9" x2="15" y1="20" y2="20"/><line x1="12" x2="12" y1="4" y2="20"/>"#
        }
        "pixelate" => {
            r#"<rect width="7" height="7" x="2" y="2" rx="1"/><rect width="7" height="7" x="15" y="2" rx="1"/><rect width="7" height="7" x="2" y="15" rx="1"/><rect width="7" height="7" x="15" y="15" rx="1"/>"#
        }
        "step-marker" => {
            r#"<line x1="4" x2="20" y1="9" y2="9"/><line x1="4" x2="20" y1="15" y2="15"/><line x1="10" x2="8" y1="3" y2="21"/><line x1="16" x2="14" y1="3" y2="21"/>"#
        }
        "eyedropper" => {
            r#"<path d="m2 22 1-1h3l9-9"/><path d="M3 21v-3l9-9"/><path d="m15 6 3.4-3.4a2.1 2.1 0 1 1 3 3L18 9l.4.4a2.1 2.1 0 1 1-3 3l-3.8-3.8a2.1 2.1 0 1 1 3-3l.4.4Z"/>"#
        }
        "pin" => {
            r#"<path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/>"#
        }
        "copy" => {
            r#"<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>"#
        }
        "upload" => {
            r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="17 8 12 3 7 8"/><line x1="12" x2="12" y1="3" y2="15"/>"#
        }
        "save" => {
            r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" x2="12" y1="15" y2="3"/>"#
        }
        "rounded-rect" => r#"<rect x="3" y="3" width="18" height="18" rx="5"/>"#,
        "ocr" => {
            r#"<path d="M4 7V4h3"/><path d="M17 4h3v3"/><path d="M4 17v3h3"/><path d="M17 20h3v-3"/><path d="M7 8h10"/><path d="M7 12h10"/><path d="M7 16h10"/>"#
        }
        "spotlight" => {
            r#"<circle cx="12" cy="12" r="3"/><path d="M3 7V3h4"/><path d="M17 3h4v4"/><path d="M21 17v4h-4"/><path d="M7 21H3v-4"/>"#
        }
        "measurement" => {
            r#"<path d="M21.3 15.3a2.4 2.4 0 0 1 0 3.4l-2.6 2.6a2.4 2.4 0 0 1-3.4 0L2.7 8.7a2.41 2.41 0 0 1 0-3.4l2.6-2.6a2.41 2.41 0 0 1 3.4 0Z"/><path d="m14.5 12.5 2-2"/><path d="m11.5 9.5 2-2"/><path d="m8.5 6.5 2-2"/><path d="m17.5 15.5 2-2"/>"#
        }
        _ => return None,
    };
    Some(wrap_svg(inner))
}
