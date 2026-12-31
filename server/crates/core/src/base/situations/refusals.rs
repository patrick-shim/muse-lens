//! Why something that the owner asked for was not done.
use super::{Tone, Words};

said! {
    /// Why something the owner asked for was not done. The names are the codes of the
    /// answers, and `Unknown` is for every other code.
    Refusal {
        Unknown "unknown" Bad
            "This could not be done"
            "It is not certain whether it was saved."
            youcan "Refresh and try again.";
        Network "network" Warn
            "The server cannot be reached"
            "It is not known yet whether your change was saved."
            youcan "Check the connection and try again.";
        RequestTimeout "request_timeout" Warn
            "The server is slow to answer"
            "It is not known yet whether it was saved."
            youcan "Refresh to check.";
        ServiceUnavailable "service_unavailable" Warn
            "The server is still getting ready"
            "It works again in a moment."
            youcan "Try again in a little while.";
        DatabaseAway "database_unavailable" Bad
            "The server cannot reach the database"
            "It is not known yet whether it was saved. The server keeps trying to connect."
            youcan "Check that the computer with the database is on and has free disk space.";
        InvalidCsrf "invalid_csrf" Warn
            "You are signed out" "It was not saved." youcan "Please sign in again.";
        Unauthorized "unauthorized" Warn
            "You are signed out" "It was not saved." youcan "Please sign in again.";
        WrongPassword "wrong_password" Warn
            "The current password is wrong" "Nothing was changed." youcan "Please enter it again.";
        PasswordTooSimple "password_too_simple" Warn
            "This cannot be the new password"
            "Nothing was changed."
            youcan "Use at least 14 characters, without spaces at the beginning or end.";
        TooManyAttempts "too_many_attempts" Warn
            "The password was wrong too many times" "Nothing was changed." youcan "Try again in about 15 minutes.";
        InvalidRequest "invalid_request" Warn
            "What you entered cannot be accepted"
            "It was not saved."
            youcan "Check what you entered.";
        RequestBodyTooLarge "request_body_too_large" Warn
            "What you sent is too large" "It was not saved." youcan "Make it shorter.";
        Conflict "conflict" Warn
            "This cannot be changed now"
            "It was not saved."
            youcan "Refresh and try again.";
        StateChanged "state_changed" Warn
            "It was changed somewhere else in the meantime"
            "Nothing was overwritten."
            youcan "Refresh and try again.";
        NotFound "not_found" Warn
            "This item no longer exists"
            "Nothing was changed."
            youcan "Refresh and try again.";
        UnfinishedJobs "unfinished_jobs" Warn
            "Some work is not finished yet"
            "Nothing was changed."
            youcan "Try again when the work is finished or canceled.";
        ProfileChanged "profile_changed" Warn
            "It was changed somewhere else in the meantime"
            "Nothing was overwritten."
            youcan "Check the current value and try again.";
        ProfileExists "profile_exists" Warn
            "This name exists already"
            "It was not saved."
            youcan "If it is not in the list, put it back from the removed profiles.";
        ProfileBusy "profile_busy" Warn
            "This profile is being collected"
            "Nothing was changed."
            youcan "Try again when the collection has stopped or finished.";
        CaptionChanged "caption_changed" Warn
            "The caption was changed in the meantime"
            "Nothing was overwritten."
            youcan "Check the current caption and try again.";
        ConnectionRequestEnded "connection_request_ended" Warn
            "This connection request has ended"
            "The computer was not connected."
            youcan "Press Connect again in the app on that computer.";
        ComputerNameTaken "computer_name_taken" Warn
            "Another computer has this name already"
            "The name was not changed. Computers that were disconnected keep their names in the records."
            youcan "Enter another name.";
        ComputerAway "computer_away" Warn
            "The app on that computer does not answer now"
            "Nothing was asked of it. The app is closed, the computer is asleep, or the app is an earlier version."
            youcan "Start the app on that computer and try again after about a minute.";
        OrderNotNow "order_not_now" Warn
            "That computer has nothing to do for this now"
            "Nothing was asked of it. It stopped, started again or changed already in the meantime."
            youcan "Look at its current state and choose again.";
        SetsFull "sets_full" Warn
            "That computer has not enough room for the sets"
            "Nothing was changed. A computer can have up to 3 sets."
            youcan "Remove a set from that computer or choose another one.";
        SetChanged "set_changed" Warn
            "This set was changed somewhere else in the meantime"
            "Nothing was overwritten."
            youcan "Check the current set and change it again.";
        ComputerThere "computer_there" Warn
            "The app on that computer was open until just now"
            "The set stays as it is."
            youcan "Change it on that computer, or close the app there and try again after 10 minutes.";
        DevelopingWaits "developing_waits" Warn
            "Developer mode cannot begin now"
            "Nothing was changed. Instagram refused requests, and the wait after that always holds."
            youcan "Turn it on again when the wait is over.";
        PhotoUnreadable "photo_unreadable" Warn
            "This photo cannot be shown as a picture"
            "The photo file is safe."
            youcan "Download the original to look at it.";
        PhotoChanged "photo_changed" Warn
            "The photo on the NAS differs from the record"
            "A changed file is not shown."
            youcan "The next check brings the records in line with the NAS.";
        PhotosAway "photos_unavailable" Warn
            "Photos cannot be read from the NAS now"
            "Photos and records are safe."
            youcan "Check that the NAS is on and connected to the server, then try again.";
        CopiesChanged "copies_changed" Warn
            "The file of this photo was changed in the meantime"
            "Nothing was moved."
            youcan "Look at the list again and choose.";
        AnotherQuestion "another_question" Warn
            "The list of missing photos changed in the meantime"
            "Nothing was changed yet."
            youcan "Look at the new list and answer again.";
        LastPlace "last_place" Warn
            "The other file that stays on the NAS could not be confirmed"
            "Nothing was moved."
            youcan "If this is the last one, open the photo and move it to the trash there.";
        FileMissing "file_missing" Warn
            "The file is not in its recorded place"
            "It was not moved."
            youcan "The next check brings the records in line with the NAS.";
        OtherBytes "other_bytes" Warn
            "The content of the file differs from the record"
            "A changed file is not moved and stays where it is."
            youcan "The next check brings the records in line with the NAS.";
        FileUnreadable "unreadable" Warn
            "The file could not be read from the NAS"
            "The file is safe."
            youcan "Check the permissions of the file and try again.";
        FileInUse "file_in_use" Warn
            "Another program is using the file"
            "The file is safe."
            youcan "Try again in a moment.";
        NameTaken "name_taken" Warn
            "There is another file with the same name"
            "The file is safe."
            youcan "The next try uses another name.";
        LastCopy "last_copy" Warn
            "The file to keep was not found on the NAS"
            "This may be the last one, so it was not moved."
            youcan "Check that the file to keep is on the NAS.";
        MoveNotAllowed "not_allowed" Warn
            "The NAS does not allow moving this file"
            "The file is safe."
            youcan "Check the owner and the permissions of the file.";
        PlaceChanged "place_changed" Warn
            "The file was moved to another place in the meantime"
            "It was not moved."
            youcan "Look at the list again and choose.";
        PhotoNotDropped "photo_not_dropped" Warn
            "This photo cannot be collected now"
            "It was collected already, or its date is outside the chosen dates."
            youcan "Check the dates to collect.";
        ProfileArchived "profile_archived" Warn
            "This profile was removed from collecting"
            "It was not saved."
            youcan "Put it back from the removed profiles first.";
        FolderTaken "folder_taken" Warn
            "Another profile uses this folder"
            "It was not saved."
            youcan "Use another folder name.";
        FolderNameLong "folder_name_long" Warn
            "The folder name is too long"
            "It was not saved. An encrypted NAS folder takes names of up to 143 English letters, or 47 Korean ones."
            youcan "Use a shorter folder name.";
        FolderRetained "folder_retained" Warn
            "This profile was deleted before"
            "It was not saved."
            youcan "Enter exactly the NAS folder name it had then.";
        AppNotConnected "app_not_connected" Warn
            "The app is not connected to a server yet"
            "It was not saved."
            youcan "Connect to the server in the settings.";
        EngineSilent "engine_silent" Warn
            "A problem in the app kept it from asking the server"
            "It does not mean that the server stopped. Your change may not have been saved."
            youcan "Try again. If this continues, restart the app.";
        AppRefused "app_refused" Bad
            "The server does not accept this app"
            "It was not saved."
            youcan "Connect to the server again in the settings.";
        ServerTooOld "server_too_old" Warn
            "The server is an earlier version"
            "With this version of the server, profiles cannot be managed in the app."
            youcan "Please update the server.";
        TooManyStreams "too_many_streams" Warn
            "Too many screens are open"
            "It connects again in a moment."
            youcan "Close the tabs that you do not need.";
    }
}
