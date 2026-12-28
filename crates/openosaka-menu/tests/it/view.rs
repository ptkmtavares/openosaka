//! Headless tests of menu lifecycle and keyboard input.
use egui::{Event, Key, Modifiers, PointerButton, RawInput, pos2};
use openosaka_config::{Binding, MenuTheme, SaveName, Settings};
use openosaka_menu::{
    Area, Menu, Page, PointerEvent, Repaint,
    host::{
        Build, CatalogueItem, ItemClass, ModRow, ModStatus, ModsView, Platform, Reply, Request, SaveCondition, SaveRow,
        SavesRequest, Snapshot,
    },
};
use std::time::{Duration, Instant};

fn fixture(text_size: u8, theme: MenuTheme) -> Snapshot {
    let mut settings = Settings::default();
    settings.interface.text_size = text_size;
    settings.interface.menu_theme = theme;
    Snapshot {
        wallpaper: openosaka_config::Settings::default(),
        wallpaper_own: Vec::new(),
        ops: Vec::new(),
        mods_at_start: None,
        running: settings.clone(),
        settings,
        forced: Vec::new(),
        platform: Platform::X11,
        build: Build { sound: true, mods: true, wallpaper: true },
        save: SaveName::default(),
        playing: None,
        catalogue: vec![
            CatalogueItem { label: None, key: "clothSummer".into(), class: ItemClass::Clothes, price: 100 },
            CatalogueItem { label: None, key: "bodyHat".into(), class: ItemClass::Accessory, price: 200 },
            CatalogueItem { label: None, key: "roomFan".into(), class: ItemClass::Room, price: 300 },
        ],
    }
}
fn lists(menu: &mut Menu) {
    let saves = ["default", "second", "third"]
        .into_iter()
        .filter_map(|name| SaveName::new(name).ok())
        .map(|name| SaveRow {
            name,
            condition: SaveCondition::Ready { balance: 100, owned: 1, items: 3, cleared: false },
            backup: false,
            in_use: false,
            modified: None,
        })
        .collect();
    let mods = ["first", "second"]
        .into_iter()
        .enumerate()
        .map(|(index, name)| ModRow {
            id: name.into(),
            name: Some(name.into()),
            version: Some("1.0".into()),
            description: None,
            warnings: Vec::new(),
            position: Some(index + 1),
            state: ModStatus::Ok,
            provides: Vec::new(),
            rule_changes: Vec::new(),
            requires: Vec::new(),
            options: Vec::new(),
        })
        .collect();
    menu.reply(Reply::Saves(saves));
    menu.reply(Reply::Mods(Some(ModsView { mods, conflicts: Vec::new() })));
}
fn key(key: Key) -> RawInput {
    RawInput {
        events: vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
        ..Default::default()
    }
}
fn click(menu: &mut Menu, rect: Area, now: Instant, x: f32, y: f32) {
    let pos = pos2(x, y);
    for (index, pressed) in [true, false].into_iter().enumerate() {
        let input = RawInput {
            events: vec![
                Event::PointerMoved(pos),
                Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
            ],
            ..Default::default()
        };
        frame(menu, rect, now + Duration::from_millis(index as u64 * 16), input);
    }
}
fn frame(menu: &mut Menu, area: Area, now: Instant, input: RawInput) -> (usize, Repaint) {
    let mut frame = menu.run(input, area, now);
    let result = (frame.primitives.len(), frame.repaint);
    frame.textures.clear();
    result
}
fn area(width: f32, height: f32) -> Area {
    Area { x: 0.0, y: 0.0, width, height }
}
#[test]
fn tabs_draw_at_supported_sizes() {
    for (width, height) in [(640.0, 480.0), (1920.0, 1080.0)] {
        for size in [85, 130] {
            for theme in [MenuTheme::Light, MenuTheme::Dark] {
                let mut menu = Menu::new();
                menu.open(fixture(size, theme));
                lists(&mut menu);
                let now = Instant::now();
                frame(&mut menu, area(width, height), now, RawInput::default());
                for (i, tab) in [Key::Num1, Key::Num2, Key::Num3].into_iter().enumerate() {
                    let time = now + Duration::from_secs(1 + i as u64 * 2);
                    frame(&mut menu, area(width, height), time, key(tab));
                    let (shapes, _) =
                        frame(&mut menu, area(width, height), time + Duration::from_millis(500), RawInput::default());
                    assert!(shapes > 0);
                }
            }
        }
    }
}
#[test]
fn idle_after_open_and_resume_after_release() {
    let mut menu = Menu::new();
    let rect = area(640.0, 480.0);
    let now = Instant::now();
    menu.open(fixture(100, MenuTheme::Light));
    frame(&mut menu, rect, now, RawInput::default());
    // egui asks for one more pass while it settles the sizes of what it saw first; then nothing asks for another.
    let mut settled = None;
    for seconds in 2..6 {
        let repaint = frame(&mut menu, rect, now + Duration::from_secs(seconds), RawInput::default()).1;
        if repaint == Repaint::Idle {
            settled = Some(seconds);
            break;
        }
    }
    let settled = settled.expect("an untouched menu settles within a few passes");
    for seconds in settled + 1..settled + 3 {
        assert_eq!(frame(&mut menu, rect, now + Duration::from_secs(seconds), RawInput::default()).1, Repaint::Idle);
    }
    menu.close();
    frame(&mut menu, rect, now + Duration::from_secs(10), RawInput::default());
    assert!(menu.dormant());
    menu.release();
    assert!(menu.dormant());
    menu.open(fixture(100, MenuTheme::Light));
    frame(&mut menu, rect, now + Duration::from_secs(11), RawInput::default());
    assert!(frame(&mut menu, rect, now + Duration::from_secs(12), RawInput::default()).0 > 0);
}
/// Left and right ends of what a frame shows, in window pixels, or `None` when it shows nothing in the window.
fn shown_span(menu: &mut Menu, area: Area, now: Instant) -> Option<(f32, f32)> {
    let mut frame = menu.run(RawInput::default(), area, now);
    frame.textures.clear();
    let mut span: Option<(f32, f32)> = None;
    for primitive in &frame.primitives {
        let egui::epaint::Primitive::Mesh(mesh) = &primitive.primitive else { continue };
        let ends = |(low, high): (f32, f32), x: f32| (low.min(x), high.max(x));
        let Some(drawn) = mesh
            .vertices
            .iter()
            .map(|vertex| vertex.pos.x)
            .fold(None, |span: Option<(f32, f32)>, x| Some(ends(span.unwrap_or((x, x)), x)))
        else {
            continue;
        };
        let left = drawn.0.max(primitive.clip_rect.left()).max(0.0) * frame.pixels_per_point;
        let right = drawn.1.min(primitive.clip_rect.right()) * frame.pixels_per_point;
        if left < right {
            span = Some(ends(ends(span.unwrap_or((left, right)), left), right));
        }
    }
    span
}
/// The menu of a clipped window is laid out in an area that begins inside the window. It slides in from the window's edge
/// and out to it, and is not cut at the edge of its area.
#[test]
fn the_menu_slides_through_the_window_and_not_only_through_its_area() {
    let rect = Area { x: 200.0, y: 150.0, width: 640.0, height: 480.0 };
    let mut snapshot = fixture(100, MenuTheme::Light);
    // Without the dimming, which covers the window, only the menu itself is drawn.
    snapshot.settings.interface.menu_dim = 0;
    let mut menu = Menu::new();
    menu.open(snapshot);
    let now = Instant::now();
    let at = |ms: u64| now + Duration::from_millis(ms);
    // egui shows an area from its second frame on.
    shown_span(&mut menu, rect, at(0));
    assert_eq!(shown_span(&mut menu, rect, at(0)), None, "it starts outside the window");
    let (left, right) = shown_span(&mut menu, rect, at(30)).expect("it is on its way");
    assert!(left < 1.0 && right > rect.x, "sliding in it reaches from the window's edge: {left}..{right}");
    let settled = shown_span(&mut menu, rect, at(2000)).expect("it is open");
    assert!(settled.0 >= rect.x && settled.1 <= rect.x + rect.width, "at rest it is in its area: {settled:?}");
    menu.close();
    shown_span(&mut menu, rect, at(2010));
    let (left, _) = shown_span(&mut menu, rect, at(2070)).expect("it is on its way out");
    assert!(left < 1.0, "sliding out it is not cut at its area: {left}");
}
#[test]
fn a_pointer_in_window_pixels_presses_what_is_under_it_at_any_scale() {
    // The Saves tab sits at (219, 48) points; a window twice the design size shows it at twice the pixels.
    for scale in [1.0, 2.0] {
        let mut menu = Menu::new();
        let rect = area(640.0 * scale, 480.0 * scale);
        let now = Instant::now();
        menu.open(fixture(100, MenuTheme::Light));
        frame(&mut menu, rect, now, RawInput::default());
        frame(&mut menu, rect, now + Duration::from_secs(1), RawInput::default());
        let at = [219.0 * scale, 48.0 * scale];
        for (step, event) in [PointerEvent::Move, PointerEvent::Press, PointerEvent::Release].into_iter().enumerate() {
            let mut frame = menu.run_pointer(
                event,
                at,
                rect,
                now + Duration::from_secs(2) + Duration::from_millis(step as u64 * 16),
            );
            frame.textures.clear();
        }
        frame(&mut menu, rect, now + Duration::from_secs(3), RawInput::default());
        let lists = menu.take_requests().filter(|r| matches!(r, Request::Saves(SavesRequest::List))).count();
        assert_eq!(lists, 1, "a click at {at:?} on a window at scale {scale} opens the saves");
    }
}
#[test]
fn recorded_text_gives_each_row_its_baseline_and_costs_nothing_when_off() {
    let mut menu = Menu::new();
    let rect = area(640.0, 480.0);
    let now = Instant::now();
    menu.open(fixture(100, MenuTheme::Light));
    lists(&mut menu);
    menu.goto(Page::Saves);
    frame(&mut menu, rect, now, RawInput::default());
    frame(&mut menu, rect, now + Duration::from_secs(1), RawInput::default());
    assert!(menu.texts().is_empty(), "nothing is kept unless asked for");

    menu.record_text(true);
    frame(&mut menu, rect, now + Duration::from_secs(2), RawInput::default());
    let texts = menu.texts();
    assert!(!texts.is_empty());
    for run in texts {
        assert!(
            run.top <= run.baseline && run.baseline <= run.top + run.height,
            "the baseline of {:?} lies inside its row: {run:?}",
            run.text
        );
    }
    // The group header's title and its note stand on one line, whatever their sizes.
    let find = |needle: &str| texts.iter().find(|run| run.text.to_lowercase().contains(needle));
    let title = find("this game").expect("the group title is drawn");
    let note = find("belong to the save").expect("the group note is drawn");
    assert!((title.baseline - note.baseline).abs() < 0.5, "{title:?} and {note:?} share a baseline");
    assert!(title.font_height != note.font_height, "the two are set in different sizes, so their tops differ");

    menu.record_text(false);
    frame(&mut menu, rect, now + Duration::from_secs(3), RawInput::default());
    assert!(menu.texts().is_empty());
}
#[test]
fn a_toast_takes_the_pointer_only_where_its_pill_is() {
    let mut menu = Menu::new();
    let rect = area(640.0, 480.0);
    let now = Instant::now();
    menu.open(fixture(100, MenuTheme::Light));
    frame(&mut menu, rect, now, RawInput::default());
    menu.reply(Reply::Notice("Moved".into()));
    for step in 1..=8 {
        frame(&mut menu, rect, now + Duration::from_millis(step * 100), RawInput::default());
    }
    let toast: Vec<_> = menu.widgets().into_iter().filter(|widget| widget.order == "Tooltip").collect();
    // The pill is the narrowest thing the toast layer holds; the layer's own rectangle is at least as wide.
    let width = |widget: &&openosaka_menu::WidgetInfo| widget.interact_rect[2] - widget.interact_rect[0];
    let pill = toast.iter().min_by(|a, b| width(a).total_cmp(&width(b))).expect("a toast is up");
    let [left, top, right, bottom] = pill.interact_rect;
    let row = (top + bottom) / 2.0;
    assert_eq!(menu.hit_test([(left + right) / 2.0, row]).top_layer.as_deref(), Some("Tooltip"), "on the pill");
    // A control under the column the toasts are laid out in, beside the pill, is not covered by the toast.
    for beside in [left - 6.0, right + 6.0] {
        let hit = menu.hit_test([beside, row]);
        assert_ne!(hit.top_layer.as_deref(), Some("Tooltip"), "the toast covers {beside}, beside its pill");
    }
}
#[test]
fn selecting_saves_requests_its_list_once() {
    let mut menu = Menu::new();
    let rect = area(640.0, 480.0);
    let now = Instant::now();
    menu.open(fixture(100, MenuTheme::Light));
    frame(&mut menu, rect, now, RawInput::default());
    frame(&mut menu, rect, now + Duration::from_secs(1), RawInput::default());
    click(&mut menu, rect, now + Duration::from_secs(2), 219.0, 48.0);
    frame(&mut menu, rect, now + Duration::from_secs(3), RawInput::default());
    let requests: Vec<_> = menu.take_requests().filter(|r| matches!(r, Request::Saves(SavesRequest::List))).collect();
    assert_eq!(requests.len(), 1);
}

fn check_escape_order(page: Page) {
    let mut menu = Menu::new();
    let rect = area(640.0, 480.0);
    let now = Instant::now();
    menu.open(fixture(100, MenuTheme::Light));
    menu.goto(page);
    frame(&mut menu, rect, now, RawInput::default());
    frame(&mut menu, rect, now + Duration::from_secs(1), RawInput::default());
    frame(&mut menu, rect, now + Duration::from_secs(2), key(Key::Escape));
    assert!(!menu.take_requests().any(|r| r == Request::Resume), "the first Escape only closes the overlay");
    frame(&mut menu, rect, now + Duration::from_secs(3), RawInput::default());
    frame(&mut menu, rect, now + Duration::from_secs(4), key(Key::Escape));
    assert!(menu.take_requests().any(|r| r == Request::Resume), "the second Escape closes the menu");
}
#[test]
fn escape_closes_an_overlay_before_the_menu() {
    let other = SaveName::new("second").expect("valid save name");
    check_escape_order(Page::DeleteSaveDialog(other));
    check_escape_order(Page::Sheet);
    check_escape_order(Page::Shelf);
}
#[test]
fn escape_resumes_the_room() {
    let mut menu = Menu::new();
    let rect = area(640.0, 480.0);
    let now = Instant::now();
    menu.open(fixture(100, MenuTheme::Light));
    frame(&mut menu, rect, now, RawInput::default());
    frame(&mut menu, rect, now + Duration::from_secs(1), key(Key::Escape));
    assert!(menu.take_requests().any(|r| r == Request::Resume));
}
#[test]
fn the_menu_key_goes_back_to_the_room() {
    let mut menu = Menu::new();
    let rect = area(640.0, 480.0);
    let now = Instant::now();
    menu.open(fixture(100, MenuTheme::Light));
    frame(&mut menu, rect, now, RawInput::default());
    frame(&mut menu, rect, now + Duration::from_secs(1), RawInput::default());
    assert!(menu.press_menu_key());
    assert!(menu.take_requests().any(|r| r == Request::Resume));
    frame(&mut menu, rect, now + Duration::from_secs(2), RawInput::default());
    frame(&mut menu, rect, now + Duration::from_secs(3), RawInput::default());
    assert!(menu.dormant(), "the closing slide ends and the menu is dormant");
    assert!(!menu.press_menu_key(), "a closed menu ignores the key");
}
#[test]
fn enter_in_the_bubble_field_presses_its_primary_button() {
    let mut menu = Menu::new();
    let rect = area(640.0, 480.0);
    let now = Instant::now();
    menu.open(fixture(100, MenuTheme::Light));
    menu.goto(Page::NewSaveDialog);
    for second in 0..3 {
        frame(&mut menu, rect, now + Duration::from_secs(second), RawInput::default());
    }
    frame(&mut menu, rect, now + Duration::from_secs(3), key(Key::Enter));
    frame(&mut menu, rect, now + Duration::from_secs(4), RawInput::default());
    let created =
        menu.take_requests().any(|r| matches!(r, Request::Saves(SavesRequest::Create(name)) if name.as_str() == "new"));
    assert!(created, "Enter creates the save named in the field");
}

fn remapped() -> Snapshot {
    let mut snapshot = fixture(100, MenuTheme::Light);
    let bind = |text: &str| Binding::parse(text).ok().flatten();
    snapshot.settings.controls.back = bind("F8");
    snapshot.settings.controls.peek = bind("O");
    snapshot.settings.controls.search = bind("F6");
    snapshot
}
#[test]
fn the_back_key_is_the_one_the_settings_name() {
    let mut menu = Menu::new();
    let rect = area(640.0, 480.0);
    let now = Instant::now();
    menu.open(remapped());
    frame(&mut menu, rect, now, RawInput::default());
    frame(&mut menu, rect, now + Duration::from_secs(1), key(Key::Escape));
    assert!(!menu.take_requests().any(|r| r == Request::Resume), "Escape is no longer the back key");
    frame(&mut menu, rect, now + Duration::from_secs(2), key(Key::F8));
    assert!(menu.take_requests().any(|r| r == Request::Resume), "F8 goes back");
}
#[test]
fn the_menu_owns_its_keys_so_that_the_exit_key_does_not_quit_with_them() {
    let key = |name: &str| Binding::parse(name).ok().flatten().expect("a binding").trigger;
    let mut menu = Menu::new();
    menu.open(fixture(100, MenuTheme::Light));
    assert!(menu.owns(key("Escape")) && menu.owns(key("P")) && menu.owns(key("/")) && menu.owns(key("Backspace")));
    assert!(!menu.owns(key("F12")));
    menu.open(remapped());
    assert!(!menu.owns(key("Escape")) && !menu.owns(key("P")), "a key that is moved is no longer the menu's");
    assert!(menu.owns(key("F8")) && menu.owns(key("O")) && menu.owns(key("F6")));
}

fn tab_key(shift: bool) -> RawInput {
    let modifiers = if shift { Modifiers::SHIFT } else { Modifiers::NONE };
    RawInput {
        events: vec![Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers }],
        ..Default::default()
    }
}
/// Opens the New save bubble, presses Tab `presses` times (Shift+Tab when `shift`), then Enter, and tells whether
/// the save was created: the field, the checkbox, Cancel and Create each took the focus in turn.
fn created_after_tabs(presses: usize, shift: bool) -> bool {
    let mut menu = Menu::new();
    let rect = area(640.0, 480.0);
    let now = Instant::now();
    menu.open(fixture(100, MenuTheme::Light));
    menu.goto(Page::NewSaveDialog);
    let mut second = 0;
    let mut next = |menu: &mut Menu, input: RawInput| {
        second += 1;
        frame(menu, rect, now + Duration::from_secs(second), input);
    };
    for _ in 0..3 {
        next(&mut menu, RawInput::default());
    }
    for _ in 0..presses {
        next(&mut menu, tab_key(shift));
        next(&mut menu, RawInput::default());
    }
    next(&mut menu, key(Key::Enter));
    next(&mut menu, RawInput::default());
    menu.take_requests().any(|r| matches!(r, Request::Saves(SavesRequest::Create(_))))
}
#[test]
fn tab_cycles_inside_the_bubble() {
    // Forward: field, checkbox, Cancel, Create, then the field again.
    assert!(!created_after_tabs(1, false), "the checkbox takes the focus, Enter toggles it");
    assert!(!created_after_tabs(2, false), "Cancel takes the focus, Enter cancels");
    assert!(created_after_tabs(3, false), "Create takes the focus, not a tab of the panel behind the scrim");
    assert!(created_after_tabs(4, false), "Tab wraps from the last control to the field");
    // Backward: Create, Cancel, checkbox.
    assert!(created_after_tabs(1, true), "Shift+Tab wraps from the field to Create, not to the scrim");
    assert!(!created_after_tabs(2, true), "Shift+Tab reaches Cancel");
    assert!(!created_after_tabs(3, true), "Shift+Tab reaches the checkbox");
}
#[test]
fn only_the_panel_is_the_menus_and_a_focused_field_is_typing() {
    let mut menu = Menu::new();
    let rect = area(1280.0, 720.0);
    let now = Instant::now();
    menu.open(fixture(100, MenuTheme::Light));
    assert!(!menu.pointer_over_panel() && !menu.typing(), "a menu that never drew has neither");
    let at = |x: f32, y: f32| RawInput { events: vec![Event::PointerMoved(pos2(x, y))], ..Default::default() };
    for step in 0..3 {
        frame(&mut menu, rect, now + Duration::from_secs(step), at(640.0, 360.0));
    }
    assert!(menu.pointer_over_panel(), "the middle of the window is the panel");
    frame(&mut menu, rect, now + Duration::from_secs(4), at(2.0, 2.0));
    assert!(!menu.pointer_over_panel(), "the corner of the window is only dimmed");
    assert!(!menu.typing(), "nothing has the keyboard");
}
