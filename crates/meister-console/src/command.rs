//! The console's command language: one grammar, two
//! presentations. Line mode reads these commands from stdin;
//! the full-screen mode's input line runs the same parser and
//! executor, so anything a hand can do in one mode it can do
//! in the other, and a line-mode session is a script.
//!
//! Object-shaped arguments come from `@file.json` tokens (the
//! file's JSON object is the argument body) — that keeps the
//! hand surface at full precision without a second grammar.
//! `call <tool> <json>` is the raw escape hatch to any tool.

use serde_json::Value;

use crate::client::ConsoleError;
use crate::facade::Facade;

/// The help text both modes show.
pub const HELP: &str = "\
meister-console commands (one grammar for line and full-screen modes):
  help                                     this text
  tools                                    list the tools the server profile serves
  projects                                 list projects
  inspect <project>                        project state, canon census, genesis summary
  create <project> <name> <engine> <genre_pack> create a project
  cast-add <project> <character> @identity.json
  cast-lock <project> <character> @lock.json
  react <project> <character> <emotion> <posture> <gesture> <stance>
  story-define <project> <arc> @args.json        (args carry beats)
  dialogue-author <project> <dialogue> @args.json (args carry lines)
  dialogue-get <project> <dialogue>
  system-define <project> <system> <kind> @spec.json
  scene-define <project> <scene> @args.json      (args carry graph)
  scene-validate <project> <scene>
  level-compose <project> <level> @args.json     (args carry layout)
  rate <project> <scheme> <rating> [descriptor ...]
  a11y <project>                           accessibility check (QA-03)
  summary <project>                        content summary (QA-02)
  playtest-define <project> <id> @script.json
  replay-check <project> <id>
  defect <project> <id> <state_ref> <summary words...>
  verdict <project> <pack> <ruling> <decision_ref> @subjects.json [@screenshots.json]
  channels                                 the channel registry (REL-01)
  register-account <channel> <account> <kind> <value_location>
  inspect-account <channel> <account>
  verify-account <channel> <account>       existence probe only (REL-04)
  preflight <project> <channel>            release preflight (REL-05)
  prepare <project> <channel>              prepare the release handoff (REL-06)
  call <tool> <json-args>                  any tool, raw arguments
  quit                                     end the session";

/// A parsed command.
#[derive(Debug, PartialEq)]
pub enum Command {
    Help,
    Tools,
    Projects,
    Inspect(String),
    Create {
        project: String,
        name: String,
        engine: String,
        genre_pack: String,
    },
    CastAdd {
        project: String,
        character: String,
        identity: Value,
    },
    CastLock {
        project: String,
        character: String,
        lock: Value,
    },
    React {
        project: String,
        character: String,
        emotion: String,
        posture: String,
        gesture: String,
        stance: String,
    },
    StoryDefine {
        project: String,
        arc: String,
        args: Value,
    },
    DialogueAuthor {
        project: String,
        dialogue: String,
        args: Value,
    },
    DialogueGet {
        project: String,
        dialogue: String,
    },
    SystemDefine {
        project: String,
        system: String,
        kind: String,
        args: Value,
    },
    SceneDefine {
        project: String,
        scene: String,
        args: Value,
    },
    SceneValidate {
        project: String,
        scene: String,
    },
    LevelCompose {
        project: String,
        level: String,
        args: Value,
    },
    Rate {
        project: String,
        scheme: String,
        rating: String,
        descriptors: Vec<String>,
    },
    A11y(String),
    Summary(String),
    PlaytestDefine {
        project: String,
        playtest: String,
        script: Value,
    },
    ReplayCheck {
        project: String,
        playtest: String,
    },
    Defect {
        project: String,
        defect: String,
        state_ref: String,
        summary: String,
    },
    Verdict {
        project: String,
        pack: String,
        ruling: String,
        decision_ref: String,
        subjects: Value,
        screenshots: Option<Value>,
    },
    Channels,
    RegisterAccount {
        channel: String,
        account: String,
        kind: String,
        location: String,
    },
    InspectAccount {
        channel: String,
        account: String,
    },
    VerifyAccount {
        channel: String,
        account: String,
    },
    Preflight {
        project: String,
        channel: String,
    },
    Prepare {
        project: String,
        channel: String,
    },
    Call {
        tool: String,
        args: Value,
    },
    Quit,
}

/// A usage failure: the line did not parse. Carries the line's
/// own problem, never a server state.
#[derive(Debug)]
pub struct Usage(pub String);

impl std::fmt::Display for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "usage: {}", self.0)
    }
}

fn need(tokens: &[&str], n: usize, what: &str) -> Result<(), Usage> {
    if tokens.len() < n {
        return Err(Usage(format!("{what} needs more arguments — see `help`")));
    }
    Ok(())
}

/// Read an `@file.json` token into a JSON value.
fn json_file(token: &str, what: &str) -> Result<Value, Usage> {
    let path = token.strip_prefix('@').ok_or_else(|| {
        Usage(format!(
            "{what} takes an @file.json argument, got `{token}`"
        ))
    })?;
    let text =
        std::fs::read_to_string(path).map_err(|e| Usage(format!("cannot read {path}: {e}")))?;
    serde_json::from_str(&text).map_err(|e| Usage(format!("{path} is not valid JSON: {e}")))
}

/// Parse one line. Blank lines and `#` comments parse to
/// `Help`-free no-ops: they return `Ok(None)`.
pub fn parse(line: &str) -> Result<Option<Command>, Usage> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return Ok(None);
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let head = tokens[0];
    let rest = &tokens[1..];
    let command = match head {
        "help" => Command::Help,
        "tools" => Command::Tools,
        "projects" => Command::Projects,
        "quit" | "exit" => Command::Quit,
        "inspect" => {
            need(rest, 1, "inspect")?;
            Command::Inspect(rest[0].to_string())
        }
        "create" => {
            need(rest, 4, "create")?;
            Command::Create {
                project: rest[0].to_string(),
                name: rest[1].to_string(),
                engine: rest[2].to_string(),
                genre_pack: rest[3].to_string(),
            }
        }
        "cast-add" => {
            need(rest, 3, "cast-add")?;
            Command::CastAdd {
                project: rest[0].to_string(),
                character: rest[1].to_string(),
                identity: json_file(rest[2], "cast-add")?,
            }
        }
        "cast-lock" => {
            need(rest, 3, "cast-lock")?;
            Command::CastLock {
                project: rest[0].to_string(),
                character: rest[1].to_string(),
                lock: json_file(rest[2], "cast-lock")?,
            }
        }
        "react" => {
            need(rest, 6, "react")?;
            Command::React {
                project: rest[0].to_string(),
                character: rest[1].to_string(),
                emotion: rest[2].to_string(),
                posture: rest[3].to_string(),
                gesture: rest[4].to_string(),
                stance: rest[5].to_string(),
            }
        }
        "story-define" => {
            need(rest, 3, "story-define")?;
            Command::StoryDefine {
                project: rest[0].to_string(),
                arc: rest[1].to_string(),
                args: json_file(rest[2], "story-define")?,
            }
        }
        "dialogue-author" => {
            need(rest, 3, "dialogue-author")?;
            Command::DialogueAuthor {
                project: rest[0].to_string(),
                dialogue: rest[1].to_string(),
                args: json_file(rest[2], "dialogue-author")?,
            }
        }
        "dialogue-get" => {
            need(rest, 2, "dialogue-get")?;
            Command::DialogueGet {
                project: rest[0].to_string(),
                dialogue: rest[1].to_string(),
            }
        }
        "system-define" => {
            need(rest, 4, "system-define")?;
            Command::SystemDefine {
                project: rest[0].to_string(),
                system: rest[1].to_string(),
                kind: rest[2].to_string(),
                args: json_file(rest[3], "system-define")?,
            }
        }
        "scene-define" => {
            need(rest, 3, "scene-define")?;
            Command::SceneDefine {
                project: rest[0].to_string(),
                scene: rest[1].to_string(),
                args: json_file(rest[2], "scene-define")?,
            }
        }
        "scene-validate" => {
            need(rest, 2, "scene-validate")?;
            Command::SceneValidate {
                project: rest[0].to_string(),
                scene: rest[1].to_string(),
            }
        }
        "level-compose" => {
            need(rest, 3, "level-compose")?;
            Command::LevelCompose {
                project: rest[0].to_string(),
                level: rest[1].to_string(),
                args: json_file(rest[2], "level-compose")?,
            }
        }
        "rate" => {
            need(rest, 3, "rate")?;
            Command::Rate {
                project: rest[0].to_string(),
                scheme: rest[1].to_string(),
                rating: rest[2].to_string(),
                descriptors: rest[3..].iter().map(|s| s.to_string()).collect(),
            }
        }
        "a11y" => {
            need(rest, 1, "a11y")?;
            Command::A11y(rest[0].to_string())
        }
        "summary" => {
            need(rest, 1, "summary")?;
            Command::Summary(rest[0].to_string())
        }
        "playtest-define" => {
            need(rest, 3, "playtest-define")?;
            Command::PlaytestDefine {
                project: rest[0].to_string(),
                playtest: rest[1].to_string(),
                script: json_file(rest[2], "playtest-define")?,
            }
        }
        "replay-check" => {
            need(rest, 2, "replay-check")?;
            Command::ReplayCheck {
                project: rest[0].to_string(),
                playtest: rest[1].to_string(),
            }
        }
        "defect" => {
            need(rest, 4, "defect")?;
            Command::Defect {
                project: rest[0].to_string(),
                defect: rest[1].to_string(),
                state_ref: rest[2].to_string(),
                summary: rest[3..].join(" "),
            }
        }
        "verdict" => {
            need(rest, 5, "verdict")?;
            Command::Verdict {
                project: rest[0].to_string(),
                pack: rest[1].to_string(),
                ruling: rest[2].to_string(),
                decision_ref: rest[3].to_string(),
                subjects: json_file(rest[4], "verdict")?,
                screenshots: match rest.get(5) {
                    Some(token) => Some(json_file(token, "verdict screenshots")?),
                    None => None,
                },
            }
        }
        "channels" => Command::Channels,
        "register-account" => {
            need(rest, 4, "register-account")?;
            Command::RegisterAccount {
                channel: rest[0].to_string(),
                account: rest[1].to_string(),
                kind: rest[2].to_string(),
                location: rest[3].to_string(),
            }
        }
        "inspect-account" => {
            need(rest, 2, "inspect-account")?;
            Command::InspectAccount {
                channel: rest[0].to_string(),
                account: rest[1].to_string(),
            }
        }
        "verify-account" => {
            need(rest, 2, "verify-account")?;
            Command::VerifyAccount {
                channel: rest[0].to_string(),
                account: rest[1].to_string(),
            }
        }
        "preflight" => {
            need(rest, 2, "preflight")?;
            Command::Preflight {
                project: rest[0].to_string(),
                channel: rest[1].to_string(),
            }
        }
        "prepare" => {
            need(rest, 2, "prepare")?;
            Command::Prepare {
                project: rest[0].to_string(),
                channel: rest[1].to_string(),
            }
        }
        "call" => {
            need(rest, 2, "call")?;
            let args_text = trimmed
                .strip_prefix("call")
                .and_then(|s| s.trim_start().strip_prefix(rest[0]))
                .map(str::trim)
                .ok_or_else(|| Usage("call needs a tool and JSON arguments".to_string()))?;
            let args: Value = serde_json::from_str(args_text)
                .map_err(|e| Usage(format!("call arguments are not valid JSON: {e}")))?;
            Command::Call {
                tool: rest[0].to_string(),
                args,
            }
        }
        other => return Err(Usage(format!("unknown command `{other}` — see `help`"))),
    };
    Ok(Some(command))
}

/// Run one parsed command against the facade. `Help` and
/// `Quit` are presentation concerns: they return `None` here
/// and the modes handle them.
pub fn run(facade: &mut Facade, command: &Command) -> Result<Option<Value>, ConsoleError> {
    let body = match command {
        Command::Help | Command::Quit => return Ok(None),
        Command::Tools => facade.tools()?,
        Command::Projects => facade.project_list()?,
        Command::Inspect(p) => facade.project_inspect(p)?,
        Command::Create {
            project,
            name,
            engine,
            genre_pack,
        } => facade.project_create(project, name, engine, genre_pack)?,
        Command::CastAdd {
            project,
            character,
            identity,
        } => facade.cast_add(project, character, identity.clone())?,
        Command::CastLock {
            project,
            character,
            lock,
        } => facade.cast_lock(project, character, lock.clone())?,
        Command::React {
            project,
            character,
            emotion,
            posture,
            gesture,
            stance,
        } => facade.reaction_set(project, character, emotion, posture, gesture, stance)?,
        Command::StoryDefine { project, arc, args } => {
            facade.story_define(project, arc, args.clone())?
        }
        Command::DialogueAuthor {
            project,
            dialogue,
            args,
        } => facade.dialogue_author(project, dialogue, args.clone())?,
        Command::DialogueGet { project, dialogue } => facade.dialogue_get(project, dialogue)?,
        Command::SystemDefine {
            project,
            system,
            kind,
            args,
        } => facade.system_define(project, system, kind, args.clone())?,
        Command::SceneDefine {
            project,
            scene,
            args,
        } => facade.scene_define(project, scene, args.clone())?,
        Command::SceneValidate { project, scene } => facade.scene_validate(project, scene)?,
        Command::LevelCompose {
            project,
            level,
            args,
        } => facade.level_compose(project, level, args.clone())?,
        Command::Rate {
            project,
            scheme,
            rating,
            descriptors,
        } => facade.rating_record(project, scheme, rating, descriptors)?,
        Command::A11y(p) => facade.accessibility_check(p)?,
        Command::Summary(p) => facade.content_summary(p)?,
        Command::PlaytestDefine {
            project,
            playtest,
            script,
        } => facade.playtest_define(project, playtest, script.clone())?,
        Command::ReplayCheck { project, playtest } => facade.replay_check(project, playtest)?,
        Command::Defect {
            project,
            defect,
            state_ref,
            summary,
        } => facade.defect_record(project, defect, state_ref, summary, None)?,
        Command::Verdict {
            project,
            pack,
            ruling,
            decision_ref,
            subjects,
            screenshots,
        } => facade.verdict_record(
            project,
            pack,
            ruling,
            decision_ref,
            subjects.clone(),
            screenshots.clone(),
        )?,
        Command::Channels => facade.channel_list()?,
        Command::RegisterAccount {
            channel,
            account,
            kind,
            location,
        } => facade.account_register(channel, account, kind, location)?,
        Command::InspectAccount { channel, account } => facade.account_inspect(channel, account)?,
        Command::VerifyAccount { channel, account } => facade.account_verify(channel, account)?,
        Command::Preflight { project, channel } => facade.preflight_run(project, channel)?,
        Command::Prepare { project, channel } => facade.release_prepare(project, channel)?,
        Command::Call { tool, args } => facade.call(tool, args.clone())?,
    };
    Ok(Some(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_and_comment_lines_are_noops() {
        assert!(parse("").unwrap().is_none());
        assert!(parse("   ").unwrap().is_none());
        assert!(parse("# a note").unwrap().is_none());
    }

    #[test]
    fn scalar_commands_parse() {
        assert_eq!(
            parse("inspect p1").unwrap(),
            Some(Command::Inspect("p1".to_string()))
        );
        assert_eq!(
            parse("create p1 Game godot puzzle").unwrap(),
            Some(Command::Create {
                project: "p1".to_string(),
                name: "Game".to_string(),
                engine: "godot".to_string(),
                genre_pack: "puzzle".to_string(),
            })
        );
        assert_eq!(
            parse("rate p1 esrb Teen Violence").unwrap(),
            Some(Command::Rate {
                project: "p1".to_string(),
                scheme: "esrb".to_string(),
                rating: "Teen".to_string(),
                descriptors: vec!["Violence".to_string()],
            })
        );
        assert_eq!(
            parse("preflight p1 google-play").unwrap(),
            Some(Command::Preflight {
                project: "p1".to_string(),
                channel: "google-play".to_string(),
            })
        );
    }

    #[test]
    fn defect_summary_keeps_the_whole_tail() {
        assert_eq!(
            parse("defect p1 d1 rec-9 the door never opens").unwrap(),
            Some(Command::Defect {
                project: "p1".to_string(),
                defect: "d1".to_string(),
                state_ref: "rec-9".to_string(),
                summary: "the door never opens".to_string(),
            })
        );
    }

    #[test]
    fn call_parses_raw_json() {
        assert_eq!(
            parse("call meister_lane_check {\"content_label\": \"sfw\"}").unwrap(),
            Some(Command::Call {
                tool: "meister_lane_check".to_string(),
                args: serde_json::json!({"content_label": "sfw"}),
            })
        );
    }

    #[test]
    fn usage_errors_name_the_command() {
        assert!(parse("inspect").unwrap_err().0.contains("inspect"));
        assert!(parse("frobnicate p1").unwrap_err().0.contains("frobnicate"));
        assert!(
            parse("cast-add p1 c1 identity.json")
                .unwrap_err()
                .0
                .contains("@file")
        );
    }
}
