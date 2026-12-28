//! The VM owns the primary lease. The gap in the extra cards' positions is eth0.
use super::*;
use crate::model::EgressPolicy;
use rusqlite::Transaction;

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS vm_network_cards (
    id TEXT PRIMARY KEY, vm_id TEXT NOT NULL, position INTEGER NOT NULL CHECK(position BETWEEN 0 AND 3),
    internet INTEGER NOT NULL, security_group_id TEXT,
    UNIQUE(vm_id, position), CHECK(id <> vm_id)
) STRICT;";

#[derive(Debug, Clone, Copy)]
pub(crate) struct Card {
    pub id: Uuid,
    pub network_id: Uuid,
    pub egress: EgressPolicy,
    pub group: Option<Uuid>,
}

impl Card {
    pub fn primary(vm: &VmRecord) -> Self {
        Self {
            id: vm.id,
            network_id: vm.micro_network_id,
            egress: vm.egress_policy,
            group: vm.security_group_id,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CardEdit {
    pub card: Card,
    pub subnet: SubnetSpec,
    pub ipv4: Option<Ipv4Addr>,
}

fn corrupt(id: Uuid) -> IpamError {
    IpamError::CorruptLease {
        vm_id: id,
        reason: "invalid network card or lease".into(),
    }
}

fn extra_ids(conn: &Connection, vm: Uuid) -> rusqlite::Result<Vec<String>> {
    conn.prepare("SELECT id FROM vm_network_cards WHERE vm_id=?1 ORDER BY position")?
        .query_map([vm.to_string()], |r| r.get(0))?
        .collect()
}

impl Store {
    pub(crate) fn address_in_use(&self, ip: Ipv4Addr, own: Uuid) -> rusqlite::Result<bool> {
        self.lock()
            .prepare(
                "SELECT 1 FROM network_leases WHERE ipv4=?1 AND vm_id<>?2 AND released_at IS NULL",
            )?
            .exists(params![ip.to_string(), own.to_string()])
    }

    pub(crate) fn card_ids(&self, vm: Uuid) -> Result<Vec<Uuid>, IpamError> {
        let mut ids = vec![vm];
        for id in extra_ids(&self.lock(), vm)? {
            ids.push(id.parse().map_err(|_| corrupt(vm))?);
        }
        Ok(ids)
    }

    pub(crate) fn cards(&self, vm: &VmRecord) -> Result<Vec<Card>, IpamError> {
        self.card_rows(vm)?.into_iter().collect()
    }

    // Restore valid siblings even if one lease or security group was lost.
    pub(crate) fn card_rows(
        &self,
        vm: &VmRecord,
    ) -> Result<Vec<Result<Card, IpamError>>, IpamError> {
        let conn = self.lock();
        let mut statement = conn.prepare(
            "SELECT c.position,c.id,l.micro_network_id,c.internet,c.security_group_id
             FROM vm_network_cards c LEFT JOIN network_leases l ON c.id=l.vm_id AND l.released_at IS NULL
             WHERE c.vm_id=?1 ORDER BY c.position")?;
        let mut rows = statement.query([vm.id.to_string()])?;
        let mut cards = vec![Ok(Card::primary(vm))];
        while let Some(row) = rows.next()? {
            let position = usize::from(row.get::<_, u8>(0)?);
            if position > cards.len() || cards.len() >= 4 {
                return Err(corrupt(vm.id));
            }
            let uuid = |s: String| s.parse().map_err(|_| corrupt(vm.id));
            let card = (|| {
                Ok(Card {
                    id: uuid(row.get(1)?)?,
                    network_id: uuid(row.get(2)?)?,
                    egress: if row.get(3)? {
                        EgressPolicy::Internet
                    } else {
                        EgressPolicy::Isolated
                    },
                    group: row.get::<_, Option<String>>(4)?.map(uuid).transpose()?,
                })
            })();
            cards.insert(position, card);
        }
        Ok(cards)
    }

    pub(crate) fn card_lease(&self, card: Card) -> Result<Lease, IpamError> {
        let conn = self.lock();
        let lease =
            ipam::active_lease(&conn, card.id)?.ok_or(IpamError::NotLeased { vm_id: card.id })?;
        if !lease_on_network(&conn, card)? {
            return Err(corrupt(card.id));
        }
        Ok(lease)
    }

    pub(crate) fn extra_group_members(
        &self,
        group: Uuid,
    ) -> Result<HashSet<Uuid>, PersistenceError> {
        let conn = self.lock();
        conn.prepare("SELECT vm_id FROM vm_network_cards WHERE security_group_id=?1")?
            .query_map([group.to_string()], |row| row.get::<_, String>(0))?
            .map(|row| {
                row?.parse().map_err(|_| PersistenceError::CorruptRecord {
                    id: group.to_string(),
                    reason: "invalid card owner".into(),
                })
            })
            .collect()
    }

    pub(crate) fn dhcp_snapshot(&self) -> Result<(u64, Vec<Lease>), IpamError> {
        let conn = self.lock();
        // Every reservation publishes a hostname. Static cards have no DHCP client.
        Ok((ipam::current_revision(&conn)?, ipam::dhcp_leases(&conn)?))
    }

    pub(crate) fn save_vm_edit(&self, vm: &VmRecord, edits: &[CardEdit]) -> Result<(), IpamError> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if execute_record(&tx, UPDATE_SQL, vm)? == 0 {
            return Err(corrupt(vm.id));
        }
        if !edits.is_empty() {
            replace_cards(&tx, vm, edits)?;
        }
        workspace_setups::update_progress(&tx, vm)?;
        tx.commit()?;
        Ok(())
    }
}

fn lease_on_network(conn: &Connection, card: Card) -> rusqlite::Result<bool> {
    conn.prepare(
        "SELECT 1 FROM network_leases
         WHERE vm_id=?1 AND micro_network_id=?2 AND released_at IS NULL",
    )?
    .exists(params![card.id.to_string(), card.network_id.to_string()])
}

fn replace_cards(tx: &Transaction<'_>, vm: &VmRecord, edits: &[CardEdit]) -> Result<(), IpamError> {
    let mut old = extra_ids(tx, vm.id)?;
    old.push(vm.id.to_string());
    for id in &old {
        let id = Uuid::parse_str(id).map_err(|_| corrupt(vm.id))?;
        if !edits.iter().any(|edit| edit.card.id == id) {
            ipam::release(tx, id)?;
        }
    }
    for edit in edits {
        let id = edit.card.id;
        if !old.contains(&id.to_string()) {
            ipam::allocate(tx, id, edit.subnet)?;
        } else if edit.ipv4.is_none() && !lease_on_network(tx, edit.card)? {
            ipam::rotate(tx, id, edit.subnet, &HashSet::new())?;
        }
        if let Some(ip) = edit.ipv4 {
            ipam::move_to(tx, id, edit.subnet, ip)?;
        }
    }

    let primary = edits
        .iter()
        .find(|e| e.card.network_id == vm.micro_network_id)
        .ok_or_else(|| corrupt(vm.id))?
        .card
        .id;
    if primary != vm.id {
        // A temporary ID keeps the unique active-lease index valid throughout the swap.
        let temporary = Uuid::new_v4();
        for (from, to) in [(vm.id, temporary), (primary, vm.id), (temporary, primary)] {
            tx.execute(
                "UPDATE network_leases SET vm_id=?2 WHERE vm_id=?1 AND released_at IS NULL",
                params![from.to_string(), to.to_string()],
            )?;
        }
        ipam::bump_lease_revision(tx)?;
    }
    tx.execute(
        "DELETE FROM vm_network_cards WHERE vm_id=?1",
        [vm.id.to_string()],
    )?;
    for (position, edit) in edits.iter().enumerate() {
        let card = edit.card;
        if card.id == primary {
            continue;
        }
        let id = if card.id == vm.id { primary } else { card.id };
        tx.execute(
            "INSERT INTO vm_network_cards(id,vm_id,position,internet,security_group_id)
            VALUES(?1,?2,?3,?4,?5)",
            params![
                id.to_string(),
                vm.id.to_string(),
                position as i64,
                card.egress == EgressPolicy::Internet,
                card.group.map(|v| v.to_string())
            ],
        )?;
    }
    Ok(())
}

pub(super) fn delete_cards(tx: &Transaction<'_>, vm: Uuid) -> Result<(), PersistenceError> {
    let changed = tx.execute(
        "UPDATE network_leases SET released_at=datetime('now')
         WHERE released_at IS NULL AND
             (vm_id=?1 OR vm_id IN (SELECT id FROM vm_network_cards WHERE vm_id=?1))",
        [vm.to_string()],
    )?;
    if changed > 0 {
        ipam::bump_lease_revision(tx)?;
    }
    tx.execute(
        "DELETE FROM vm_network_cards WHERE vm_id=?1",
        [vm.to_string()],
    )?;
    Ok(())
}

// An older service can move the primary onto a network already used by a static card.
fn release_duplicates(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    let mut statement = tx.prepare(
        "WITH extras AS (
            SELECT c.id, c.vm_id, c.position, l.micro_network_id,
                   v.micro_network_id AS primary_network,
                   row_number() OVER (
                       PARTITION BY c.vm_id, l.micro_network_id ORDER BY c.position
                   ) AS ordinal
            FROM vm_network_cards c JOIN vms v ON v.id=c.vm_id
            JOIN network_leases l ON l.vm_id=c.id AND l.released_at IS NULL
            WHERE l.micro_network_id IS NOT NULL
         )
         SELECT id, vm_id, position, micro_network_id FROM extras
         WHERE micro_network_id=primary_network OR ordinal>1 ORDER BY position DESC",
    )?;
    let duplicates = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, u8>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if duplicates.is_empty() {
        return Ok(());
    }
    for (id, vm, position, network) in duplicates {
        tx.execute(
            "UPDATE network_leases SET released_at=datetime('now')
             WHERE vm_id=?1 AND released_at IS NULL",
            [&id],
        )?;
        tx.execute("DELETE FROM vm_network_cards WHERE id=?1", [&id])?;
        // Close each gap in order without colliding with the unique position index.
        for next in position + 1..4 {
            tx.execute(
                "UPDATE vm_network_cards SET position=position-1 WHERE vm_id=?1 AND position=?2",
                params![vm, next],
            )?;
        }
        tracing::warn!(vm_id=%vm, card_id=%id, network_id=%network, "removing duplicate network card");
    }
    ipam::bump_lease_revision(tx)
}

// Older services only delete the VM row and release the primary lease.
pub(super) fn recover_deleted(conn: &mut Connection) -> Result<(), PersistenceError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let deleted = tx
        .prepare(
            "SELECT DISTINCT vm_id FROM vm_network_cards c
         WHERE NOT EXISTS(SELECT 1 FROM vms WHERE id=c.vm_id)",
        )?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for owner in deleted {
        let vm = owner.parse().map_err(|_| PersistenceError::CorruptRecord {
            id: owner,
            reason: "invalid card owner".into(),
        })?;
        delete_cards(&tx, vm)?;
    }
    release_duplicates(&tx)?;
    tx.commit()?;
    Ok(())
}
