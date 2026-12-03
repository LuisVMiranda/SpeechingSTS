use serde::{Deserialize, Serialize};

pub const MAX_NAME_CHARS: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    #[default]
    Personal,
    Off,
    Saved(usize),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Profiles {
    selection: Selection,
    saved: Vec<Profile>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Profile {
    name: String,
    instructions: String,
}

impl Profiles {
    pub fn selection(&self) -> Selection {
        match self.selection {
            Selection::Saved(index) if index >= self.saved.len() => Selection::Personal,
            current => current,
        }
    }

    pub fn select(&mut self, selection: Selection) {
        self.selection = selection;
    }

    pub fn names(&self) -> impl ExactSizeIterator<Item = &str> {
        self.saved.iter().map(|profile| profile.name.as_str())
    }

    pub fn selected_name(&self) -> Option<&str> {
        let Selection::Saved(index) = self.selection() else {
            return None;
        };
        Some(&self.saved[index].name)
    }

    pub fn text<'a>(&'a self, personal: &'a str) -> &'a str {
        match self.selection() {
            Selection::Personal => personal,
            Selection::Off => "",
            Selection::Saved(index) => &self.saved[index].instructions,
        }
    }

    pub fn editable_text<'a>(&'a mut self, personal: &'a mut String) -> Option<&'a mut String> {
        match self.selection() {
            Selection::Personal => Some(personal),
            Selection::Off => None,
            Selection::Saved(index) => Some(&mut self.saved[index].instructions),
        }
    }

    pub fn create(&mut self, name: &str, instructions: String) -> Result<(), &'static str> {
        let name = self.valid_name(name, None)?;
        self.saved.push(Profile { name, instructions });
        self.selection = Selection::Saved(self.saved.len() - 1);
        Ok(())
    }

    pub fn rename_selected(&mut self, name: &str) -> Result<(), &'static str> {
        let Selection::Saved(index) = self.selection() else {
            return Err("Choose a saved instruction profile.");
        };
        self.saved[index].name = self.valid_name(name, Some(index))?;
        Ok(())
    }

    pub fn delete_selected(&mut self) {
        if let Selection::Saved(index) = self.selection() {
            self.saved.remove(index);
            self.selection = Selection::Personal;
        }
    }

    fn valid_name(&self, name: &str, except: Option<usize>) -> Result<String, &'static str> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a profile name.");
        }
        if name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
            return Err("Use a single line of up to 64 characters.");
        }
        let folded = name.to_lowercase();
        if self
            .saved
            .iter()
            .enumerate()
            .any(|(index, profile)| Some(index) != except && profile.name.to_lowercase() == folded)
        {
            return Err("An instruction profile already uses this name.");
        }
        Ok(name.to_owned())
    }
}
