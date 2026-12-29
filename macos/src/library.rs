use rusqlite::{Connection, Result, params};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DramaFavorite {
    pub series_id: String,
    pub title: String,
    pub cover: String,
    pub episode_cnt: u32,
}

#[derive(Debug, Clone)]
pub struct DramaHistory {
    pub series_id: String,
    pub title: String,
    pub cover: String,
    pub episode_cnt: u32,
    pub last_ep: u32,
    pub last_vid: String,
}

#[derive(Debug, Clone)]
pub struct Film {
    pub id: i64,
    pub path: PathBuf,
    pub title: String,
    pub favorite: bool,
    pub watched: i64,
    pub position: f64,
    pub duration: f64,
}

impl Film {
    pub fn resume(&self) -> f64 {
        if self.position >= 2.0 && self.position + 2.0 < self.duration {
            self.position
        } else {
            0.0
        }
    }
}

pub fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|suffix| matches!(suffix.to_ascii_lowercase().as_str(), "mov" | "mp4" | "m4v"))
}

// Index direct children only: importing a folder does not grant recursive access.
pub fn collect(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut videos = vec![];
    for path in paths {
        if path.is_dir() {
            if let Ok(entries) = path.read_dir() {
                videos.extend(entries.flatten().map(|e| e.path()).filter(|p| {
                    !p.is_symlink()
                        && supported(p)
                        && p.is_file()
                        && !p
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .starts_with('.')
                }));
            }
        } else if path.is_file() && supported(&path) {
            videos.push(path);
        }
    }
    videos.sort();
    videos.dedup();
    videos
}

pub struct Library(Connection);

impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS films(
            id INTEGER PRIMARY KEY, path TEXT UNIQUE NOT NULL,
            favorite INTEGER NOT NULL DEFAULT 0, watched INTEGER NOT NULL DEFAULT 0,
            position REAL NOT NULL DEFAULT 0, duration REAL NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS drama_favorites(
            series_id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            cover TEXT NOT NULL DEFAULT '',
            episode_cnt INTEGER NOT NULL DEFAULT 0,
            added_at INTEGER NOT NULL DEFAULT (unixepoch())
        );
        CREATE TABLE IF NOT EXISTS drama_likes(
            vid TEXT PRIMARY KEY,
            series_id TEXT NOT NULL,
            liked_at INTEGER NOT NULL DEFAULT (unixepoch())
        );
        CREATE TABLE IF NOT EXISTS drama_history(
            series_id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            cover TEXT NOT NULL DEFAULT '',
            episode_cnt INTEGER NOT NULL DEFAULT 0,
            last_ep INTEGER NOT NULL DEFAULT 1,
            last_vid TEXT NOT NULL DEFAULT '',
            watched_at INTEGER NOT NULL DEFAULT (unixepoch())
        );",
        )?;
        Ok(Self(conn))
    }

    pub fn add(&mut self, videos: &[PathBuf]) -> Result<usize> {
        let tx = self.0.transaction()?;
        let mut count = 0;
        for path in videos {
            if let Some(name) = path.to_str() {
                count += tx.execute("INSERT OR IGNORE INTO films(path) VALUES (?)", [name])?;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    pub fn list(&self) -> Result<Vec<Film>> {
        self.0
            .prepare("SELECT id,path,favorite,watched,position,duration FROM films ORDER BY id")?
            .query_map([], |row| {
                let path = PathBuf::from(row.get::<_, String>(1)?);
                let title = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                Ok(Film {
                    id: row.get(0)?,
                    path,
                    title,
                    favorite: row.get(2)?,
                    watched: row.get(3)?,
                    position: row.get(4)?,
                    duration: row.get(5)?,
                })
            })?
            .collect()
    }

    pub fn favorite(&self, id: i64) -> Result<()> {
        self.0
            .execute("UPDATE films SET favorite=NOT favorite WHERE id=?", [id])?;
        Ok(())
    }

    pub fn remove(&self, id: i64) -> Result<()> {
        self.0.execute("DELETE FROM films WHERE id=?", [id])?;
        Ok(())
    }

    pub fn save(&self, id: i64, position: f64, duration: f64) -> Result<()> {
        if position.is_finite() && duration.is_finite() && duration > 0.0 {
            self.0.execute(
                "UPDATE films SET watched=unixepoch(),position=?,duration=? WHERE id=?",
                params![position.clamp(0., duration), duration, id],
            )?;
        }
        Ok(())
    }

    pub fn list_drama_favorites(&self) -> Result<Vec<DramaFavorite>> {
        self.0
            .prepare(
                "SELECT series_id, title, cover, episode_cnt FROM drama_favorites ORDER BY added_at DESC",
            )?
            .query_map([], |row| {
                Ok(DramaFavorite {
                    series_id: row.get(0)?,
                    title: row.get(1)?,
                    cover: row.get(2)?,
                    episode_cnt: row.get(3)?,
                })
            })?
            .collect()
    }

    pub fn is_drama_favorite(&self, series_id: &str) -> bool {
        self.0
            .query_row(
                "SELECT 1 FROM drama_favorites WHERE series_id=?",
                [series_id],
                |_| Ok(()),
            )
            .is_ok()
    }

    pub fn toggle_drama_favorite(
        &self,
        series_id: &str,
        title: &str,
        cover: &str,
        episode_cnt: u32,
    ) -> Result<bool> {
        if self.is_drama_favorite(series_id) {
            self.0
                .execute("DELETE FROM drama_favorites WHERE series_id=?", [series_id])?;
            Ok(false)
        } else {
            self.0.execute(
                "INSERT OR REPLACE INTO drama_favorites(series_id, title, cover, episode_cnt, added_at) VALUES (?, ?, ?, ?, unixepoch())",
                params![series_id, title, cover, episode_cnt],
            )?;
            Ok(true)
        }
    }

    pub fn is_episode_liked(&self, vid: &str) -> bool {
        self.0
            .query_row("SELECT 1 FROM drama_likes WHERE vid=?", [vid], |_| Ok(()))
            .is_ok()
    }

    pub fn toggle_episode_like(&self, vid: &str, series_id: &str) -> Result<bool> {
        if self.is_episode_liked(vid) {
            self.0
                .execute("DELETE FROM drama_likes WHERE vid=?", [vid])?;
            Ok(false)
        } else {
            self.0.execute(
                "INSERT OR REPLACE INTO drama_likes(vid, series_id, liked_at) VALUES (?, ?, unixepoch())",
                params![vid, series_id],
            )?;
            Ok(true)
        }
    }

    pub fn record_drama_history(
        &self,
        series_id: &str,
        title: &str,
        cover: &str,
        episode_cnt: u32,
        last_ep: u32,
        last_vid: &str,
    ) -> Result<()> {
        if series_id.is_empty() {
            return Ok(());
        }
        self.0.execute(
            "INSERT OR REPLACE INTO drama_history(series_id, title, cover, episode_cnt, last_ep, last_vid, watched_at)
             VALUES (?, ?, ?, ?, ?, ?, unixepoch())",
            params![series_id, title, cover, episode_cnt, last_ep, last_vid],
        )?;
        Ok(())
    }

    pub fn list_drama_history(&self) -> Result<Vec<DramaHistory>> {
        self.0
            .prepare(
                "SELECT series_id, title, cover, episode_cnt, last_ep, last_vid
                 FROM drama_history ORDER BY watched_at DESC LIMIT 100",
            )?
            .query_map([], |row| {
                Ok(DramaHistory {
                    series_id: row.get(0)?,
                    title: row.get(1)?,
                    cover: row.get(2)?,
                    episode_cnt: row.get(3)?,
                    last_ep: row.get(4)?,
                    last_vid: row.get(5)?,
                })
            })?
            .collect()
    }

    pub fn clear_drama_history(&self) -> Result<()> {
        self.0.execute("DELETE FROM drama_history", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_only_direct_video_children() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let clip = assets.join("PlaybackTest.mp4");
        assert_eq!(collect(vec![assets, clip.clone()]), vec![clip]);
        assert!(collect(vec![PathBuf::from(env!("CARGO_MANIFEST_DIR"))]).is_empty());
    }

    #[test]
    fn progress_survives_reopen_and_ignores_invalid_samples() {
        let dir = std::env::temp_dir().join(format!("hongguo-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("state.sqlite3");
        {
            let mut db = Library::open(&path).unwrap();
            db.add(&[PathBuf::from("剧集 01.mov")]).unwrap();
            db.save(1, 18.5, 120.).unwrap();
            db.save(1, f64::NAN, 120.).unwrap();
            db.save(1, 0., 0.).unwrap();
            db.favorite(1).unwrap();
        }
        let film = Library::open(&path).unwrap().list().unwrap().pop().unwrap();
        assert_eq!(film.resume(), 18.5);
        assert!(film.favorite);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn import_and_resume() {
        let mut db = Library::open(Path::new(":memory:")).unwrap();
        let file = PathBuf::from("/影片/测试.MP4");
        assert!(supported(&file));
        assert!(!supported(Path::new("not.mp4.txt")));
        assert_eq!(db.add(&[file.clone(), file]).unwrap(), 1);
        db.favorite(1).unwrap();
        db.save(1, 22., 60.).unwrap();
        let film = db.list().unwrap().pop().unwrap();
        assert_eq!(film.title, "测试");
        assert!(film.favorite && film.watched > 0);
        assert_eq!(film.resume(), 22.);
        db.save(1, 59., 60.).unwrap();
        assert_eq!(db.list().unwrap()[0].resume(), 0.);
        db.remove(1).unwrap();
        assert!(db.list().unwrap().is_empty());
    }
}
