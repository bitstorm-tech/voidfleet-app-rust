//! Dev-Konsole: `^` (die Taste links neben der 1, [`KeyCode::Backquote`]) öffnet oben eine Eingabezeile, Enter führt
//! den Befehl aus, ↑ und ↓ blättern im Verlauf, `^` oder Escape schließt sie. Die Befehle wirken an allen Regeln
//! vorbei (die `dev_*`-Methoden von [`Battle`](voidfleet_core::battle::Battle) und
//! [`Run`](voidfleet_core::run::Run)); im Gefecht gehen ihre Ereignisse als [`BattleEvents`] an die Wiedergabe wie
//! die einer Aktion, also nur in der Planung eines laufenden Gefechts. Spalten zählen 0–2, Reihen 0 (Front) und 1
//! (Back), Ids wie in den Daten (`snake_case`); ohne Slot gilt ein Befehl dem Flaggschiff.
//!
//! - `/help` — alle Befehle.
//! - `/repair <n>`, `/damage <n>` — Hülle des Flaggschiffs, ohne Reparaturgrenze bzw. ohne Abzüge; `/repair`
//!   außerhalb des Gefechts am Run.
//! - `/destroy <spalte> <reihe>` — zerstört die Einheit dort wie ein Abschuss (Nachrücker, Sieg).
//! - `/spawn <gegner> <spalte> <reihe>` — stellt die Vorlage des Gegners in den freien Slot.
//! - `/burn [<spalte> <reihe>]`, `/shield <n> [<spalte> <reihe>]` — Brand umschalten, Schild geben.
//! - `/win`, `/lose` — beendet das Gefecht sofort (ein Sieg ohne Durchbruch).
//! - `/card <karte> [+]`, `/points <n>`, `/round <n>` — Karte auf die Hand, Befehlspunkte, Runde.
//! - `/module <modul>`, `/scrap <±n>` — für den Run (ein Modul im Gefecht auch dort).
//! - `/goto <sektor 1–3> <reihe> <knoten>` — fliegt zu diesem Knoten (Reihe und Knoten ab 0); ein Gefecht endet.
//! - `/god` — schaltet um, ob das Flaggschiff fallen kann; gilt bis zum Schließen der App, auch in neuen Gefechten.

use bevy::{
    input_focus::{AutoFocus, InputFocus, tab_navigation::TabIndex},
    prelude::*,
    text::{EditableText, TextEdit},
    ui_widgets::TextInput,
};
use serde::de::DeserializeOwned;
use voidfleet_core::{
    battle::BattleResult,
    board::{COLUMNS, EnemySlot, Row},
    cards::{CardId, DeckCard},
    enemies::EnemyId,
    events::BattleEvent,
    modules::ModuleId,
};

use crate::{
    controller::ControllerSystems,
    game::{Battle, BattleEvents, LeaveBattle},
    i18n::Locale,
    palette,
    run::{ActiveRun, RunView, load_maps},
    scene::sync::BoardMode,
    ui::{Fonts, theme::Modal},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DevCommand {
    Help,
    Repair(u32),
    Damage(u32),
    Destroy(EnemySlot),
    Spawn(EnemyId, EnemySlot),
    Burn(Option<EnemySlot>),
    Shield(u32, Option<EnemySlot>),
    End(BattleResult),
    Card(CardId, bool),
    Points(u32),
    Round(u32),
    Module(ModuleId),
    Scrap(i32),
    Goto(u32, usize, usize),
    God,
}

fn parse(line: &str) -> Option<DevCommand> {
    use DevCommand::*;
    let words: Vec<&str> = line.split_whitespace().collect();
    let (&name, args) = words.split_first()?;
    Some(match (name, args) {
        ("/help", []) => Help,
        ("/repair", [n]) => Repair(n.parse().ok()?),
        ("/damage", [n]) => Damage(n.parse().ok()?),
        ("/destroy", [column, row]) => Destroy(slot(column, row)?),
        ("/spawn", [enemy, column, row]) => Spawn(id(enemy)?, slot(column, row)?),
        ("/burn", []) => Burn(None),
        ("/burn", [column, row]) => Burn(Some(slot(column, row)?)),
        ("/shield", [n]) => Shield(n.parse().ok()?, None),
        ("/shield", [n, column, row]) => Shield(n.parse().ok()?, Some(slot(column, row)?)),
        ("/win", []) => End(BattleResult::Won),
        ("/lose", []) => End(BattleResult::Lost),
        ("/card", [card]) => Card(id(card)?, false),
        ("/card", [card, "+"]) => Card(id(card)?, true),
        ("/points", [n]) => Points(n.parse().ok()?),
        ("/round", [n]) => Round(n.parse().ok().filter(|&n| n > 0)?),
        ("/module", [module]) => Module(id(module)?),
        ("/scrap", [n]) => Scrap(n.parse().ok()?),
        ("/goto", [sector, row, column]) => Goto(
            sector.parse().ok()?,
            row.parse().ok()?,
            column.parse().ok()?,
        ),
        ("/god", []) => God,
        _ => return None,
    })
}

fn slot(column: &str, row: &str) -> Option<EnemySlot> {
    let column: usize = column.parse().ok().filter(|&c| c < COLUMNS)?;
    let row = match row {
        "0" => Row::Front,
        "1" => Row::Back,
        _ => return None,
    };
    Some(EnemySlot::new(row, column))
}

/// Eine Id unter ihrem Namen in den Daten.
fn id<T: DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(name.to_owned())).ok()
}

/// Ein Befehl am laufenden Gefecht; `None`, wenn er dort nicht geht.
fn fight(battle: &mut Battle, command: DevCommand) -> Option<Vec<BattleEvent>> {
    match command {
        DevCommand::Repair(n) => Some(battle.dev_repair(n)),
        DevCommand::Damage(n) => Some(battle.dev_damage(n)),
        DevCommand::Destroy(slot) => battle.dev_destroy(slot),
        DevCommand::Spawn(enemy, slot) => battle.dev_spawn(enemy, slot),
        DevCommand::Burn(slot) => battle.dev_burn(slot),
        DevCommand::Shield(n, slot) => battle.dev_shield(n, slot),
        DevCommand::End(result) => Some(battle.dev_end(result)),
        DevCommand::Card(id, upgraded) => {
            battle.hand.push(DeckCard { id, upgraded });
            Some(Vec::new())
        }
        DevCommand::Points(n) => {
            battle.points = n;
            Some(Vec::new())
        }
        DevCommand::Round(n) => {
            battle.round = n;
            Some(Vec::new())
        }
        _ => None,
    }
}

/// Die offene Konsole; als [`Modal`] schweigen solange die Tasten des HUD (Escape, Leertaste, V, F, Pfeile).
#[derive(Component)]
struct Console;

#[derive(Component)]
struct ConsoleInput;

/// Die Zeile unter der Eingabe: Hilfe, Echo des letzten Befehls oder warum er nicht ging.
#[derive(Component)]
struct ConsoleReply;

/// Die ausgeführten Zeilen und die gerade gezeigte (`at == lines.len()`: die leere neue).
#[derive(Resource, Default)]
struct History {
    lines: Vec<String>,
    at: usize,
}

/// `/god`: Das Flaggschiff fällt nicht, auch in den folgenden Gefechten.
#[derive(Resource, Default)]
struct God(bool);

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<History>()
        .init_resource::<God>()
        .add_systems(
            Update,
            (
                (toggle, browse, submit)
                    .chain()
                    .after(ControllerSystems::Input),
                keep_god.run_if(resource_added::<Battle>),
            ),
        );
}

fn toggle(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    console: Query<Entity, With<Console>>,
    focus: Res<InputFocus>,
    inputs: Query<(), With<EditableText>>,
    fonts: Res<Fonts>,
    locale: Res<Locale>,
) {
    if let Ok(console) = console.single() {
        if keys.any_just_pressed([KeyCode::Backquote, KeyCode::Escape]) {
            commands.entity(console).despawn();
        }
        return;
    }
    // Ein anderes Textfeld (Befehlskarten-Editor) behält seine Tasten.
    if !keys.just_pressed(KeyCode::Backquote) || focus.get().is_some_and(|e| inputs.contains(e)) {
        return;
    }
    commands.spawn((
        Name::new("Dev-Konsole"),
        Console,
        Modal,
        Node {
            position_type: PositionType::Absolute,
            top: px(0),
            left: px(0),
            right: px(0),
            flex_direction: FlexDirection::Column,
            row_gap: px(6),
            padding: UiRect::all(px(10)),
            ..default()
        },
        BackgroundColor(palette::BACKGROUND.with_alpha(0.92)),
        GlobalZIndex(100),
        children![
            (
                ConsoleInput,
                TextInput,
                EditableText::new(""),
                AutoFocus,
                TabIndex(0),
                Node {
                    padding: UiRect::axes(px(8), px(5)),
                    border: UiRect::all(px(1)),
                    ..default()
                },
                fonts.body(16.0),
                TextColor(palette::TEXT),
                BorderColor::all(palette::PLAYER.with_alpha(0.5)),
            ),
            (
                ConsoleReply,
                Text::new(locale.console_hint()),
                fonts.body(14.0),
                TextColor(palette::TEXT.with_alpha(0.7)),
            ),
        ],
    ));
}

/// ↑ und ↓ holen frühere Zeilen in die Eingabe.
fn browse(
    keys: Res<ButtonInput<KeyCode>>,
    mut input: Query<&mut EditableText, With<ConsoleInput>>,
    mut history: ResMut<History>,
) {
    let Ok(mut input) = input.single_mut() else {
        return;
    };
    let at = if keys.just_pressed(KeyCode::ArrowUp) {
        history.at.saturating_sub(1)
    } else if keys.just_pressed(KeyCode::ArrowDown) {
        (history.at + 1).min(history.lines.len())
    } else {
        return;
    };
    history.at = at;
    let line = history.lines.get(at).cloned().unwrap_or_default();
    input.clear();
    input.queue_edit(TextEdit::Insert(line.into()));
}

fn submit(
    keys: Res<ButtonInput<KeyCode>>,
    mut input: Query<&mut EditableText, With<ConsoleInput>>,
    mut reply: Query<&mut Text, With<ConsoleReply>>,
    locale: Res<Locale>,
    mut history: ResMut<History>,
    mut god: ResMut<God>,
    mut battle: Option<ResMut<Battle>>,
    mut run: Option<ResMut<ActiveRun>>,
    mut view: ResMut<RunView>,
    mode: Option<Res<State<BoardMode>>>,
    mut events: MessageWriter<BattleEvents>,
    mut leave: MessageWriter<LeaveBattle>,
) {
    let (true, Ok(mut input), Ok(mut reply)) = (
        keys.just_pressed(KeyCode::Enter),
        input.single_mut(),
        reply.single_mut(),
    ) else {
        return;
    };
    let line = input.value().to_string().trim().to_owned();
    input.clear();
    if line.is_empty() {
        return;
    }
    history.lines.retain(|old| *old != line);
    history.lines.push(line.clone());
    history.at = history.lines.len();
    let Some(command) = parse(&line) else {
        reply.0 = locale.console_invalid(&line);
        return;
    };
    // Mitten in der Wiedergabe ändert sich das Gefecht nicht (wie `controller::can_act`).
    let playing = battle.is_some() && mode.is_some_and(|mode| *mode.get() == BoardMode::Playback);
    let happened = match command {
        DevCommand::Help => {
            reply.0 = locale.console_help().to_owned();
            return;
        }
        DevCommand::God => {
            god.0 = !god.0;
            if let Some(battle) = battle.as_deref_mut() {
                battle.dev_immortal = god.0;
            }
            reply.0 = format!("> {line}: {}", locale.on_off(god.0));
            return;
        }
        DevCommand::Scrap(n) => run.as_deref_mut().map(|run| {
            run.scrap = run.scrap.saturating_add_signed(n);
            Vec::new()
        }),
        DevCommand::Module(module) => {
            run.as_deref_mut()
                .filter(|run| !run.has(module))
                .map(|run| {
                    run.add_module(module);
                    if let Some(battle) = battle.as_deref_mut() {
                        battle.modules.push(module);
                    }
                    Vec::new()
                })
        }
        DevCommand::Goto(sector, row, column) if !playing => run
            .as_deref_mut()
            .and_then(|run| run.dev_goto(load_maps(), sector, row, column).ok())
            .map(|()| {
                if battle.is_some() {
                    leave.write(LeaveBattle);
                }
                view.outcome = None;
                Vec::new()
            }),
        DevCommand::Repair(n) if battle.is_none() => run.as_deref_mut().map(|run| {
            run.hull = (run.hull + n as i32).min(run.max_hull);
            Vec::new()
        }),
        command => battle
            .as_deref_mut()
            .filter(|battle| battle.result.is_none() && !playing)
            .and_then(|battle| fight(battle, command)),
    };
    let Some(happened) = happened else {
        reply.0 = locale.console_not_now(&line);
        return;
    };
    reply.0 = format!("> {line}");
    if !happened.is_empty() {
        events.write(BattleEvents(happened));
    }
}

/// Ein neues Gefecht übernimmt `/god`.
fn keep_god(god: Res<God>, mut battle: ResMut<Battle>) {
    battle.dev_immortal = god.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        use DevCommand::*;
        let back_right = EnemySlot::new(Row::Back, 2);
        for (line, command) in [
            ("/repair 12", Repair(12)),
            ("  /destroy 2 1 ", Destroy(back_right)),
            ("/spawn raiders 2 1", Spawn(EnemyId::Raiders, back_right)),
            ("/burn", Burn(None)),
            ("/shield 5 2 1", Shield(5, Some(back_right))),
            ("/card torpedo +", Card(CardId::Torpedo, true)),
            (
                "/module reinforced_frames",
                Module(ModuleId::ReinforcedFrames),
            ),
            ("/scrap -20", Scrap(-20)),
            ("/goto 3 7 0", Goto(3, 7, 0)),
            ("/lose", End(BattleResult::Lost)),
        ] {
            assert_eq!(parse(line), Some(command), "{line}");
        }
        for wrong in [
            "",
            "/repair",
            "/repair -3",
            "/destroy 3 0",
            "/destroy 0 2",
            "/spawn nobody 0 0",
            "/card torpedo ++",
            "/round 0",
            "/heal 4",
        ] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }
}
