//! Closes the passes once every post of the list was looked at.
use super::*;

/// Close only after publication inspection has classified the finite scope.
/// Both full-scan passes retain their independent server-side eligible-set proof.
pub async fn close(
    discovery: &mut Discovery,
    api: &ApiClient,
    job: &ClaimResponse,
    journal: &Journal,
    s: &Settings,
    lease: &Lease,
    pipe: &NativePipe,
) -> Result<()> {
    if discovery.coverage_closed {
        return Ok(());
    }
    if discovery.passes.is_empty() {
        return Err(Error::new(Kind::Protocol));
    }
    if discovery.unresolved_count != 0
        || discovery.passes.iter().any(|pass| pass.coverage_incomplete)
    {
        let _ = pipe.event(&format!("Coverage remains open: {} registered member identities need verification; primary collection coverage must be resolved before completion. Verified photos are preserved.",discovery.unresolved_count),true).await;
        return Err(Error::new(Kind::IncompleteWork));
    }
    for pass in &discovery.passes {
        let ack = send(
            api,
            job,
            journal,
            s,
            lease,
            Batch {
                mode: &pass.mode,
                pass: pass.pass,
                reload: pass.reload,
                sequence: pass.sequence,
                observations: &[],
                final_batch: true,
                reached_end: true,
                coverage_incomplete: false,
                restart_checkpoint: false,
            },
        )
        .await
        .map_err(|error| {
            if error.kind == Kind::Conflict {
                Error::new(Kind::IncompleteWork)
            } else {
                error
            }
        })?;
        let expected = if pass.mode == "full_rescan" && pass.pass == 1 {
            "reload_required"
        } else {
            "closed"
        };
        if ack.scan_state.as_str() != expected {
            return Err(Error::new(Kind::Protocol));
        }
    }
    discovery.coverage_closed = true;
    Ok(())
}
