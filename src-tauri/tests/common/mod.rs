use relay_lib::core::model::DraftInput;

pub fn message(text: &str) -> DraftInput {
    DraftInput {
        text: text.into(),
        ..Default::default()
    }
}
