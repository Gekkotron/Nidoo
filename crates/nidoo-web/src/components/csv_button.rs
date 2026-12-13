//! The "Export CSV" button of a chart: builds the file when tapped, so a chart pays nothing
//! until someone asks for it.

use leptos::prelude::*;

use crate::i18n::history::{HistoryText, history_text};
use crate::i18n::use_lang;

/// Downloads `build()` as `name` when tapped.
#[component]
pub fn CsvButton(
    /// The file name, from `csv::file_name`.
    #[prop(into)]
    name: String,
    /// Builds the file's content.
    make: Callback<(), String>,
) -> impl IntoView {
    let lang = use_lang();
    view! {
        <button
            type="button"
            class="btn btn--compact csv-button"
            on:click=move |_| crate::csv::download(&name, &make.run(()))
        >
            {move || history_text(lang(), HistoryText::ExportCsv)}
        </button>
    }
}
