//! Which life of the database this is, in one row of the settings. A database that comes back
//! from a backup begins a new one. The photo folder names the life that stores photos in it, so
//! an old server that is switched on again leaves it alone. The row says only which one this is;
//! whoever looks at the folder decides with [`Life::standing`].
use muselens_core::{Error, Result};
use serde_json::Value;
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

const FIND: &str =
    "SELECT document FROM library.settings WHERE category='deployment' AND name='life' AND active";
/// Another program may have begun it meanwhile.
const BEGIN: &str = "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,activated_at,activated_by,active)
 VALUES('deployment','life',1,1,jsonb_build_object('id',gen_random_uuid(),'claims',false),$1,clock_timestamp(),clock_timestamp(),$1,true)
 ON CONFLICT(category,name,revision_no) DO NOTHING";
const CLAIMS: &str = "UPDATE library.settings SET document=document||jsonb_build_object('claims',$1::boolean),activated_at=clock_timestamp(),activated_by=$2
 WHERE category='deployment' AND name='life' AND active";
const ANEW: &str = "UPDATE library.settings SET document=document||jsonb_build_object('id',gen_random_uuid(),'claims',true),activated_at=clock_timestamp(),activated_by=$1
 WHERE category='deployment' AND name='life' AND active";
const ENDED: &str =
    "WITH ended AS (UPDATE library.clients SET enabled=false,revoked_at=clock_timestamp()
 WHERE kind=ANY($1) AND revoked_at IS NULL RETURNING kind)
 SELECT count(*) FILTER(WHERE kind='desktop') FROM ended";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Life {
    pub id: Uuid,
    /// The owner wants this one to store the photos, whoever did before.
    pub claims: bool,
}
/// What a life may do with a photo folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Stores,
    /// The folder has to name this life first.
    Claims,
    /// Another one stores there.
    Waits,
}
impl Life {
    /// `named` is the life that the folder names.
    pub fn standing(&self, named: Option<Uuid>) -> Standing {
        match named {
            Some(named) if named == self.id => Standing::Stores,
            Some(_) if !self.claims => Standing::Waits,
            _ => Standing::Claims,
        }
    }
}

pub async fn life(connection: &mut PgConnection, actor: &str) -> Result<Life> {
    if let Some(life) = find(connection).await? {
        return Ok(life);
    }
    sqlx::query(BEGIN)
        .bind(actor)
        .execute(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    find(connection)
        .await?
        .ok_or_else(|| Error::conflict("The life of this database is not known."))
}
async fn find(connection: &mut PgConnection) -> Result<Option<Life>> {
    let document: Option<Value> = sqlx::query_scalar(FIND)
        .fetch_optional(connection)
        .await
        .map_err(crate::database_error)?;
    document
        .map(|document| {
            let id = document["id"].as_str().and_then(|id| id.parse().ok());
            id.zip(document["claims"].as_bool())
                .map(|(id, claims)| Life { id, claims })
                .ok_or_else(|| Error::conflict("The stored life of the database is invalid."))
        })
        .transpose()
}
/// Whether this life takes the photo folder from the one that has it.
pub async fn claims(connection: &mut PgConnection, claims: bool, actor: &str) -> Result<()> {
    life(connection, actor).await?;
    sqlx::query(CLAIMS)
        .bind(claims)
        .bind(actor)
        .execute(connection)
        .await
        .map(drop)
        .map_err(crate::database_error)
}

/// What a database from a backup needs before a server may use it. Everybody who signed in, and
/// unless the owner keeps them every computer, has to be let in again: one that was sent away
/// after the backup would otherwise be back. Says how many computers those are.
pub async fn begin_anew(
    connection: &mut PgConnection,
    keep_computers: bool,
    actor: &str,
) -> Result<i64> {
    let mut change = connection.begin().await.map_err(crate::database_error)?;
    life(&mut change, actor).await?;
    sqlx::query(ANEW)
        .bind(actor)
        .execute(&mut *change)
        .await
        .map_err(crate::database_error)?;
    let kinds: &[&str] = if keep_computers {
        &["admin_session", "enrollment"]
    } else {
        &["admin_session", "enrollment", "credential", "desktop"]
    };
    let computers = sqlx::query_scalar(ENDED)
        .bind(kinds)
        .fetch_one(&mut *change)
        .await
        .map_err(crate::database_error)?;
    change.commit().await.map_err(crate::database_error)?;
    Ok(computers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_changes_hands_only_when_nobody_has_it_or_the_owner_wants_it() {
        let [mine, other] = [1, 2].map(Uuid::from_u128);
        let of = |claims, named| Life { id: mine, claims }.standing(named);
        assert_eq!(of(false, None), Standing::Claims);
        assert_eq!(of(false, Some(mine)), Standing::Stores);
        assert_eq!(of(false, Some(other)), Standing::Waits);
        assert_eq!(of(true, Some(other)), Standing::Claims);
    }
}
