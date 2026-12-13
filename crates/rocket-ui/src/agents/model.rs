//! Saved metadata contains no process handles, output, credentials or implicit startup.
use crate::i18n::tr;
use rocket_git::{Error, Result};
use serde_json::{Value, json};
use std::path::PathBuf;

pub const MAX_SESSIONS: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Provider {
    #[default]
    Claude,
    Codex,
    Copilot,
    Custom,
}
impl Provider {
    pub const ALL: [Self; 4] = [Self::Claude, Self::Codex, Self::Copilot, Self::Custom];
    pub fn key(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Copilot => "copilot",
            Self::Custom => "custom",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Copilot => "GitHub Copilot",
            Self::Custom => "Custom command",
        }
    }
    /// Where this preset's program is: the path chosen by hand, else where Rocket looks
    /// for it. Neither is checked here, so the path may name no file.
    pub fn installed(self, chosen: Chosen) -> String {
        let by_hand = match self {
            Self::Claude => chosen.claude,
            Self::Codex => chosen.codex,
            Self::Copilot => chosen.copilot,
            Self::Custom => "",
        }
        .trim();
        if !by_hand.is_empty() {
            return by_hand.to_owned();
        }
        let path = match self {
            Self::Claude => rocket_git::DraftProvider::Claude.default_program(),
            Self::Codex => rocket_git::DraftProvider::Codex.default_program(),
            Self::Copilot => super::discovery::copilot(),
            Self::Custom => None,
        };
        path.map_or_else(String::new, |p| p.to_string_lossy().into_owned())
    }
    pub fn command(self, chosen: Chosen) -> Command {
        Command {
            program: self.installed(chosen),
            // The reviewed binary is held while the session runs. Updates are
            // an explicit action outside Rocket, not a side effect of launch.
            arguments: if self == Self::Copilot {
                "--no-auto-update"
            } else {
                ""
            }
            .into(),
        }
    }
}

/// The presets' programs chosen by hand with Browse, used before looking for them.
/// Claude Code's and Codex's are the AI features' own settings; GitHub Copilot's is
/// kept with Agents. Empty means none was chosen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Chosen<'a> {
    pub claude: &'a str,
    pub codex: &'a str,
    pub copilot: &'a str,
}
impl<'a> Chosen<'a> {
    pub fn of(drafting: &'a crate::commit_draft::Settings, copilot: &'a str) -> Self {
        use rocket_git::DraftProvider::{Claude, Codex};
        Self {
            claude: drafting.program_setting_of(Claude),
            codex: drafting.program_setting_of(Codex),
            copilot,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Command {
    pub program: String,
    /// Literal argv entries; never a shell command, template or automatic prompt.
    pub arguments: String,
}
impl Command {
    pub fn args(&self) -> Vec<String> {
        self.arguments.lines().map(str::to_owned).collect()
    }
    pub fn validate(&self) -> Result<()> {
        if !rocket_git::valid_custom_program_path(std::path::Path::new(&self.program))
            || self.args().len() > 64
            || self.arguments.len() > 16000
            || self.args().iter().any(|a| !visible(a))
        {
            return Err(invalid(
                tr("Choose an absolute executable and at most 64 literal argument lines without hidden characters."),
            ));
        }
        Ok(())
    }
}

/// What a session can start from on the repository's host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Issue,
    Pull,
    Run,
}
impl Kind {
    pub const ALL: [Self; 3] = [Self::Issue, Self::Pull, Self::Run];
    pub fn key(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::Pull => "pull",
            Self::Run => "run",
        }
    }
}

/// A pull request's branch on the remote it was read from, and the commit the session
/// started on: where Integrate pushes the agent's commits back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PushBack {
    pub remote: String,
    pub branch: String,
    pub head: String,
}

/// The issue, pull request or CI run a session started from. Only what names and links
/// it is saved; the host's text is not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    pub kind: Kind,
    /// The issue's or pull request's number; a run's id.
    pub number: u64,
    pub title: String,
    pub url: String,
    /// The host's name as Hosting shows it: "GitHub", "GitLab".
    pub host: String,
    pub repository: String,
    pub push: Option<PushBack>,
}
impl Origin {
    /// "#482", or a run's title.
    pub fn short(&self) -> String {
        match self.kind {
            Kind::Run => self.title.clone(),
            _ => format!("#{}", self.number),
        }
    }
    pub fn validate(&self) -> Result<()> {
        let web = self.url.starts_with("https://")
            || self.url.starts_with("http://127.0.0.1:")
            || self.url.starts_with("http://localhost:");
        let fine = |s: &str, max: usize| s.len() <= max && visible(s);
        let push = self.push.as_ref().is_none_or(|p| {
            !p.remote.is_empty()
                && fine(&p.remote, 256)
                && !p.remote.starts_with('-')
                && !p.branch.is_empty()
                && fine(&p.branch, 1024)
                && !p.branch.starts_with('-')
                && matches!(p.head.len(), 40 | 64)
                && p.head.bytes().all(|b| b.is_ascii_hexdigit())
        });
        if self.number == 0
            || !web
            || !fine(&self.url, 2048)
            || self.url.contains(char::is_whitespace)
            || !fine(&self.title, 1024)
            || !fine(&self.host, 64)
            || !fine(&self.repository, 1024)
            || !push
        {
            return Err(invalid(tr("Invalid saved issue or pull request for this session.")));
        }
        Ok(())
    }
    fn encode(&self) -> Value {
        json!({"kind":self.kind.key(),"number":self.number,"title":self.title,"url":self.url,"host":self.host,"repository":self.repository,
            "push":self.push.as_ref().map(|p|json!({"remote":p.remote,"branch":p.branch,"head":p.head}))})
    }
    fn decode(v: &Value) -> Option<Self> {
        let text = |v: &Value, k: &str| v[k].as_str().map(str::to_owned);
        let push = if v["push"].is_null() {
            None
        } else {
            let p = &v["push"];
            Some(PushBack { remote: text(p, "remote")?, branch: text(p, "branch")?, head: text(p, "head")? })
        };
        Some(Self {
            kind: Kind::ALL.into_iter().find(|k| Some(k.key()) == v["kind"].as_str())?,
            number: v["number"].as_u64()?,
            title: text(v, "title")?,
            url: text(v, "url")?,
            host: text(v, "host")?,
            repository: text(v, "repository")?,
            push,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    /// The issue, pull request or run it started from, if any.
    pub origin: Option<Origin>,
    pub attention: bool,
    pub last_activity: super::events::Activity,
    pub tracking: bool,
    pub conversation: Option<String>,
    pub approval: Option<String>,
    pub id: u64,
    pub name: String,
    pub source: PathBuf,
    pub destination: PathBuf,
    pub branch: String,
    pub base: String,
    pub provider: Provider,
    pub command: Command,
    pub setup: Option<Command>,
}
impl Record {
    pub fn validate(&self) -> Result<()> {
        if self.conversation.as_deref().is_some_and(|s|!super::events::valid_id(s))
            || self.approval.as_deref().is_some_and(|s|s.len()!=64 || !s.bytes().all(|b|b.is_ascii_hexdigit())) {
            return Err(invalid(tr("Invalid saved conversation identity or executable review.")));
        }
        if self.name.trim().is_empty()
            || self.name.len() > 160
            || !visible(&self.name)
            || !self.source.is_absolute()
            || !self.destination.is_absolute()
            || [&self.branch, &self.base]
                .iter()
                .any(|s| s.is_empty() || s.len() > 1024 || !visible(s))
        {
            return Err(invalid(
                tr("Enter a task name, branch, base and absolute worktree folder."),
            ));
        }
        self.command.validate()?;
        if let Some(c) = &self.setup {
            c.validate()?;
        }
        if let Some(o) = &self.origin {
            o.validate()?;
        }
        Ok(())
    }
}
fn visible(s: &str) -> bool {
    !s.chars().any(|c| c.is_control() || matches!(c,'\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
}
pub(super) fn invalid(s: &str) -> Error {
    Error::InvalidInput(s.into())
}

pub(crate) fn encode(records: &[Record]) -> std::io::Result<Vec<u8>> {
    if records.len() > MAX_SESSIONS {
        return Err(std::io::Error::other("Too many agent sessions"));
    }
    let mut ids = std::collections::HashSet::new();
    let command = |c: &Command| json!({"program":c.program,"arguments":c.arguments});
    let mut rows = Vec::new();
    for r in records {
        r.validate().map_err(std::io::Error::other)?;
        if r.id == 0
            || r.id >= (1 << 63)
            || !ids.insert(r.id)
            || r.source.to_str().is_none()
            || r.destination.to_str().is_none()
        {
            return Err(std::io::Error::other("Invalid agent session identity"));
        }
        rows.push(json!({"id":r.id,"name":r.name,"source":r.source,"destination":r.destination,"branch":r.branch,"base":r.base,"provider":r.provider.key(),"command":command(&r.command),"setup":r.setup.as_ref().map(command),"tracking":r.tracking,"conversation":r.conversation,"approval":r.approval,"attention":r.attention,"last_activity":r.last_activity.label(),"origin":r.origin.as_ref().map(Origin::encode)}));
    }
    serde_json::to_vec(&rows).map_err(std::io::Error::other)
}
pub(crate) fn decode(bytes: &[u8]) -> std::io::Result<Vec<Record>> {
    let bad = || std::io::Error::other("Invalid saved agent sessions");
    let v: Value = serde_json::from_slice(bytes).map_err(std::io::Error::other)?;
    let rows = v.as_array().ok_or_else(bad)?;
    if rows.len() > MAX_SESSIONS {
        return Err(bad());
    }
    let text = |v: &Value, k: &str| v[k].as_str().map(str::to_owned).ok_or_else(bad);
    let command = |v: &Value| -> std::io::Result<Command> {
        Ok(Command {
            program: text(v, "program")?,
            arguments: text(v, "arguments")?,
        })
    };
    let mut records = Vec::new();
    for v in rows {
        records.push(Record {
            // Saved before sessions could start from an issue or pull request: none.
            origin: if v["origin"].is_null() { None } else { Some(Origin::decode(&v["origin"]).ok_or_else(bad)?) },
            attention: if v["attention"].is_null(){false}else{v["attention"].as_bool().ok_or_else(bad)?},
            last_activity: if v["last_activity"].is_null(){Default::default()}else{super::events::Activity::ALL.into_iter().find(|a|Some(a.label())==v["last_activity"].as_str()).ok_or_else(bad)?},
            tracking: if v["tracking"].is_null(){false}else{v["tracking"].as_bool().ok_or_else(bad)?},
            conversation: if v["conversation"].is_null(){None}else{Some(text(v,"conversation")?)},
            approval: if v["approval"].is_null(){None}else{Some(text(v,"approval")?)},
            id: v["id"].as_u64().ok_or_else(bad)?,
            name: text(v, "name")?,
            source: PathBuf::from(text(v, "source")?),
            destination: PathBuf::from(text(v, "destination")?),
            branch: text(v, "branch")?,
            base: text(v, "base")?,
            provider: Provider::ALL
                .into_iter()
                .find(|p| Some(p.key()) == v["provider"].as_str())
                .ok_or_else(bad)?,
            command: command(&v["command"])?,
            setup: if v["setup"].is_null() {
                None
            } else {
                Some(command(&v["setup"])?)
            },
        });
    }
    encode(&records)?;
    Ok(records)
}
