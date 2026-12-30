//! Applications as files: a zip archive with `app.json`, `main.js` and an icon.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};

use super::manifest::{FILE, MAIN, Manifest, file_of};
use crate::render::Panel;
use crate::util::{Fail, Res, input, service};

/// What an archive may contain when it is unpacked.
const LARGEST: usize = 48 * 1024 * 1024;
const MOST: usize = 800;
/// The icons, the best one for a web page first. The panels need the second.
pub const ICONS: [&str; 2] = ["icon.svg", "icon.png"];

/// Whether a text names a file inside a folder and nowhere else.
pub fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.contains(['\\', ':', '\0'])
        && name.split('/').all(|part| !part.is_empty() && !part.starts_with('.') && part.trim() == part)
}

fn number(data: &[u8], at: usize, size: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(size)?)?;
    Some(bytes.iter().rev().fold(0usize, |all, &b| all << 8 | b as usize))
}

/// The files in a zip archive. Folders and what systems add are left out.
fn unzip(data: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    const END: usize = 22;
    let from = data.len().checked_sub(END)?;
    let end = (from.saturating_sub(65_535)..=from).rev().find(|&i| data[i..].starts_with(b"PK\x05\x06"))?;
    let (count, mut at) = (number(data, end + 10, 2)?, number(data, end + 16, 4)?);
    let (mut files, mut room) = (Vec::new(), LARGEST);
    if count > MOST {
        return None;
    }
    for _ in 0..count {
        if !data.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let field = |offset: usize, size: usize| number(data, at + offset, size);
        let (method, sum, packed, full) = (field(10, 2)?, field(16, 4)?, field(20, 4)?, field(24, 4)?);
        let (name, extra, comment) = (field(28, 2)?, field(30, 2)?, field(32, 2)?);
        let start = field(42, 4)?;
        let title = String::from_utf8(data.get(at + 46..at + 46 + name)?.to_vec()).ok()?;
        at += 46 + name + extra + comment;
        let hidden = title.split('/').any(|part| match part {
            "." | ".." => false,
            "__MACOSX" | "Thumbs.db" => true,
            part => part.starts_with('.'),
        });
        if title.ends_with('/') || hidden {
            continue;
        }
        room = room.checked_sub(full)?;
        if !is_name(&title) || !data.get(start..)?.starts_with(b"PK\x03\x04") {
            return None;
        }
        let begin = start + 30 + number(data, start + 26, 2)? + number(data, start + 28, 2)?;
        let body = data.get(begin..begin.checked_add(packed)?)?;
        let mut file = Vec::new();
        match method {
            0 => file.extend_from_slice(body),
            // One byte more shows that the size was a lie.
            8 => drop(DeflateDecoder::new(body).take(full as u64 + 1).read_to_end(&mut file).ok()?),
            _ => return None,
        }
        let mut check = Crc::new();
        check.update(&file);
        if file.len() != full || check.sum() as usize != sum {
            return None;
        }
        files.push((title, file));
    }
    Some(files)
}

/// Write such an archive.
pub fn zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let mut packer = DeflateEncoder::new(Vec::new(), Compression::best());
        let packed = packer.write_all(data).and_then(|()| packer.finish()).expect("writes to memory");
        let mut check = Crc::new();
        check.update(data);
        let start = out.len() as u32;
        // Version, names in UTF-8, packed, and the first day that can be
        // written, so that the same files always give the same archive.
        let mut head = Vec::new();
        for part in [20u16, 0x0800, 8, 0, 0x21] {
            head.extend(part.to_le_bytes());
        }
        for part in [check.sum(), packed.len() as u32, data.len() as u32] {
            head.extend(part.to_le_bytes());
        }
        head.extend((name.len() as u16).to_le_bytes());
        head.extend(0u16.to_le_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(&head);
        out.extend(name.as_bytes());
        out.extend(&packed);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&head);
        list.extend([0; 10]);
        list.extend(start.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let (at, size, count) = (out.len() as u32, list.len() as u32, files.len() as u16);
    out.extend(list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0; 2]);
    out
}

/// An application that is not installed yet.
pub struct Package {
    pub manifest: Manifest,
    files: Vec<(String, Vec<u8>)>,
}

impl Package {
    pub fn read(data: &[u8]) -> Res<Self> {
        let Some(mut files) = unzip(data) else {
            return input("这不是可以安装的应用。应用是一个 .zip 文件，内含 app.json 与 main.js。");
        };
        // Whoever packs a folder has all of it in one.
        let folder = files.first().and_then(|(name, _)| name.split_once('/')).map(|(folder, _)| format!("{folder}/"));
        if let Some(folder) = folder.filter(|folder| files.iter().all(|(name, _)| name.starts_with(folder))) {
            files.iter_mut().for_each(|(name, _)| *name = name[folder.len()..].to_string());
        }
        Self::check(files)
    }

    /// The same from a folder, for whoever is writing one.
    pub fn from_folder(folder: &Path) -> Res<Self> {
        let mut files = Vec::new();
        collect(folder, "", &mut files).map_err(|e| Fail::Io(format!("无法读取 {}：{e}", folder.display())))?;
        files.sort();
        let package = Self::check(files)?;
        package.manifest.check_names()?;
        for panel in Panel::ALL.into_iter().filter(|panel| !package.manifest.fits(*panel)) {
            let file = file_of(panel);
            if package.files.iter().any(|(name, _)| *name == file) {
                return input(format!("有 {file}，但 {FILE} 的 screens 中没有 {}。", panel.id()));
            }
        }
        Ok(package)
    }

    fn check(files: Vec<(String, Vec<u8>)>) -> Res<Self> {
        let file = |wanted: &str| files.iter().find(|(name, _)| name == wanted).map(|(_, data)| data);
        let Some(manifest) = file(FILE) else { return input(format!("缺少 {FILE}。")) };
        let manifest = Manifest::read(manifest)?;
        if file(MAIN).is_none() {
            return input(format!("缺少 {MAIN}。"));
        }
        // There is no general version that is stretched to fit another screen.
        for panel in Panel::ALL.into_iter().filter(|panel| manifest.fits(*panel)) {
            let own = file_of(panel);
            if file(&own).is_none() {
                return input(format!(
                    "{FILE} 写明适配 {}，但缺少 {own}。每种屏幕的画面与操作要单独编写。",
                    panel.name()
                ));
            }
        }
        if file(ICONS[1]).is_none_or(|icon| super::surface::picture_size(icon).is_none()) {
            return input("缺少 icon.png，或它不是图片。请提供正方形的黑白图标，边长 192 像素或更大。");
        }
        if let Some(page) = &manifest.page
            && file(page).is_none()
        {
            return input(format!("缺少 {page}。"));
        }
        Ok(Self { manifest, files })
    }

    /// The archive of a folder.
    pub fn pack(&self) -> Vec<u8> {
        zip(&self.files)
    }

    /// Put it below `apps`, instead of another version. An installation that
    /// is interrupted leaves the present one as it is.
    pub fn install(&self, apps: &Path) -> Res<PathBuf> {
        let place = apps.join(&self.manifest.id);
        let (new, old) =
            (apps.join(format!(".new-{}", self.manifest.id)), apps.join(format!(".old-{}", self.manifest.id)));
        let write = || -> std::io::Result<()> {
            for folder in [&new, &old] {
                if folder.exists() {
                    fs::remove_dir_all(folder)?;
                }
            }
            for (name, data) in &self.files {
                let file = new.join(name);
                fs::create_dir_all(file.parent().expect("is below the folder"))?;
                fs::write(file, data)?;
            }
            if place.exists() {
                fs::rename(&place, &old)?;
            }
            fs::rename(&new, &place)?;
            if old.exists() {
                fs::remove_dir_all(&old)?;
            }
            Ok(())
        };
        if let Err(e) = write() {
            if !place.exists() && old.exists() {
                let _ = fs::rename(&old, &place);
            }
            return service(format!("应用保存失败：{e}"));
        }
        Ok(place)
    }
}

fn collect(folder: &Path, before: &str, files: &mut Vec<(String, Vec<u8>)>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        // What belongs to the work on it, not to the application.
        if name.starts_with('.') || name == "node_modules" || files.len() > MOST {
            continue;
        }
        let (path, name) = (entry.path(), format!("{before}{name}"));
        if entry.file_type()?.is_dir() {
            collect(&path, &format!("{name}/"), files)?;
        } else if is_name(&name) {
            files.push((name, fs::read(path)?));
        }
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn icon() -> Vec<u8> {
        let mut png = Vec::new();
        let picture =
            image::GrayImage::from_fn(192, 192, |x, y| image::Luma([if (x / 48 + y / 48) % 2 == 0 { 0 } else { 255 }]));
        picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        png
    }

    /// What a screen shows and does if the object in `main.js` can do it all.
    pub const VIEW: &str = "export default {
        draw(g) { this.main.draw(g); }, card(g) { this.main.card(g); }, key(name) { return this.main.key?.(name); },
        touch(x, y) { this.main.touch?.(x, y); }, swipe(to) { this.main.swipe?.(to); } };";

    /// An application whose `main` does everything.
    pub fn sample(id: &str, change: serde_json::Value, main: &str) -> Vec<u8> {
        sample_with(id, change, main, VIEW)
    }

    pub fn sample_with(id: &str, change: serde_json::Value, main: &str, view: &str) -> Vec<u8> {
        let mut manifest = serde_json::json!({"id": id, "name": "样例", "version": "1.0", "screens": {"papers3": {}}});
        manifest.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        let mut files = vec![
            (FILE.into(), manifest.to_string().into_bytes()),
            (MAIN.into(), main.as_bytes().to_vec()),
            (ICONS[1].into(), icon()),
        ];
        let screens = manifest["screens"].as_object().unwrap().keys();
        files.extend(screens.map(|name| (format!("{name}.js"), view.as_bytes().to_vec())));
        zip(&files)
    }

    #[test]
    fn an_archive_is_what_was_packed() {
        let files = [("a/b.txt".to_string(), b"hello hello hello".to_vec()), ("长.bin".into(), vec![0; 5000])];
        let packed = zip(&files);
        assert!(packed.len() < 400);
        assert_eq!(unzip(&packed).unwrap(), files);
        // Nothing is taken from a damaged one, or one that wants to write
        // elsewhere.
        for i in [40, packed.len() - 5] {
            let mut bad = packed.clone();
            bad[i] ^= 0xff;
            assert_ne!(unzip(&bad).as_deref(), Some(&files[..]));
        }
        assert_eq!(unzip(&packed[..packed.len() - 30]), None);
        assert_eq!(unzip(b"no archive"), None);
        for name in ["../a", "/a", "a//b", "a/../b", "c:\\a", "a\\b", "a /b"] {
            assert_eq!(unzip(&zip(&[(name.into(), vec![1])])), None, "{name}");
        }
        // What systems add does not count.
        let more = zip(&[("__MACOSX/a".into(), vec![1]), (".DS_Store".into(), vec![1]), ("a".into(), vec![2])]);
        assert_eq!(unzip(&more).unwrap(), [("a".to_string(), vec![2])]);
    }

    #[test]
    fn a_folder_can_be_packed_as_a_whole() {
        let inside = unzip(&sample("x", serde_json::json!({}), "1")).unwrap();
        let folder: Vec<_> = inside.iter().map(|(name, data)| (format!("my app/{name}"), data.clone())).collect();
        assert_eq!(Package::read(&zip(&folder)).unwrap().manifest.id, "x");
        let without = |name: &str| zip(&inside.iter().filter(|(n, _)| n != name).cloned().collect::<Vec<_>>());
        for name in [FILE, MAIN, ICONS[1]] {
            assert!(Package::read(&without(name)).err().unwrap().to_string().contains(name), "{name}");
        }
    }

    #[test]
    fn a_new_version_takes_the_place_of_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        for main in ["1", "2"] {
            let place = Package::read(&sample("x", serde_json::json!({}), main)).unwrap().install(dir.path()).unwrap();
            assert_eq!(fs::read_to_string(place.join(MAIN)).unwrap(), main);
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "nothing is left behind");
        let again = Package::from_folder(&dir.path().join("x")).unwrap();
        assert_eq!(Package::read(&again.pack()).unwrap().manifest, again.manifest);
    }
}
