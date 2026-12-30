use std::path::PathBuf;

use pulse_core::{
    Change, Keeper, Load, Location, Problem, ProblemKind, ProjectId, Server, UNMAPPED, Workspace,
};
use pulse_settings::{Database, HiddenColumns};

use crate::ui::rows::{Column, Columns};

const FILE: &str = "pulsereader.db";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedSource {
    pub server: Option<String>,
    pub folder: String,
    pub name: String,
    pub load: Load,
}

#[derive(Clone, Debug)]
pub struct Saved {
    pub name: String,
    pub sources: Vec<SavedSource>,
    pub servers: Vec<Server>,
}

pub struct Store {
    path: Option<PathBuf>,
    database: Option<Database>,
}

impl Store {
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self {
            path: folder.map(|folder| folder.join(FILE)),
            database: None,
        }
    }

    fn database(&mut self, create: bool) -> Result<Option<&mut Database>, Problem> {
        if self.database.is_none() {
            let Some(path) = &self.path else {
                return if create {
                    Err(Problem::new(
                        ProblemKind::NotFound,
                        "There’s no home folder to save projects in.",
                        "Set PULSE_TUI_HOME to a folder.",
                    ))
                } else {
                    Ok(None)
                };
            };
            if !create && !path.exists() {
                return Ok(None);
            }
            self.database = Some(Database::open(path)?);
        }
        Ok(self.database.as_mut())
    }

    pub fn columns(&mut self) -> Result<Columns, Problem> {
        let mut columns = Columns::default();
        let Some(database) = self.database(false)? else {
            return Ok(columns);
        };
        let hidden = database.layout()?.hidden_columns.unwrap_or_default();
        let hidden = [hidden.time, hidden.level, hidden.file, hidden.fields];
        for (column, hidden) in Column::ALL.into_iter().zip(hidden) {
            columns.set(column, !hidden);
        }
        Ok(columns)
    }

    pub fn keep_columns(&mut self, columns: Columns) -> Result<(), Problem> {
        if self.path.is_none() {
            return Ok(());
        }
        let Some(database) = self.database(true)? else {
            return Ok(());
        };
        let [time, level, file, fields] = Column::ALL.map(|column| !columns.shows(column));
        let mut layout = database.layout()?;
        layout.hidden_columns = Some(HiddenColumns {
            time,
            level,
            file,
            fields,
        });
        database.save_layout(&layout)
    }

    pub fn projects(&mut self) -> Result<Vec<Saved>, Problem> {
        let Some(database) = self.database(false)? else {
            return Ok(Vec::new());
        };
        let workspace = database.load()?;
        let mut projects: Vec<Saved> = workspace
            .projects
            .iter()
            .filter(|project| project.id != UNMAPPED)
            .map(|project| saved(&workspace, project.id, &project.name))
            .collect();
        projects.sort_by_key(|project| project.name.to_lowercase());
        Ok(projects)
    }

    pub fn find(&mut self, name: &str) -> Result<Option<Saved>, Problem> {
        Ok(self
            .projects()?
            .into_iter()
            .find(|project| project.name.to_lowercase() == name.to_lowercase()))
    }

    pub fn save(
        &mut self,
        name: &str,
        sources: &[SavedSource],
        servers: &[Server],
    ) -> Result<(), Problem> {
        let Some(database) = self.database(true)? else {
            return Ok(());
        };
        let mut workspace = database.load()?;
        workspace.settle();
        let held = workspace
            .projects
            .iter()
            .find(|project| project.name.to_lowercase() == name.to_lowercase())
            .map(|project| project.id);
        let id = match held {
            Some(UNMAPPED) => {
                return Err(Problem::new(
                    ProblemKind::NotAllowed,
                    format!("{name} is a name PulseReader keeps for itself."),
                    "Pick another name.",
                ));
            }
            Some(id) => {
                empty(&mut workspace, id)?;
                id
            }
            None => {
                workspace.apply(Change::CreateProject(name.into()))?;
                workspace.projects.first().map_or(UNMAPPED, |new| new.id)
            }
        };
        for source in sources {
            let location = match &source.server {
                Some(server) => Location::Server(server.clone()),
                None => Location::ThisComputer,
            };
            workspace.add_source(id, location, &source.folder, &source.name, source.load)?;
        }
        for server in servers {
            match workspace
                .servers
                .iter_mut()
                .find(|held| held.name == server.name)
            {
                Some(held) => *held = server.clone(),
                None => workspace.servers.push(server.clone()),
            }
        }
        database.save(&workspace)
    }

    pub fn forget(&mut self, name: &str) -> Result<bool, Problem> {
        let Some(database) = self.database(false)? else {
            return Ok(false);
        };
        let mut workspace = database.load()?;
        let Some(id) = workspace
            .projects
            .iter()
            .find(|p| p.id != UNMAPPED && p.name.to_lowercase() == name.to_lowercase())
            .map(|p| p.id)
        else {
            return Ok(false);
        };
        empty(&mut workspace, id)?;
        workspace.apply(Change::DeleteProject(id))?;
        database.save(&workspace)?;
        Ok(true)
    }
}

fn empty(workspace: &mut Workspace, project: ProjectId) -> Result<(), Problem> {
    let held: Vec<_> = workspace
        .sources_of(project)
        .map(|source| source.id)
        .collect();
    for source in held {
        workspace.apply(Change::RemoveSource(source))?;
    }
    Ok(())
}

fn saved(workspace: &Workspace, project: ProjectId, name: &str) -> Saved {
    let sources: Vec<SavedSource> = workspace
        .sources_of(project)
        .map(|source| SavedSource {
            server: match &source.location {
                Location::Server(server) => Some(server.clone()),
                Location::ThisComputer => None,
            },
            folder: source.folder.clone(),
            name: source.name.clone(),
            load: source.load,
        })
        .collect();
    let servers = workspace
        .servers
        .iter()
        .filter(|server| {
            sources
                .iter()
                .any(|source| source.server.as_deref() == Some(server.name.as_str()))
        })
        .cloned()
        .collect();
    Saved {
        name: name.into(),
        sources,
        servers,
    }
}

#[cfg(test)]
mod tests {
    use pulse_core::SignIn;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("pulse_tui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    fn source(server: Option<&str>, name: &str) -> SavedSource {
        SavedSource {
            server: server.map(String::from),
            folder: "/var/log".into(),
            name: name.into(),
            load: Load::LastLines(10),
        }
    }

    #[test]
    fn hidden_columns_are_kept_for_next_time() {
        let folder = folder("columns");
        let mut store = Store::new(Some(folder.clone()));
        assert_eq!(store.columns().unwrap(), Columns::default());
        assert!(!folder.exists());
        let mut columns = Columns::default();
        columns.set(Column::Time, false);
        columns.set(Column::Fields, false);
        store.keep_columns(columns).unwrap();
        let mut other = Store::new(Some(folder.clone()));
        assert_eq!(other.columns().unwrap(), columns);
        assert!(other.projects().unwrap().is_empty());
        store.keep_columns(Columns::default()).unwrap();
        assert_eq!(other.columns().unwrap(), Columns::default());
        assert!(Store::new(None).keep_columns(columns).is_ok());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn projects_are_saved_replaced_and_forgotten() {
        let folder = folder("store");
        let mut store = Store::new(Some(folder.clone()));
        assert!(store.projects().unwrap().is_empty());
        assert!(!folder.exists());
        let web = Server {
            name: "me@web:22".into(),
            host: "web".into(),
            port: 22,
            user: "me".into(),
            sign_in: SignIn::Password,
        };
        let held = [
            source(None, "app.log"),
            source(Some("me@web:22"), "api.log"),
        ];
        store
            .save("Api", &held, std::slice::from_ref(&web))
            .unwrap();
        let mut other = Store::new(Some(folder.clone()));
        let found = other.find("api").unwrap().unwrap();
        assert_eq!(found.name, "Api");
        assert_eq!(found.sources, held);
        assert_eq!(found.servers, [web]);
        store.save("api", &[source(None, "new.log")], &[]).unwrap();
        let found = other.find("Api").unwrap().unwrap();
        assert_eq!(found.sources, [source(None, "new.log")]);
        assert_eq!(other.projects().unwrap().len(), 1);
        assert!(other.forget("API").unwrap());
        assert!(!other.forget("api").unwrap());
        assert!(store.projects().unwrap().is_empty());
        assert!(store.save("UnMapped", &held, &[]).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
