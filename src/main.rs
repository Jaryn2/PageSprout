use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, Read, Seek, SeekFrom, Write},
};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs::{self, File, OpenOptions},
    io::BufRead,
    path::{Path, PathBuf},
};
type Id = u64;
type Rows = Vec<(u32, String)>;
const BLOCK: usize = 4096;
const MAX: usize = 24;
#[derive(Clone, Serialize, Deserialize, Debug)]
enum Page {
    Header { root: Id, next: Id },
    Branch { keys: Vec<u32>, kids: Vec<Id> },
    Leaf { rows: Rows, next: Option<Id> },
}
type Changes = BTreeMap<Id, Page>;
fn invalid() -> io::Error {
    io::Error::other("Invalid page or command. See README.")
}
fn encode(page: &Page) -> io::Result<[u8; BLOCK]> {
    let data = serde_json::to_vec(page)?;
    if data.len() > BLOCK - 2 {
        return Err(invalid());
    }
    let mut block = [0; BLOCK];
    block[..2].copy_from_slice(&(data.len() as u16).to_le_bytes());
    block[2..2 + data.len()].copy_from_slice(&data);
    Ok(block)
}
#[cfg(not(target_arch = "wasm32"))]
fn sync_parent(_path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(_path.canonicalize()?.parent().ok_or_else(invalid)?)?.sync_all()?;
    Ok(())
}
struct Store {
    #[cfg(not(target_arch = "wasm32"))]
    file: File,
    #[cfg(not(target_arch = "wasm32"))]
    wal: PathBuf,
    #[cfg(target_arch = "wasm32")]
    file: io::Cursor<Vec<u8>>,
    dirty: Changes,
    cache: VecDeque<(Id, Page)>,
    hits: usize,
    misses: usize,
    transaction: bool,
}
impl Store {
    #[cfg(not(target_arch = "wasm32"))]
    fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        file.try_lock()?;
        let mut name = path.as_os_str().to_owned();
        name.push(".wal");
        let mut db = Self {
            file,
            wal: name.into(),
            dirty: Changes::new(),
            cache: VecDeque::new(),
            hits: 0,
            misses: 0,
            transaction: false,
        };
        if db.wal.try_exists()? {
            db.dirty = serde_json::from_reader(File::open(&db.wal)?)?;
            db.apply()?
        }
        if db.file.metadata()?.len() == 0 {
            db.dirty.insert(0, Page::Header { root: 1, next: 2 });
            db.dirty.insert(
                1,
                Page::Leaf {
                    rows: vec![],
                    next: None,
                },
            );
            db.commit()?
        }
        Ok(db)
    }
    fn page(&mut self, id: Id) -> io::Result<Page> {
        if let Some(p) = self.dirty.get(&id) {
            return Ok(p.clone());
        }
        if let Some(i) = self.cache.iter().position(|x| x.0 == id) {
            self.hits += 1;
            let pair = self.cache.remove(i).unwrap();
            let result = pair.1.clone();
            self.cache.push_front(pair);
            return Ok(result);
        }
        self.misses += 1;
        let mut buf = [0; BLOCK];
        self.file.seek(SeekFrom::Start(
            id.checked_mul(BLOCK as Id).ok_or_else(invalid)?,
        ))?;
        self.file.read_exact(&mut buf)?;
        let n = u16::from_le_bytes([buf[0], buf[1]]) as usize;
        let p: Page = serde_json::from_slice(buf.get(2..2 + n).ok_or_else(invalid)?)?;
        if self.cache.len() == 16 {
            self.cache.pop_back();
        }
        self.cache.push_front((id, p.clone()));
        Ok(p)
    }
    fn header(&mut self) -> io::Result<(Id, Id)> {
        match self.page(0)? {
            Page::Header { root, next } => Ok((root, next)),
            _ => Err(invalid()),
        }
    }
    fn allocate(&mut self, p: Page) -> io::Result<Id> {
        let (root, next) = self.header()?;
        self.dirty.insert(
            0,
            Page::Header {
                root,
                next: next + 1,
            },
        );
        self.dirty.insert(next, p);
        Ok(next)
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn write_log(&self) -> io::Result<()> {
        for p in self.dirty.values() {
            encode(p)?;
        }
        let temp = self.wal.with_extension("wal.pending");
        // An abandoned pending file was never committed.
        if temp.try_exists()? {
            fs::remove_file(&temp)?;
        }
        let mut f = File::create_new(&temp)?;
        serde_json::to_writer(&mut f, &self.dirty)?;
        f.flush()?;
        f.sync_all()?;
        drop(f);
        fs::rename(temp, &self.wal)?;
        sync_parent(&self.wal)
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn apply(&mut self) -> io::Result<()> {
        for (id, p) in &self.dirty {
            self.file.seek(SeekFrom::Start(
                id.checked_mul(BLOCK as Id).ok_or_else(invalid)?,
            ))?;
            self.file.write_all(&encode(p)?)?
        }
        self.file.sync_all()?;
        sync_parent(&self.wal)?;
        fs::remove_file(&self.wal)?;
        #[cfg(unix)]
        File::open(
            self.wal
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        )?
        .sync_all()?;
        self.cache.retain(|(id, _)| !self.dirty.contains_key(id));
        self.dirty.clear();
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn commit(&mut self) -> io::Result<()> {
        if !self.dirty.is_empty() {
            self.write_log()?;
            self.apply()?
        }
        self.transaction = false;
        Ok(())
    }
    fn update(&mut self, id: Id, key: u32, value: Option<&str>) -> io::Result<Option<(u32, Id)>> {
        let mut p = self.page(id)?;
        let mut split = None;
        match &mut p {
            Page::Leaf { rows, next } => {
                let i = rows.partition_point(|x| x.0 < key);
                if rows.get(i).is_some_and(|v| v.0 == key) {
                    rows.remove(i);
                }
                if let Some(v) = value {
                    rows.insert(i, (key, v.into()));
                }
                if rows.len() > MAX {
                    let right = rows.split_off(MAX / 2);
                    let pivot = right[0].0;
                    let r = self.allocate(Page::Leaf {
                        rows: right,
                        next: *next,
                    })?;
                    *next = Some(r);
                    split = Some((pivot, r));
                }
            }
            Page::Branch { keys, kids } => {
                let i = keys.partition_point(|k| *k <= key);
                if let Some((pivot, right)) = self.update(kids[i], key, value)? {
                    keys.insert(i, pivot);
                    kids.insert(i + 1, right);
                    if keys.len() > MAX {
                        let mid = MAX / 2;
                        let r = self.allocate(Page::Branch {
                            keys: keys.split_off(mid + 1),
                            kids: kids.split_off(mid + 1),
                        })?;
                        split = Some((keys.pop().unwrap(), r))
                    }
                } else {
                    return Ok(None);
                }
            }
            _ => return Err(invalid()),
        }
        self.dirty.insert(id, p);
        Ok(split)
    }
    fn put(&mut self, k: u32, v: Option<&str>) -> io::Result<()> {
        if let Some(text) = v
            && serde_json::to_vec(text)?.len() > 140
        {
            return Err(invalid());
        }
        let root = self.header()?.0;
        if let Some((pivot, right)) = self.update(root, k, v)? {
            let root = self.allocate(Page::Branch {
                keys: vec![pivot],
                kids: vec![root, right],
            })?;
            let next = self.header()?.1;
            self.dirty.insert(0, Page::Header { root, next });
        }
        if !self.transaction {
            self.commit()?
        }
        Ok(())
    }
    fn range(&mut self, start: u32, end: u32) -> io::Result<Rows> {
        let (mut id, limit) = self.header()?;
        let mut out = vec![];
        for _ in 0..limit {
            match self.page(id)? {
                Page::Branch { keys, kids } => id = kids[keys.partition_point(|k| *k <= start)],
                Page::Leaf { rows, next } => {
                    for row in rows {
                        if row.0 > end {
                            return Ok(out);
                        }
                        if row.0 >= start {
                            out.push(row)
                        }
                    }
                    if let Some(n) = next {
                        id = n
                    } else {
                        return Ok(out);
                    }
                }
                _ => return Err(invalid()),
            }
        }
        Err(invalid())
    }
    fn command(&mut self, line: &str) -> io::Result<String> {
        let id = |v: &str| v.parse::<u32>().map_err(|_| invalid());
        let parts = line
            .trim()
            .trim_end_matches(';')
            .split_whitespace()
            .collect::<Vec<_>>();
        match parts.as_slice() {
            ["BEGIN"] if !self.transaction => self.transaction = true,
            ["COMMIT"] if self.transaction => self.commit()?,
            ["ROLLBACK"] if self.transaction => {
                self.dirty.clear();
                self.transaction = false
            }
            ["PUT", k, v @ ..] if !v.is_empty() => self.put(id(k)?, Some(&v.join(" ")))?,
            ["DELETE", k] | ["DELETE", "FROM", "items", "WHERE", "id", "=", k] => {
                self.put(id(k)?, None)?
            }
            ["GET", k] | ["SELECT", "*", "FROM", "items", "WHERE", "id", "=", k] => {
                return Ok(serde_json::to_string(&self.range(id(k)?, id(k)?)?)?);
            }
            ["SCAN", a, b]
            | [
                "SELECT",
                "*",
                "FROM",
                "items",
                "WHERE",
                "id",
                "BETWEEN",
                a,
                "AND",
                b,
            ] => return Ok(serde_json::to_string(&self.range(id(a)?, id(b)?)?)?),
            ["EXPLAIN", "GET", k] => {
                id(k)?;
                return Ok("B+ tree point lookup".into());
            }
            ["EXPLAIN", "SCAN", a, b] => {
                id(a)?;
                id(b)?;
                return Ok("B+ tree lower bound + linked leaf scan".into());
            }
            ["STATS"] => {
                return Ok(format!(
                    "pages={} hits={} misses={} dirty={}",
                    self.header()?.1,
                    self.hits,
                    self.misses,
                    self.dirty.len()
                ));
            }
            _ => return Err(invalid()),
        }
        Ok("OK".into())
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn main() -> io::Result<()> {
    let path = std::env::args().nth(1).unwrap_or_else(|| "items.db".into());
    let mut db = Store::open(Path::new(&path))?;
    for line in io::stdin().lock().lines() {
        let line = line?;
        if !line.is_empty() {
            println!("{}", db.command(&line)?)
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn path(n: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "pagesprout-{}-{}-{n}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }
    #[test]
    fn splits_and_reopen() -> io::Result<()> {
        let p = path("split");
        let mut db = Store::open(&p)?;
        db.command("BEGIN")?;
        let mut model = BTreeMap::new();
        for i in 0..5000 {
            let k = (i * 227) % 5003;
            db.put(k, Some(&k.to_string()))?;
            model.insert(k, k.to_string());
        }
        db.commit()?;
        drop(db);
        let mut db = Store::open(&p)?;
        db.command("BEGIN")?;
        for i in (0..5000).step_by(3) {
            db.put(i, None)?;
            model.remove(&i);
        }
        db.commit()?;
        for k in (0..4990).step_by(49) {
            assert_eq!(
                db.range(k, k + 70)?,
                model
                    .range(k..=k + 70)
                    .map(|(k, v)| (*k, v.clone()))
                    .collect::<Rows>()
            );
        }
        assert!(db.cache.len() <= 16);
        drop(db);
        fs::remove_file(p)
    }
    #[test]
    fn recovery_and_rollback() -> io::Result<()> {
        let p = path("replay");
        let mut db = Store::open(&p)?;
        assert!(Store::open(&p).is_err());
        db.command("BEGIN")?;
        db.command("PUT 4 hello world")?;
        db.write_log()?;
        drop(db);
        let mut db = Store::open(&p)?;
        db.command("BEGIN")?;
        db.command("DELETE 4")?;
        assert_eq!(db.command("GET 4")?, "[]");
        db.command("ROLLBACK")?;
        assert_eq!(
            db.command("SELECT * FROM items WHERE id = 4;")?,
            r#"[[4,"hello world"]]"#
        );
        assert!(db.command("BEGIN bad").is_err());
        drop(db);
        fs::remove_file(p)
    }
}

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
fn main() {}
#[test]
fn command_boundaries() -> io::Result<()> {
    let p = tests::path("commands");
    let mut db = Store::open(&p)?;
    db.command("BEGIN")?;
    assert!(db.command("BEGIN").is_err());
    assert!(db.command("PUT 4294967296 overflow").is_err());
    db.command("PUT 0 first")?;
    db.command("PUT 4294967295 last")?;
    db.command("PUT 0 café")?;
    assert!(db.command(&format!("PUT 0 {}", "x".repeat(139))).is_err());
    db.command("COMMIT")?;
    assert_eq!(
        db.command("SELECT * FROM items WHERE id = 0;   ")?,
        r#"[[0,"café"]]"#
    );
    assert_eq!(db.command("SCAN 100 0")?, "[]");
    db.command("DELETE 4294967295")?;
    assert_eq!(db.command("GET 4294967295")?, "[]");
    drop(db);
    fs::remove_file(p)
}
