use crate::constants::{APP_NAME, DB_FILE, SOCKET_FILE};
use anyhow::{Context, Result};
use std::path::PathBuf;

pub fn app_home_dir() -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(format!(".{APP_NAME}")))
}

pub fn run_dir() -> Result<PathBuf> {
    Ok(app_home_dir()?.join("run"))
}

pub fn data_dir() -> Result<PathBuf> {
    Ok(app_home_dir()?.join("data"))
}

pub fn socket_path() -> Result<PathBuf> {
    Ok(run_dir()?.join(SOCKET_FILE))
}

pub fn db_path() -> Result<PathBuf> {
    Ok(data_dir()?.join(DB_FILE))
}

pub fn ensure_runtime_dirs() -> Result<()> {
    let run = run_dir()?;
    let data = data_dir()?;
    std::fs::create_dir_all(&run)
        .with_context(|| format!("failed creating run dir {}", run.display()))?;
    std::fs::create_dir_all(&data)
        .with_context(|| format!("failed creating data dir {}", data.display()))?;
    Ok(())
}
