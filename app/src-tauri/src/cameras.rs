//! Записная книжка кодов CCTV-камер для карты и монументов.

use anyhow::Context;
use serde::{Deserialize, Serialize};

/// Одна запись: имя камеры и её код канала (например `OILRIG3A`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CameraEntry {
    /// Уникальный id (UUID v4).
    pub id: String,
    /// Пользовательское имя камеры.
    pub name: String,
    /// Код CCTV-канала.
    pub code: String,
}

/// Книга камер, сериализуется в JSON.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct CameraBook {
    pub entries: Vec<CameraEntry>,
}

impl CameraBook {
    /// Добавляет камеру и возвращает её новый id (UUID v4).
    pub fn add(&mut self, name: &str, code: &str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        self.entries.push(CameraEntry {
            id: id.clone(),
            name: name.to_string(),
            code: code.to_string(),
        });
        id
    }

    /// Обновляет имя и код камеры с данным id; неизвестный id — no-op.
    pub fn update(&mut self, id: &str, name: &str, code: &str) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.name = name.to_string();
            entry.code = code.to_string();
        }
    }

    /// Удаляет камеру с данным id; неизвестный id — no-op.
    pub fn remove(&mut self, id: &str) {
        self.entries.retain(|e| e.id != id);
    }

    /// Сохраняет книгу как pretty JSON.
    ///
    /// # Errors
    /// Returns an error when serialization or writing fails.
    pub fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let json = serde_json::to_string_pretty(self).context("serialize camera book")?;
        std::fs::write(path, json)
            .with_context(|| format!("write camera book to {}", path.display()))?;
        Ok(())
    }

    /// Загружает книгу из pretty JSON.
    ///
    /// # Errors
    /// Returns an error when reading or deserialization fails.
    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("read camera book from {}", path.display()))?;
        serde_json::from_str(&raw).context("parse camera book JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_update_remove() {
        let mut book = CameraBook::default();
        let id1 = book.add("Масличная вышка", "OILRIG3A");
        let id2 = book.add("Аутпост", "OUTPOST");
        assert_eq!(book.entries.len(), 2);
        assert_eq!(book.entries[0].id, id1);
        assert_eq!(book.entries[0].code, "OILRIG3A");
        // Ids are unique UUIDs.
        assert_ne!(id1, id2);

        book.update(id1.as_str(), "Большая вышка", "OILRIG3B");
        assert_eq!(book.entries[0].name, "Большая вышка");
        assert_eq!(book.entries[0].code, "OILRIG3B");

        // Unknown id is a no-op.
        book.update("does-not-exist", "x", "y");
        assert_eq!(book.entries.len(), 2);

        book.remove(id2.as_str());
        assert_eq!(book.entries.len(), 1);
        book.remove("does-not-exist");
        assert_eq!(book.entries.len(), 1);
        assert_eq!(book.entries[0].id, id1);
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join("rustcopilotpro_cameras_tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cameras.json");

        let mut book = CameraBook::default();
        book.add("Airfield", "AIRFIELDHELICOPTER");
        book.add("Launch Site", "LAUNCHTUBE1");

        book.save(&path).unwrap();
        let loaded = CameraBook::load(&path).unwrap();
        assert_eq!(loaded, book);

        // Loading a missing file is an error, not a panic.
        assert!(CameraBook::load(&dir.join("does-not-exist.json")).is_err());
        std::fs::remove_file(&path).ok();
    }
}
