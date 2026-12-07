use std::{
    env, fs, io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use windows::{
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize, IPersistFile, STGM_READ,
        },
        UI::Shell::{IShellLinkW, ShellLink},
    },
    core::{Interface, PCWSTR},
};

const LINK_NAME: &str = "Plus Keep (managed).lnk";
const LINK_MARKER: &str = "Plus Keep / managed VRCX registration";
static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);

pub fn startup_folder() -> io::Result<Option<PathBuf>> {
    let Some(appdata) = env::var_os("APPDATA").filter(|path| !path.is_empty()) else {
        return Ok(None);
    };
    find_startup_folder(Path::new(&appdata))
}

fn find_startup_folder(appdata: &Path) -> io::Result<Option<PathBuf>> {
    let folder = appdata.join("VRCX").join("startup");
    match fs::metadata(&folder) {
        Ok(metadata) if metadata.is_dir() => Ok(Some(folder)),
        Ok(_) => Err(io::Error::new(io::ErrorKind::NotADirectory, "VRCX startup")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn is_registered(folder: &Path) -> io::Result<bool> {
    let path = folder.join(LINK_NAME);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_file() => {
            let _com = Apartment::enter()?;
            if is_owned(&path, LINK_MARKER)? {
                Ok(true)
            } else {
                Err(occupied())
            }
        }
        Ok(_) => Err(occupied()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub fn set_registered(folder: &Path, enabled: bool) -> io::Result<()> {
    let exe = if enabled {
        Some(env::current_exe()?)
    } else {
        None
    };
    update(folder, exe.as_deref())
}

fn update(folder: &Path, target: Option<&Path>) -> io::Result<()> {
    let path = folder.join(LINK_NAME);
    let registered = is_registered(folder)?;
    let Some(target) = target else {
        return if registered {
            fs::remove_file(path)
        } else {
            Ok(())
        };
    };

    // Stage outside the directory scanned by VRCX, so only complete links are visible.
    let parent = folder.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let stage = loop {
        let serial = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
        let dir = parent.join(format!(".plus-keep-{}-{serial}", std::process::id()));
        match fs::create_dir(&dir) {
            Ok(()) => break dir,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let temporary = stage.join(LINK_NAME);
    let result = (|| {
        let _com = Apartment::enter()?;
        write_link(&temporary, target, LINK_MARKER)?;
        let output = wide(&temporary);
        if registered {
            // A portable copy may be moved. Only refresh links this app owns.
            if !is_registered(folder)? {
                return Err(io::ErrorKind::NotFound.into());
            }
            fs::rename(&temporary, &path)
        } else {
            // Publish without replacing a shortcut created in the meantime.
            let destination = wide(&path);
            unsafe {
                MoveFileExW(
                    PCWSTR(output.as_ptr()),
                    PCWSTR(destination.as_ptr()),
                    MOVE_FILE_FLAGS(0),
                )?
            };
            Ok(())
        }
    })();
    let _ = fs::remove_file(&temporary);
    let _ = fs::remove_dir(&stage);
    result
}

fn occupied() -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        "VRCX shortcut is not managed by this app",
    )
}

fn new_link() -> windows::core::Result<IShellLinkW> {
    unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
}

fn write_link(path: &Path, target: &Path, marker: &str) -> io::Result<()> {
    let link = new_link()?;
    let target_w = wide(target);
    let workdir = wide(target.parent().ok_or(io::ErrorKind::InvalidInput)?);
    let marker: Vec<_> = marker.encode_utf16().chain([0]).collect();
    let output = wide(path);
    unsafe {
        link.SetPath(PCWSTR(target_w.as_ptr()))?;
        link.SetWorkingDirectory(PCWSTR(workdir.as_ptr()))?;
        link.SetDescription(PCWSTR(marker.as_ptr()))?;
        link.cast::<IPersistFile>()?
            .Save(PCWSTR(output.as_ptr()), false)?;
    }
    Ok(())
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn read_link(path: &Path) -> windows::core::Result<IShellLinkW> {
    let input = wide(path);
    let link = new_link()?;
    unsafe {
        link.cast::<IPersistFile>()?
            .Load(PCWSTR(input.as_ptr()), STGM_READ)?
    };
    Ok(link)
}

fn is_owned(path: &Path, marker: &str) -> io::Result<bool> {
    let link = read_link(path)?;
    let mut description = [0_u16; 256];
    unsafe { link.GetDescription(&mut description)? };
    Ok(description
        .into_iter()
        .take_while(|unit| *unit != 0)
        .eq(marker.encode_utf16()))
}

struct Apartment(bool);

impl Apartment {
    fn enter() -> windows::core::Result<Self> {
        // The windowing library may have already initialized COM on this thread.
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        result.ok()?;
        Ok(Self(true))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        ffi::OsString,
        os::windows::ffi::OsStringExt,
        time::{SystemTime, UNIX_EPOCH},
    };
    use windows::Win32::UI::Shell::SLGP_RAWPATH;

    fn assert_link_target(path: &Path, expected: &Path) {
        let _com = Apartment::enter().unwrap();
        let link = read_link(path).unwrap();
        let mut buffer = [0_u16; 1024];
        unsafe { link.GetPath(&mut buffer, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32) }.unwrap();
        let raw_path = buffer.split(|&unit| unit == 0).next().unwrap();
        let actual = PathBuf::from(OsString::from_wide(raw_path));
        assert_eq!(
            fs::canonicalize(actual).unwrap(),
            fs::canonicalize(expected).unwrap()
        );
    }

    #[test]
    fn vrcx_registration_writes_refreshes_and_removes_only_the_managed_link() {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = env::temp_dir().join(format!("pulse-vrcx-{}-{timestamp}", std::process::id()));
        let folder = base.join("VRCX").join("startup");
        fs::create_dir_all(&base).unwrap();
        assert_eq!(find_startup_folder(&base).unwrap(), None);
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(find_startup_folder(&base).unwrap(), Some(folder.clone()));

        let own = folder.join(LINK_NAME);
        let other = folder.join("Manually created.lnk");
        fs::write(&other, b"not ours").unwrap();
        assert!(!is_registered(&folder).unwrap());
        let exe = env::current_exe().unwrap();
        let moved = base.join("日本語 테스트").join("Plus Keep.exe");
        fs::create_dir(moved.parent().unwrap()).unwrap();
        fs::copy(&exe, &moved).unwrap();

        for target in [&exe, &moved] {
            update(&folder, Some(target)).unwrap();
            assert!(is_registered(&folder).unwrap());
            assert_link_target(&own, target);
        }
        update(&folder, None).unwrap();
        update(&folder, None).unwrap();
        assert!(!own.exists());
        assert_eq!(fs::read(&other).unwrap(), b"not ours");

        fs::write(&own, b"conflicting entry").unwrap();
        assert!(update(&folder, Some(&exe)).is_err());
        assert!(update(&folder, None).is_err());
        assert_eq!(fs::read(&own).unwrap(), b"conflicting entry");
        fs::remove_file(own).unwrap();
        fs::remove_file(other).unwrap();
        fs::remove_file(moved.clone()).unwrap();
        fs::remove_dir(moved.parent().unwrap()).unwrap();
        fs::remove_dir(folder).unwrap();
        fs::remove_dir(base.join("VRCX")).unwrap();
        fs::remove_dir(base).unwrap();
    }
}
