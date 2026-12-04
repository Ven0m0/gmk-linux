//! TOML configuration: schema, defaults, loading, and validation.
//!
//! The schema is versioned and deliberately small. Validation happens once at
//! startup so the input hot path never has to re-check configuration values.
//! Everything here is host-independent and unit-tested without hardware.

use std::env;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::bindings::{BindingConfig, BindingSource, BindingTarget, ButtonInput, GamepadButton, JoystickInput};
use crate::keys::Key;
use crate::mapping::keyboard::KeyboardKeys;
use crate::mapping::stick::{ResponseCurve, StickSettings};
use crate::usb::{self, DeviceSelector, VENDOR_ID};

/// Supported configuration schema version.
pub const CONFIG_VERSION: u32 = 1;

/// Default radial deadzone.
pub const DEFAULT_DEADZONE: f64 = 0.10;

/// Default Snap-76 intensity, reserved for a future implementation.
pub const DEFAULT_SNAP76_INTENSITY: u32 = 20;

/// `uinput` names are limited to 80 bytes including the terminating NUL, and
/// the `evdev` builder additionally asserts that one byte stays free.
pub const MAX_OUTPUT_NAME_BYTES: usize = 78;

/// Maximum accepted absolute rotation.
pub const MAX_ROTATION_DEG: f64 = 360.0;

/// Top-level configuration document.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    #[serde(default)]
    pub device: DeviceConfig,
    #[serde(default)]
    pub output: OutputConfig,
    #[serde(default)]
    pub stick: StickConfig,
    #[serde(default)]
    pub keyboard: KeyboardConfig,
    /// Optional explicit bindings. An empty list selects the built-in mapping
    /// for the configured output mode.
    #[serde(default)]
    pub bindings: Vec<BindingConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            device: DeviceConfig::default(),
            output: OutputConfig::default(),
            stick: StickConfig::default(),
            keyboard: KeyboardConfig::default(),
            bindings: Vec::new(),
        }
    }
}

impl Config {
    /// Parses and validates a configuration document.
    pub fn from_toml(text: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text).map_err(|source| ConfigError::Parse { source })?;
        config.validate()?;
        Ok(config)
    }

    /// Reads and validates a configuration file.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_toml(&text)
    }

    /// Loads an explicit path, or the default path when it exists. A missing
    /// default file yields built-in defaults; a missing explicit file is an
    /// error.
    pub fn load_or_default(path: Option<&Path>) -> Result<Self, ConfigError> {
        if let Some(path) = path {
            return Self::load(path);
        }

        match default_config_path() {
            Some(path) if path.exists() => Self::load(&path),
            _ => Ok(Self::default()),
        }
    }

    /// Validates cross-field constraints that serde cannot express.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.version != CONFIG_VERSION {
            return Err(ConfigError::Invalid(format!(
                "unsupported configuration version {}; this build supports version {CONFIG_VERSION}",
                self.version
            )));
        }

        if let Some(product_id) = self.device.product_id
            && usb::supported_device(product_id).is_none()
        {
            return Err(ConfigError::Invalid(format!(
                "device.product_id {product_id:#06x} is not supported; expected 0x5750 or 0x5751"
            )));
        }

        validate_output_name("output.name", self.output.name.as_deref())?;
        validate_output_name("output.keyboard_name", self.output.keyboard_name.as_deref())?;

        if !self.stick.rotation_deg.is_finite()
            || !(-MAX_ROTATION_DEG..=MAX_ROTATION_DEG).contains(&self.stick.rotation_deg)
        {
            return Err(ConfigError::Invalid(format!(
                "stick.rotation_deg must be finite and within -{MAX_ROTATION_DEG}..={MAX_ROTATION_DEG}, got {}",
                self.stick.rotation_deg
            )));
        }

        if !self.stick.deadzone.is_finite() || !(0.0..=1.0).contains(&self.stick.deadzone) {
            return Err(ConfigError::Invalid(format!(
                "stick.deadzone must be finite and within 0.0..=1.0, got {}",
                self.stick.deadzone
            )));
        }

        if self.stick.snap76_intensity > 100 {
            return Err(ConfigError::Invalid(format!(
                "stick.snap76_intensity must be within 0..=100, got {}",
                self.stick.snap76_intensity
            )));
        }

        if let Some((key, _)) = self.keyboard.keys().duplicate_pair() {
            return Err(ConfigError::Invalid(format!(
                "keyboard keys must be distinct; '{key}' is configured more than once"
            )));
        }

        crate::bindings::validate(&self.bindings).map_err(ConfigError::Invalid)?;

        Ok(())
    }

    /// The validated primary output name, or a mode-specific default.
    pub fn output_name(&self) -> &str {
        match self.output.mode {
            OutputMode::Gamepad => self.gamepad_name(),
            OutputMode::Keyboard => self.keyboard_name(),
            OutputMode::Both => self.output.name.as_deref().unwrap_or("GMK Virtual Gamepad + Keyboard"),
        }
    }

    /// Name for the gamepad device in gamepad and both modes.
    pub fn gamepad_name(&self) -> &str {
        match self.output.mode {
            OutputMode::Gamepad | OutputMode::Both => self.output.name.as_deref().unwrap_or("GMK Virtual Gamepad"),
            OutputMode::Keyboard => "GMK Virtual Gamepad",
        }
    }

    /// Name for the keyboard device in keyboard and both modes.
    pub fn keyboard_name(&self) -> &str {
        match self.output.mode {
            OutputMode::Keyboard => self.output.name.as_deref().unwrap_or("GMK Virtual Keyboard"),
            OutputMode::Both => self.output.keyboard_name.as_deref().unwrap_or("GMK Virtual Keyboard"),
            OutputMode::Gamepad => "GMK Virtual Keyboard",
        }
    }

    /// Returns explicit bindings, or the built-in mapping for the output mode.
    ///
    /// The L3 input and output are omitted when the attached model does not
    /// have a stick click.
    pub fn bindings(&self, has_l3: bool) -> Vec<BindingConfig> {
        if !self.bindings.is_empty() {
            return self.bindings.clone();
        }

        let mut bindings = Vec::new();
        if matches!(self.output.mode, OutputMode::Gamepad | OutputMode::Both) {
            self.push_gamepad_defaults(&mut bindings, has_l3);
        }
        if matches!(self.output.mode, OutputMode::Keyboard | OutputMode::Both) {
            self.push_keyboard_defaults(&mut bindings, has_l3);
        }
        bindings
    }

    fn default_joystick_source(&self) -> BindingSource {
        let settings = self.stick.settings();
        BindingSource::Joystick {
            joystick: JoystickInput::Left,
            axis: None,
            rotation_deg: settings.rotation_deg,
            deadzone: settings.deadzone,
            response: settings.response,
            snap76: settings.snap76,
            snap76_intensity: settings.snap76_intensity,
            invert_x: settings.invert_x,
            invert_y: settings.invert_y,
        }
    }

    fn push_gamepad_defaults(&self, bindings: &mut Vec<BindingConfig>, has_l3: bool) {
        bindings.push(BindingConfig {
            source: self.default_joystick_source(),
            target: BindingTarget::Joystick {
                joystick: JoystickInput::Left,
            },
        });
        bindings.push(BindingConfig {
            source: BindingSource::Button { button: ButtonInput::A },
            target: BindingTarget::Button {
                button: GamepadButton::A,
            },
        });
        if has_l3 {
            bindings.push(BindingConfig {
                source: BindingSource::Button {
                    button: ButtonInput::LeftThumb,
                },
                target: BindingTarget::Button {
                    button: GamepadButton::LeftThumb,
                },
            });
        }
    }

    fn push_keyboard_defaults(&self, bindings: &mut Vec<BindingConfig>, has_l3: bool) {
        bindings.push(BindingConfig {
            source: self.default_joystick_source(),
            target: BindingTarget::Directions {
                left: self.keyboard.left,
                up: self.keyboard.up,
                right: self.keyboard.right,
                down: self.keyboard.down,
            },
        });
        bindings.push(BindingConfig {
            source: BindingSource::Button { button: ButtonInput::A },
            target: BindingTarget::Keyboard {
                keys: vec![self.keyboard.button_a],
            },
        });
        if has_l3 {
            bindings.push(BindingConfig {
                source: BindingSource::Button {
                    button: ButtonInput::LeftThumb,
                },
                target: BindingTarget::Keyboard {
                    keys: vec![self.keyboard.button_l3],
                },
            });
        }
    }

    /// Rejects explicit targets the attached model cannot produce.
    pub fn validate_for_device(&self, has_l3: bool) -> Result<(), ConfigError> {
        if has_l3 {
            return Ok(());
        }

        for (index, binding) in self.bindings.iter().enumerate() {
            if matches!(
                binding.target,
                BindingTarget::Button {
                    button: GamepadButton::LeftThumb
                }
            ) {
                return Err(ConfigError::Invalid(format!(
                    "bindings[{index}] targets left_thumb, but this model has no L3 stick click"
                )));
            }
        }
        Ok(())
    }

    /// The configured selector, if a product ID was set.
    pub fn device_selector(&self) -> Option<DeviceSelector> {
        self.device
            .product_id
            .map(|product_id| DeviceSelector::new(VENDOR_ID, product_id))
    }

    /// Resolves the product ID to use.
    ///
    /// A configured ID wins when the attached set is empty (discovery reports
    /// the absence separately) or contains it. An omitted ID requires exactly
    /// one attached supported device.
    pub fn resolve_product_id(&self, attached: &[u16]) -> Result<u16, ConfigError> {
        if let Some(product_id) = self.device.product_id {
            if !attached.is_empty() && !attached.contains(&product_id) {
                return Err(ConfigError::Invalid(format!(
                    "configured product ID {product_id:#06x} is not attached"
                )));
            }
            return Ok(product_id);
        }

        match attached {
            [product_id] => Ok(*product_id),
            [] => Err(ConfigError::Invalid(
                "no supported GMK device is attached; expected 0483:5750 or 0483:5751".to_string(),
            )),
            _ => Err(ConfigError::Invalid(format!(
                "{} supported devices are attached; set device.product_id to choose one",
                attached.len()
            ))),
        }
    }
}

/// Device selection section.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeviceConfig {
    /// Product ID as a decimal or `0x`-prefixed TOML integer. Optional when
    /// exactly one supported device is attached.
    #[serde(default)]
    pub product_id: Option<u16>,
}

/// Output mode.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OutputMode {
    #[default]
    Gamepad,
    Keyboard,
    Both,
}

/// Output section.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OutputConfig {
    #[serde(default)]
    pub mode: OutputMode,
    #[serde(default)]
    pub name: Option<String>,
    /// Keyboard device name in `both` mode. `name` remains the gamepad name.
    #[serde(default)]
    pub keyboard_name: Option<String>,
}

/// Stick processing section.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StickConfig {
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default = "default_deadzone")]
    pub deadzone: f64,
    #[serde(default)]
    pub response: ResponseCurve,
    #[serde(default)]
    pub snap76: bool,
    #[serde(default = "default_snap76_intensity")]
    pub snap76_intensity: u32,
    #[serde(default)]
    pub invert_x: bool,
    #[serde(default)]
    pub invert_y: bool,
}

impl Default for StickConfig {
    fn default() -> Self {
        Self {
            rotation_deg: 0.0,
            deadzone: DEFAULT_DEADZONE,
            response: ResponseCurve::Linear,
            snap76: false,
            snap76_intensity: DEFAULT_SNAP76_INTENSITY,
            invert_x: false,
            invert_y: false,
        }
    }
}

impl StickConfig {
    /// Converts the validated configuration into mapper settings.
    pub fn settings(&self) -> StickSettings {
        StickSettings {
            rotation_deg: self.rotation_deg,
            deadzone: self.deadzone,
            response: self.response,
            snap76: self.snap76,
            snap76_intensity: self.snap76_intensity,
            invert_x: self.invert_x,
            invert_y: self.invert_y,
        }
    }
}

/// Keyboard mapping section. Defaults to WASD plus Space and Left Shift.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct KeyboardConfig {
    #[serde(default = "default_left")]
    pub left: Key,
    #[serde(default = "default_up")]
    pub up: Key,
    #[serde(default = "default_right")]
    pub right: Key,
    #[serde(default = "default_down")]
    pub down: Key,
    #[serde(default = "default_button_a")]
    pub button_a: Key,
    #[serde(default = "default_button_l3")]
    pub button_l3: Key,
}

impl Default for KeyboardConfig {
    fn default() -> Self {
        Self {
            left: default_left(),
            up: default_up(),
            right: default_right(),
            down: default_down(),
            button_a: default_button_a(),
            button_l3: default_button_l3(),
        }
    }
}

impl KeyboardConfig {
    pub const fn keys(&self) -> KeyboardKeys {
        KeyboardKeys {
            left: self.left,
            up: self.up,
            right: self.right,
            down: self.down,
            button_a: self.button_a,
            button_l3: self.button_l3,
        }
    }
}

const fn default_left() -> Key {
    Key::A
}

const fn default_up() -> Key {
    Key::W
}

const fn default_right() -> Key {
    Key::D
}

const fn default_down() -> Key {
    Key::S
}

const fn default_button_a() -> Key {
    Key::SPACE
}

const fn default_button_l3() -> Key {
    Key::LEFTSHIFT
}

const fn default_deadzone() -> f64 {
    DEFAULT_DEADZONE
}

const fn default_snap76_intensity() -> u32 {
    DEFAULT_SNAP76_INTENSITY
}

fn validate_output_name(field: &str, name: Option<&str>) -> Result<(), ConfigError> {
    let Some(name) = name else {
        return Ok(());
    };
    if name.trim().is_empty() {
        return Err(ConfigError::Invalid(format!("{field} must not be empty")));
    }
    if name.len() > MAX_OUTPUT_NAME_BYTES {
        return Err(ConfigError::Invalid(format!(
            "{field} must be at most {MAX_OUTPUT_NAME_BYTES} bytes, got {}",
            name.len()
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(ConfigError::Invalid(format!(
            "{field} must not contain control characters"
        )));
    }
    Ok(())
}

/// The default configuration path: `$XDG_CONFIG_HOME/gmk-linux/config.toml`,
/// falling back to `$HOME/.config/gmk-linux/config.toml`.
pub fn default_config_path() -> Option<PathBuf> {
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(xdg).join("gmk-linux").join("config.toml"));
    }

    env::var_os("HOME").filter(|value| !value.is_empty()).map(|home| {
        PathBuf::from(home)
            .join(".config")
            .join("gmk-linux")
            .join("config.toml")
    })
}

/// Reasons configuration loading or validation failed.
#[derive(Debug)]
pub enum ConfigError {
    /// The file could not be read.
    Read { path: PathBuf, source: io::Error },
    /// The document was not valid TOML for the schema.
    Parse { source: toml::de::Error },
    /// The document parsed but violated a semantic constraint.
    Invalid(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => {
                write!(f, "failed to read configuration {}: {source}", path.display())
            }
            Self::Parse { source } => write!(f, "invalid configuration: {source}"),
            Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl Error for ConfigError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::Parse { source } => Some(source),
            Self::Invalid(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = "version = 1\n";

    const FULL: &str = r#"
version = 1

[device]
product_id = 0x5750

[output]
mode = "keyboard"
name = "Test Keyboard"

[stick]
rotation_deg = 90.0
deadzone = 0.2
response = "cubic"
snap76 = false
snap76_intensity = 30
invert_x = true
invert_y = true

[keyboard]
left = "KEY_LEFT"
up = "KEY_UP"
right = "KEY_RIGHT"
down = "KEY_DOWN"
button_a = "KEY_ENTER"
button_l3 = "KEY_LEFTSHIFT"
"#;

    fn invalid(text: &str) -> String {
        match Config::from_toml(text) {
            Err(ConfigError::Invalid(message)) => message,
            other => panic!("expected Invalid, got {other:?}"),
        }
    }

    #[test]
    fn parses_the_full_shape() {
        let config = Config::from_toml(FULL).expect("full config should parse");
        assert_eq!(config.version, 1);
        assert_eq!(config.device.product_id, Some(0x5750));
        assert_eq!(config.output.mode, OutputMode::Keyboard);
        assert_eq!(config.output_name(), "Test Keyboard");
        assert_eq!(config.stick.rotation_deg, 90.0);
        assert_eq!(config.stick.deadzone, 0.2);
        assert_eq!(config.stick.response, ResponseCurve::Cubic);
        assert_eq!(config.keyboard.left, Key::from_name("KEY_LEFT").expect("left"));
        assert_eq!(config.keyboard.button_a, Key::from_name("KEY_ENTER").expect("enter"));
    }

    #[test]
    fn the_example_file_is_valid() {
        let config =
            Config::from_toml(include_str!("../config.example.toml")).expect("config.example.toml should validate");
        assert_eq!(config.version, CONFIG_VERSION);
    }

    #[test]
    fn omitted_sections_use_documented_defaults() {
        let config = Config::from_toml(MINIMAL).expect("minimal config should parse");
        assert_eq!(config.device.product_id, None);
        assert_eq!(config.output.mode, OutputMode::Gamepad);
        assert_eq!(config.output_name(), "GMK Virtual Gamepad");
        assert_eq!(config.stick.deadzone, DEFAULT_DEADZONE);
        assert_eq!(config.stick.response, ResponseCurve::Linear);
        assert_eq!(config.keyboard.keys(), KeyboardKeys::default());
    }

    #[test]
    fn keyboard_default_name_depends_on_mode() {
        let config =
            Config::from_toml("version = 1\n[output]\nmode = \"keyboard\"\n").expect("keyboard mode should parse");
        assert_eq!(config.output_name(), "GMK Virtual Keyboard");
    }

    #[test]
    fn rejects_unknown_fields() {
        assert!(matches!(
            Config::from_toml("version = 1\nmystery = true\n"),
            Err(ConfigError::Parse { .. })
        ));
        assert!(matches!(
            Config::from_toml("version = 1\n[stick]\nmystery = true\n"),
            Err(ConfigError::Parse { .. })
        ));
    }

    #[test]
    fn rejects_unknown_key_names() {
        let error =
            Config::from_toml("version = 1\n[keyboard]\nleft = \"KEY_NOPE\"\n").expect_err("unknown key should fail");
        let message = error.to_string();
        assert!(message.contains("KEY_NOPE"), "{message}");
    }

    #[test]
    fn rejects_duplicate_keys() {
        let message = invalid("version = 1\n[keyboard]\ndown = \"KEY_W\"\n");
        assert!(message.contains("distinct"), "{message}");
    }

    #[test]
    fn rejects_unsupported_versions() {
        let message = invalid("version = 2\n");
        assert!(message.contains("version 2"), "{message}");
    }

    #[test]
    fn rejects_invalid_modes() {
        assert!(matches!(
            Config::from_toml("version = 1\n[output]\nmode = \"mouse\"\n"),
            Err(ConfigError::Parse { .. })
        ));
    }

    #[test]
    fn rejects_invalid_deadzones() {
        for value in ["-0.1", "1.1", "nan", "inf"] {
            let text = format!("version = 1\n[stick]\ndeadzone = {value}\n");
            let message = invalid(&text);
            assert!(message.contains("deadzone"), "{value}: {message}");
        }
    }

    #[test]
    fn rejects_invalid_rotations() {
        for value in ["360.1", "-360.1", "nan", "inf"] {
            let text = format!("version = 1\n[stick]\nrotation_deg = {value}\n");
            let message = invalid(&text);
            assert!(message.contains("rotation_deg"), "{value}: {message}");
        }
    }

    #[test]
    fn accepts_snap_settings_and_rejects_bad_intensity() {
        let config = Config::from_toml("version = 1\n[stick]\nsnap76 = true\nsnap76_intensity = 35\n")
            .expect("snap settings should validate");
        assert!(config.stick.snap76);
        assert!(config.stick.settings().snap76);
        assert_eq!(config.stick.settings().snap76_intensity, 35);

        let message = invalid("version = 1\n[stick]\nsnap76_intensity = 101\n");
        assert!(message.contains("snap76_intensity"), "{message}");
    }

    #[test]
    fn rejects_unsupported_product_ids() {
        let message = invalid("version = 1\n[device]\nproduct_id = 0x5740\n");
        assert!(message.contains("0x5740"), "{message}");
    }

    #[test]
    fn rejects_bad_output_names() {
        let message = invalid("version = 1\n[output]\nname = \"   \"\n");
        assert!(message.contains("must not be empty"), "{message}");

        let long = "x".repeat(MAX_OUTPUT_NAME_BYTES + 1);
        let text = format!("version = 1\n[output]\nname = \"{long}\"\n");
        let message = invalid(&text);
        assert!(message.contains("at most"), "{message}");
    }

    #[test]
    fn resolves_omitted_and_configured_product_ids() {
        let config = Config::from_toml(MINIMAL).expect("minimal config");
        assert_eq!(config.resolve_product_id(&[0x5751]).ok(), Some(0x5751));
        assert!(config.resolve_product_id(&[]).is_err());
        assert!(config.resolve_product_id(&[0x5750, 0x5751]).is_err());

        let config = Config::from_toml("version = 1\n[device]\nproduct_id = 0x5750\n").expect("configured product");
        assert_eq!(config.resolve_product_id(&[0x5750, 0x5751]).ok(), Some(0x5750));
        assert!(config.resolve_product_id(&[0x5751]).is_err());
        assert_eq!(config.device_selector(), Some(DeviceSelector::new(VENDOR_ID, 0x5750)));
    }

    #[test]
    fn converts_to_mapper_settings() {
        let config = Config::from_toml(FULL).expect("full config");
        let settings = config.stick.settings();
        assert_eq!(settings.rotation_deg, 90.0);
        assert_eq!(settings.deadzone, 0.2);
        assert_eq!(settings.response, ResponseCurve::Cubic);
        assert!(settings.invert_x);
        assert!(settings.invert_y);
    }
}
