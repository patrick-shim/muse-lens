//! How busy this computer is: processor, graphics processor, memory, the disk that holds the
//! data of the app, and the network. Only what was measured is told. What a system does not
//! tell is left out.
use crate::platform::{Current, Gauges, Platform};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    time::Instant,
};
use sysinfo::{DiskKind, DiskRefreshKind, Disks, MINIMUM_CPU_UPDATE_INTERVAL, Networks, System};

/// Free space changes slowly, and macOS takes its time to tell it.
const SPACE_EVERY: u32 = 30;

#[derive(Serialize, Debug, PartialEq)]
pub struct Reading {
    /// From 0 to 1, over all cores.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f32>,
    /// From 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<Memory>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk: Option<Space>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<Traffic>,
}
/// Bytes.
#[derive(Serialize, Debug, PartialEq)]
pub struct Memory {
    pub used: u64,
    pub total: u64,
}
/// Bytes, and bytes each second.
#[derive(Serialize, Debug, PartialEq)]
pub struct Space {
    /// Left out when the system does not know what kind of disk it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssd: Option<bool>,
    pub free: u64,
    pub total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub written: Option<u64>,
}
/// Bytes each second.
#[derive(Serialize, Debug, PartialEq)]
pub struct Traffic {
    pub received: u64,
    pub sent: u64,
}

pub struct Machine {
    /// Its disk is the one that is told about.
    folder: PathBuf,
    system: System,
    disks: Disks,
    networks: Networks,
    gauges: <Current as Platform>::Gauges,
    last: Instant,
    looks: u32,
}

impl Machine {
    /// Between two looks passes at least this long, or the processor is not known.
    pub const SHORTEST: std::time::Duration = MINIMUM_CPU_UPDATE_INTERVAL;

    pub fn new(folder: &Path) -> Self {
        let mut system = System::new();
        system.refresh_cpu_usage();
        Self {
            folder: folder.to_owned(),
            system,
            disks: Disks::new_with_refreshed_list(),
            networks: Networks::new_with_refreshed_list(),
            gauges: Gauges::open(),
            last: Instant::now(),
            looks: 0,
        }
    }

    /// What happened since the last look.
    pub fn look(&mut self) -> Reading {
        let seconds = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        self.looks += 1;
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.networks.refresh(true);
        let every = DiskRefreshKind::nothing().with_io_usage();
        let space = self.looks.is_multiple_of(SPACE_EVERY);
        self.disks
            .refresh_specifics(false, if space { every.with_storage() } else { every });
        let each_second = |bytes: u64| (bytes as f64 / seconds.max(0.001)) as u64;
        Reading {
            cpu: (!self.system.cpus().is_empty())
                .then(|| (self.system.global_cpu_usage() / 100.0).clamp(0.0, 1.0)),
            gpu: self.gauges.gpu().map(|busy| busy.clamp(0.0, 1.0)),
            memory: Some(Memory {
                used: self.system.used_memory(),
                total: self.system.total_memory(),
            })
            .filter(|memory| memory.total > 0),
            disk: self
                .disks
                .list()
                .iter()
                .filter(|disk| self.folder.starts_with(disk.mount_point()))
                .max_by_key(|disk| disk.mount_point().components().count())
                .map(|disk| {
                    let usage = disk.usage();
                    // A disk that never read anything is one whose counters are not told.
                    let known = usage.total_read_bytes > 0;
                    Space {
                        ssd: match disk.kind() {
                            DiskKind::SSD => Some(true),
                            DiskKind::HDD => Some(false),
                            DiskKind::Unknown(_) => None,
                        },
                        free: disk.available_space(),
                        total: disk.total_space(),
                        read: known.then(|| each_second(usage.read_bytes)),
                        written: known.then(|| each_second(usage.written_bytes)),
                    }
                }),
            network: self
                .networks
                .iter()
                .filter(|(name, _)| <Current as Platform>::Gauges::real_network(name))
                .map(|(_, data)| (data.received(), data.transmitted()))
                .reduce(|all, one| (all.0 + one.0, all.1 + one.1))
                .map(|(received, sent)| Traffic {
                    received: each_second(received),
                    sent: each_second(sent),
                }),
        }
    }

    /// Whether other windows hide this one completely.
    pub fn covered(window: u64) -> bool {
        <Current as Platform>::Gauges::covered(window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_tells_only_numbers_that_can_be() {
        let mut machine = Machine::new(&std::env::temp_dir());
        std::thread::sleep(Machine::SHORTEST);
        let reading = machine.look();
        assert!((0.0..=1.0).contains(&reading.cpu.expect("every system tells it")));
        assert!(reading.gpu.is_none_or(|busy| (0.0..=1.0).contains(&busy)));
        let memory = reading.memory.expect("every system tells it");
        assert!(memory.used > 0 && memory.used <= memory.total);
        assert!(
            reading
                .disk
                .is_none_or(|disk| disk.free <= disk.total && disk.total > 0)
        );
    }

    #[test]
    fn what_is_not_known_is_left_out() {
        let nothing = Reading {
            cpu: None,
            gpu: None,
            memory: None,
            disk: None,
            network: None,
        };
        assert_eq!(serde_json::to_string(&nothing).unwrap(), "{}");
    }
}
