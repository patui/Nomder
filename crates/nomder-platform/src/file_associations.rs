//! Nomder's per-user registration as an available opener, not as the default.
//! Keys and identifiers intentionally match the existing deployment script.
#![cfg_attr(
    not(any(target_os = "windows", test)),
    allow(dead_code, unused_imports)
)]
use std::{io, path::Path};

const PROG_ID: &str = "Nomder.Markdown";
const PROG: &str = r"Software\Classes\Nomder.Markdown";
const APP: &str = r"Software\Classes\Applications\nomder.exe";
const CAP: &str = r"Software\Nomder\Capabilities";
const REGISTERED: &str = r"Software\RegisteredApplications";
const PROG_COMMAND: &str = r"Software\Classes\Nomder.Markdown\shell\open\command";
const APP_COMMAND: &str = r"Software\Classes\Applications\nomder.exe\shell\open\command";

pub const EXTENSIONS: [&str; 3] = [".md", ".markdown", ".mdown"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registration {
    Absent,
    Current,
    Partial,
    OtherCopy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Text(String),
    Present,
}

trait Registry {
    fn read(&self, key: &str, name: &str) -> io::Result<Option<Value>>;
    fn write(&mut self, key: &str, name: &str, value: &Value) -> io::Result<()>;
    fn remove_value(&mut self, key: &str, name: &str) -> io::Result<()>;
}

struct Plan {
    command: String,
    icon: String,
}

fn shell_path(path: &Path) -> io::Result<String> {
    let path = path
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Path is not valid Unicode"))?;
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        Ok(format!(r"\\{unc}"))
    } else {
        Ok(path.strip_prefix(r"\\?\").unwrap_or(path).into())
    }
}

impl Plan {
    fn new(executable: &Path) -> io::Result<Self> {
        let exe = shell_path(executable)?;
        if !executable.is_absolute()
            || !executable
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("nomder.exe"))
            || exe.contains(['"', '%', '\r', '\n', '\0'])
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Use a valid absolute path to nomder.exe",
            ));
        }
        let sidecar = executable.with_file_name("nomder.ico");
        let icon_path = if sidecar.is_file() {
            shell_path(&sidecar)?
        } else {
            exe.clone()
        };
        Ok(Self {
            command: format!("\"{exe}\" \"%1\""),
            icon: format!("\"{icon_path}\",0"),
        })
    }

    fn values(&self) -> Vec<(String, &'static str, Value)> {
        let txt = |s: &str| Value::Text(s.into());
        let mut result = vec![
            (PROG.into(), "", txt("Nomder Markdown document")),
            (format!(r"{PROG}\DefaultIcon"), "", txt(&self.icon)),
            (PROG_COMMAND.into(), "", txt(&self.command)),
            (APP.into(), "FriendlyAppName", txt("Nomder")),
            (APP_COMMAND.into(), "", txt(&self.command)),
            (CAP.into(), "ApplicationName", txt("Nomder")),
            (
                CAP.into(),
                "ApplicationDescription",
                txt("Read and edit Markdown files."),
            ),
            (CAP.into(), "ApplicationIcon", txt(&self.icon)),
        ];
        for ext in EXTENSIONS {
            result.extend([
                (
                    format!(r"Software\Classes\{ext}\OpenWithProgids"),
                    PROG_ID,
                    Value::Present,
                ),
                (format!(r"{APP}\SupportedTypes"), ext, txt("")),
                (format!(r"{CAP}\FileAssociations"), ext, txt(PROG_ID)),
            ]);
        }
        result.push((REGISTERED.into(), "Nomder", txt(CAP)));
        result
    }

    fn ownership(&self, registry: &impl Registry) -> io::Result<(bool, bool)> {
        let expected = Value::Text(self.command.clone());
        let prog = registry.read(PROG_COMMAND, "")?;
        let app = registry.read(APP_COMMAND, "")?;
        let ours = prog.as_ref() == Some(&expected) || app.as_ref() == Some(&expected);
        let other = [prog, app].into_iter().flatten().any(|c| c != expected);
        Ok((ours, other))
    }

    fn status(&self, registry: &impl Registry) -> io::Result<Registration> {
        match self.ownership(registry)? {
            (_, true) => Ok(Registration::OtherCopy),
            (false, false) => Ok(Registration::Absent),
            (true, false) => {
                for (key, name, value) in self.values() {
                    // Existence is sufficient for an OpenWithProgids named value.
                    let actual = registry.read(&key, name)?;
                    if actual.is_none() || (value != Value::Present && actual != Some(value)) {
                        return Ok(Registration::Partial);
                    }
                }
                Ok(Registration::Current)
            }
        }
    }

    fn enable(&self, registry: &mut impl Registry) -> io::Result<()> {
        for (key, name, value) in self.values() {
            registry.write(&key, name, &value)?;
        }
        Ok(())
    }

    fn disable(&self, registry: &mut impl Registry) -> io::Result<()> {
        match self.ownership(registry)? {
            (_, true) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Another copy of Nomder is registered; it was not removed",
                ));
            }
            (false, false) => return Ok(()),
            (true, false) => {}
        }
        // Remove only the specific values we own, never parents or the Windows user choice.
        // Leave the two identity commands until last so a partially failed removal is retryable.
        let values = self.values();
        for commands in [false, true] {
            for (key, name, expected) in &values {
                if commands != (key == PROG_COMMAND || key == APP_COMMAND) {
                    continue;
                }
                let actual = registry.read(key, name)?;
                if (expected == &Value::Present && actual.is_some())
                    || actual.as_ref() == Some(expected)
                {
                    registry.remove_value(key, name)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use super::*;
    use rune_win32::Win32::UI::{
        Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellExecuteW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    };
    use std::ptr::null;
    use winreg::{RegKey, RegValue, enums::*};

    struct CurrentUser(RegKey);
    impl Default for CurrentUser {
        fn default() -> Self {
            Self(RegKey::predef(HKEY_CURRENT_USER))
        }
    }

    fn optional<T>(value: io::Result<T>) -> io::Result<Option<T>> {
        match value {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    impl Registry for CurrentUser {
        fn read(&self, key: &str, name: &str) -> io::Result<Option<Value>> {
            let Some(key) = optional(
                self.0
                    .open_subkey_with_flags(key, KEY_READ | KEY_WOW64_64KEY),
            )?
            else {
                return Ok(None);
            };
            let Some(v) = optional(key.get_raw_value(name))? else {
                return Ok(None);
            };
            if v.vtype == REG_SZ {
                Ok(Some(Value::Text(
                    winreg::types::FromRegValue::from_reg_value(&v)?,
                )))
            } else {
                Ok(Some(Value::Present))
            }
        }
        fn write(&mut self, key: &str, name: &str, value: &Value) -> io::Result<()> {
            let (key, _) = self
                .0
                .create_subkey_with_flags(key, KEY_WRITE | KEY_WOW64_64KEY)?;
            match value {
                Value::Text(text) => key.set_value(name, text),
                Value::Present => key.set_raw_value(
                    name,
                    &RegValue {
                        bytes: Vec::new().into(),
                        vtype: REG_NONE,
                    },
                ),
            }
        }
        fn remove_value(&mut self, key: &str, name: &str) -> io::Result<()> {
            if let Some(key) = optional(
                self.0
                    .open_subkey_with_flags(key, KEY_WRITE | KEY_WOW64_64KEY),
            )? {
                optional(key.delete_value(name))?;
            }
            Ok(())
        }
    }

    fn notify() {
        // SAFETY: a global association-change notification takes no item pointers.
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null());
        }
    }

    pub fn status() -> io::Result<Registration> {
        Plan::new(&std::env::current_exe()?)?.status(&CurrentUser::default())
    }

    pub fn register() -> io::Result<()> {
        Plan::new(&std::env::current_exe()?)?.enable(&mut CurrentUser::default())?;
        notify();
        Ok(())
    }

    pub fn unregister() -> io::Result<()> {
        Plan::new(&std::env::current_exe()?)?.disable(&mut CurrentUser::default())?;
        notify();
        Ok(())
    }

    pub fn open_settings(reveal_nomder: bool) -> io::Result<()> {
        let call = |uri: &str| {
            let target: Vec<_> = uri.encode_utf16().chain([0]).collect();
            // SAFETY: the constant URI is NUL-terminated and stays alive for the call.
            // All other optional pointers are null (default verb and no parameters).
            unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    null(),
                    target.as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                ) as usize
            }
        };
        if reveal_nomder && call("ms-settings:defaultapps?registeredAppUser=Nomder") > 32 {
            return Ok(());
        }
        let result = call("ms-settings:defaultapps");
        if result > 32 {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "Windows could not open Default apps (code {result})"
            )))
        }
    }
}

#[cfg(target_os = "windows")]
pub use windows::{open_settings, register, status, unregister};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Memory(BTreeMap<(String, String), Value>);
    impl Registry for Memory {
        fn read(&self, key: &str, name: &str) -> io::Result<Option<Value>> {
            Ok(self.0.get(&(key.into(), name.into())).cloned())
        }
        fn write(&mut self, key: &str, name: &str, value: &Value) -> io::Result<()> {
            self.0.insert((key.into(), name.into()), value.clone());
            Ok(())
        }
        fn remove_value(&mut self, key: &str, name: &str) -> io::Result<()> {
            self.0.remove(&(key.into(), name.into()));
            Ok(())
        }
    }

    fn fixture() -> Plan {
        #[cfg(windows)]
        let plan = Plan::new(Path::new(r"C:\Some Folder\中文\Nomder.exe"));
        #[cfg(not(windows))]
        let plan = Plan::new(Path::new("/Some Folder/中文/Nomder.exe"));
        plan.unwrap()
    }

    #[test]
    fn registers_only_markdown_and_never_touches_default_choices() {
        let p = fixture();
        assert!(p.command.ends_with("\" \"%1\""));
        let mut registry = Memory::default();
        let existing =
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.md\UserChoice";
        registry
            .write(existing, "ProgId", &Value::Text("Some.OtherApp".into()))
            .unwrap();
        let unrelated = r"Software\Classes\.md\OpenWithProgids";
        registry
            .write(unrelated, "Other.Alternative", &Value::Present)
            .unwrap();
        let before = registry.0.clone();
        assert_eq!(p.status(&registry).unwrap(), Registration::Absent);
        p.enable(&mut registry).unwrap();
        assert_eq!(p.status(&registry).unwrap(), Registration::Current);
        assert!(registry.0.keys().all(|(k, _)| !k.contains(".txt")));
        p.disable(&mut registry).unwrap();
        assert_eq!(p.status(&registry).unwrap(), Registration::Absent);
        assert_eq!(registry.0, before);
    }

    #[test]
    fn a_different_copy_is_detected_and_cannot_be_unregistered_from_here() {
        let p = fixture();
        let mut registry = Memory::default();
        registry
            .write(APP_COMMAND, "", &Value::Text("different executable".into()))
            .unwrap();
        assert_eq!(p.status(&registry).unwrap(), Registration::OtherCopy);
        assert!(p.disable(&mut registry).is_err());
        assert_eq!(registry.0.len(), 1);
        p.enable(&mut registry).unwrap();
        registry.remove_value(CAP, "ApplicationName").unwrap();
        assert_eq!(p.status(&registry).unwrap(), Registration::Partial);
    }
}
