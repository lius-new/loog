//! The application's components an extension may ask a node to be drawn as
//! (`loog:ui/components`): which there are and what each is told. An extension
//! names one and describes it with a JSON object; anything not listed here, or
//! a property a component does not have, is refused.

use serde::{Deserialize, Serialize};

/// The most bytes of one component's description.
pub const MAX_PROPS: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Look {
    #[default]
    Default,
    Outline,
    Secondary,
    Destructive,
    Ghost,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mark {
    #[default]
    Info,
    Alert,
    Check,
    Close,
    File,
    Folder,
    Search,
    Sparkle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ground {
    #[default]
    Plain,
    Outline,
    Muted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MarkerKind {
    #[default]
    Inline,
    Separator,
    Bordered,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tone {
    #[default]
    Default,
    Secondary,
    Muted,
    Tinted,
    Outline,
    Ghost,
    Destructive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Upload {
    Idle,
    Uploading,
    Processing,
    Error,
    #[default]
    Done,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    Done,
    Running,
    Failed,
    #[default]
    Pending,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Series {
    pub name: String,
    pub values: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Block {
    Heading { level: u8, text: String },
    Paragraph { text: String },
    Lead { text: String },
    Quote { text: String },
    Bullet { text: String },
    Code { text: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reaction {
    pub emoji: String,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageAction {
    pub name: String,
    #[serde(default)]
    pub icon: Mark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceLine {
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub state: Step,
    #[serde(default)]
    pub more: Vec<String>,
    #[serde(default)]
    pub depth: u8,
}

fn yes() -> bool {
    true
}

/// One component and what it was told.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "name", content = "props", rename_all = "kebab-case", rename_all_fields = "kebab-case", deny_unknown_fields)]
pub enum Component {
    Alert {
        title: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        destructive: bool,
        #[serde(default)]
        action: String,
    },
    AspectRatio {
        ratio: f32,
        #[serde(default)]
        name: String,
    },
    Attachment {
        name: String,
        #[serde(default)]
        state: Upload,
        /// Percent sent, while uploading.
        #[serde(default)]
        progress: u8,
        #[serde(default)]
        vertical: bool,
    },
    Avatar {
        name: String,
        #[serde(default)]
        badge: bool,
    },
    AvatarGroup {
        names: Vec<String>,
        #[serde(default)]
        most: usize,
    },
    Badge {
        text: String,
        #[serde(default)]
        variant: Look,
        #[serde(default)]
        icon: Option<Mark>,
        #[serde(default)]
        spinner: bool,
    },
    Bubble {
        text: String,
        #[serde(default)]
        tone: Tone,
        #[serde(default)]
        mine: bool,
        #[serde(default)]
        reactions: Vec<Reaction>,
        /// Lines shown until asked for more; 0 for all.
        #[serde(default)]
        clamp: usize,
    },
    Card {
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        action: String,
        #[serde(default)]
        footer: Vec<String>,
        #[serde(default)]
        small: bool,
    },
    Chart {
        labels: Vec<String>,
        series: Vec<Series>,
    },
    CodeBlock {
        #[serde(default)]
        title: String,
        source: String,
        #[serde(default)]
        first_line: usize,
        #[serde(default)]
        highlight: Vec<usize>,
        #[serde(default)]
        diff: bool,
        #[serde(default)]
        most: usize,
    },
    Empty {
        #[serde(default)]
        icon: Mark,
        title: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        actions: Vec<String>,
        #[serde(default)]
        filled: bool,
    },
    Item {
        title: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        icon: Mark,
        /// A name whose initials stand in the icon's place.
        #[serde(default)]
        avatar: String,
        #[serde(default)]
        surface: Ground,
        #[serde(default)]
        action: String,
        #[serde(default)]
        link: bool,
    },
    Kbd {
        keys: Vec<String>,
    },
    Label {
        text: String,
    },
    Marker {
        text: String,
        #[serde(default)]
        kind: MarkerKind,
        #[serde(default)]
        icon: Option<Mark>,
        #[serde(default)]
        busy: bool,
        #[serde(default)]
        pressable: bool,
    },
    Message {
        who: String,
        #[serde(default)]
        when: String,
        text: String,
        #[serde(default)]
        mine: bool,
        #[serde(default = "yes")]
        head: bool,
        #[serde(default)]
        actions: Vec<MessageAction>,
        #[serde(default)]
        status: String,
    },
    Progress {
        name: String,
        /// Percent done.
        value: f32,
    },
    Separator {},
    Skeleton {
        #[serde(default)]
        radius: f32,
    },
    Spinner {},
    Table {
        #[serde(default)]
        caption: String,
        head: Vec<String>,
        rows: Vec<Vec<String>>,
        #[serde(default)]
        footer: Option<(String, String)>,
    },
    Trace {
        lines: Vec<TraceLine>,
    },
    Typography {
        blocks: Vec<Block>,
    },
}

impl Component {
    /// The component `name` with the properties in the JSON object `props`.
    pub fn parse(name: &str, props: &str) -> Result<Self, String> {
        if props.len() > MAX_PROPS {
            return Err(format!("the properties are longer than {MAX_PROPS} bytes"));
        }
        let props: serde_json::Value = if props.trim().is_empty() {
            serde_json::Value::Object(Default::default())
        } else {
            serde_json::from_str(props).map_err(|error| format!("the properties are not JSON: {error}"))?
        };
        if !props.is_object() {
            return Err("the properties must be a JSON object".into());
        }
        let parsed: Self = serde_json::from_value(serde_json::json!({ "name": name, "props": props }))
            .map_err(|error| format!("{name}: {error}"))?;
        parsed.check().map_err(|error| format!("{name}: {error}"))?;
        Ok(parsed)
    }

    fn check(&self) -> Result<(), &'static str> {
        match self {
            Self::AspectRatio { ratio, .. } if !(0.1..=10.0).contains(ratio) => Err("ratio must be between 0.1 and 10"),
            Self::Progress { value, .. } if !(0.0..=100.0).contains(value) => Err("value must be between 0 and 100"),
            Self::Skeleton { radius } if !(0.0..=64.0).contains(radius) => Err("radius must be between 0 and 64"),
            Self::Chart { labels, series } if labels.is_empty() || series.is_empty() => {
                Err("a chart needs labels and at least one series")
            }
            Self::Chart { labels, series }
                if series.iter().any(|s| s.values.len() != labels.len() || s.values.iter().any(|v| !v.is_finite())) =>
            {
                Err("every series needs one number for each label")
            }
            Self::Table { head, .. } if head.is_empty() => Err("a table needs a head"),
            Self::Table { head, rows, .. } if rows.iter().any(|row| row.len() != head.len()) => {
                Err("every row needs one cell for each column")
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_component_is_read_from_its_name_and_properties() {
        let alert = Component::parse("alert", r#"{"title":"Saved","action":"Undo"}"#).unwrap();
        assert!(matches!(alert, Component::Alert { ref title, ref action, .. } if title == "Saved" && action == "Undo"));
        assert_eq!(Component::parse("separator", "").unwrap(), Component::Separator {});
        assert!(Component::parse("code-block", r#"{"source":"a","first-line":3}"#).is_ok());
    }

    #[test]
    fn what_no_component_has_or_no_drawing_could_use_is_refused() {
        for (name, props) in [
            ("unknown", "{}"),
            ("alert", "{}"),
            ("alert", r#"{"title":"a","colour":"red"}"#),
            ("alert", "[1]"),
            ("progress", r#"{"name":"a","value":101}"#),
            ("chart", r#"{"labels":["a"],"series":[{"name":"b","values":[1,2]}]}"#),
            ("table", r#"{"head":["a"],"rows":[["b","c"]]}"#),
        ] {
            assert!(Component::parse(name, props).is_err(), "{name} {props}");
        }
        let long = format!(r#"{{"text":"{}"}}"#, "a".repeat(MAX_PROPS));
        assert!(Component::parse("label", &long).is_err());
    }
}
