use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
        System::Threading::CreateMutexW,
    },
    core::{PCWSTR, w},
};

// Keep the existing mutex identifier so an older executable also prevents a second instance.
const NAME: PCWSTR = w!("Local\\VRC Pulse Keep 6ed33186-5447-4ef1-b5c6-de3604c6c71d");

/// Keep the named mutex alive for the entire app run. No lock file is needed,
/// and Windows releases the handle when the process exits.
pub struct Instance(HANDLE);

impl Instance {
    pub fn acquire() -> windows::core::Result<Option<Self>> {
        Self::acquire_named(NAME)
    }

    fn acquire_named(name: PCWSTR) -> windows::core::Result<Option<Self>> {
        // The existence of the object, not mutex ownership, is the guard.
        let handle = unsafe { CreateMutexW(None, false, name)? };
        let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let instance = Self(handle);
        if already_running {
            Ok(None)
        } else {
            Ok(Some(instance))
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_duplicates_until_the_first_instance_releases_its_handle() {
        let name: Vec<u16> = format!("Local\\Plus Keep instance test {}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        let name = PCWSTR(name.as_ptr());
        let first = Instance::acquire_named(name).unwrap().unwrap();
        assert!(Instance::acquire_named(name).unwrap().is_none());
        assert!(Instance::acquire_named(name).unwrap().is_none());
        drop(first);
        assert!(Instance::acquire_named(name).unwrap().is_some());
    }
}
