use crate::{now, Error, Result, Store};
use rusqlite::{params, Connection};

pub(crate) fn upgrade(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS hidden_projects(repo_cwd TEXT PRIMARY KEY, hidden_at TEXT NOT NULL);")?;
    Ok(())
}

fn list(db: &Connection) -> Result<Vec<String>> {
    let mut stmt = db.prepare("SELECT repo_cwd FROM hidden_projects ORDER BY repo_cwd")?;
    let rows = stmt
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

impl Store {
    pub fn list_hidden_projects(&self) -> Result<Vec<String>> {
        self.read(list)
    }

    pub fn set_project_hidden(&self, repo_cwd: &str, hidden: bool) -> Result<Vec<String>> {
        if repo_cwd.is_empty() {
            return Err(Error::Invalid("repo_cwd must not be empty"));
        }
        let repo_cwd = repo_cwd.to_owned();
        self.write(move |db| {
            if hidden {
                db.execute(
                    "INSERT OR IGNORE INTO hidden_projects(repo_cwd, hidden_at) VALUES (?1, ?2)",
                    params![repo_cwd, now(db)?],
                )?;
            } else {
                db.execute(
                    "DELETE FROM hidden_projects WHERE repo_cwd = ?1",
                    [&repo_cwd],
                )?;
            }
            list(db)
        })
    }
}
