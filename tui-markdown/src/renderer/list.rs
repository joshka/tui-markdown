//! Markdown list and task-item rendering.

use pulldown_cmark::Event;
use ratatui_core::text::{Line, Span};

use super::{LinePrefix, TextWriter};
use crate::StyleSheet;

/// Records how an active list item occupies the rendered output.
///
/// List markers are written as soon as pulldown-cmark emits an item start, but tables are buffered
/// until the matching table end. Remembering the marker's location lets the completed table attach
/// to that already-written marker instead of appearing as a separate, unindented block. These
/// values form a stack because an outer item remains active while a nested item is parsed.
#[derive(Clone, Copy, Debug)]
pub struct ListItemLayout {
    /// Output line containing the list marker.
    pub marker_line: usize,
    /// Number of spans on `marker_line` immediately after writing the marker.
    ///
    /// Comparing this with the eventual span count distinguishes a table that is the item's first
    /// content from a table following text on the same line.
    pub marker_span_count: usize,
}

impl<'a, 'theme, I, S> TextWriter<'a, 'theme, I, S>
where
    I: Iterator<Item = Event<'a>>,
    S: StyleSheet,
{
    pub fn start_list(&mut self, index: Option<u64>) {
        if self.list_indices.is_empty() && self.needs_newline {
            self.push_blank_line();
        }
        self.list_indices.push(index);
    }

    pub fn end_list(&mut self) {
        self.list_indices.pop();
        self.needs_newline = true;
    }

    pub fn start_item(&mut self) {
        let marker_line = self.text.lines.len();
        self.push_line(Line::default());
        // Nested markers sit at multiples of four columns from the edge of the enclosing quote, so
        // add only what the enclosing items have not already indented.
        let (depth, indent) = self
            .line_prefixes
            .iter()
            .rev()
            .map_while(|prefix| match prefix {
                LinePrefix::ListItem { width } => Some(*width),
                LinePrefix::Quote => None,
            })
            .fold((0, 0), |(depth, indent), width| (depth + 1, indent + width));
        let width = (depth * 4usize).saturating_sub(indent) + 1;
        let span = match self.list_indices.last_mut() {
            // Caller-supplied events can contain an item without its enclosing list. The list kind
            // is then unknown, so render the item as a bullet.
            None | Some(None) => Span::from(" ".repeat(width - 1) + "- "),
            Some(Some(index)) => {
                *index += 1;
                Span::styled(
                    format!("{:width$}. ", *index - 1),
                    self.styles.list_marker(),
                )
            }
        };
        let width = span.width();
        self.push_span(span);
        let marker_span_count = self.text.lines[marker_line].spans.len();
        self.list_items.push(ListItemLayout {
            marker_line,
            marker_span_count,
        });
        self.line_prefixes.push(LinePrefix::ListItem { width });
        self.needs_newline = false;
    }

    pub fn end_item(&mut self) {
        self.list_items.pop();
        self.line_prefixes.pop();
    }

    pub fn task_list_marker(&mut self, checked: bool) {
        let marker = if checked { 'x' } else { ' ' };
        let marker_span = Span::from(format!("[{marker}] "));
        if let Some(line) = self.text.lines.last_mut() {
            // The checkbox is the item's first inline content, so it belongs at the end of the
            // line, after any blockquote prefix, indentation, and list or heading marker.
            if let Some(last_span) = line.spans.last_mut() {
                let content = last_span.content.to_mut();
                if content.ends_with("- ") {
                    content.push_str(&format!("[{marker}] "));
                    return;
                }
            }
            line.spans.push(marker_span);
        } else {
            self.push_span(marker_span);
        }
    }
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use ratatui_core::style::{Color, Modifier};
    use rstest::rstest;

    use crate::renderer::test_support::{with_tracing, DefaultGuard};
    use crate::renderer::*;

    #[rstest]
    fn list_single(_with_tracing: DefaultGuard) {
        insta::assert_debug_snapshot!(from_str(indoc!("
            - List item 1
        ")), @r#"Text::from(Line::from_iter([Span::from("- "), Span::from("List item 1")]))"#);
    }

    #[rstest]
    fn list_multiple(_with_tracing: DefaultGuard) {
        insta::assert_debug_snapshot!(from_str(indoc!("
            - List item 1
            - List item 2
        ")), @r#"
        Text::from_iter([
            Line::from_iter([
                Span::from("- "),
                Span::from("List item 1"),
            ]),
            Line::from_iter([
                Span::from("- "),
                Span::from("List item 2"),
            ]),
        ])
        "#);
    }

    #[rstest]
    fn list_ordered(_with_tracing: DefaultGuard) {
        insta::assert_debug_snapshot!(from_str(indoc!("
            1. List item 1
            2. List item 2
        ")), @r#"
        Text::from_iter([
            Line::from_iter([
                Span::from("1. ").light_blue(),
                Span::from("List item 1"),
            ]),
            Line::from_iter([
                Span::from("2. ").light_blue(),
                Span::from("List item 2"),
            ]),
        ])
        "#);
    }

    #[rstest]
    fn styled_list_items_keep_content_on_marker_line(_with_tracing: DefaultGuard) {
        insta::assert_debug_snapshot!(
            "styled_list_items_keep_content_on_marker_line",
            from_str(indoc!(
                "
                - *Emphasis* and **strong**
                - Before **strong *emphasis*** after

                1. **Strong**
                2. Before *emphasis* after
            "
            ))
        );
    }

    #[rstest]
    fn loose_styled_list_items_keep_first_paragraph_on_marker_line(_with_tracing: DefaultGuard) {
        // Regression: loose lists emit paragraph boundaries after their item markers.
        insta::assert_debug_snapshot!(
            "loose_styled_list_items_keep_first_paragraph_on_marker_line",
            from_str(indoc!(
                "
                - *Emphasized first item.*

                - **Strong second item.**

                1. **Strong first item.**

                2. *Emphasized second item.*
            "
            ))
        );
    }

    #[rstest]
    fn later_styled_paragraph_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_debug_snapshot!(from_str(indoc!("
            - **First paragraph.**

              *Second paragraph.*
        ")), @r#"
        Text::from_iter([
            Line::from_iter([
                Span::from("- "),
                Span::from("First paragraph.").bold(),
            ]),
            Line::default(),
            Line::from_iter([
                Span::from("  "),
                Span::from("Second paragraph.").italic(),
            ]),
        ])
        "#);
    }

    #[rstest]
    fn later_paragraph_in_ordered_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            10. First paragraph.

                Second paragraph.
        ")), @r"
            10. First paragraph.

                Second paragraph.
        ");
    }

    #[rstest]
    fn later_paragraphs_in_nested_list_keep_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - Parent
              - Child

                Child continuation

              Parent continuation
        ")), @r"
            - Parent
                - Child

                  Child continuation

              Parent continuation
        ");
    }

    #[rstest]
    fn later_paragraph_in_quoted_list_keeps_indentation(_with_tracing: DefaultGuard) {
        // The list is inside the quote, so the indentation follows the quote marker.
        // See <https://spec.commonmark.org/0.31.2/#example-259>.
        insta::assert_snapshot!(from_str(indoc!("
            > - First paragraph.
            >
            >   Second paragraph.
        ")), @r"
            > - First paragraph.
            > 
            >   Second paragraph.
        ");
    }

    #[rstest]
    fn blockquote_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        // The quote is inside the item, so its marker aligns with the item's content.
        // See <https://spec.commonmark.org/0.31.2/#example-254>.
        insta::assert_snapshot!(from_str(indoc!("
            - Item

              > First quoted paragraph.
              >
              > Second quoted paragraph.

              After quote.
        ")), @r"
            - Item

              > First quoted paragraph.
              > 
              > Second quoted paragraph.

              After quote.
        ");
    }

    #[rstest]
    fn blockquote_in_ordered_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            10. Item

                > Quote
        ")), @r"
            10. Item

                > Quote
        ");
    }

    #[rstest]
    fn blockquote_in_nested_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - Parent
              - Child

                > Quote
        ")), @r"
            - Parent
                - Child

                  > Quote
        ");
    }

    #[rstest]
    fn blockquote_in_quoted_list_keeps_indentation(_with_tracing: DefaultGuard) {
        // Outer quote, then a list item, then a quote inside that item.
        insta::assert_snapshot!(from_str(indoc!("
            > - Item
            >
            >   > Quote
        ")), @r"
            > - Item
            > 
            >   > Quote
        ");
    }

    #[rstest]
    fn alert_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - Item

              > [!NOTE]
              > Body
        ")), @r"
            - Item

              > ℹ️ Note
              > Body
        ");
    }

    #[rstest]
    fn list_in_blockquote_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - Item

              > - Quoted item
              >
              >   Second paragraph.
        ")), @r"
            - Item

              > - Quoted item
              > 
              >   Second paragraph.
        ");
    }

    #[rstest]
    fn table_in_blockquote_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - Item

              > | A |
              > |---|
              > | B |
        ")), @r"
            - Item

              > ┌───┐
              > │ A │
              > ├───┤
              > │ B │
              > └───┘
        ");
    }

    #[rstest]
    fn indented_code_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        // See <https://spec.commonmark.org/0.31.2/#example-254>.
        insta::assert_snapshot!(from_str(indoc!("
            1.  A paragraph
                with two lines.

                    indented code

                > A block quote.
        ")), @r"
            1. A paragraph with two lines.

               ```
               indented code
               ```

               > A block quote.
        ");
    }

    #[rstest]
    fn fenced_code_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        // Only indentation beyond the item's content column belongs to the code.
        // See <https://spec.commonmark.org/0.31.2/#example-263>.
        insta::assert_snapshot!(from_str(indoc!("
            1.  foo

                ```
                bar

                  indented bar
                ```

                baz

                > bam
        ")), @r"
            1. foo

               ```
               bar

                 indented bar
               ```

               baz

               > bam
        ");
    }

    #[rstest]
    fn highlighted_code_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - Item

              ```rust
              fn main() {

                  body();
              }
              ```
        ")), @r"
            - Item

              ```rust
              fn main() {

                  body();
              }
              ```
        ");
    }

    #[rstest]
    fn hard_break_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!(r"
            - First line\
              Second line

              Third line\
              Fourth line
        ")), @r"
            - First line
              Second line

              Third line
              Fourth line
        ");
    }

    #[rstest]
    fn heading_and_rule_in_list_keep_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - Item

              ## Heading

              ***

              After
        ")), @r"
            - Item

              ## Heading

              ---

              After
        ");
    }

    #[rstest]
    fn html_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - Item

              <div>
                text
              </div>

              After
        ")), @r"
            - Item

              <div>
                text
              </div>

              After
        ");
    }

    #[rstest]
    fn definition_list_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - Item

              Term

              : First paragraph.

                Second paragraph.
        ")), @r"
            - Item

              Term
              : First paragraph.

              Second paragraph.
        ");
    }

    #[rstest]
    fn footnote_in_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - Item

              [^a]: Footnote

              After
        ")), @r"
            - Item

              [a]: Footnote

              After
        ");
    }

    #[rstest]
    fn text_after_code_in_tight_list_keeps_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - Item
              ```
              code
              ```
              After
        ")), @r"
            - Item

              ```
              code
              ```
              After
        ");
    }

    #[rstest]
    fn task_list_in_blockquote_keeps_checkbox_after_marker(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            > - [x] Done
            > - [ ] To do
        ")), @r"
            > - [x] Done
            > - [ ] To do
        ");
    }

    #[rstest]
    fn list_nested_in_wide_ordered_list_aligns_with_parent_content(_with_tracing: DefaultGuard) {
        // The parent's content starts beyond the usual four-column nesting indent.
        insta::assert_snapshot!(from_str(indoc!("
            100. Parent

                 - Child

                   Child continuation

                 Parent continuation
        ")), @r"
            100. Parent
                 - Child

                   Child continuation

                 Parent continuation
        ");
    }

    #[rstest]
    fn deeply_nested_lists_keep_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - One
              - Two
                - Three

                  Three continuation

                Two continuation

              One continuation
        ")), @r"
            - One
                - Two
                    - Three

                      Three continuation

                  Two continuation

              One continuation
        ");
    }

    #[rstest]
    fn alternating_lists_and_blockquotes_keep_indentation(_with_tracing: DefaultGuard) {
        insta::assert_snapshot!(from_str(indoc!("
            - One

              > - Two
              >
              >   > Three
              >
              >   Two continuation
              >
              > Quote continuation

              One continuation
        ")), @r"
            - One

              > - Two
              > 
              >   > Three
              > 
              >   Two continuation
              > 
              > Quote continuation

              One continuation
        ");
    }

    #[rstest]
    fn ordered_list_respects_start_index(_with_tracing: DefaultGuard) {
        insta::assert_debug_snapshot!(from_str(indoc!("
            10. Tenth
            11. Eleventh
        ")), @r#"
        Text::from_iter([
            Line::from_iter([
                Span::from("10. ").light_blue(),
                Span::from("Tenth"),
            ]),
            Line::from_iter([
                Span::from("11. ").light_blue(),
                Span::from("Eleventh"),
            ]),
        ])
        "#);
    }

    #[rstest]
    fn list_nested(_with_tracing: DefaultGuard) {
        insta::assert_debug_snapshot!(from_str(indoc!("
            - List item 1
              - Nested list item 1
        ")), @r#"
        Text::from_iter([
            Line::from_iter([
                Span::from("- "),
                Span::from("List item 1"),
            ]),
            Line::from_iter([
                Span::from("  "),
                Span::from("  - "),
                Span::from("Nested list item 1"),
            ]),
        ])
        "#);
    }

    #[rstest]
    fn list_task_items(_with_tracing: DefaultGuard) {
        insta::assert_debug_snapshot!(from_str(indoc!("
            - [ ] Incomplete
            - [x] Complete
        ")), @r#"
        Text::from_iter([
            Line::from_iter([
                Span::from("- [ ] "),
                Span::from("Incomplete"),
            ]),
            Line::from_iter([
                Span::from("- [x] "),
                Span::from("Complete"),
            ]),
        ])
        "#);
    }

    #[rstest]
    fn list_task_items_ordered(_with_tracing: DefaultGuard) {
        insta::assert_debug_snapshot!(from_str(indoc!("
            1. [ ] Incomplete
            2. [x] Complete
        ")), @r#"
        Text::from_iter([
            Line::from_iter([
                Span::from("1. ").light_blue(),
                Span::from("[ ] "),
                Span::from("Incomplete"),
            ]),
            Line::from_iter([
                Span::from("2. ").light_blue(),
                Span::from("[x] "),
                Span::from("Complete"),
            ]),
        ])
        "#);
    }

    #[rstest]
    fn list_does_not_indent_following_paragraph(_with_tracing: DefaultGuard) {
        insta::assert_debug_snapshot!(from_str(indoc!("
            - Item

            After
        ")), @r#"
        Text::from_iter([
            Line::from_iter([
                Span::from("- "),
                Span::from("Item"),
            ]),
            Line::default(),
            Line::from("After"),
        ])
        "#);
    }

    #[rstest]
    fn list_does_not_indent_paragraph_below_content_column(_with_tracing: DefaultGuard) {
        // One space is not enough to continue the item, so the paragraph is outside the list.
        // See <https://spec.commonmark.org/0.31.2/#example-255>.
        insta::assert_snapshot!(from_str(indoc!("
            - Item

             After
        ")), @r"
            - Item

            After
        ");
    }

    #[rstest]
    fn items_without_list_render_as_bullets(_with_tracing: DefaultGuard) {
        let events: Vec<_> = Parser::new(indoc! {"
            3. First
            4. Second
        "})
        .collect();
        // Omit the list's start and end events, which carry the numbering.
        let items = events[1..events.len() - 1].to_vec();

        insta::assert_snapshot!(Options::default().render_events(items), @r"
            - First
            - Second
        ");
    }

    #[rstest]
    fn item_without_list_keeps_content_indentation(_with_tracing: DefaultGuard) {
        let events: Vec<_> = Parser::new(indoc! {"
            - Parent

              Parent continuation

              - Child
        "})
        .collect();
        // Omit only the outer list's start and end events.
        let item = events[1..events.len() - 1].to_vec();

        insta::assert_snapshot!(Options::default().render_events(item), @r"
            - Parent

              Parent continuation

                - Child
        ");
    }

    #[rstest]
    fn item_without_list_keeps_enclosing_quote(_with_tracing: DefaultGuard) {
        // Ending the item must remove only its own indentation, not the quote marker.
        let events = Parser::new(indoc! {"
            > - Item
            >
            > After
        "})
        .filter(|event| {
            !matches!(
                event,
                Event::Start(Tag::List(_)) | Event::End(TagEnd::List(_))
            )
        });

        insta::assert_snapshot!(Options::default().render_events(events), @r"
            > - Item
            > After
        ");
    }

    #[rstest]
    fn ordered_list_marker_uses_style_sheet(_with_tracing: DefaultGuard) {
        #[derive(Clone, Copy)]
        struct CustomListMarkerStyle;

        impl StyleSheet for CustomListMarkerStyle {
            fn list_marker(&self) -> Style {
                Style::new().magenta().bold()
            }
        }

        let options = Options::new(CustomListMarkerStyle);
        insta::assert_debug_snapshot!(from_str_with_options(indoc!("
            1. List item 1
            2. List item 2
        "), &options), @r#"
        Text::from_iter([
            Line::from_iter([
                Span::from("1. ").magenta().bold(),
                Span::from("List item 1"),
            ]),
            Line::from_iter([
                Span::from("2. ").magenta().bold(),
                Span::from("List item 2"),
            ]),
        ])
        "#);
    }

    #[rstest]
    fn unordered_list_marker_is_not_affected_by_style_sheet(_with_tracing: DefaultGuard) {
        #[derive(Clone, Copy)]
        struct CustomListMarkerStyle;

        impl StyleSheet for CustomListMarkerStyle {
            fn list_marker(&self) -> Style {
                Style::new().magenta().bold()
            }
        }

        let options = Options::new(CustomListMarkerStyle);

        insta::assert_debug_snapshot!(
            from_str_with_options(indoc!("
                - List item 1
            "), &options),
            @r#"Text::from(Line::from_iter([Span::from("- "), Span::from("List item 1")]))"#
        );
    }

    #[derive(Clone, Copy)]
    struct HeadingStyles {
        hidden: bool,
    }

    impl StyleSheet for HeadingStyles {
        fn heading_marker(&self, level: u8) -> &str {
            if self.hidden {
                ""
            } else if level == 1 {
                "#"
            } else {
                "##"
            }
        }

        fn heading(&self, _: u8) -> Style {
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        }
    }

    #[rstest]
    #[case::unordered("-", "  ")]
    #[case::ordered("1.", "   ")]
    #[case::multi_digit_ordered("10.", "    ")]
    fn task_list_setext_heading_keeps_checkbox_text_and_style(
        #[case] list_marker: &str,
        #[case] indent: &str,
        #[values("[ ]", "[x]")] checkbox: &str,
        #[values("---", "===")] underline: &str,
        #[values(false, true)] hidden: bool,
    ) {
        let source = format!("{list_marker} {checkbox} task\n{indent}{underline}");
        let styles = HeadingStyles { hidden };
        let level = if underline == "===" { 1 } else { 2 };
        let marker = styles.heading_marker(level);
        let prefix = if hidden {
            String::new()
        } else {
            format!("{marker} ")
        };
        let text = from_str_with_options(&source, &Options::new(styles));

        assert_eq!(
            text.to_string(),
            format!("{list_marker} \n{indent}{prefix}{checkbox} task")
        );
        assert_eq!(text.lines[1].style, styles.heading(level));
    }

    #[rstest]
    #[case::unchecked("- [ ] task\n  ---", "- \n  ## [ ] task")]
    #[case::checked("- [x] task\n  ===", "- \n  # [x] task")]
    fn default_heading_markers_keep_existing_task_output(
        #[case] source: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(from_str(source).to_string(), expected);
    }

    #[rstest]
    fn ordinary_tasks_keep_markers_and_nested_indentation(#[values(false, true)] hidden: bool) {
        let options = Options::new(HeadingStyles { hidden });
        assert_eq!(
            from_str_with_options("- [ ] first\n  - [x] nested\n- [x] last", &options).to_string(),
            "- [ ] first\n    - [x] nested\n- [x] last"
        );
        assert_eq!(
            from_str_with_options("1. [ ] first\n2. [x] last", &options).to_string(),
            "1. [ ] first\n2. [x] last"
        );
    }

    #[test]
    fn nested_task_heading_can_hide_its_marker() {
        let options = Options::new(HeadingStyles { hidden: true });
        let source = "- outer\n  - [x] task\n    ---";
        assert_eq!(
            from_str_with_options(source, &options).to_string(),
            "- outer\n    - \n      [x] task"
        );
    }
}
