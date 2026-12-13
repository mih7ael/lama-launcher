//! LAMA's icon is fixed: the llama baked into the exe and installers from
//! `src-tauri/icons` (made by `tools/make_icons.py`).
//!
//! An earlier version let users choose an icon style and pointed their LAMA
//! shortcuts at generated `.ico` files in the data folder. `restore_shortcuts`
//! points those shortcuts back at the exe's own icon and removes the files.

use crate::error::{AppError, AppResult};
use std::path::Path;

pub fn encode_png(rgba: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::High);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(buf)
}

/// Undo the old per-user icon choice, once. Does nothing if it never ran.
pub fn restore_shortcuts(data_dir: &Path) -> AppResult<()> {
    let dir = data_dir.join("icons");
    if !dir.is_dir() {
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    shortcuts::restore_all(&exe, &dir)?;
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

/// Make a desktop shortcut that runs LAMA with `args` (launch a game or
/// start a profile). Never replaces a shortcut that isn't LAMA's.
/// Returns the shortcut's path.
pub fn desktop_shortcut(name: &str, args: &str, icon: Option<&Path>, description: &str) -> AppResult<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    let icon = icon.filter(|p| p.is_file()).unwrap_or(&exe);
    shortcuts::create_desktop(&safe_file_name(name), &exe, args, icon, description)
}

/// A file name Windows accepts, made from a game or profile name.
pub fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let cleaned: String = cleaned.trim_matches(|c| c == '.' || c == ' ').chars().take(80).collect();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "LPT1", "LPT2", "LPT3"];
    if cleaned.is_empty() || reserved.iter().any(|r| r.eq_ignore_ascii_case(&cleaned)) {
        "LAMA shortcut".into()
    } else {
        cleaned
    }
}

mod shortcuts {
    use super::{AppError, AppResult};
    use std::path::{Path, PathBuf};
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, STGM_READ, STGM_READWRITE,
    };
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_RoamingAppData, IShellLinkW, SHChangeNotify, SHGetKnownFolderPath,
        ShellLink, KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
    };

    fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
        unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s.map(PathBuf::from)
        }
    }

    fn lnk_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() && depth > 0 {
                lnk_files(&p, depth - 1, out);
            } else if p.extension().and_then(|x| x.to_str()).map(|x| x.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
                out.push(p);
            }
        }
    }

    /// Point every shortcut of the current user that uses an icon from
    /// `icon_dir` back at `exe`'s own icon.
    pub fn restore_all(exe: &Path, icon_dir: &Path) -> AppResult<()> {
        let mut files = Vec::new();
        if let Some(d) = known_folder(&FOLDERID_Desktop) {
            lnk_files(&d, 0, &mut files);
        }
        if let Some(d) = known_folder(&FOLDERID_Programs) {
            lnk_files(&d, 1, &mut files);
        }
        if let Some(d) = known_folder(&FOLDERID_RoamingAppData) {
            lnk_files(&d.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"), 0, &mut files);
        }
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let mut changed = false;
            for f in files {
                if let Ok(true) = restore_one(&f, exe, icon_dir) {
                    changed = true;
                }
            }
            if changed {
                SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
            }
            if init.is_ok() {
                CoUninitialize();
            }
        }
        Ok(())
    }

    unsafe fn target_of(lnk: &Path) -> Option<PathBuf> {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(lnk.as_os_str()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])))
    }

    pub fn create_desktop(name: &str, exe: &Path, args: &str, icon: &Path, description: &str) -> AppResult<PathBuf> {
        let desktop = known_folder(&FOLDERID_Desktop).ok_or_else(|| AppError::new(crate::tr!("The desktop folder could not be found.")))?;
        let err = |e: windows::core::Error| AppError::new(e.message());
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let ours = |p: &Path| target_of(p).map(|t| crate::launch::process::same_path(&t, exe)).unwrap_or(false);
            let mut path = desktop.join(format!("{name}.lnk"));
            if path.exists() && !ours(&path) {
                path = desktop.join(format!("{name} (LAMA).lnk"));
                if path.exists() && !ours(&path) {
                    if init.is_ok() {
                        CoUninitialize();
                    }
                    return Err(AppError::new(crate::tr!("A shortcut named \"{name}\" already exists on the desktop.", name = name)));
                }
            }
            let res = (|| -> AppResult<()> {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(err)?;
                link.SetPath(&HSTRING::from(exe.as_os_str())).map_err(err)?;
                link.SetArguments(&HSTRING::from(args)).map_err(err)?;
                if let Some(dir) = exe.parent() {
                    link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str())).map_err(err)?;
                }
                link.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0).map_err(err)?;
                link.SetDescription(&HSTRING::from(description)).map_err(err)?;
                let file: IPersistFile = link.cast().map_err(err)?;
                file.Save(&HSTRING::from(path.as_os_str()), true).map_err(err)?;
                Ok(())
            })();
            if init.is_ok() {
                CoUninitialize();
            }
            res.map(|_| path)
        }
    }

    unsafe fn restore_one(lnk: &Path, exe: &Path, icon_dir: &Path) -> AppResult<bool> {
        let err = |e: windows::core::Error| AppError::new(e.message());
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(err)?;
        let file: IPersistFile = link.cast().map_err(err)?;
        file.Load(&HSTRING::from(lnk.as_os_str()), STGM_READ).map_err(err)?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).map_err(err)?;
        let target = PathBuf::from(String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]));
        let mut ibuf = [0u16; 1024];
        let mut index = 0i32;
        link.GetIconLocation(&mut ibuf, &mut index).map_err(err)?;
        let icon = PathBuf::from(String::from_utf16_lossy(&ibuf[..ibuf.iter().position(|&c| c == 0).unwrap_or(ibuf.len())]));
        if !crate::launch::process::same_path(&target, exe) || !crate::launch::process::is_inside(&icon, icon_dir) {
            return Ok(false);
        }
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(err)?;
        let file: IPersistFile = link.cast().map_err(err)?;
        file.Load(&HSTRING::from(lnk.as_os_str()), STGM_READWRITE).map_err(err)?;
        link.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0).map_err(err)?;
        file.Save(PCWSTR::null(), true).map_err(err)?;
        Ok(true)
    }
}

#[cfg(test)]
mod brand {
    //! Build-time tool: turns the llama artwork into the in-app logo image and
    //! the icons bundled into the exe and installers.

    use super::encode_png;
    use std::path::Path;

    pub struct Rgba {
        pub w: usize,
        pub h: usize,
        pub px: Vec<u8>,
    }

    pub fn load(path: &Path) -> Rgba {
        let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
        let mut reader = dec.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!(info.bit_depth, png::BitDepth::Eight, "8-bit PNG expected");
        let (w, h) = (info.width as usize, info.height as usize);
        let px = match info.color_type {
            png::ColorType::Rgba => buf[..w * h * 4].to_vec(),
            png::ColorType::Rgb => buf[..w * h * 3].chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            t => panic!("unsupported PNG colour type {t:?}"),
        };
        Rgba { w, h, px }
    }

    /// Crop to the visible pixels.
    pub fn trim(img: &Rgba) -> Rgba {
        let (mut x0, mut y0, mut x1, mut y1) = (img.w, img.h, 0, 0);
        for y in 0..img.h {
            for x in 0..img.w {
                if img.px[(y * img.w + x) * 4 + 3] > 8 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                }
            }
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let mut px = Vec::with_capacity(w * h * 4);
        for y in y0..y1 {
            px.extend_from_slice(&img.px[(y * img.w + x0) * 4..(y * img.w + x1) * 4]);
        }
        Rgba { w, h, px }
    }

    /// Area-average resize with premultiplied alpha (no dark fringes).
    pub fn resize(img: &Rgba, w: usize, h: usize) -> Rgba {
        let (sx, sy) = (img.w as f64 / w as f64, img.h as f64 / h as f64);
        let mut px = vec![0u8; w * h * 4];
        for oy in 0..h {
            let (fy0, fy1) = (oy as f64 * sy, (oy + 1) as f64 * sy);
            for ox in 0..w {
                let (fx0, fx1) = (ox as f64 * sx, (ox + 1) as f64 * sx);
                let mut acc = [0f64; 4];
                let mut area = 0f64;
                let mut y = fy0.floor() as usize;
                while (y as f64) < fy1 && y < img.h {
                    let wy = (fy1.min(y as f64 + 1.0) - fy0.max(y as f64)).max(0.0);
                    let mut x = fx0.floor() as usize;
                    while (x as f64) < fx1 && x < img.w {
                        let wx = (fx1.min(x as f64 + 1.0) - fx0.max(x as f64)).max(0.0);
                        let a = wx * wy;
                        let p = &img.px[(y * img.w + x) * 4..][..4];
                        let al = p[3] as f64 / 255.0;
                        acc[0] += p[0] as f64 * al * a;
                        acc[1] += p[1] as f64 * al * a;
                        acc[2] += p[2] as f64 * al * a;
                        acc[3] += al * a;
                        area += a;
                        x += 1;
                    }
                    y += 1;
                }
                let o = &mut px[(oy * w + ox) * 4..][..4];
                if acc[3] > 0.0 {
                    for c in 0..3 {
                        o[c] = (acc[c] / acc[3]).round().clamp(0.0, 255.0) as u8;
                    }
                    o[3] = (acc[3] / area * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        Rgba { w, h, px }
    }

    /// Centre the image on a transparent square canvas with a margin.
    pub fn square(img: &Rgba, size: usize, margin: f64) -> Rgba {
        let inner = size as f64 * (1.0 - 2.0 * margin);
        let scale = inner / img.w.max(img.h) as f64;
        let (w, h) = (((img.w as f64 * scale).round() as usize).max(1), ((img.h as f64 * scale).round() as usize).max(1));
        let small = resize(img, w, h);
        let mut px = vec![0u8; size * size * 4];
        let (ox, oy) = ((size - w) / 2, (size - h) / 2);
        for y in 0..h {
            px[((oy + y) * size + ox) * 4..((oy + y) * size + ox + w) * 4].copy_from_slice(&small.px[y * w * 4..(y + 1) * w * 4]);
        }
        Rgba { w: size, h: size, px }
    }

    pub fn png(img: &Rgba) -> Vec<u8> {
        encode_png(&img.px, img.w as u32, img.h as u32).unwrap()
    }

    /// Multi-size .ico with PNG-compressed entries.
    pub fn ico(src: &Rgba, margin: f64) -> Vec<u8> {
        const SIZES: &[usize] = &[16, 20, 24, 32, 40, 48, 64, 128, 256];
        let images: Vec<Vec<u8>> = SIZES.iter().map(|&s| png(&square(src, s, margin))).collect();
        let mut out = vec![0, 0, 1, 0];
        out.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
        let mut offset = 6 + 16 * SIZES.len() as u32;
        for (s, img) in SIZES.iter().zip(&images) {
            let dim = if *s >= 256 { 0 } else { *s as u8 };
            out.extend_from_slice(&[dim, dim, 0, 0]);
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&32u16.to_le_bytes());
            out.extend_from_slice(&(img.len() as u32).to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            offset += img.len() as u32;
        }
        for img in &images {
            out.extend_from_slice(img);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn shortcut_names_are_safe() {
        assert_eq!(super::safe_file_name("Tom Clancy's: Rainbow Six\\Siege?"), "Tom Clancy's Rainbow Six Siege");
        assert_eq!(super::safe_file_name(" ..CON.. "), "LAMA shortcut");
        assert_eq!(super::safe_file_name("***"), "LAMA shortcut");
    }

    use super::brand::*;
    use std::path::PathBuf;

    #[test]
    fn resize_keeps_colour_and_coverage() {
        let img = Rgba { w: 4, h: 4, px: [200u8, 10, 10, 255].repeat(16) };
        let small = resize(&img, 2, 2);
        assert_eq!(&small.px[..4], &[200, 10, 10, 255]);
        let sq = square(&img, 8, 0.25);
        assert_eq!(sq.px[3], 0, "margin is transparent");
        assert_eq!(&sq.px[(4 * 8 + 4) * 4..][..4], &[200, 10, 10, 255]);
        let ico = ico(&img, 0.0);
        assert_eq!(&ico[..4], &[0, 0, 1, 0]);
    }

    /// `LAMA_LOGO_SRC=<llama png> [LAMA_WORDMARK_SRC=<logo png>] cargo test
    /// generate_brand_assets -- --ignored` writes the in-app logo images
    /// (not the bundled icons: see tools/make_icons.py).
    #[test]
    #[ignore = "writes src/assets/brand"]
    fn generate_brand_assets() {
        let src = PathBuf::from(std::env::var("LAMA_LOGO_SRC").expect("set LAMA_LOGO_SRC"));
        let llama = trim(&load(&src));
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let brand = root.join("../src/assets/brand");
        let fit_h = |img: &Rgba, h: usize| resize(img, (img.w as f64 * h as f64 / img.h as f64).round() as usize, h);
        // Collapsed-sidebar mark: sharp at 42 px on displays scaled up to 300 %.
        std::fs::write(brand.join("llama.png"), png(&fit_h(&llama, 128))).unwrap();
        // Full logo (llama + lettering), rendered from scratchpad HTML by headless Chrome.
        if let Ok(w) = std::env::var("LAMA_WORDMARK_SRC") {
            let word = trim(&load(&PathBuf::from(w)));
            // Note: the checked-in wordmark.png was edited afterwards: 14 px
            // more space between "LAMA" and "LAUNCHER", and a white outline
            // around the llama (tools/llama_outline.py). Redo both if this is
            // regenerated from the old source.
            std::fs::write(brand.join("wordmark.png"), png(&fit_h(&word, 270))).unwrap();
        }
        // The bundled app icons (src-tauri/icons) are made by tools/make_icons.py,
        // which tunes the small sizes for the taskbar and tray.
    }
}
