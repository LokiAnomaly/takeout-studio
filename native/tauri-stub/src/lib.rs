//! Just enough of Tauri's API for the unchanged engine to compile without Tauri.
pub struct AppHandle;
pub struct Paths;
impl Paths { pub fn resource_dir(&self) -> Result<std::path::PathBuf, ()> { Err(()) } }
pub trait Manager { fn path(&self) -> Paths { Paths } }
impl Manager for AppHandle {}
pub trait Emitter { fn emit<T>(&self, _: &str, _: T) -> Result<(), ()> { Ok(()) } }
impl Emitter for AppHandle {}
