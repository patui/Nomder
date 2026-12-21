#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(any(target_os = "windows", test, feature = "test-model"))]
pub mod file_associations;

#[cfg(windows)]
pub mod file_rename;
