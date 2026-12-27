// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original - Slint build script compiling ui/main.slint, embedding
// UI assets, and attaching the SubSync icon and version metadata on Windows.

fn main() {
    println!("cargo:rerun-if-changed=ui/main.slint");
    println!("cargo:rerun-if-changed=ui/assets/icons/subsync.ico");
    println!("cargo:rerun-if-changed=ui/assets/logo/subsync-mark.svg");
    println!("cargo:rerun-if-changed=ui/assets/logo/subsync-mark-256.png");
    println!("cargo:rerun-if-changed=ui/assets");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("ui/assets/icons/subsync.ico");
        res.set("ProductName", "SubSync");
        res.set("FileDescription", "SubSync Desktop");
        res.set("CompanyName", "SubSync Contributors");
        res.set("LegalCopyright", "Copyright (c) 2026 SubSync Contributors");
        res.set("OriginalFilename", "subsync-desktop.exe");
        res.set("FileVersion", env!("CARGO_PKG_VERSION"));
        res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        res.compile()
            .expect("failed to embed Windows icon resource");
    }

    slint_build::compile_with_config(
        "ui/main.slint",
        slint_build::CompilerConfiguration::new()
            .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles),
    )
    .expect("failed to compile Slint UI");
}
