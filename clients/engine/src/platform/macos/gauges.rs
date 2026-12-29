//! What macOS tells about the graphics processor: the same entry of its registry that
//! `ioreg -c IOAccelerator` shows.
use crate::platform::Gauges;
use core_foundation::{
    base::{CFType, TCFType, kCFAllocatorDefault},
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::{CFString, CFStringRef},
};
use std::ffi::{c_char, c_void};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingServices(port: u32, matching: *mut c_void, found: *mut u32) -> i32;
    fn IOIteratorNext(iterator: u32) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: CFStringRef,
        allocator: *const c_void,
        options: u32,
    ) -> *const c_void;
    fn IOObjectRelease(object: u32) -> i32;
}

/// An object of IOKit that this program holds.
struct Object(u32);
impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: this value owns the object and releases it once.
        unsafe { IOObjectRelease(self.0) };
    }
}

pub struct Registry(Vec<Object>);
impl Gauges for Registry {
    fn open() -> Self {
        let mut found = 0;
        // SAFETY: the name is a C string, and the call takes over the dictionary it makes.
        let refused = unsafe {
            IOServiceGetMatchingServices(
                0,
                IOServiceMatching(c"IOAccelerator".as_ptr()),
                &mut found,
            )
        };
        if refused != 0 {
            return Self(Vec::new());
        }
        let found = Object(found);
        // SAFETY: the iterator lives through the loop, and each object it gives is ours.
        let next = || unsafe { IOIteratorNext(found.0) };
        Self(
            std::iter::from_fn(|| Some(next()).filter(|entry| *entry != 0))
                .map(Object)
                .collect(),
        )
    }

    fn gpu(&mut self) -> Option<f32> {
        self.0.iter().filter_map(busy).reduce(f32::max)
    }

    fn real_network(name: &str) -> bool {
        name.starts_with("en")
    }
}

fn busy(accelerator: &Object) -> Option<f32> {
    let key = CFString::from_static_string("PerformanceStatistics");
    // SAFETY: the entry and the key live through the call.
    let value = unsafe {
        IORegistryEntryCreateCFProperty(
            accelerator.0,
            key.as_concrete_TypeRef(),
            kCFAllocatorDefault.cast(),
            0,
        )
    };
    if value.is_null() {
        return None;
    }
    // SAFETY: the call before gave us one reference to a value of Core Foundation.
    let value = unsafe { CFType::wrap_under_create_rule(value.cast()) };
    if !value.instance_of::<CFDictionary>() {
        return None;
    }
    // SAFETY: it is a dictionary, and macOS puts strings and Core Foundation values into it.
    let facts: CFDictionary<CFString, CFType> =
        unsafe { CFDictionary::wrap_under_get_rule(value.as_CFTypeRef() as CFDictionaryRef) };
    let percent = facts
        .find(CFString::from_static_string("Device Utilization %"))?
        .downcast::<CFNumber>()?
        .to_f64()?;
    Some((percent / 100.0) as f32)
}
