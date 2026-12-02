#[derive(Debug, Clone, Default)]
pub struct NavigationHistory {
    entries: Vec<String>,
    cursor: Option<usize>,
}

impl NavigationHistory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, url: String) {
        if let Some(idx) = self.cursor {
            if self.entries.get(idx).map(String::as_str) == Some(url.as_str()) {
                return;
            }
            self.entries.truncate(idx + 1);
        }
        self.entries.push(url);
        self.cursor = Some(self.entries.len() - 1);
    }

    pub fn reset(&mut self, url: String) {
        self.entries.clear();
        self.entries.push(url);
        self.cursor = Some(0);
    }

    pub fn current(&self) -> Option<&str> {
        self.cursor
            .and_then(|idx| self.entries.get(idx))
            .map(String::as_str)
    }

    pub fn can_go_back(&self) -> bool {
        matches!(self.cursor, Some(idx) if idx > 0)
    }

    pub fn can_go_forward(&self) -> bool {
        matches!(self.cursor, Some(idx) if idx + 1 < self.entries.len())
    }

    pub fn go_back(&mut self) -> Option<&str> {
        if let Some(idx) = self.cursor
            && idx > 0
        {
            self.cursor = Some(idx - 1);
            return self.current();
        }
        None
    }

    pub fn go_forward(&mut self) -> Option<&str> {
        if let Some(idx) = self.cursor
            && idx + 1 < self.entries.len()
        {
            self.cursor = Some(idx + 1);
            return self.current();
        }
        None
    }

    pub fn depth(&self) -> (usize, usize) {
        match self.cursor {
            Some(idx) => (idx + 1, self.entries.len()),
            None => (0, 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::NavigationHistory;

    #[test]
    fn navigates_back_forward_and_truncates_on_new_branch() {
        let mut history = NavigationHistory::new();
        history.reset("https://a.example".into());
        history.push("https://b.example".into());
        history.push("https://c.example".into());

        assert_eq!(history.depth(), (3, 3));
        assert_eq!(history.go_back(), Some("https://b.example"));
        assert_eq!(history.go_back(), Some("https://a.example"));
        assert_eq!(history.go_back(), None);
        assert_eq!(history.go_forward(), Some("https://b.example"));

        history.push("https://d.example".into());
        assert!(!history.can_go_forward());
        assert_eq!(history.depth(), (3, 3));
        assert_eq!(history.current(), Some("https://d.example"));
    }
}
