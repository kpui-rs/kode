// @author kongweiguang

//! Pure-Rust build script that embeds `assets/kode.ico` as Win32 icon resource ID `1`.

use std::env;
use std::fs;
use std::path::PathBuf;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const LANG_EN_US: u16 = 0x0409;
const APP_ICON_GROUP_ID: u16 = 1;

struct IcoEntry {
    width: u8,
    height: u8,
    color_count: u8,
    planes: u16,
    bit_count: u16,
    bytes: Vec<u8>,
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, String> {
    let slice = data
        .get(offset..offset + 2)
        .ok_or_else(|| "truncated ICO u16".to_owned())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, String> {
    let slice = data
        .get(offset..offset + 4)
        .ok_or_else(|| "truncated ICO u32".to_owned())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn parse_ico(data: &[u8]) -> Result<Vec<IcoEntry>, String> {
    if read_u16(data, 0)? != 0 || read_u16(data, 2)? != 1 {
        return Err("assets/kode.ico is not a valid ICO header".to_owned());
    }
    let count = usize::from(read_u16(data, 4)?);
    if count == 0 {
        return Err("assets/kode.ico contains zero images".to_owned());
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let base = 6 + index * 16;
        let width = *data.get(base).ok_or_else(|| "truncated ICO entry".to_owned())?;
        let height = *data
            .get(base + 1)
            .ok_or_else(|| "truncated ICO entry".to_owned())?;
        let color_count = *data
            .get(base + 2)
            .ok_or_else(|| "truncated ICO entry".to_owned())?;
        let planes = read_u16(data, base + 4)?;
        let bit_count = read_u16(data, base + 6)?;
        let size = usize::try_from(read_u32(data, base + 8)?)
            .map_err(|_| "ICO entry size overflow".to_owned())?;
        let offset = usize::try_from(read_u32(data, base + 12)?)
            .map_err(|_| "ICO entry offset overflow".to_owned())?;
        let end = offset
            .checked_add(size)
            .ok_or_else(|| "ICO entry range overflow".to_owned())?;
        let bytes = data
            .get(offset..end)
            .ok_or_else(|| "ICO entry out of bounds".to_owned())?
            .to_vec();
        entries.push(IcoEntry {
            width,
            height,
            color_count,
            planes,
            bit_count,
            bytes,
        });
    }
    Ok(entries)
}

fn push_id_resource(out: &mut Vec<u8>, res_type: u16, res_id: u16, payload: &[u8]) {
    let data_size = payload.len() as u32;
    let header_size: u32 = 32;
    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&header_size.to_le_bytes());
    // Integer resource type: 0xFFFF followed by 16-bit ID.
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    // Integer resource name: 0xFFFF followed by 16-bit ID.
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&0x0030u16.to_le_bytes()); // MemoryFlags: MOVEABLE | PURE
    out.extend_from_slice(&LANG_EN_US.to_le_bytes()); // LanguageId
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(payload);
    // Win32 `.res` records must be padded to a 4-byte boundary.
    let pad = (4 - (payload.len() % 4)) % 4;
    out.resize(out.len() + pad, 0);
}

fn build_res_bytes(entries: &[IcoEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    // Required 32-byte null header identifying a 32-bit Win32 `.res` stream.
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
    out.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
    out.extend_from_slice(&[0u8; 16]);

    for (idx, entry) in entries.iter().enumerate() {
        let icon_id = (idx as u16).saturating_add(1);
        push_id_resource(&mut out, RT_ICON, icon_id, &entry.bytes);
    }

    let mut group = Vec::with_capacity(6 + entries.len() * 14);
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (idx, entry) in entries.iter().enumerate() {
        let icon_id = (idx as u16).saturating_add(1);
        group.push(entry.width);
        group.push(entry.height);
        group.push(entry.color_count);
        group.push(0);
        group.extend_from_slice(&entry.planes.to_le_bytes());
        group.extend_from_slice(&entry.bit_count.to_le_bytes());
        group.extend_from_slice(&(entry.bytes.len() as u32).to_le_bytes());
        group.extend_from_slice(&icon_id.to_le_bytes());
    }
    push_id_resource(&mut out, RT_GROUP_ICON, APP_ICON_GROUP_ID, &group);
    out
}

fn main() {
    println!("cargo:rerun-if-changed=assets/kode.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let ico_path = PathBuf::from("assets/kode.ico");
    let data = match fs::read(&ico_path) {
        Ok(bytes) => bytes,
        Err(err) => {
            println!("cargo:warning=failed to read assets/kode.ico: {err}");
            return;
        }
    };
    let entries = match parse_ico(&data) {
        Ok(list) => list,
        Err(err) => {
            println!("cargo:warning=invalid assets/kode.ico: {err}");
            return;
        }
    };
    let res_bytes = build_res_bytes(&entries);
    let Ok(out_dir) = env::var("OUT_DIR") else {
        println!("cargo:warning=OUT_DIR missing while generating kode_icon.res");
        return;
    };
    let res_path = PathBuf::from(out_dir).join("kode_icon.res");
    if let Err(err) = fs::write(&res_path, res_bytes) {
        println!("cargo:warning=failed to write kode_icon.res: {err}");
        return;
    }
    println!("cargo:rustc-link-arg-bin=kode={}", res_path.display());
}
