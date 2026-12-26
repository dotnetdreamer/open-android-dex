//! `--register` and `--unregister`: a phone's folder made known to Explorer,
//! and forgotten again. Runs for half a second, in a process of its own (shell.rs).

use windows::core::{Result, HSTRING};
use windows::Storage::Provider::*;
use windows::Storage::StorageFolder;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

fn com() {
    // SAFETY: first thing on this thread. Nothing here outlives the process, so nothing closes it.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

pub fn add(id: &str, root: &str, name: &str, icon: &str) -> Result<()> {
    com();
    let i = StorageProviderSyncRootInfo::new()?;
    i.SetId(&HSTRING::from(id))?;
    i.SetPath(&StorageFolder::GetFolderFromPathAsync(&HSTRING::from(root))?.join()?)?;
    i.SetDisplayNameResource(&HSTRING::from(name))?;
    i.SetIconResource(&HSTRING::from(icon))?;
    // The first one to read a file waits until all of it is here. "Partial",
    // where each piece is there as soon as it has come, would begin to play a
    // film at once and show how a copy of it goes, but Windows 11 makes wrong
    // copies then. Its CopyFile, which Explorer and everything else copies
    // with, reads through the system's own threads (NtCopyFileChunk), and of a
    // file that is not all here some of those get "no more to read" or an
    // error: up to one copy in five was all zeros at its end, and Windows said
    // it had gone well. With this, none of 3,000 was.
    i.SetHydrationPolicy(StorageProviderHydrationPolicy::Full)?;
    // Windows may give back the space of a file nobody has opened for long.
    i.SetHydrationPolicyModifier(StorageProviderHydrationPolicyModifier::AutoDehydrationAllowed)?;
    // A folder is listed when it is opened, and whole.
    i.SetPopulationPolicy(StorageProviderPopulationPolicy::Full)?;
    // A file written to is out of step; what this program does itself is not.
    i.SetInSyncPolicy(StorageProviderInSyncPolicy::FileLastWriteTime | StorageProviderInSyncPolicy::PreserveInsyncForSyncEngine)?;
    i.SetHardlinkPolicy(StorageProviderHardlinkPolicy::None)?;
    i.SetVersion(&HSTRING::from(env!("CARGO_PKG_VERSION")))?;
    // "Always keep on this device" has no meaning for a phone that goes.
    i.SetAllowPinning(false)?;
    i.SetShowSiblingsAsGroup(false)?;
    StorageProviderSyncRootManager::Register(&i).or_else(|e| {
        // Before Windows 10 1809 that last one is not known. If it was something else, the first answer says more.
        i.SetHydrationPolicyModifier(StorageProviderHydrationPolicyModifier::None)?;
        StorageProviderSyncRootManager::Register(&i).map_err(|_| e)
    })
}

pub fn remove(id: &str) -> Result<()> {
    com();
    StorageProviderSyncRootManager::Unregister(&HSTRING::from(id))
}
