use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const HISTORY_FILE: &str = "query_history";
const CHUNK: u64 = 4096;
const NEWLINE: u8 = b'\n';

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryStore {
    path: Option<PathBuf>,
    head_offset: u64,
    end_offset: u64,
    entries: Vec<String>,
}

fn unreadable(error: io::Error) -> String {
    format!("クエリ履歴を読めません: {error}")
}

fn unsaved(error: io::Error) -> String {
    format!("クエリ履歴を保存できません: {error}")
}

fn open_existing(path: &Path) -> io::Result<Option<File>> {
    match File::open(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        opened => opened.map(Some),
    }
}

fn read_span(file: &mut File, start: u64, len: u64) -> io::Result<Vec<u8>> {
    let mut buffer = vec![0; len as usize];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut buffer)?;
    Ok(buffer)
}

fn sanitize_line(query: &str) -> String {
    if !query.contains(['\r', '\n']) {
        return query.to_string();
    }
    query
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn line_text(line: &[u8]) -> String {
    let body = line.strip_suffix(&[NEWLINE]).unwrap_or(line);
    String::from_utf8_lossy(body).into_owned()
}

fn body_end(carry: &[u8]) -> usize {
    match carry.last() {
        Some(&NEWLINE) => carry.len() - 1,
        _ => carry.len(),
    }
}

struct ReverseReader<'a> {
    file: &'a mut File,
    cursor: u64,
    carry: Vec<u8>,
}

impl<'a> ReverseReader<'a> {
    fn new(file: &'a mut File, end: u64) -> Self {
        Self {
            file,
            cursor: end,
            carry: Vec::new(),
        }
    }

    fn load_chunk(&mut self) -> io::Result<bool> {
        if self.cursor == 0 {
            return Ok(false);
        }
        let step = CHUNK.min(self.cursor);
        self.cursor -= step;
        let mut chunk = read_span(self.file, self.cursor, step)?;
        chunk.extend_from_slice(&self.carry);
        self.carry = chunk;
        Ok(true)
    }

    fn take_tail(&mut self, start: usize) -> (u64, String) {
        let text = line_text(&self.carry[start..]);
        self.carry.truncate(start);
        (self.cursor + start as u64, text)
    }

    fn split_last_newline(&self) -> Option<usize> {
        let end = body_end(&self.carry);
        self.carry[..end].iter().rposition(|byte| *byte == NEWLINE)
    }

    fn next_line(&mut self) -> io::Result<Option<(u64, String)>> {
        loop {
            if self.carry.is_empty() && !self.load_chunk()? {
                return Ok(None);
            }
            if let Some(nl) = self.split_last_newline() {
                return Ok(Some(self.take_tail(nl + 1)));
            }
            if !self.load_chunk()? {
                return Ok(Some(self.take_tail(0)));
            }
        }
    }
}

impl HistoryStore {
    pub fn open_tail(dir: PathBuf, min_lines: usize) -> Result<Self, String> {
        let path = dir.join(HISTORY_FILE);
        let found = open_existing(&path).map_err(unreadable)?;
        let mut store = Self {
            path: Some(path),
            ..Self::default()
        };
        let Some(mut file) = found else {
            return Ok(store);
        };
        let len = file.metadata().map_err(unreadable)?.len();
        store.head_offset = len;
        store.end_offset = len;
        store.prepend(&mut file, min_lines).map_err(unreadable)?;
        Ok(store)
    }

    pub fn in_memory(initial: &str) -> Self {
        Self {
            entries: vec![initial.to_string()],
            ..Self::default()
        }
    }

    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    pub fn has_older(&self) -> bool {
        self.head_offset > 0
    }

    pub fn from_newest(&self, age: usize) -> Option<&str> {
        let index = self.entries.len().checked_sub(1 + age)?;
        self.entries.get(index).map(String::as_str)
    }

    fn prepend(&mut self, file: &mut File, count: usize) -> io::Result<usize> {
        let mut seen: HashSet<String> = self.entries.iter().cloned().collect();
        let mut reader = ReverseReader::new(file, self.head_offset);
        let mut added = Vec::new();
        let mut next_head = self.head_offset;
        while let Some((line_start, text)) = reader.next_line()? {
            if seen.contains(&text) {
                next_head = line_start;
                continue;
            }
            if added.len() >= count {
                break;
            }
            seen.insert(text.clone());
            added.push(text);
            next_head = line_start;
        }
        let added_len = added.len();
        added.reverse();
        self.head_offset = next_head;
        self.entries.splice(0..0, added);
        Ok(added_len)
    }

    pub fn ensure_loaded(&mut self, min_entries: usize) -> Result<(), String> {
        if self.entries.len() > min_entries || !self.has_older() {
            return Ok(());
        }
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        let need = min_entries.saturating_sub(self.entries.len());
        let mut file = File::open(path).map_err(unreadable)?;
        self.prepend(&mut file, need).map_err(unreadable)?;
        Ok(())
    }

    fn write_line(&self, query: &str) -> io::Result<u64> {
        let end = self.end_offset;
        let line_len = query.len() as u64 + 1;
        let Some(path) = &self.path else {
            return Ok(end + line_len);
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        let need_nl = end > 0 && read_span(&mut file, end - 1, 1)? != [NEWLINE];
        file.set_len(end)?;
        file.seek(SeekFrom::Start(end))?;
        let mut prefix = 0;
        if need_nl {
            file.write_all(&[NEWLINE])?;
            prefix = 1;
        }
        file.write_all(format!("{query}\n").as_bytes())?;
        Ok(end + prefix + line_len)
    }

    pub fn append(&mut self, query: &str) -> Result<usize, String> {
        let query = sanitize_line(query);
        if self.entries.last().is_some_and(|last| *last == query) {
            return Ok(self.entries.len() - 1);
        }
        let end = self.write_line(&query).map_err(unsaved)?;
        self.end_offset = end;
        if let Some(old) = self.entries.iter().position(|item| *item == query) {
            self.entries.remove(old);
        }
        self.entries.push(query);
        Ok(self.entries.len() - 1)
    }
}
