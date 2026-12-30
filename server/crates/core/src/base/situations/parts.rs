//! The parts of the server, what can be wrong with them, and what of it the owner is told.
use super::{Line, Situation, Tone};
use crate::base::reasons::{HealthPart, ProblemKind};
use muselens_language::phrase;

news! {
    /// How a part of the server does, as long as it has no problem of its own.
    Shape {
        ServerFine "server_fine" Ok "Running well";
        ServerRoom "server_room" Ok "Running well. {count} GB of disk space left";
        DatabaseFine "database_fine" Ok "Connected";
        ArchiveFine "archive_fine" Ok "Photos can be saved";
        ArchiveRests "archive_rests" Ok "Saving rests during maintenance";
        ArchiveNew "archive_new" Warn "The NAS has not been checked yet. That happens soon";
        ArchiveNone "archive_none" Warn "No place to save photos has been set yet";
        ArchiveSilent "archive_silent" Bad "The program that saves photos does not answer. Please restart the server";
        BackupDone "backup_done" Ok "The database is backed up";
        BackupOpen "backup_open" Ok "The database is backed up, but the backup is not encrypted yet. To encrypt it, run muselens-ops recovery-key --show on the server computer";
        BackupFirst "backup_first" Ok "Waiting for the first backup";
        BackupUnknown "backup_unknown" Warn "No record of a backup was found";
        CaptionsDone "captions_done" Ok "No photos are waiting";
        CaptionsWork "captions_work" Ok "Captions are being written. Photos waiting: {count}";
        CaptionsIdle "captions_idle" Warn "Photos waiting: {count}, but no new captions are written. Check that a caption computer is on, and look on the Captions screen of the app for photos without a caption";
    }
}

pub fn part_name(part: HealthPart) -> &'static str {
    phrase(match part {
        HealthPart::Server => "Server",
        HealthPart::Database => "Database",
        HealthPart::Archive => "NAS",
        HealthPart::Backup => "Backup",
        HealthPart::Captions => "Captions",
    })
}

/// Minutes that something may last before the owner is notified. What usually passes by itself
/// is only on the screen and in the log until then.
pub type Minutes = u32;
const AT_ONCE: Minutes = 0;
const LONG: Minutes = 30;

/// After how long the owner of this computer hears of a situation. Work that has stopped is
/// told at once; what is waited for only when it lasts. `None`: never.
pub fn told_after(situation: Situation) -> Option<Minutes> {
    match situation {
        Situation::ServerAway
        | Situation::ServerStarting
        | Situation::DatabaseAway
        | Situation::StorageAway => Some(LONG),
        other => (other.words().tone == Tone::Bad).then_some(AT_ONCE),
    }
}

/// A problem in the list of the server. `{who}` is the profile and `{count}` the number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProblemWords {
    /// Fits in a column.
    pub label: &'static str,
    pub title: &'static str,
    pub text: &'static str,
    pub tone: Tone,
    /// The part of the server that has it. `None`: it is one of a profile.
    pub part: Option<HealthPart>,
    /// After how long the owner is notified. `None`: never, as it goes away by itself or can wait.
    pub told_after: Option<Minutes>,
}

/// The title with the profile that it is about, or without one.
pub fn problem_title(title: &str, who: &str) -> String {
    title.replace("{who}", who).replace(" ()", "")
}

pub fn problem(kind: ProblemKind) -> ProblemWords {
    let found = in_english(kind);
    ProblemWords {
        label: phrase(found.label),
        title: phrase(found.title),
        text: phrase(found.text),
        ..found
    }
}

fn in_english(kind: ProblemKind) -> ProblemWords {
    let words = |label, title, text| ProblemWords {
        label,
        title,
        text,
        tone: Tone::Warn,
        part: None,
        told_after: None,
    };
    let of = |part, tone, told: Minutes, words: ProblemWords| ProblemWords {
        tone,
        part: Some(part),
        told_after: Some(told),
        ..words
    };
    match kind {
        ProblemKind::FailedJob => words(
            "Collection failed",
            "Collecting failed ({who})",
            "Failures in the last 7 days: {count}. This disappears after the next successful collection.",
        ),
        ProblemKind::FailedPhotos => words(
            "Photo not saved",
            "Photos could not be saved ({who})",
            "Photos in the last 7 days: {count}. They are collected again next time, and this disappears once they are saved. If it stays, the logs of the server say why.",
        ),
        ProblemKind::Archive => of(
            HealthPart::Archive,
            Tone::Bad,
            LONG,
            words(
                "NAS not confirmed",
                "The NAS storage cannot be confirmed",
                "Places with a problem: {count}.",
            ),
        ),
        ProblemKind::DatabaseCertificate => of(
            HealthPart::Database,
            Tone::Warn,
            AT_ONCE,
            words(
                "Database certificate: days left {count}",
                "The database certificate has to be replaced",
                "Days left: {count}. After that the database cannot be reached, and collecting, saving and backups may stop.",
            ),
        ),
        ProblemKind::DatabaseCertificateEnded => of(
            HealthPart::Database,
            Tone::Bad,
            AT_ONCE,
            words(
                "Database certificate expired",
                "The database certificate has expired",
                "The database cannot be reached, so collecting, saving and backups may stop. This disappears once the certificate is replaced.",
            ),
        ),
        ProblemKind::DatabaseFull => of(
            HealthPart::Database,
            Tone::Bad,
            AT_ONCE,
            words(
                "Database disk full",
                "The disk of the computer with the database is full",
                "Saving stopped so that no photo is lost. Delete files that you do not need on that computer, and it continues by itself. Do not delete files of the database. If that does not help, check that PostgreSQL is running.",
            ),
        ),
        ProblemKind::DatabaseReadOnly => of(
            HealthPart::Database,
            Tone::Bad,
            AT_ONCE,
            words(
                "Database read-only",
                "The database takes no new records",
                "Saving stopped so that no photo is lost. If the database is being restored, it continues by itself afterwards. If this lasts long, check whether the database was set to read-only.",
            ),
        ),
        ProblemKind::RecordsBroken => records_broken(),
        ProblemKind::DatabaseUnsafe => database_unsafe(),
        ProblemKind::BackupUnproven => backup_unproven(),
        ProblemKind::ArchiveOfAnother => archive_of_another(),
        ProblemKind::KeptNames => words(
            "Photos not renamed",
            "Some photos could not be renamed",
            "Photos: {count}. Another program is using them or permission is missing, so they keep their old names. They are linked to their posts, and the server tries to rename them again by itself.",
        ),
        ProblemKind::BackupOverdue => of(
            HealthPart::Backup,
            Tone::Warn,
            AT_ONCE,
            words(
                "Database backup late",
                "There has been no database backup for more than two days",
                "Photos and the database are fine, and collecting continues. Check the backup job of the server and the disk that holds the backups. This disappears after the next backup.",
            ),
        ),
        ProblemKind::BackupCopyOverdue => of(
            HealthPart::Backup,
            Tone::Warn,
            AT_ONCE,
            words(
                "Copy of the backup late",
                "The database backup cannot be copied to its second place",
                "The backups on the server are fine. Check that the NAS is on, connected to the server and has free space. The next backup copies everything that is missing, and then this disappears.",
            ),
        ),
        ProblemKind::ServerDiskFull => of(
            HealthPart::Server,
            Tone::Bad,
            AT_ONCE,
            words(
                "Server disk low",
                "The disk of the server is almost full",
                "{count} GB left. When it is full, no new photos are taken and backups stop. This disappears once you delete files on the server that you do not need.",
            ),
        ),
        ProblemKind::ArchiveFull => of(
            HealthPart::Archive,
            Tone::Warn,
            AT_ONCE,
            words(
                "NAS space low",
                "The NAS is almost full",
                "{count} GB left. When it is full, new photos wait on the server and are saved by themselves once there is space. The saved photos are safe.",
            ),
        ),
        ProblemKind::ArchiveSlow => of(
            HealthPart::Archive,
            Tone::Warn,
            LONG,
            words(
                "NAS slow",
                "The NAS is much slower than usual",
                "Saving one photo takes about {count} seconds. All photos are saved one after another. If the NAS is making a backup, checking its disks or copying large files, it gets faster afterwards. If this lasts long, look for disk problems in the administration of the NAS.",
            ),
        ),
        ProblemKind::WorkStuck => of(
            HealthPart::Archive,
            Tone::Bad,
            AT_ONCE,
            words(
                "Photo saving stuck",
                "Photos are waiting and not saved to the NAS",
                "Photos waiting for more than an hour: {count}. They are on the server and are not lost. First check that the NAS has free space. If it has and this continues, restart the server.",
            ),
        ),
        ProblemKind::SkippedPosts => words(
            "Many posts skipped",
            "Suddenly many more posts are skipped",
            "Posts in the last 24 hours: {count}. The Instagram page may have changed, or the connection is bad. Most of them are opened again in the next collection. For the others, open the profile on the Profiles screen and collect them again.",
        ),
        ProblemKind::SmallPhotos => words(
            "Small photos",
            "Photos are smaller than usual",
            "Photos in the last 24 hours that are smaller than usual: {count}. Instagram may be giving small files. They are saved safely, and the large files can be collected later.",
        ),
        ProblemKind::DamagedPhotos => of(
            HealthPart::Archive,
            Tone::Warn,
            AT_ONCE,
            words(
                "Damaged photo",
                "Photos are damaged on the NAS ({who})",
                "Photos that cannot be opened: {count}. If your backup has them, put those files back. If not, delete the damaged files, and the next collection gets them again. The server never deletes or overwrites them by itself.",
            ),
        ),
        ProblemKind::ArchiveCheckFailed => of(
            HealthPart::Archive,
            Tone::Warn,
            AT_ONCE,
            words(
                "NAS check failed",
                "The NAS check cannot be finished",
                "Failures in a row: {count}. Photos and records are fine, and collecting continues. Check that the NAS is on and connected to the server, then press Check now under 'NAS check' on the Tidy screen. This disappears after one finished check.",
            ),
        ),
        ProblemKind::ChosenLate => chosen_late(),
        ProblemKind::MissingFiles => of(
            HealthPart::Archive,
            Tone::Warn,
            AT_ONCE,
            words(
                "Photos missing",
                "Many photos are missing from the NAS",
                "Files that are not in their place: {count}. Say under 'NAS check' on the Tidy screen whether you deleted them. The records stay as they are until you answer.",
            ),
        ),
        ProblemKind::DamagedFiles => of(
            HealthPart::Archive,
            Tone::Warn,
            AT_ONCE,
            words(
                "Damaged photo",
                "There are damaged photos on the NAS",
                "Files whose content differs from what was saved: {count}. You find them under 'NAS check' on the Tidy screen. If your backup has them, put those files back.",
            ),
        ),
    }
}

const fn records_broken() -> ProblemWords {
    ProblemWords {
        label: "Records do not match",
        title: "Records in the database contradict each other",
        text: "Records: {count}. The photos are safe on the NAS, and the server does not repair or delete anything by itself. To see which records, run muselens server database verify on the server. This disappears once they match.",
        tone: Tone::Warn,
        part: Some(HealthPart::Database),
        told_after: Some(AT_ONCE),
    }
}
const fn database_unsafe() -> ProblemWords {
    ProblemWords {
        label: "Database not safe in a power cut",
        title: "The database reports data as saved before it is on the disk",
        text: "A power cut could lose the newest records or damage the database. This disappears once fsync, full_page_writes and synchronous_commit of PostgreSQL are all set back to on.",
        tone: Tone::Warn,
        part: Some(HealthPart::Database),
        told_after: Some(AT_ONCE),
    }
}
const fn backup_unproven() -> ProblemWords {
    ProblemWords {
        label: "Backup not proven",
        title: "A test to restore a backup failed",
        text: "The database in use and the photos are fine. Run muselens-ops backup --rehearse on the server computer to find out why. This disappears after one successful restore.",
        tone: Tone::Warn,
        part: Some(HealthPart::Backup),
        told_after: Some(AT_ONCE),
    }
}
const fn archive_of_another() -> ProblemWords {
    ProblemWords {
        label: "NAS used by another server",
        title: "Another server is saving to this NAS",
        text: "This server stopped saving so that the photos stay consistent. If this is the old server from before a restore, turn it off. If this is the right one, run muselens-ops archive-owner --take on the server computer.",
        tone: Tone::Bad,
        part: Some(HealthPart::Archive),
        told_after: Some(AT_ONCE),
    }
}
const fn chosen_late() -> ProblemWords {
    ProblemWords {
        label: "Chosen profiles late",
        title: "Chosen profiles have not been collected for days",
        text: "Profiles more than 3 days late: {count}. They are collected as soon as you start the app on their computer. If you cannot, take them on another computer or start a collection of all profiles.",
        part: Some(HealthPart::Server),
        tone: Tone::Warn,
        told_after: Some(AT_ONCE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_stays_or_needs_the_owner_is_told() {
        for each in Situation::ALL {
            let told = told_after(*each);
            // Whoever is called has to find something to do.
            assert!(
                told.is_none() || each.words().you_can.is_some(),
                "{}",
                each.name()
            );
        }
        for calm in [
            Situation::Rest,
            Situation::TooManyRequests,
            Situation::NetworkAway,
            Situation::EngineAgain,
            Situation::EngineSilent,
            Situation::PageAgain,
            Situation::Updating,
        ] {
            assert_eq!(told_after(calm), None, "{}", calm.name());
        }
        assert_eq!(told_after(Situation::SignIn), Some(AT_ONCE));
        assert_eq!(told_after(Situation::DatabaseAway), Some(LONG));
        assert_eq!(problem(ProblemKind::Archive).told_after, Some(LONG));
        assert_eq!(problem(ProblemKind::SkippedPosts).told_after, None);
    }
}
