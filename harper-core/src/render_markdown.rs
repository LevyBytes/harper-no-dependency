/// The standard Markdown rendering function for the crate.
/// Do not call `harper_markdown` directly. Use this.
pub fn render_markdown(markdown: &str) -> String {
    let mut html = String::new();
    harper_markdown::push_html(
        &mut html,
        harper_markdown::parse(markdown)
            .into_iter()
            .map(|(event, _)| event),
    );
    html
}
