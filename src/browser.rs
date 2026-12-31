// The demo uses the same parser, tree and page encoding with a volatile backing store.
use super::*;
use serde_json::json;
use std::cell::RefCell;
impl Store {
    fn memory() -> Self {
        let mut store = Self {
            file: io::Cursor::new(Vec::new()),
            dirty: Changes::from([
                (0, Page::Header { root: 1, next: 2 }),
                (
                    1,
                    Page::Leaf {
                        rows: vec![],
                        next: None,
                    },
                ),
            ]),
            cache: VecDeque::new(),
            hits: 0,
            misses: 0,
            transaction: false,
        };
        store.commit().expect("empty pages fit");
        store
    }
    pub(super) fn commit(&mut self) -> io::Result<()> {
        for (id, page) in &self.dirty {
            self.file.set_position(*id * BLOCK as u64);
            self.file.write_all(&encode(page)?)?;
        }
        self.cache.retain(|(id, _)| !self.dirty.contains_key(id));
        self.dirty.clear();
        self.transaction = false;
        Ok(())
    }
    fn run(&mut self, line: &str) -> io::Result<serde_json::Value> {
        let result = self.command(line)?;
        let (root, next) = self.header()?;
        // Reading the map should not change cache state or diagnostics.
        let mut pages = Vec::new();
        for id in 1..next {
            let page = if let Some(p) = self.dirty.get(&id) {
                p.clone()
            } else {
                let i = id as usize * BLOCK;
                let buf = &self.file.get_ref()[i..i + BLOCK];
                let len = u16::from_le_bytes([buf[0], buf[1]]) as usize;
                serde_json::from_slice(&buf[2..2 + len])?
            };
            pages.push(page);
        }
        Ok(
            json!({"result":result,"root":root,"pages":pages,"transaction":self.transaction,"dirty":self.dirty.keys().collect::<Vec<_>>() }),
        )
    }
}
thread_local! {
    static DB:RefCell<Store>=RefCell::new(Store::memory());
    static INPUT:RefCell<[u8;1024]>=const {RefCell::new([0;1024])};
    static OUTPUT:RefCell<Vec<u8>>=const {RefCell::new(Vec::new())};
}
#[unsafe(no_mangle)]
pub extern "C" fn input_ptr() -> *mut u8 {
    INPUT.with_borrow_mut(|buf| buf.as_mut_ptr())
}
#[unsafe(no_mangle)]
pub extern "C" fn execute(size: usize) -> usize {
    let value = INPUT
        .with_borrow(|buf| {
            let line =
                std::str::from_utf8(buf.get(..size).ok_or_else(invalid)?).map_err(|_| invalid())?;
            DB.with_borrow_mut(|db| db.run(line))
        })
        .unwrap_or_else(|_| json!({"error":true}));
    OUTPUT.with_borrow_mut(|v| {
        *v = value.to_string().into_bytes();
        v.len()
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn output_ptr() -> *const u8 {
    OUTPUT.with_borrow(|v| v.as_ptr())
}
