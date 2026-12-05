//! Tests of the layouts that the user selects, the hidden sections and the zoom (issue #321) with the Ratatui TestBackend.
use super::{fixture, press, rows, screen};
use crate::console::{cursor::Focus, model::Model};
use crossterm::event::KeyCode::{self, Char};

const NARROW: (u16, u16) = (80, 24);
const NORMAL: (u16, u16) = (120, 40);
const WIDE: (u16, u16) = (180, 50);

fn footer(model: &Model, size: (u16, u16)) -> String {
    rows(model, size.0, size.1).pop().unwrap_or_default()
}

/// The screen row that has `text`, and the column where `text` starts.
fn spot(model: &Model, size: (u16, u16), text: &str) -> Option<(usize, usize)> {
    rows(model, size.0, size.1)
        .iter()
        .enumerate()
        .find_map(|(row, line)| line.find(text).map(|at| (row, line[..at].chars().count())))
}

#[test]
fn l_cycles_the_named_layouts_and_the_footer_names_the_current_one() {
    let mut model = fixture();
    assert!(footer(&model, WIDE).contains("L layout auto"), "{}", footer(&model, WIDE));
    for name in ["horizontal", "vertical", "columns", "auto"] {
        press(&mut model, WIDE, &[Char('L')]);
        let last = footer(&model, WIDE);
        assert!(last.contains(&format!("L layout {name}")), "{last}");
    }
}

#[test]
fn horizontal_stacks_the_sections_at_full_width() {
    let mut model = fixture();
    press(&mut model, NORMAL, &[Char('L')]);
    let (fleet_row, fleet_column) = spot(&model, NORMAL, "Fleet (12)").expect("Fleet shows");
    let (view_row, view_column) = spot(&model, NORMAL, "Messages (1)").expect("the view shows");
    let (detail_row, _) = spot(&model, NORMAL, "Detail: message").expect("the detail shows");
    assert!(fleet_row < view_row && view_row < detail_row);
    // Each title is one column after the corner of a full-width box.
    assert_eq!((fleet_column, view_column), (1, 1));
    // The message line has the full width.
    assert!(screen(&model, NORMAL.0, NORMAL.1).contains("END-OF-BODY"));
}

#[test]
fn vertical_has_two_columns_and_columns_has_three() {
    let mut model = fixture();
    press(&mut model, WIDE, &[Char('L'), Char('L')]);
    let text = screen(&model, WIDE.0, WIDE.1);
    assert_eq!(spot(&model, WIDE, "Fleet (12)").map(|(row, _)| row), Some(1));
    assert_eq!(spot(&model, WIDE, "Messages (1)").map(|(row, _)| row), Some(1));
    assert!(!text.contains("Detail: message"), "vertical has two columns: {text}");
    press(&mut model, NORMAL, &[Char('L')]);
    for title in ["Fleet (12)", "Messages (1)", "Detail: message"] {
        assert_eq!(spot(&model, NORMAL, title).map(|(row, _)| row), Some(1), "{title}");
    }
}

#[test]
fn a_layout_that_does_not_fit_falls_back_with_one_line_and_stays_chosen() {
    let mut model = fixture();
    press(&mut model, NARROW, &[Char('L'), Char('L'), Char('L')]);
    let text = rows(&model, NARROW.0, NARROW.1);
    assert!(
        text.iter().any(|row| row.contains("Layout columns does not fit 80x24")),
        "{text:#?}"
    );
    // The tab line of the narrow auto layout shows.
    assert!(text.iter().any(|row| row.contains("[1 Messages]")), "{text:#?}");
    // The choice is kept: a wider window shows it.
    assert_eq!(spot(&model, NORMAL, "Detail: message").map(|(row, _)| row), Some(1));
    assert!(!screen(&model, NORMAL.0, NORMAL.1).contains("does not fit"));
}

#[test]
fn each_section_hides_and_opens_and_the_focus_stays_on_a_visible_one() {
    let mut model = fixture();
    let shown = |model: &Model, title: &str| screen(model, WIDE.0, WIDE.1).contains(title);
    for (key, title) in [('F', "Fleet (12)"), ('V', "Messages (1)"), ('D', "Detail: message")] {
        assert!(shown(&model, title), "{title} shows at the start");
        press(&mut model, WIDE, &[Char(key)]);
        assert!(!shown(&model, title), "{key} hides {title}");
        press(&mut model, WIDE, &[Char(key)]);
        assert!(shown(&model, title), "{key} opens {title} again");
    }
    // The focused view hides: the focus goes to Fleet.
    assert_eq!(model.cursor.focus, Focus::View);
    press(&mut model, WIDE, &[Char('V')]);
    assert_eq!(model.cursor.focus, Focus::Fleet);
    // Tab does not go to a hidden section.
    press(&mut model, WIDE, &[KeyCode::Tab]);
    assert_eq!(model.cursor.focus, Focus::Fleet);
    // At least one section stays open: Fleet does not hide now.
    press(&mut model, WIDE, &[Char('F')]);
    assert!(shown(&model, "Fleet (12)"));
    assert!(footer(&model, WIDE).contains("stays open"), "{}", footer(&model, WIDE));
    // Fleet hides when the view is open again; the focus goes to the view.
    press(&mut model, WIDE, &[Char('V'), Char('F')]);
    assert_eq!(model.cursor.focus, Focus::View);
    assert!(!shown(&model, "Fleet (12)"));
}

#[test]
fn z_gives_the_focused_section_the_full_window_and_gives_the_layout_back() {
    let mut model = fixture();
    let before = screen(&model, WIDE.0, WIDE.1);
    press(&mut model, WIDE, &[Char('z')]);
    let text = screen(&model, WIDE.0, WIDE.1);
    assert!(!text.contains("Fleet (12)"), "{text}");
    assert!(!text.contains("Detail: message"), "{text}");
    assert_eq!(spot(&model, WIDE, "Messages (1)"), Some((1, 1)));
    // Tab moves the focus, and the zoom follows it.
    press(&mut model, WIDE, &[KeyCode::Tab]);
    assert_eq!(spot(&model, WIDE, "Fleet (12)"), Some((1, 1)));
    press(&mut model, WIDE, &[KeyCode::Tab, Char('z')]);
    assert_eq!(screen(&model, WIDE.0, WIDE.1), before);
}

#[test]
fn a_restarted_console_has_the_same_layout_and_hidden_sections() {
    let home = std::env::temp_dir().join(format!(
        "coor-layout-{}-{}",
        std::process::id(),
        crate::message::new_nonce().unwrap()
    ));
    std::fs::create_dir(&home).unwrap();
    let mut model = fixture();
    press(&mut model, WIDE, &[Char('L'), Char('L'), Char('L'), Char('D')]);
    let before = screen(&model, WIDE.0, WIDE.1);
    model.save_filters(&home).unwrap();
    let mut restarted = fixture();
    restarted.restore_filters(&home).unwrap();
    assert_eq!(screen(&restarted, WIDE.0, WIDE.1), before);
    assert!(footer(&restarted, WIDE).contains("L layout columns"));
    std::fs::remove_dir_all(home).unwrap();
}
