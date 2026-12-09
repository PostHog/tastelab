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
    Question,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QuestionResponseKind {
    Text,
    SingleSelect,
    MultiSelect,
    Spectrum,
    Sketch,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct SpectrumInput {
    pub left_label: String,
    pub right_label: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct QuestionResponse {
    pub kind: QuestionResponseKind,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub spectrum: Option<SpectrumInput>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RoundDirection {
    OnTrack,
    Refine,
    Rethink,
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
    #[serde(default)]
    pub response: Option<QuestionResponse>,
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
    #[serde(default)]
    pub selected_options: Vec<String>,
    #[serde(default)]
    pub spectrum_value: Option<u8>,
    #[serde(default)]
    pub answer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch_image_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch_data_url: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct RoundFeedback {
    pub round_id: String,
    #[serde(default)]
    pub submitted_at: String,
    #[serde(default)]
    pub direction: Option<RoundDirection>,
    #[serde(default)]
    pub overall_note: String,
    #[serde(default)]
    pub items: Vec<ItemFeedback>,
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
