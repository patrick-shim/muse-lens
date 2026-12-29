//! The answers that the server keeps to give the same one to a request that comes twice. After
//! 30 days no app asks again. Only the owner of the schema may delete them, never the server.
use chrono::{DateTime, Utc};
use muselens_core::{Error, Result};
use serde::Serialize;
use sqlx::{PgPool, Postgres, Transaction};

/// Both times have to be over: when it ends, and 30 days after it was made.
const OLD: &str = "kind='replay' AND expires_at<=$1 AND created_at<=$1-interval '30 days'";

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct OldAnswers {
    /// Of this moment. The same moment gives the same count again.
    pub until: DateTime<Utc>,
    pub old: i64,
    pub kept: i64,
}

pub async fn count(pool: &PgPool, until: Option<DateTime<Utc>>) -> Result<OldAnswers> {
    let mut transaction = pool.begin().await.map_err(crate::database_error)?;
    let found = count_in(&mut transaction, until).await?;
    transaction
        .rollback()
        .await
        .map_err(crate::database_error)?;
    Ok(found)
}

async fn count_in(
    transaction: &mut Transaction<'_, Postgres>,
    until: Option<DateTime<Utc>>,
) -> Result<OldAnswers> {
    let (now, until): (DateTime<Utc>, DateTime<Utc>) =
        sqlx::query_as("SELECT statement_timestamp(),coalesce($1,statement_timestamp())")
            .bind(until)
            .fetch_one(&mut **transaction)
            .await
            .map_err(crate::database_error)?;
    if until > now {
        return Err(Error::invalid("The moment has to be in the past."));
    }
    let (old, kept) = sqlx::query_as(&format!(
        "SELECT count(*) FILTER (WHERE {OLD}),count(*) FILTER (WHERE NOT ({OLD}))
           FROM library.receipts WHERE kind='replay'"
    ))
    .bind(until)
    .fetch_one(&mut **transaction)
    .await
    .map_err(crate::database_error)?;
    Ok(OldAnswers { until, old, kept })
}

/// All of them or none: another count than the one that was looked at changes nothing.
pub async fn delete(pool: &PgPool, until: DateTime<Utc>, expected: i64) -> Result<OldAnswers> {
    let mut transaction = pool.begin().await.map_err(crate::database_error)?;
    sqlx::query("SET LOCAL lock_timeout='10s'")
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    let found = count_in(&mut transaction, Some(until)).await?;
    if found.old != expected {
        return Err(Error::conflict(
            "There is another number of old answers than expected. Nothing was deleted.",
        ));
    }
    // Whatever else points to an answer, the database refuses to delete it. These two are the
    // ones it is quick for, and neither may take its own rows along.
    let expected_links: bool = sqlx::query_scalar(
        "SELECT array_agg(conrelid::regclass::text||confdeltype::text ORDER BY conrelid::regclass::text)
                =ARRAY['library.eventsa','library.processing_tasksa']
           FROM pg_constraint WHERE contype='f' AND confrelid='library.receipts'::regclass",
    )
    .fetch_one(&mut *transaction)
    .await
    .map_err(crate::database_error)?;
    if !expected_links {
        return Err(Error::conflict(
            "Another table points to the answers. Nothing was deleted.",
        ));
    }
    // PostgreSQL looks for each deleted row in both tables. They go before anyone sees them,
    // so the database keeps its structure.
    for statement in [
        "CREATE INDEX old_answer_events ON library.events(receipt_id) WHERE receipt_id IS NOT NULL",
        "CREATE INDEX old_answer_tasks ON library.processing_tasks(receipt_id) WHERE receipt_id IS NOT NULL",
    ] {
        sqlx::query(statement)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
    }
    let deleted = sqlx::query(&format!("DELETE FROM library.receipts WHERE {OLD}"))
        .bind(until)
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?
        .rows_affected();
    if i64::try_from(deleted) != Ok(expected) {
        return Err(Error::conflict(
            "The old answers changed meanwhile. Nothing was deleted.",
        ));
    }
    sqlx::query("DROP INDEX library.old_answer_events,library.old_answer_tasks")
        .execute(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(
        "INSERT INTO library.events(event_type,source_key,occurred_at,actor,detail)
         VALUES('old_answers_deleted',gen_random_uuid()::text,clock_timestamp(),'native-operator',
                jsonb_build_object('until',$1::timestamptz,'deleted',$2::bigint,'kept',$3::bigint))",
    )
    .bind(until)
    .bind(found.old)
    .bind(found.kept)
    .execute(&mut *transaction)
    .await
    .map_err(crate::database_error)?;
    transaction.commit().await.map_err(crate::database_error)?;
    Ok(found)
}
