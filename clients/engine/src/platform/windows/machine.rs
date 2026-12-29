//! Which machine this is: the number that the board has from its maker, as Windows read it at its
//! start. It stays when Windows is installed anew.
use muselens_core::computers::connecting::machine_hash;
use uuid::Uuid;
use windows_sys::Win32::System::{
    Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW},
    SystemInformation::GetSystemFirmwareTable,
};

/// "RSMB", the tables of the board.
const TABLES: u32 = 0x5253_4D42;
/// Before the tables: how they are called for, their version and their length.
const HEADER: usize = 8;
/// The one about the whole machine, and where its number lies.
const SYSTEM: u8 = 1;
const NUMBER: std::ops::Range<usize> = 8..24;

pub fn number() -> Option<String> {
    let real = |number: &String| machine_hash(number).is_some();
    let board = || find(tables()?.get(HEADER..)?);
    // Another one after each installation of Windows, but better than nothing.
    board().filter(real).or_else(|| installed().filter(real))
}

fn tables() -> Option<Vec<u8>> {
    // SAFETY: without room the call only tells how much it needs.
    let length = unsafe { GetSystemFirmwareTable(TABLES, 0, std::ptr::null_mut(), 0) };
    let mut tables = vec![0; length as usize];
    // SAFETY: the call writes at most the length that is told, and the memory lives here.
    let written = unsafe { GetSystemFirmwareTable(TABLES, 0, tables.as_mut_ptr(), length) };
    (written > 0 && written <= length).then(|| {
        tables.truncate(written as usize);
        tables
    })
}

/// Each table has its kind, its length and then texts that end with two zeros.
pub(super) fn find(mut tables: &[u8]) -> Option<String> {
    while let [kind, length, ..] = *tables {
        let table = tables.get(..usize::from(length)).filter(|_| length >= 4)?;
        if kind == SYSTEM {
            // The first three parts have their lowest byte first since version 2.6, and Windows
            // shows them so.
            let number: [u8; 16] = table.get(NUMBER)?.try_into().ok()?;
            return Some(Uuid::from_bytes_le(number).to_string());
        }
        let texts = &tables[table.len()..];
        let end = texts.windows(2).position(|two| two == [0, 0])?;
        tables = &texts[end + 2..];
    }
    None
}

fn installed() -> Option<String> {
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (
        wide(r"SOFTWARE\Microsoft\Cryptography"),
        wide("MachineGuid"),
    );
    let mut text = [0_u16; 64];
    let mut bytes = size_of_val(&text) as u32;
    // SAFETY: both names end with a zero, and the call writes at most the bytes that are told.
    let refused = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    let end = text.iter().position(|unit| *unit == 0)?;
    (refused == 0).then(|| String::from_utf16_lossy(&text[..end]))
}
