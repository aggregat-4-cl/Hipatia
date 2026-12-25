// Arena: flat, contiguous, index-addressed storage (SoA friendly).
// All indices in hipatia are u32.

pub struct Arena<T> {
    data: Vec<T>,
}

impl<T> Arena<T> {
    pub fn new() -> Self {
        Arena { data: Vec::new() }
    }
    pub fn push(&mut self, v: T) -> u32 {
        self.data.push(v);
        (self.data.len() - 1) as u32
    }
    pub fn get(&self, i: u32) -> &T {
        &self.data[i as usize]
    }
    pub fn len(&self) -> u32 {
        self.data.len() as u32
    }
}

pub struct SymTab {
    names: Vec<String>,
    index: std::collections::HashMap<String, u32>,
}

impl SymTab {
    pub fn new() -> Self {
        SymTab { names: Vec::new(), index: std::collections::HashMap::new() }
    }
    pub fn intern(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.index.get(s) { return i; }
        self.index.insert(s.to_string(), self.names.len() as u32);
        self.names.push(s.to_string());
        (self.names.len() - 1) as u32
    }
    pub fn get(&self, i: u32) -> &str {
        &self.names[i as usize]
    }
}
