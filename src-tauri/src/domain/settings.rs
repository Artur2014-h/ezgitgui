#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    En,
    Ru,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePreference {
    Light,
    Dark,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMode {
    Simple,
    Advanced,
}

/// Persisted application settings domain model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub locale: Locale,
    pub theme: ThemePreference,
    pub mode: AppMode,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            locale: Locale::En,
            theme: ThemePreference::System,
            mode: AppMode::Simple,
        }
    }
}

impl AppSettings {
    /// Domain-level invariant check. All current values are closed enums, but
    /// keeping construction/validation explicit prevents future fields from
    /// bypassing validation.
    pub fn validate(&self) -> Result<(), SettingsValidationError> {
        if !matches!(self.locale, Locale::En | Locale::Ru)
            || !matches!(
                self.theme,
                ThemePreference::Light | ThemePreference::Dark | ThemePreference::System
            )
            || !matches!(self.mode, AppMode::Simple | AppMode::Advanced)
        {
            return Err(SettingsValidationError("invalid settings value"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsValidationError(pub &'static str);

impl std::fmt::Display for SettingsValidationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for SettingsValidationError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_validation_accepts_all_supported_values() {
        let defaults = AppSettings::default();
        assert!(defaults.validate().is_ok());
        let settings = AppSettings {
            locale: Locale::Ru,
            theme: ThemePreference::Dark,
            mode: AppMode::Advanced,
        };
        assert!(settings.validate().is_ok());
    }
}
