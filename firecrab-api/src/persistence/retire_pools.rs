use rusqlite::Connection;

// Firecrab 0.5.3 kept warm VMs in pools. Their disks and network leases belong to the VMs.
pub(super) fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute_batch(
        "UPDATE vms SET purpose = 'instance' WHERE purpose = 'pool';
         DROP TABLE IF EXISTS vm_pool_leases;
         DROP TABLE IF EXISTS vm_pool_members;
         DROP TABLE IF EXISTS vm_pools;",
    )?;
    tx.commit()
}

#[cfg(test)]
mod tests;
