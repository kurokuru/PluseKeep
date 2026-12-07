use super::{Frame, PREFIX, Value};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_RULES: usize = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    #[default]
    Int,
    Float,
    Bool,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Int => "Int",
            Self::Float => "Float",
            Self::Bool => "Bool",
        }
    }

    pub const ALL: [Self; 3] = [Self::Int, Self::Float, Self::Bool];

    fn number(self, n: f64) -> Value {
        match self {
            Self::Int => Value::Int(n.round() as i32),
            Self::Float => Value::Float(n as f32),
            Self::Bool => unreachable!("validated numeric OSC type"),
        }
    }

    fn valid_number(self, n: f64) -> bool {
        n.is_finite()
            && match self {
                Self::Int => n >= f64::from(i32::MIN) && n <= f64::from(i32::MAX),
                Self::Float => n.abs() <= f64::from(f32::MAX),
                Self::Bool => false,
            }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Input {
    #[default]
    Bpm,
    Average,
    Units,
    Tens,
    Hundreds,
    Map,
    Active,
    Measured,
    Beat,
    Constant,
}

impl Input {
    pub fn choices(kind: Kind) -> &'static [Self] {
        if kind == Kind::Bool {
            &[Self::Active, Self::Measured, Self::Beat, Self::Constant]
        } else {
            &[
                Self::Bpm,
                Self::Average,
                Self::Units,
                Self::Tens,
                Self::Hundreds,
                Self::Map,
                Self::Constant,
            ]
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stop {
    #[default]
    Zero,
    Fixed,
    Keep,
}

impl Stop {
    pub const ALL: [Self; 3] = [Self::Zero, Self::Fixed, Self::Keep];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationError {
    NameRequired,
    NameInvalid,
    InputTypeMismatch,
    InvalidRange,
    InvalidFixedValue,
    DuplicateAddress,
    NoParameters,
    TooManyParameters,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub name: String,
    pub kind: Kind,
    pub input: Input,
    pub input_min: f64,
    pub input_max: f64,
    pub output_min: f64,
    pub output_max: f64,
    pub constant: f64,
    pub constant_bool: bool,
    pub stop: Stop,
    pub stop_number: f64,
    pub stop_bool: bool,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: Kind::Int,
            input: Input::Bpm,
            input_min: 0.0,
            input_max: 200.0,
            output_min: 0.0,
            output_max: 1.0,
            constant: 0.0,
            constant_bool: false,
            stop: Stop::Zero,
            stop_number: 0.0,
            stop_bool: false,
        }
    }
}

impl Rule {
    pub fn name(&self) -> Result<&str, ValidationError> {
        let name = self.name.trim();
        let name = name.strip_prefix(PREFIX).unwrap_or(name);
        if name.is_empty() {
            return Err(ValidationError::NameRequired);
        }
        if name.len() > 72
            || name.split('/').any(|part| part.is_empty())
            || !name
                .bytes()
                .all(|c| c.is_ascii_graphic() && !b"#*,?[]{}".contains(&c))
        {
            return Err(ValidationError::NameInvalid);
        }
        Ok(name)
    }

    fn error(&self) -> Option<ValidationError> {
        if let Err(error) = self.name() {
            return Some(error);
        }
        if !Input::choices(self.kind).contains(&self.input) {
            return Some(ValidationError::InputTypeMismatch);
        }
        if self.input == Input::Map
            && !(self.input_min.is_finite()
                && self.input_max.is_finite()
                && self.input_min >= 0.0
                && self.input_max <= f64::from(u16::MAX)
                && self.input_min < self.input_max
                && self.kind.valid_number(self.output_min)
                && self.kind.valid_number(self.output_max))
        {
            return Some(ValidationError::InvalidRange);
        }
        if self.kind != Kind::Bool
            && ((self.input == Input::Constant && !self.kind.valid_number(self.constant))
                || (self.stop == Stop::Fixed && !self.kind.valid_number(self.stop_number)))
        {
            return Some(ValidationError::InvalidFixedValue);
        }
        None
    }

    pub(super) fn value(&self, frame: Frame) -> Option<Value> {
        if frame.bpm == 0 {
            return match (self.stop, self.kind) {
                (Stop::Keep, _) => None,
                (Stop::Zero, Kind::Bool) => Some(Value::Bool(false)),
                (Stop::Fixed, Kind::Bool) => Some(Value::Bool(self.stop_bool)),
                (Stop::Zero, kind) => Some(kind.number(0.0)),
                (Stop::Fixed, kind) => Some(kind.number(self.stop_number)),
            };
        }
        let bpm = frame.bpm;
        Some(match self.input {
            Input::Active => Value::Bool(true),
            Input::Measured => Value::Bool(frame.measured),
            Input::Beat => Value::Bool(frame.beat),
            Input::Constant if self.kind == Kind::Bool => Value::Bool(self.constant_bool),
            input => self.kind.number(match input {
                Input::Bpm => f64::from(bpm),
                Input::Average => f64::from(frame.average),
                Input::Units => f64::from(bpm % 10),
                Input::Tens => f64::from(bpm / 10 % 10),
                Input::Hundreds => f64::from(bpm / 100 % 10),
                Input::Map => {
                    let t = ((f64::from(bpm) - self.input_min) / (self.input_max - self.input_min))
                        .clamp(0.0, 1.0);
                    self.output_min * (1.0 - t) + self.output_max * t
                }
                Input::Constant => self.constant,
                _ => unreachable!(),
            }),
        })
    }
}

pub fn errors(rules: &[Rule]) -> Vec<Option<ValidationError>> {
    let mut seen = HashSet::new();
    rules
        .iter()
        .map(|rule| {
            let duplicate = rule.name().is_ok_and(|name| !seen.insert(name));
            rule.error()
                .or(duplicate.then_some(ValidationError::DuplicateAddress))
        })
        .collect()
}

pub fn validate(rules: &[Rule]) -> Result<(), ValidationError> {
    if rules.is_empty() {
        return Err(ValidationError::NoParameters);
    }
    if rules.len() > MAX_RULES {
        return Err(ValidationError::TooManyParameters);
    }
    if let Some(error) = errors(rules).into_iter().flatten().next() {
        return Err(error);
    }
    Ok(())
}

pub fn preview(rule: &Rule, frame: Frame) -> Result<Option<String>, ValidationError> {
    if let Some(error) = rule.error() {
        return Err(error);
    }
    Ok(rule.value(frame).map(|value| match value {
        Value::Int(v) => format!("{v}"),
        Value::Float(v) => format!("{v:.6}"),
        Value::Bool(v) => format!("{v}"),
    }))
}
