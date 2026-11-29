use std::fmt::Display;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::fsutil::write_private_atomic;
use crate::report::Format;

pub const SKILL: &str = include_str!("../plugins/aurl/skills/aurl/SKILL.md");
pub const AGENT_HOME_ENV: &str = "AURL_AGENT_HOME";
const MARKER_PREFIX: &str = "<!-- aurl-skill-version: ";
const MARKER_SUFFIX: &str = " -->";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Cursor,
}

impl Agent {
    pub fn as_str(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Cursor => "cursor",
        }
    }

    fn dir_name(self) -> &'static str {
        match self {
            Agent::Claude => ".claude",
            Agent::Cursor => ".cursor",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    User,
    Project,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::User => "user",
            Scope::Project => "project",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub agent: Agent,
    pub scope: Scope,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Roots {
    pub home: PathBuf,
    pub project: PathBuf,
}

impl Roots {
    pub fn resolve(
        get: impl Fn(&str) -> Option<String>,
        home: Option<PathBuf>,
        project: PathBuf,
    ) -> Result<Roots, SkillError> {
        let home = get(AGENT_HOME_ENV)
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or(home)
            .ok_or(SkillError::NoHomeDir)?;
        Ok(Roots { home, project })
    }
}

pub fn skill_file(target: Target, roots: &Roots) -> PathBuf {
    let base = match target.scope {
        Scope::User => &roots.home,
        Scope::Project => &roots.project,
    };
    base.join(target.agent.dir_name())
        .join("skills")
        .join("aurl")
        .join("SKILL.md")
}

pub fn installed_text(version: &str) -> String {
    format!(
        "{}\n{}{}{}\n",
        SKILL.trim_end(),
        MARKER_PREFIX,
        version,
        MARKER_SUFFIX
    )
}

fn marker_version(text: &str) -> Option<&str> {
    text.trim_end()
        .lines()
        .last()?
        .strip_prefix(MARKER_PREFIX)?
        .strip_suffix(MARKER_SUFFIX)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Created,
    UpToDate,
    Updated { from: String },
    Conflict,
}

impl Action {
    fn as_str(&self) -> &'static str {
        match self {
            Action::Created => "created",
            Action::UpToDate => "up_to_date",
            Action::Updated { .. } => "updated",
            Action::Conflict => "conflict",
        }
    }
}

pub fn decide(existing: Option<&str>, version: &str) -> Action {
    let Some(existing) = existing else {
        return Action::Created;
    };
    if existing == installed_text(version) {
        return Action::UpToDate;
    }
    match marker_version(existing) {
        Some(from) if from != version => Action::Updated {
            from: from.to_string(),
        },
        _ => Action::Conflict,
    }
}

#[derive(Debug, PartialEq)]
pub enum SkillError {
    NoHomeDir,
    Io(String),
    Conflicts(Vec<PathBuf>),
}

impl Display for SkillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SkillError::NoHomeDir => write!(
                f,
                "can not find home directory (set {} to choose where the skill is written)",
                AGENT_HOME_ENV
            ),
            SkillError::Io(s) => write!(f, "{}", s),
            SkillError::Conflicts(files) => {
                write!(
                    f,
                    "Not written, because the file was not written by this version of aurl or was edited (use --force to replace it):"
                )?;
                for file in files {
                    write!(f, "\n  - {}", file.display())?;
                }
                Ok(())
            }
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Installed {
    pub target: Target,
    pub file: PathBuf,
    pub action: Action,
}

fn read_existing(file: &Path) -> Result<Option<String>, SkillError> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(SkillError::Io(format!("{}: {}", file.display(), e))),
    }
}

pub fn install(
    targets: &[Target],
    roots: &Roots,
    version: &str,
    force: bool,
) -> Result<Vec<Installed>, SkillError> {
    let mut plan = Vec::new();
    for target in targets {
        let file = skill_file(*target, roots);
        let action = decide(read_existing(&file)?.as_deref(), version);
        plan.push(Installed {
            target: *target,
            file,
            action,
        });
    }
    let conflicts: Vec<PathBuf> = plan
        .iter()
        .filter(|i| i.action == Action::Conflict)
        .map(|i| i.file.clone())
        .collect();
    if !conflicts.is_empty() && !force {
        return Err(SkillError::Conflicts(conflicts));
    }
    for installed in &plan {
        if installed.action != Action::UpToDate {
            write_private_atomic(&installed.file, &installed_text(version))
                .map_err(SkillError::Io)?;
        }
    }
    Ok(plan)
}

pub fn render_installed(installed: &[Installed], version: &str, format: Format) -> String {
    match format {
        Format::Plain => installed
            .iter()
            .map(|i| {
                let what = match &i.action {
                    Action::Created => "created".to_string(),
                    Action::UpToDate => "up to date".to_string(),
                    Action::Updated { from } => format!("updated (aurl {} -> {})", from, version),
                    Action::Conflict => "replaced".to_string(),
                };
                format!("{} {}", what, i.file.display())
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Format::Json => json!({
            "skills": installed.iter().map(|i| json!({
                "agent": i.target.agent.as_str(),
                "scope": i.target.scope.as_str(),
                "path": i.file.display().to_string(),
                "action": i.action.as_str(),
            })).collect::<Vec<_>>(),
        })
        .to_string(),
    }
}

pub fn render_paths(targets: &[Target], roots: &Roots, format: Format) -> String {
    let files: Vec<(Target, PathBuf)> = targets
        .iter()
        .map(|t| (*t, skill_file(*t, roots)))
        .collect();
    match format {
        Format::Plain => files
            .iter()
            .map(|(t, file)| {
                format!(
                    "{} ({}): {}",
                    t.agent.as_str(),
                    t.scope.as_str(),
                    file.display()
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Format::Json => json!({
            "skills": files.iter().map(|(t, file)| json!({
                "agent": t.agent.as_str(),
                "scope": t.scope.as_str(),
                "path": file.display().to_string(),
            })).collect::<Vec<_>>(),
        })
        .to_string(),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::test_support::TempDir;

    fn roots(dir: &TempDir) -> Roots {
        Roots {
            home: dir.path().join("home"),
            project: dir.path().join("project"),
        }
    }

    fn user(agent: Agent) -> Target {
        Target {
            agent,
            scope: Scope::User,
        }
    }

    #[test]
    fn the_embedded_skill_has_the_frontmatter_an_agent_needs() {
        assert!(
            SKILL.starts_with("---\nname: aurl\ndescription: "),
            "{}",
            SKILL
        );
        assert!(SKILL.matches("\n---\n").count() >= 1);
    }

    #[test]
    fn the_skill_forbids_reading_the_secret_directories() {
        for directory in ["~/.config/aurl/", "~/.local/state/aurl/"] {
            assert!(SKILL.contains(directory), "{}", directory);
        }
    }

    #[test]
    fn the_skill_says_what_to_do_for_every_exit_status() {
        for row in ["| `0` |", "| `1` |", "| `2` |", "| `3` |", "| `22` |"] {
            assert!(SKILL.contains(row), "{}", row);
        }
        assert!(SKILL.contains("aurl login <profile>"));
        assert!(SKILL.contains("aurl exec"));
    }

    #[test]
    fn the_plugin_version_is_the_crate_version() {
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../plugins/aurl/.claude-plugin/plugin.json"))
                .unwrap();
        assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn every_command_the_skill_names_exists() {
        for command in [
            "aurl init",
            "aurl login",
            "aurl logout",
            "aurl status",
            "aurl profile list",
            "aurl profile show",
            "aurl profile validate",
            "aurl profile doctor",
        ] {
            assert!(SKILL.contains(command), "{}", command);
        }
    }

    #[test]
    fn files_go_where_each_agent_looks() {
        let r = Roots {
            home: PathBuf::from("/h"),
            project: PathBuf::from("/p"),
        };
        assert_eq!(
            skill_file(user(Agent::Claude), &r),
            PathBuf::from("/h/.claude/skills/aurl/SKILL.md")
        );
        assert_eq!(
            skill_file(user(Agent::Cursor), &r),
            PathBuf::from("/h/.cursor/skills/aurl/SKILL.md")
        );
        let project = Target {
            agent: Agent::Claude,
            scope: Scope::Project,
        };
        assert_eq!(
            skill_file(project, &r),
            PathBuf::from("/p/.claude/skills/aurl/SKILL.md")
        );
    }

    #[test]
    fn the_agent_home_variable_replaces_the_home_directory() {
        let r = Roots::resolve(
            |key| (key == AGENT_HOME_ENV).then(|| "/custom".to_string()),
            Some(PathBuf::from("/real")),
            PathBuf::from("/p"),
        )
        .unwrap();
        assert_eq!(r.home, PathBuf::from("/custom"));
        assert_eq!(
            Roots::resolve(|_| None, None, PathBuf::from("/p")),
            Err(SkillError::NoHomeDir)
        );
    }

    #[test]
    fn what_to_do_with_an_existing_file() {
        let current = installed_text("1.0.0");
        assert_eq!(decide(None, "1.0.0"), Action::Created);
        assert_eq!(decide(Some(&current), "1.0.0"), Action::UpToDate);
        assert_eq!(
            decide(Some(&current), "1.1.0"),
            Action::Updated {
                from: "1.0.0".to_string()
            }
        );
        let edited = current.replace("# aurl", "# my aurl");
        assert_eq!(decide(Some(&edited), "1.0.0"), Action::Conflict);
        assert_eq!(decide(Some("my own skill\n"), "1.0.0"), Action::Conflict);
        assert_eq!(decide(Some(SKILL), "1.0.0"), Action::Conflict);
    }

    #[test]
    fn installing_twice_changes_nothing_and_a_newer_version_updates() {
        let dir = TempDir::new("skill-install");
        let r = roots(&dir);
        let targets = [user(Agent::Claude), user(Agent::Cursor)];
        let first = install(&targets, &r, "1.0.0", false).unwrap();
        assert!(first.iter().all(|i| i.action == Action::Created));
        let written = fs::read_to_string(&first[0].file).unwrap();
        assert_eq!(written, installed_text("1.0.0"));
        let second = install(&targets, &r, "1.0.0", false).unwrap();
        assert!(second.iter().all(|i| i.action == Action::UpToDate));
        let third = install(&targets, &r, "1.1.0", false).unwrap();
        assert!(
            third
                .iter()
                .all(|i| matches!(&i.action, Action::Updated { from } if from == "1.0.0"))
        );
        assert_eq!(
            fs::read_to_string(&third[1].file).unwrap(),
            installed_text("1.1.0")
        );
    }

    #[test]
    fn a_foreign_file_stops_everything_unless_forced() {
        let dir = TempDir::new("skill-conflict");
        let r = roots(&dir);
        let cursor = skill_file(user(Agent::Cursor), &r);
        fs::create_dir_all(cursor.parent().unwrap()).unwrap();
        fs::write(&cursor, "my own skill\n").unwrap();
        let targets = [user(Agent::Claude), user(Agent::Cursor)];
        let error = install(&targets, &r, "1.0.0", false).unwrap_err();
        assert_eq!(error, SkillError::Conflicts(vec![cursor.clone()]));
        assert!(
            !skill_file(user(Agent::Claude), &r).exists(),
            "nothing is written"
        );
        assert_eq!(fs::read_to_string(&cursor).unwrap(), "my own skill\n");
        install(&targets, &r, "1.0.0", true).unwrap();
        assert_eq!(
            fs::read_to_string(&cursor).unwrap(),
            installed_text("1.0.0")
        );
    }

    #[test]
    fn the_report_names_each_file_and_action() {
        let dir = TempDir::new("skill-report");
        let r = roots(&dir);
        let installed = install(&[user(Agent::Claude)], &r, "1.0.0", false).unwrap();
        let plain = render_installed(&installed, "1.0.0", Format::Plain);
        assert!(
            plain.starts_with("created ") && plain.ends_with("SKILL.md"),
            "{}",
            plain
        );
        let json = render_installed(&installed, "1.0.0", Format::Json);
        assert!(
            json.contains(r#""action":"created""#) && json.contains(r#""agent":"claude""#),
            "{}",
            json
        );
        assert!(
            render_paths(&[user(Agent::Cursor)], &r, Format::Plain).starts_with("cursor (user): ")
        );
    }
}
