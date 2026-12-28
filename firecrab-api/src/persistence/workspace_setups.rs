use super::{PersistenceError, Store};
use crate::workspace_setup::SavedSetup;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use uuid::Uuid;

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS workspace_setups (
 id TEXT PRIMARY KEY, vm_id TEXT NOT NULL UNIQUE, record TEXT NOT NULL
) STRICT;";

fn decode(id: &str, vm: &str, json: &str) -> Result<SavedSetup, PersistenceError> {
    let saved: SavedSetup = serde_json::from_str(json).map_err(|_| corrupt())?;
    if saved.progress.id.to_string() != id
        || saved.progress.vm_id.to_string() != vm
        || saved.request.id != saved.progress.id
    {
        return Err(corrupt());
    }
    Ok(saved)
}
fn corrupt() -> PersistenceError {
    PersistenceError::CorruptRecord {
        id: "workspace_setup".into(),
        reason: "invalid workspace setup identity".into(),
    }
}

impl Store {
    pub(crate) fn workspace_setup(&self, id: Uuid) -> Result<Option<SavedSetup>, PersistenceError> {
        let row: Option<(String, String)> = self
            .lock()
            .query_row(
                "SELECT vm_id,record FROM workspace_setups WHERE id=?1",
                [id.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(vm, json)| decode(&id.to_string(), &vm, &json))
            .transpose()
    }
    pub(crate) fn workspace_setups(&self) -> Result<Vec<SavedSetup>, PersistenceError> {
        let conn = self.lock();
        let mut statement =
            conn.prepare("SELECT id,vm_id,record FROM workspace_setups ORDER BY rowid DESC")?;
        statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .map(|row| {
                let (id, vm, json) = row?;
                decode(&id, &vm, &json)
            })
            .collect()
    }
    pub(crate) fn save_workspace_setup(&self, saved: &SavedSetup) -> Result<(), PersistenceError> {
        let json = serde_json::to_string(saved).map_err(|_| corrupt())?;
        if saved.request.id != saved.progress.id {
            return Err(corrupt());
        }
        let updated=self.lock().execute("INSERT INTO workspace_setups(id,vm_id,record) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET record=excluded.record WHERE workspace_setups.vm_id=excluded.vm_id",params![saved.progress.id.to_string(),saved.progress.vm_id.to_string(),json])?;
        if updated != 1 {
            return Err(corrupt());
        }
        Ok(())
    }
    /// Writes a renamed setup and, when it exists, its VM row's name in one transaction.
    /// Any failure rolls back both, so the workspace and VM never disagree on disk.
    pub(crate) fn rename_workspace_setup(
        &self,
        saved: &SavedSetup,
        rename_vm: bool,
    ) -> Result<(), PersistenceError> {
        let json = serde_json::to_string(saved).map_err(|_| corrupt())?;
        let id = saved.progress.id.to_string();
        let vm = saved.progress.vm_id.to_string();
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if rename_vm
            && tx.execute(
                "UPDATE vms SET name=?2 WHERE id=?1",
                params![vm, saved.progress.name],
            )? != 1
        {
            return Err(PersistenceError::MissingVm {
                id: saved.progress.vm_id,
            });
        }
        if tx.execute(
            "UPDATE workspace_setups SET record=?3 WHERE id=?1 AND vm_id=?2",
            params![id, vm, json],
        )? != 1
        {
            return Err(corrupt());
        }
        tx.commit()?;
        Ok(())
    }
}

pub(super) fn update_progress(
    tx: &rusqlite::Transaction<'_>,
    vm: &crate::model::VmRecord,
) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE workspace_setups SET record=json_set(record,
       '$.progress.name',?2,'$.progress.cpu',?3,'$.progress.ram',?4,
       '$.progress.diskGb',?5,'$.progress.microNetworkId',?6)
       WHERE vm_id=?1 AND json_extract(record,'$.progress.state')='failed'",
        params![
            vm.id.to_string(),
            vm.name,
            vm.cpu,
            vm.ram,
            vm.disk_gb,
            vm.micro_network_id.to_string()
        ],
    )?;
    Ok(())
}

impl Store {
    pub(crate) fn setup_for_vm(&self, vm: Uuid) -> Result<Option<SavedSetup>, PersistenceError> {
        let key = vm.to_string();
        self.lock()
            .query_row(
                "SELECT id,record FROM workspace_setups WHERE vm_id=?1",
                [&key],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
            .map(|(id, json)| decode(&id, &key, &json))
            .transpose()
    }
}
