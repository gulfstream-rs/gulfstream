use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, bail};

use crate::config::StorageConfig;

/// Names of working files, all created below the temporary root.
const TEMPORARY_PREFIXES: [&str; 4] = ["upload-", "remote-", "stream-", ".probe-"];

#[derive(Clone, Debug)]
pub struct Storage {
    config: Arc<StorageConfig>,
}

impl Storage {
    pub async fn initialize(config: StorageConfig) -> anyhow::Result<Self> {
        tokio::fs::create_dir_all(&config.root)
            .await
            .with_context(|| format!("create storage root {}", config.root.display()))?;
        tokio::fs::create_dir_all(&config.temporary_root)
            .await
            .with_context(|| {
                format!("create temporary root {}", config.temporary_root.display())
            })?;
        ensure_same_filesystem(&config).await?;
        Ok(Self {
            config: Arc::new(config),
        })
    }

    /// Whether both storage roots accept writes.
    pub async fn check_writable(&self) -> std::io::Result<()> {
        for root in [&self.config.root, &self.config.temporary_root] {
            let probe = root.join(format!(".probe-{}", uuid::Uuid::new_v4()));
            tokio::fs::write(&probe, b"").await?;
            tokio::fs::remove_file(&probe).await?;
        }
        Ok(())
    }

    /// Removes working files left behind by a previous process.
    pub async fn remove_stale_temporary_files(&self) -> anyhow::Result<usize> {
        let mut removed = 0;
        let mut entries = tokio::fs::read_dir(&self.config.temporary_root).await?;
        while let Some(entry) = entries.next_entry().await? {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !TEMPORARY_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix))
            {
                continue;
            }
            if entry.file_type().await?.is_dir() {
                tokio::fs::remove_dir_all(entry.path()).await?;
            } else {
                tokio::fs::remove_file(entry.path()).await?;
            }
            removed += 1;
        }
        Ok(removed)
    }

    #[must_use]
    pub fn temporary_file(&self, identifier: &str) -> PathBuf {
        self.config.temporary_root.join(identifier)
    }

    #[must_use]
    pub fn media_root(&self, account_id: &str, media_id: &str) -> PathBuf {
        self.config.root.join(account_id).join(media_id)
    }

    #[must_use]
    pub fn original_directory(&self, account_id: &str, media_id: &str) -> PathBuf {
        self.media_root(account_id, media_id)
            .join(&self.config.original_directory_name)
    }

    #[must_use]
    pub fn stream_directory(&self, account_id: &str, media_id: &str) -> PathBuf {
        self.media_root(account_id, media_id)
            .join(&self.config.stream_directory_name)
    }

    #[must_use]
    pub fn stream_staging_directory(&self, job_id: &str) -> PathBuf {
        self.config.temporary_root.join(format!("stream-{job_id}"))
    }

    pub fn object_key(&self, absolute_path: &Path) -> anyhow::Result<String> {
        let relative = absolute_path
            .strip_prefix(&self.config.root)
            .context("object is outside the storage root")?;
        validate_relative_path(relative)?;
        Ok(relative.to_string_lossy().replace('\\', "/"))
    }

    pub fn object_path(&self, object_key: &str) -> anyhow::Result<PathBuf> {
        let relative = Path::new(object_key);
        validate_relative_path(relative)?;
        Ok(self.config.root.join(relative))
    }

    pub async fn move_to_trash(&self, account_id: &str, media_id: &str) -> anyhow::Result<()> {
        let source = self.media_root(account_id, media_id);
        if tokio::fs::metadata(&source).await.is_err() {
            return Ok(());
        }
        let trash = self
            .config
            .root
            .join(&self.config.trash_directory_name)
            .join(account_id);
        tokio::fs::create_dir_all(&trash).await?;
        let destination = trash.join(media_id);
        if tokio::fs::metadata(&destination).await.is_ok() {
            tokio::fs::remove_dir_all(&destination).await?;
        }
        tokio::fs::rename(source, destination).await?;
        Ok(())
    }
}

/// Finished files are published by renaming them, which is atomic only within
/// one filesystem.
async fn ensure_same_filesystem(config: &StorageConfig) -> anyhow::Result<()> {
    let name = format!(".probe-{}", uuid::Uuid::new_v4());
    let source = config.temporary_root.join(&name);
    let destination = config.root.join(&name);
    tokio::fs::write(&source, b"")
        .await
        .with_context(|| format!("write to {}", config.temporary_root.display()))?;
    if let Err(error) = tokio::fs::rename(&source, &destination).await {
        let _ = tokio::fs::remove_file(&source).await;
        return Err(error).with_context(|| {
            format!(
                "move a file from {} to {}; storage.temporary_root and storage.root must be on \
                 the same filesystem",
                config.temporary_root.display(),
                config.root.display()
            )
        });
    }
    tokio::fs::remove_file(&destination).await?;
    Ok(())
}

pub async fn directory_size(path: &Path) -> anyhow::Result<u64> {
    let mut total = 0_u64;
    let mut pending = vec![path.to_owned()];
    while let Some(directory) = pending.pop() {
        let mut entries = tokio::fs::read_dir(&directory).await?;
        while let Some(entry) = entries.next_entry().await? {
            let metadata = entry.metadata().await?;
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    Ok(total)
}

pub fn validate_relative_path(path: &Path) -> anyhow::Result<()> {
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        bail!("invalid relative storage path");
    }
    Ok(())
}
