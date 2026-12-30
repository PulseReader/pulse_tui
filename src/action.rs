#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Search,
    Older,
    Newer,
    OnlyMatches,
    ClearSearch,
    Time,
    ClearTime,
    Follow,
    Top,
    Bottom,
    Menu,
    Around,
    Select,
    Copy,
    CopyLine,
    Details,
    Sidebar,
    Wrap,
    Fields,
    Columns,
    AllColumns,
    Utc,
    Levels,
    AllLevels,
    Files,
    AllFiles,
    LoadOlder,
    LoadAll,
    Open,
    Projects,
    Save,
    NextTab,
    PrevTab,
    CloseTab,
    Reconnect,
    Disconnect,
    Commands,
    Help,
    Keys,
    Quit,
}

const COMMANDS: [Action; 38] = [
    Action::Search,
    Action::OnlyMatches,
    Action::Older,
    Action::Newer,
    Action::ClearSearch,
    Action::Time,
    Action::ClearTime,
    Action::Follow,
    Action::Around,
    Action::Copy,
    Action::CopyLine,
    Action::Select,
    Action::Menu,
    Action::Details,
    Action::Sidebar,
    Action::Wrap,
    Action::Fields,
    Action::Columns,
    Action::AllColumns,
    Action::Utc,
    Action::Levels,
    Action::AllLevels,
    Action::Files,
    Action::AllFiles,
    Action::Open,
    Action::Projects,
    Action::Save,
    Action::NextTab,
    Action::PrevTab,
    Action::CloseTab,
    Action::LoadOlder,
    Action::LoadAll,
    Action::Top,
    Action::Bottom,
    Action::Reconnect,
    Action::Disconnect,
    Action::Help,
    Action::Keys,
];

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::Search => "Search",
            Self::Older => "Older match",
            Self::Newer => "Newer match",
            Self::OnlyMatches => "Show only matches",
            Self::ClearSearch => "Clear the search",
            Self::Time => "Choose a time range",
            Self::ClearTime => "Show all times",
            Self::Follow => "Follow new lines",
            Self::Top => "Go to the first line",
            Self::Bottom => "Go to the newest line",
            Self::Menu => "Actions for this line",
            Self::Around => "Show lines around this one",
            Self::Select => "Select lines",
            Self::Copy => "Copy the message",
            Self::CopyLine => "Copy the line as written",
            Self::Details => "Show or hide details",
            Self::Sidebar => "Show or hide the side panel",
            Self::Wrap => "Wrap long lines",
            Self::Fields => "Show or hide fields",
            Self::Columns => "Show or hide columns",
            Self::AllColumns => "Show all columns",
            Self::Utc => "Local time or UTC",
            Self::Levels => "Choose levels",
            Self::AllLevels => "Show all levels",
            Self::Files => "Choose files",
            Self::AllFiles => "Show all files",
            Self::LoadOlder => "Load older lines",
            Self::LoadAll => "Load whole logs",
            Self::Open => "Open logs",
            Self::Projects => "Saved projects",
            Self::Save => "Save this tab as a project",
            Self::NextTab => "Next tab",
            Self::PrevTab => "Previous tab",
            Self::CloseTab => "Close this tab",
            Self::Reconnect => "Reconnect to the server",
            Self::Disconnect => "Disconnect from the server",
            Self::Commands => "All commands",
            Self::Help => "Keys and mouse",
            Self::Keys => "Change key bindings",
            Self::Quit => "Quit",
        }
    }
}

fn in_order(wanted: &str, name: &str) -> bool {
    let mut chars = name.chars();
    wanted
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|c| chars.any(|held| held == c))
}

pub fn matching(typed: &str) -> Vec<Action> {
    let typed = typed.trim().to_lowercase();
    let mut found: Vec<(u8, Action)> = COMMANDS
        .into_iter()
        .chain([Action::Quit])
        .filter_map(|action| {
            let name = action.name().to_lowercase();
            let rank = if name.starts_with(&typed) {
                0
            } else if typed.split_whitespace().all(|word| name.contains(word)) {
                1
            } else if in_order(&typed, &name) {
                2
            } else {
                return None;
            };
            Some((rank, action))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, action)| action).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_narrows_the_commands_best_first() {
        assert_eq!(matching("").len(), COMMANDS.len() + 1);
        assert_eq!(matching("search")[0], Action::Search);
        assert_eq!(matching("only match")[0], Action::OnlyMatches);
        assert_eq!(matching("load whole"), [Action::LoadAll]);
        assert!(matching("sap").contains(&Action::Save));
        assert!(matching("zzz").is_empty());
    }
}
