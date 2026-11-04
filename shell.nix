# Development shell for NixOS and Nix users: `nix-shell`, then `cargo run --release -p pathcraft`.
#
# It also provides cargo-deny and wasmtime, which `cargo xtask ci` (the `deny` gate) and
# `cargo xtask golden --wasi` need; elsewhere scripts/install-tools.sh installs them.
#
# rustup reads the pinned toolchain from rust-toolchain.toml. The desktop app loads the window
# system and graphics libraries at run time (winit's `wayland-dlopen`, X11, xkbcommon, the
# Vulkan loader, OpenGL as wgpu's fallback), so they go on LD_LIBRARY_PATH: NixOS has no global
# library directory to find them in. The GPU drivers themselves come from the system
# (`hardware.graphics.enable = true;` on NixOS, which provides /run/opengl-driver).
{ pkgs ? import <nixpkgs> { } }:

let
  runtimeLibs = with pkgs; [
    wayland
    libxkbcommon
    vulkan-loader
    libGL
    # The X11 libraries under their current names; nixpkgs before the rename (the `xorg`
    # package set, deprecated) has only the old ones.
    (pkgs.libx11 or pkgs.xorg.libX11)
    (pkgs.libxcursor or pkgs.xorg.libXcursor)
    (pkgs.libxrandr or pkgs.xorg.libXrandr)
    (pkgs.libxi or pkgs.xorg.libXi)
  ];
in
pkgs.mkShell {
  packages = [ pkgs.rustup pkgs.cargo-deny pkgs.wasmtime ];
  LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;
}
