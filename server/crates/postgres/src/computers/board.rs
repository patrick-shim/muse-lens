//! The board of the computers for the processes of the server. The apps speak to one of them and the
//! owner to the other, so each tells the news to both through the database, which keeps none of it.
use crate::{
    base::{
        audit::{AuditEvent, record},
        bell::listen_on,
    },
    database_error,
};
use async_trait::async_trait;
use chrono::Utc;
use muselens_core::{
    Error, Result,
    computers::board::{Asker, Board, ComputerBoard, News, news_of},
    contracts::orders::{ComputerOrder, ComputerSaid, GivenOrder, LastOrder, SayState},
};
use serde_json::json;
use sqlx::{PgExecutor, PgPool};
use std::sync::Arc;
use uuid::Uuid;

const CHANNEL: &str = "muselens_computers";

pub struct SharedBoard {
    pool: PgPool,
    board: Arc<Board>,
}
impl SharedBoard {
    /// The board, and the work that hears the news of the other processes. That work never ends.
    pub fn new(pool: PgPool) -> (Self, impl Future<Output = ()> + Send) {
        let board = Arc::new(Board::default());
        let hears = Arc::clone(&board);
        let from = pool.clone();
        let listening = async move {
            let heard = |told: &str| match serde_json::from_str(told) {
                Ok(news) => hears.hear(news, Utc::now()),
                // From another version of the server, while one replaces the other.
                Err(_) => tracing::debug!(event = "computer_news_unknown"),
            };
            listen_on(&from, CHANNEL, || (), heard).await;
        };
        (Self { pool, board }, listening)
    }
}

async fn tell(db: impl PgExecutor<'_>, news: &News) -> Result<()> {
    let news = serde_json::to_string(news)
        .map_err(|_| Error::internal("The news of a computer could not be written."))?;
    sqlx::query("SELECT pg_notify($1,$2)")
        .bind(CHANNEL)
        .bind(news)
        .execute(db)
        .await
        .map_err(database_error)?;
    Ok(())
}

#[async_trait]
impl ComputerBoard for SharedBoard {
    async fn say(&self, computer: Uuid, said: SayState) -> Result<Option<GivenOrder>> {
        for news in news_of(computer, said)? {
            if let News::Ended(_, ended) = &news {
                tracing::info!(event = "computer_order_ended", computer_id = %computer, request_id = %ended.id, yes = ended.done);
            }
            tell(&self.pool, &news).await?;
            self.board.hear(news, Utc::now());
        }
        Ok(self.board.waiting(computer, Utc::now()))
    }
    async fn order(
        &self,
        computer: Uuid,
        request: Uuid,
        order: ComputerOrder,
        asker: Asker<'_>,
    ) -> Result<()> {
        let same = |waiting: GivenOrder| waiting.id == request;
        if self.board.waiting(computer, Utc::now()).is_some_and(same) {
            return Ok(());
        }
        self.board.takes(computer, order, Utc::now())?;
        let by_computer;
        let (actor, id) = match asker {
            Asker::Owner(name) => ("admin", name),
            Asker::Computer(own) => {
                by_computer = own.to_string();
                ("agent", by_computer.as_str())
            }
        };
        let news = News::Asked(computer, GivenOrder { id: request, order });
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        record(
            &mut transaction,
            AuditEvent {
                actor_type: actor,
                actor_id: id,
                action: "agent.order",
                target_type: "agent",
                target_id: Some(&computer.to_string()),
                detail: json!({"order": order, "id": request}),
            },
        )
        .await?;
        tell(&mut *transaction, &news).await?;
        transaction.commit().await.map_err(database_error)?;
        tracing::info!(event = "computer_ordered", computer_id = %computer, request_id = %request, kind = ?order, source = actor);
        self.board.hear(news, Utc::now());
        Ok(())
    }
    fn said(&self, computer: Uuid) -> Option<ComputerSaid> {
        self.board.said(computer, Utc::now())
    }
    fn last_order(&self, computer: Uuid) -> Option<LastOrder> {
        self.board.last(computer, Utc::now())
    }
    fn mark(&self) -> String {
        self.board.mark(Utc::now())
    }
}
