//! Same companion menu kit, geometry, highlights and pointers; different owner and verbs.
use super::*;
use crate::frame_menu::{Exchange, ExchangeButton, ExchangeRoot, FrameMenu, PAGE};
use fnv_util::words::tr;

#[allow(clippy::too_many_arguments)]
pub(in crate::menu) fn draw_exchange(
    mut commands: Commands,
    frame: Option<Res<FrameMenu>>,
    state: Option<Res<State<crate::PlayState>>>,
    roots: Query<(Entity, &ExchangeRoot)>,
    data: Option<Res<GameData>>,
    mut images: ResMut<Assets<Image>>,
    formats: Option<Res<bevy::image::CompressedImageFormatSupport>>,
    glyphs: Res<crate::pad::PadGlyphs>,
    mut kit: Local<Option<Kit>>,
) {
    let live = frame.as_deref().and_then(FrameMenu::exchange).filter(|_| {
        state
            .as_deref()
            .is_some_and(|s| *s.get() == crate::PlayState::Menu)
    });
    if roots.single().is_ok_and(|(_, root)| Some(&root.0) == live) {
        return;
    }
    for (entity, _) in &roots {
        commands.entity(entity).despawn();
    }
    let Some(e) = live else {
        return;
    };
    let bc = crate::interface::bc_supported(formats.as_deref());
    let kit = kit.get_or_insert_with(|| Kit::load(data.as_deref(), &mut images, bc));
    let mut c = Ctx {
        kit,
        data: data.as_deref(),
        images: &mut images,
        bc,
        glyphs: &glyphs,
    };
    let screen = Node {
        position_type: PositionType::Absolute,
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    };
    let main = Node {
        width: crate::interface::u(MAIN.x),
        height: crate::interface::u(MAIN.y),
        ..default()
    };
    commands
        .spawn((ExchangeRoot(e.clone()), screen, GlobalZIndex(100)))
        .with_children(|root| {
            root.spawn(main).with_children(|p| {
                let bright = amber(255.0);
                let behind = at(-40.0, -105.0, 1144.0, 970.0);
                let shade = Color::srgba(0.0, 0.0, 0.0, SHADE);
                if c.image(
                    p,
                    "interface\\shared\\background\\solid_black.dds",
                    behind.clone(),
                    shade,
                )
                .is_none()
                {
                    p.spawn((behind, BackgroundColor(shade)));
                }
                for side in 0..2 {
                    pane(p, &mut c, e, side);
                }
                c.line(p, LEFT_X, BRACKET_Y, MAIN.x, THICK, bright);
                for x in [LEFT_X, LEFT_X + MAIN.x - THICK] {
                    c.fade(p, x, BRACKET_Y - CORNER + 1.0, true, bright);
                }
                let s = e.side;
                if let Some((slot, part)) = e.rows(s).nth(e.selected[s]) {
                    let condition = part.condition_milli;
                    let detail = format!(
                        "{}    {} {}.{}%    #{:X}",
                        tr(slot),
                        tr("CND"),
                        condition / 10,
                        condition % 10,
                        part.id
                    );
                    c.text(
                        p,
                        false,
                        &detail,
                        MAIN.x / 2.0,
                        535.0,
                        Align::Centre,
                        bright,
                    );
                }
                if let Some(note) = e.note.as_ref() {
                    let text = note.text();
                    c.text(
                        p,
                        false,
                        text.as_ref(),
                        MAIN.x / 2.0,
                        690.0,
                        Align::Centre,
                        bright,
                    );
                }
                for (x, action, label) in [
                    (LEFT_X, ExchangeButton::Back, tr("Back")),
                    (RIGHT_X + HALF_W - 180.0, ExchangeButton::Close, tr("Exit")),
                ] {
                    p.spawn((Button, action, at(x, BUTTONS_Y, 180.0, 55.0)))
                        .with_children(|b| {
                            c.text(b, false, label, 90.0, 18.0, Align::Centre, bright);
                            c.line(b, 0.0, 53.0, 180.0, THICK, bright);
                        });
                }
                if e.available() {
                    let action = if s == 0 { tr("Install") } else { tr("Take") };
                    c.text(
                        p,
                        false,
                        &format!("{} (Enter)", action),
                        MAIN.x / 2.0,
                        BUTTONS_Y + 18.0,
                        Align::Centre,
                        bright,
                    );
                }
            });
        });
}

fn pane(p: &mut ChildSpawnerCommands, c: &mut Ctx, e: &Exchange, side: usize) {
    let x = [LEFT_X, RIGHT_X][side];
    let title = if side == 0 {
        tr("Player")
    } else {
        tr("Power armor frame")
    };
    let bright = amber(255.0);
    let tint = if side == e.side { bright } else { amber(160.0) };
    let title_w = first_line(&c.kit.title.font, title).width * c.kit.text_size;
    let (_, title_x, _, (line_x, line_len)) = heading(title_w);
    c.fade(p, x, TOP, false, tint);
    c.line(p, x, TOP, 25.0, THICK, tint);
    c.text(p, true, title, x + title_x, TOP - 12.5, Align::Left, tint);
    c.line(p, x + line_x, TOP, line_len, THICK, tint);
    c.fade(p, x + HALF_W - THICK, TOP, false, tint);
    c.fade(p, x, TOP + FOOTER_Y - CORNER, true, tint);
    c.line(p, x, TOP + FOOTER_Y, HALF_W, THICK, tint);
    c.fade(p, x + HALF_W - THICK, TOP + FOOTER_Y - CORNER, true, tint);
    let count = e.rows(side).count();
    if !e.available() || count == 0 {
        let label = match (side, e.available()) {
            (0, true) => tr("No compatible armor parts"),
            (_, false) => tr("No armor parts available"),
            _ => tr("Empty"),
        };
        c.text(
            p,
            false,
            label,
            x + NAME_X,
            TOP + LIST_Y + TEXT_Y,
            Align::Left,
            tint,
        );
        return;
    }
    let first = e.first(side);
    let width = if side == 0 { 462.0 } else { 464.0 };
    let row_w = width - BAR_W - 5.0;
    p.spawn(Node {
        overflow: Overflow::clip(),
        ..at(x + LIST_DX, TOP + LIST_Y, width, LIST_H)
    })
    .with_children(|list| {
        if let Some((y, h)) = marker(count, first) {
            c.image(list, "arrow_up.dds", at(0.0, 0.0, BAR_W, BAR_ARROW), bright);
            c.image(
                list,
                "arrow_down.dds",
                at(0.0, LIST_H - BAR_ARROW, BAR_W, BAR_ARROW),
                bright,
            );
            c.line(list, 12.0, BAR_ARROW + y, 6.0, h, bright);
        }
        for (index, (slot, part)) in e.rows(side).enumerate().skip(first).take(PAGE) {
            let y = (index - first) as f32 * ROW_H;
            let node = Node {
                overflow: Overflow::clip(),
                ..at(BAR_W, y, row_w, ROW_H)
            };
            list.spawn((Button, ExchangeButton::Row(side, index), node))
                .with_children(|row| {
                    if side == e.side && index == e.selected[side] {
                        let h = ROW_H - 1.0;
                        let fill = amber(128.0).with_alpha((HIGHLIGHT_FILL / 255.0).powf(2.2));
                        row.spawn((at(0.0, 0.0, row_w, h), BackgroundColor(fill)));
                        let line = amber(HIGHLIGHT_LINE);
                        for yy in [0.0, h - THICK] {
                            c.line(row, 0.0, yy, row_w, THICK, line);
                        }
                        for xx in [0.0, row_w - THICK] {
                            c.line(row, xx, THICK, THICK, h - 2.0 * THICK, line);
                        }
                    }
                    if side == 1 {
                        c.image(
                            row,
                            "square_filled.dds",
                            at(MARK_AT, MARK_AT, MARK, MARK),
                            bright,
                        );
                    }
                    let name = format!("{}  {}", tr(slot), part.name);
                    c.text(row, false, &name, NAME_X, TEXT_Y, Align::Left, bright);
                });
        }
    });
}
