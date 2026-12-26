# Third-party notices

Snipping Tool UL is a standalone product and repository. Capture, annotation, and supporting code originated in HydroShot v1.1.3 (commit f84df6b684bd3b796bc811bfd4932091f1bcc129), copyright 2026 Real-Fruit-Snacks, MIT. Its required copyright and permission notice are retained in LICENSE. New launcher, product identity, integration, and subsequent improvements are developed here.

Embedded Open Sans is under SIL Open Font License 1.1; see assets/OpenSans-OFL.txt. Dependency versions are pinned in Cargo.lock; available license notices and declared licenses are collected in docs/DEPENDENCY_NOTICES.md.

Segoe UI is read from the installed Windows system for interface labels and optional annotation text. Consolas is loaded on demand for optional annotation text. No Microsoft font file is distributed; Open Sans provides a fallback.

Toolbar icon paths come from Lucide (ISC) and Feather-derived icons (MIT). The complete notices are in assets/Lucide-LICENSE.txt.

The parallel PNG encoder in src/png_encode.rs reproduces the output of two crates already in the dependency graph: its Huffman table, run coder and block header follow fdeflate 0.3.7, and its adaptive row filter follows png 0.18.1, both by the image-rs developers under MIT OR Apache-2.0.

The source research in docs/INSPIRATION.md informs new implementations. No code from the other compared projects has been copied into this repository.

Windows screen capture uses windows-capture 2.0.1 by NiiightmareXD, licensed under MIT (Copyright 2023 NiiightmareXD). Its full MIT notice is included in docs/DEPENDENCY_NOTICES.md. The crate is used for Windows Graphics Capture only; H.264 encoding is provided by the installed Windows Media Foundation components.
