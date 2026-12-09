use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Accept,
    Maybe,
    Reject,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum QuickTag {
    AiSlop,
    TooWordy,
    TooGeneric,
    WrongTone,
    TooBusy,
    Dizzying,
    OffBrand,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SketchKind {
    Ui,
    Animation,
    Copy,
    Pair,
    Url,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct CopySlot {
    pub id: String,
    pub label: String,
    pub text: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct CopyVariant {
    pub id: String,
    pub label: String,
    pub slots: Vec<CopySlot>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct PairInput {
    pub left_label: String,
    pub left_html: String,
    pub right_label: String,
    pub right_html: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct RoundItemInput {
    pub id: String,
    pub kind: SketchKind,
    #[serde(default)]
    pub category: Option<String>,
    pub title: String,
    pub question: String,
    #[serde(default)]
    pub html: Option<String>,
    #[serde(default)]
    pub pair: Option<PairInput>,
    #[serde(default)]
    pub copy_variants: Option<Vec<CopyVariant>>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct Round {
    pub id: String,
    pub title: String,
    pub goal: String,
    pub created_at: String,
    pub items: Vec<RoundItemInput>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct CopyEditDiff {
    #[serde(default)]
    pub variant_id: Option<String>,
    pub slot_id: String,
    pub label: String,
    pub before: String,
    pub after: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct ItemFeedback {
    pub item_id: String,
    #[serde(default)]
    pub verdict: Option<Verdict>,
    #[serde(default)]
    pub preferred_variant: Option<String>,
    #[serde(default)]
    pub tags: Vec<QuickTag>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub copy_edits: Vec<CopyEditDiff>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct RoundFeedback {
    pub round_id: String,
    #[serde(default)]
    pub submitted_at: String,
    #[serde(default)]
    pub overall_note: String,
    #[serde(default)]
    pub items: Vec<ItemFeedback>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProfileScope {
    User,
    Project,
}

impl ProfileScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Project => "project",
        }
    }
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackStatus {
    Pending,
    Submitted,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CreateRoundStatus {
    Submitted,
    TimedOut,
    Cancelled,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct ProfileData {
    pub user_path: String,
    pub user_content: String,
    pub project_path: String,
    pub project_content: String,
}
