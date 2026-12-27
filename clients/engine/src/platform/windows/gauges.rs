//! What Windows tells about the graphics processor and about windows: the counters behind the
//! Task Manager, and which window stands at a point of the screen.
use crate::platform::Gauges;
use std::{
    collections::HashMap,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2},
        System::Performance::{
            PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
            PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
            PdhGetFormattedCounterArrayW, PdhOpenQueryW,
        },
        UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetWindowRect, WindowFromPoint},
    },
    core::w,
};

/// Null when Windows has no such counters, as before Windows 10 or in a virtual machine.
pub struct Counters {
    query: PDH_HQUERY,
    engines: PDH_HCOUNTER,
}

impl Gauges for Counters {
    fn open() -> Self {
        let mut open = Self {
            query: null_mut(),
            engines: null_mut(),
        };
        // SAFETY: both calls write one handle each, and the names are constant strings.
        unsafe {
            if PdhOpenQueryW(null(), 0, &mut open.query) != 0 {
                open.query = null_mut();
                return open;
            }
            let name = w!(r"\GPU Engine(*)\Utilization Percentage");
            if PdhAddEnglishCounterW(open.query, name, 0, &mut open.engines) != 0 {
                open.engines = null_mut();
            } else {
                // The first load is known from the second look on.
                PdhCollectQueryData(open.query);
            }
        }
        open
    }

    fn gpu(&mut self) -> Option<f32> {
        // SAFETY: the query lives as long as this value.
        if self.engines.is_null() || unsafe { PdhCollectQueryData(self.query) } != 0 {
            return None;
        }
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: without a place for the items the call only tells how large they are.
        let asked = unsafe {
            PdhGetFormattedCounterArrayW(
                self.engines,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                null_mut(),
            )
        };
        if asked != PDH_MORE_DATA {
            return None;
        }
        // The names stand behind the items in the same memory, so it is counted in bytes.
        let item = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let mut items: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> =
            Vec::with_capacity((bytes as usize).div_ceil(item));
        // SAFETY: the memory is as large as asked for, and lives until the names are read.
        let given = unsafe {
            PdhGetFormattedCounterArrayW(
                self.engines,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                items.as_mut_ptr(),
            )
        };
        if given != 0 {
            return None;
        }
        // SAFETY: the call wrote this many items.
        unsafe { items.set_len(count as usize) };
        busiest(items.iter().filter_map(|item| {
            // SAFETY: the name ends with a zero, and a good state means that the number is one.
            unsafe {
                (item.FmtValue.CStatus <= 1)
                    .then(|| (text(item.szName), item.FmtValue.Anonymous.doubleValue))
            }
        }))
    }

    /// A virtual one, as of WSL or VMware, would tell the traffic of the real one once more.
    fn real_network(name: &str) -> bool {
        /// HardwareInterface and ConnectorPresent: Windows gives both only to a real adapter.
        const REAL: u8 = 0b101;
        let mut table = null_mut();
        // SAFETY: the call writes the place of a table that it makes itself.
        if unsafe { GetIfTable2(&mut table) } != 0 {
            return false;
        }
        // SAFETY: the table has this many rows, and is given back once after the last look.
        unsafe {
            let first = (&raw const (*table).Table).cast::<MIB_IF_ROW2>();
            let rows = std::slice::from_raw_parts(first, (*table).NumEntries as usize);
            let real = rows.iter().any(|row| {
                row.InterfaceAndOperStatusFlags._bitfield & REAL == REAL
                    && text(row.Alias.as_ptr()) == name
            });
            FreeMibTable(table.cast());
            real
        }
    }

    /// Looks at points all over the window. One that shows is enough.
    fn covered(window: u64) -> bool {
        const EACH_WAY: i32 = 6;
        let window = window as usize as HWND;
        let mut place = RECT::default();
        // SAFETY: a window that is gone is refused, and the call writes only the rectangle.
        if unsafe { GetWindowRect(window, &mut place) } == 0 {
            return false;
        }
        let at =
            |from: i32, to: i32, step: i32| from + (to - from) * (2 * step + 1) / (2 * EACH_WAY);
        !(0..EACH_WAY * EACH_WAY).any(|step| {
            let point = POINT {
                x: at(place.left, place.right, step % EACH_WAY),
                y: at(place.top, place.bottom, step / EACH_WAY),
            };
            // SAFETY: neither call reads or writes memory of this program.
            unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) == window }
        })
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        if !self.query.is_null() {
            // SAFETY: this value owns the query, and its counter goes with it.
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}

/// # Safety
/// The text ends with a zero.
unsafe fn text(start: *const u16) -> String {
    let length = (0..)
        .find(|at| unsafe { *start.add(*at) } == 0)
        .unwrap_or_default();
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(start, length) })
}

/// Every program has its own share of every engine (3D, copy, video, compute). A graphics
/// processor is as busy as its busiest engine, which is how the Task Manager counts, too.
fn busiest(shares: impl Iterator<Item = (String, f64)>) -> Option<f32> {
    let mut engines = HashMap::<String, f64>::new();
    for (name, percent) in shares {
        // pid_1234_luid_0x00000000_0x0000D1A5_phys_0_eng_0_engtype_3D
        if let Some((_, engine)) = name.split_once("_luid_") {
            *engines.entry(engine.to_owned()).or_default() += percent;
        }
    }
    let most = engines.into_values().reduce(f64::max)?;
    Some((most / 100.0).min(1.0) as f32)
}

#[cfg(test)]
mod tests {
    use super::busiest;

    #[test]
    fn an_engine_is_shared_by_programs_and_the_busiest_one_counts() {
        let shares = [
            ("pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 20.0),
            ("pid_2_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 15.0),
            ("pid_2_luid_0x0_0x1_phys_0_eng_5_engtype_Copy", 30.0),
            ("something else", 99.0),
        ];
        let busy = busiest(
            shares
                .map(|(name, share)| (name.to_owned(), share))
                .into_iter(),
        );
        assert_eq!(busy, Some(0.35));
        assert_eq!(busiest(std::iter::empty()), None);
    }
}
