#![allow(dead_code)]

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IniError {
    #[error("File I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("Invalid INI line at {line_number}: {content}")]
    InvalidLine { line_number: usize, content: String },
    #[error("Invalid INI entry '{entry}': {reason}")]
    InvalidEntry { entry: String, reason: String },
    #[error("Failed to parse [{section}] {key} with value '{value}': {reason}")]
    ParseValue {
        section: String,
        key: String,
        value: String,
        reason: String,
    },
    #[error("No file path is associated with this INI document")]
    MissingPath,
}

#[derive(Debug, Clone, Default)]
struct IniSection {
    name: String,
    entries: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct IniFile {
    path: Option<PathBuf>,
    sections: Vec<IniSection>,
}

impl IniFile {
    /// Creates an empty INI document that will be saved to `path`.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: Some(path.into()),
            sections: Vec::new(),
        }
    }

    /// Loads and parses an INI file from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, IniError> {
        let path = path.as_ref();
        let content = fs::read_to_string(path)?;
        let mut ini = Self::parse(&content)?;
        ini.path = Some(path.to_path_buf());
        Ok(ini)
    }

    /// Parses INI content. Blank lines and lines beginning with `;` or `#` are ignored.
    pub fn parse(content: &str) -> Result<Self, IniError> {
        let mut ini = Self::default();
        let mut current_section = String::new();

        for (index, raw_line) in content.lines().enumerate() {
            let line_number = index + 1;
            let line = if line_number == 1 {
                raw_line.strip_prefix('\u{feff}').unwrap_or(raw_line).trim()
            } else {
                raw_line.trim()
            };

            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }

            if line.starts_with('[') {
                if !line.ends_with(']') {
                    return Err(IniError::InvalidLine {
                        line_number,
                        content: raw_line.to_string(),
                    });
                }

                current_section = line[1..line.len() - 1].trim().to_string();
                if current_section.is_empty() {
                    return Err(IniError::InvalidLine {
                        line_number,
                        content: raw_line.to_string(),
                    });
                }
                ini.ensure_section(&current_section);
                continue;
            }

            let Some((raw_key, raw_value)) = line.split_once('=') else {
                return Err(IniError::InvalidLine {
                    line_number,
                    content: raw_line.to_string(),
                });
            };
            let key = raw_key.trim();
            if key.is_empty() {
                return Err(IniError::InvalidLine {
                    line_number,
                    content: raw_line.to_string(),
                });
            }

            ini.set_in_section(&current_section, key, raw_value.trim());
        }

        Ok(ini)
    }

    /// Returns a string value from the given section and key.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.sections
            .iter()
            .find(|candidate| candidate.name == section)?
            .entries
            .iter()
            .find(|(candidate, _)| candidate == key)
            .map(|(_, value)| value.as_str())
    }

    /// Returns a value parsed into `T`, or `None` if the key does not exist.
    pub fn get_as<T>(&self, section: &str, key: &str) -> Result<Option<T>, IniError>
    where
        T: FromStr,
        T::Err: fmt::Display,
    {
        let Some(value) = self.get(section, key) else {
            return Ok(None);
        };

        value
            .parse::<T>()
            .map(Some)
            .map_err(|error| IniError::ParseValue {
                section: section.to_string(),
                key: key.to_string(),
                value: value.to_string(),
                reason: error.to_string(),
            })
    }

    /// Adds or updates a value in memory.
    pub fn set(
        &mut self,
        section: impl Into<String>,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> Result<(), IniError> {
        let section = section.into();
        let trimmed_section = section.trim().to_string();
        let key = key.into();
        let trimmed_key = key.trim().to_string();
        let value = value.into();
        let trimmed_value = value.trim().to_string();

        if section
            .chars()
            .any(|character| matches!(character, '\n' | '\r'))
        {
            return Err(IniError::InvalidEntry {
                entry: section,
                reason: "section names cannot contain line breaks".to_string(),
            });
        }
        if !section.is_empty() && trimmed_section.is_empty() {
            return Err(IniError::InvalidEntry {
                entry: section,
                reason: "section name cannot be empty".to_string(),
            });
        }
        if trimmed_key.is_empty()
            || key
                .chars()
                .any(|character| matches!(character, '=' | '\n' | '\r'))
        {
            return Err(IniError::InvalidEntry {
                entry: key,
                reason: "key must be non-empty and cannot contain '=' or line breaks".to_string(),
            });
        }
        if value
            .chars()
            .any(|character| matches!(character, '\n' | '\r'))
        {
            return Err(IniError::InvalidEntry {
                entry: trimmed_key,
                reason: "values cannot contain line breaks".to_string(),
            });
        }

        self.set_in_section(&trimmed_section, &trimmed_key, &trimmed_value);
        Ok(())
    }

    /// Removes a key from a section and returns whether it existed.
    pub fn remove(&mut self, section: &str, key: &str) -> bool {
        let Some(section) = self
            .sections
            .iter_mut()
            .find(|candidate| candidate.name == section)
        else {
            return false;
        };

        let Some(index) = section
            .entries
            .iter()
            .position(|(candidate, _)| candidate == key)
        else {
            return false;
        };

        section.entries.remove(index);
        true
    }

    /// Returns section names in their original order.
    pub fn sections(&self) -> impl Iterator<Item = &str> {
        self.sections
            .iter()
            .filter(|section| !section.name.is_empty())
            .map(|section| section.name.as_str())
    }

    /// Renders the document, preserving section and key order.
    pub fn render(&self) -> String {
        let mut output = String::new();
        let mut has_content = false;

        for section in &self.sections {
            if section.entries.is_empty() {
                continue;
            }

            if has_content {
                output.push('\n');
            }
            if !section.name.is_empty() {
                output.push('[');
                output.push_str(&section.name);
                output.push_str("]\n");
            }

            for (key, value) in &section.entries {
                output.push_str(key);
                output.push('=');
                output.push_str(value);
                output.push('\n');
            }
            has_content = true;
        }

        output
    }

    /// Writes the document to the path associated with this instance.
    pub fn save(&self) -> Result<(), IniError> {
        let path = self.path.as_deref().ok_or(IniError::MissingPath)?;
        self.save_to(path)
    }

    /// Writes the document to `path`.
    pub fn save_to(&self, path: impl AsRef<Path>) -> Result<(), IniError> {
        fs::write(path, self.render())?;
        Ok(())
    }

    fn ensure_section(&mut self, name: &str) -> &mut IniSection {
        if let Some(index) = self
            .sections
            .iter()
            .position(|section| section.name == name)
        {
            return &mut self.sections[index];
        }

        self.sections.push(IniSection {
            name: name.to_string(),
            entries: Vec::new(),
        });
        self.sections.last_mut().expect("section was just inserted")
    }

    fn set_in_section(&mut self, section: &str, key: &str, value: &str) {
        let section = self.ensure_section(section);
        if let Some((_, existing_value)) = section
            .entries
            .iter_mut()
            .find(|(candidate, _)| candidate == key)
        {
            *existing_value = value.to_string();
        } else {
            section.entries.push((key.to_string(), value.to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{IniError, IniFile};

    #[test]
    fn parses_sections_and_preserves_order_when_rendering() {
        let ini = IniFile::parse(
            "\u{feff}; settings\nroot=value\n[server]\nport=8080\nname=example=host\n[client]\nenabled=true\n",
        )
        .unwrap();

        assert_eq!(ini.get("", "root"), Some("value"));
        assert_eq!(ini.get("server", "name"), Some("example=host"));
        assert_eq!(
            ini.render(),
            "root=value\n\n[server]\nport=8080\nname=example=host\n\n[client]\nenabled=true\n"
        );
    }

    #[test]
    fn updates_removes_and_parses_typed_values() {
        let mut ini = IniFile::parse("[server]\nport=8080\n").unwrap();
        assert_eq!(ini.get_as::<u16>("server", "port").unwrap(), Some(8080));
        ini.set("server", "port", "9090").unwrap();
        assert_eq!(ini.get("server", "port"), Some("9090"));
        assert!(ini.remove("server", "port"));
        assert_eq!(ini.get("server", "port"), None);
    }

    #[test]
    fn reports_malformed_lines_and_invalid_typed_values() {
        assert!(matches!(
            IniFile::parse("[server]\nmissing separator\n"),
            Err(IniError::InvalidLine { line_number: 2, .. })
        ));

        let ini = IniFile::parse("[server]\nport=not-a-number\n").unwrap();
        assert!(matches!(
            ini.get_as::<u16>("server", "port"),
            Err(IniError::ParseValue { .. })
        ));
    }

    #[test]
    fn rejects_values_that_cannot_round_trip() {
        let mut ini = IniFile::default();
        assert!(matches!(
            ini.set("server", "motd", "first line\nsecond line"),
            Err(IniError::InvalidEntry { .. })
        ));
    }

    #[test]
    fn saves_and_loads_a_file() {
        let path =
            std::env::temp_dir().join(format!("ini-manager-{}-roundtrip.ini", std::process::id()));
        let mut ini = IniFile::new(&path);
        ini.set("server", "port", "8080").unwrap();
        ini.save().unwrap();

        let loaded = IniFile::load(&path).unwrap();
        assert_eq!(loaded.get_as::<u16>("server", "port").unwrap(), Some(8080));
        std::fs::remove_file(path).unwrap();
    }
}
