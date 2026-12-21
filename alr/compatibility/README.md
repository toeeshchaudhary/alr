# compatibility

Versioned compatibility results, app corpus and hardware/driver profiles (PRD §12.3, COMP-01).

## Results (ALRMini, headless, host x86-64)

| app | result |
|---|---|
| Simple Flashlight, Privacy Friendly Sudoku / Dicer / Ruler (Views) | first frame rendered |
| F-Droid 2.0 (Jetpack Compose, Material 3) | first frame rendered: `fdroid-compose.png` |
| Torch Client (Rust/wgpu, ARM64-only, via Tachyon + host Vulkan) | renders its real UI; see `alr/tachyon/docs/TORCH.md` |

Compose needed: a window-attached decor (`attachDecor`: bare `AttachInfo` + real `ViewRootImpl` over an inert
`IWindowSession`), a synthetic-vsync Choreographer shim (API 36 `doFrame` dereferences a null
`DisplayEventReceiver` when there is no SurfaceFlinger), and empty `IPackageInstaller` session lists.
