//! The posts that the server says are left to look at.
use super::*;

/// A checkpoint contributes work only when its attested coverage agrees with
/// the live fenced worklist. Reused open passes are the server's continuation.
pub async fn checkpoint(
    api: &ApiClient,
    job: &ClaimResponse,
    lease: &Lease,
    pipe: &NativePipe,
) -> Result<Discovery> {
    let checkpoint = job
        .resume_discovery
        .as_ref()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let closed = checkpoint.state == ResumeDiscoveryMode::Closed;
    let passes = if checkpoint.state == ResumeDiscoveryMode::Finalize {
        checkpoint
            .passes
            .iter()
            .map(|pass| PassClosure {
                mode: checkpoint.mode.as_str().to_owned(),
                pass: pass.pass_number,
                reload: pass.reload_id,
                sequence: pass.next_batch_sequence,
                coverage_incomplete: false,
            })
            .collect()
    } else {
        Vec::new()
    };
    let work = read_worklist(api, job, lease, checkpoint.reached_end, closed, passes).await?;
    if checkpoint.state == ResumeDiscoveryMode::Finalize && work.unresolved_count != 0 {
        return Err(Error::new(Kind::Protocol));
    }
    publish_worklist(&work, pipe).await?;
    Ok(work)
}
/// The posts that are known of a list whose end nobody has seen yet.
pub async fn known(
    api: &ApiClient,
    job: &ClaimResponse,
    lease: &Lease,
    pipe: &NativePipe,
) -> Result<Discovery> {
    let work = read_worklist(api, job, lease, false, false, Vec::new()).await?;
    publish_worklist(&work, pipe).await?;
    Ok(work)
}
pub(super) async fn read_worklist(
    api: &ApiClient,
    job: &ClaimResponse,
    lease: &Lease,
    reached_end: bool,
    coverage_closed: bool,
    passes: Vec<PassClosure>,
) -> Result<Discovery> {
    let mut posts = Vec::new();
    let mut after = 0;
    let mut counts = None;
    let mut seen = BTreeSet::new();
    loop {
        lease.check().await?;
        let mut body = lease_body(job);
        body["after_post_id"] = json!(after);
        body["limit"] = json!(200);
        body["ownership_skips"] = json!(true);
        body["post_skips"] = json!(true);
        let page: JobWorklistResponse = api
            .read(
                &format!("/api/v1/jobs/{}/worklist", job.job_id),
                Some(&body),
            )
            .await?;
        if page.job_id != job.job_id
            || page.run_id != job.run_id
            || page.fence_generation != job.fence_generation
            || page.posts.len() > 200
            || page.scope_total < 0
            || page.history_terminal_count < 0
            || page.history_terminal_count > page.scope_total
            || page.unresolved_count < 0
            || page.unresolved_count > page.scope_total - page.history_terminal_count
            || (page.coverage_closed && page.unresolved_count != 0)
            || page.ownership_skipped_count.is_none()
            || page.acquisition_skipped_count.is_none()
        {
            return Err(Error::new(Kind::Protocol));
        }
        // A list that this very run read to its end is not as the claim said. A new claim knows it.
        if page.coverage_closed != coverage_closed {
            return Err(Error::new(Kind::Protocol).at_operation("job.worklist"));
        }
        let current = (
            page.scope_total,
            page.history_terminal_count,
            page.coverage_closed,
            page.unresolved_count,
            page.ownership_skipped_count.unwrap_or_default(),
            page.acquisition_skipped_count.unwrap_or_default(),
        );
        if counts.is_some_and(|c| c != current) {
            return Err(Error::new(Kind::Protocol));
        }
        counts = Some(current);
        for post in page.posts {
            if post.post_id <= after
                || !seen.insert(post.shortcode.clone())
                || post.acquisition_skipped == Some(false)
                || (post.acquisition_skipped == Some(true)
                    && (post.ownership_skipped == Some(true)
                        || (post
                            .skip_stage
                            .is_none_or(|stage| stage.as_str() != "membership")
                            && post.membership_state != MembershipState::Verified)
                        || post.skip_stage.is_none()
                        || post.skip_reason.is_none()))
                || (post.acquisition_skipped.is_none()
                    && (post.skip_stage.is_some() || post.skip_reason.is_some()))
                || post.ownership_skipped == Some(false)
                || post.ownership_skip_eligible == Some(false)
                || (post.ownership_skip_eligible == Some(true)
                    && (post.ownership_skipped == Some(true)
                        || post.membership_state != MembershipState::Unresolved))
            {
                return Err(Error::new(Kind::Protocol));
            }
            after = post.post_id;
            posts.push(post);
        }
        let expected = current.0 - current.1;
        if posts.len() as i64 > expected {
            return Err(Error::new(Kind::Protocol));
        }
        match page.next_after_post_id {
            None => {
                if posts.len() as i64 != expected {
                    return Err(Error::new(Kind::Protocol));
                }
                break;
            }
            Some(cursor) if cursor == after && (posts.len() as i64) < expected => {}
            _ => return Err(Error::new(Kind::Protocol)),
        }
    }
    let unresolved_in_worklist = posts
        .iter()
        .filter(|post| {
            post.membership_state == MembershipState::Unresolved
                && post.ownership_skipped != Some(true)
                && post.acquisition_skipped != Some(true)
        })
        .count() as i64;
    let skipped_in_worklist = posts
        .iter()
        .filter(|post| post.ownership_skipped == Some(true))
        .count() as i64;
    let acquisition_skipped_in_worklist = posts
        .iter()
        .filter(|post| post.acquisition_skipped == Some(true))
        .count() as i64;
    if counts.is_none_or(|counts| {
        counts.3 != unresolved_in_worklist
            || counts.4 != skipped_in_worklist
            || counts.5 != acquisition_skipped_in_worklist
    }) {
        return Err(Error::new(Kind::Protocol));
    }
    posts.sort_by_key(|p| (p.discovery_position, p.post_id));
    if reached_end {
        posts.reverse();
    }
    let (scope_total, history_terminal, coverage_closed, unresolved_count, _, _) =
        counts.ok_or_else(|| Error::new(Kind::Protocol))?;
    let mut shortcodes = Vec::new();
    let mut membership_skip_candidates = Vec::new();
    let mut ownership_skipped = Vec::new();
    let mut acquisition_skipped = Vec::new();
    let mut finished = Vec::new();
    for post in posts {
        if post.acquisition_skipped == Some(true) {
            let skipped = AcquisitionSkip {
                shortcode: post.shortcode,
                stage: post.skip_stage.ok_or_else(|| Error::new(Kind::Protocol))?,
                reason: post.skip_reason.ok_or_else(|| Error::new(Kind::Protocol))?,
            };
            skipped.validate()?;
            acquisition_skipped.push(skipped);
        } else if post.ownership_skipped == Some(true) {
            ownership_skipped.push(post.shortcode);
        } else if post.membership_state == MembershipState::Verified {
            if post.finished == Some(true) {
                finished.push(post.shortcode.clone());
            }
            shortcodes.push(post.shortcode);
        } else if reached_end {
            membership_skip_candidates.push(post.shortcode);
        }
    }
    Ok(Discovery {
        shortcodes,
        membership_skip_candidates,
        ownership_skipped,
        acquisition_skipped,
        finished,
        scope_total,
        shown_total: 0,
        history_terminal,
        coverage_closed,
        unresolved_count,
        reached_end,
        left: false,
        passes,
    })
}
pub(super) async fn publish_worklist(work: &Discovery, pipe: &NativePipe) -> Result<()> {
    pipe.progress(Update::Scope {
        total: work.scope_total.max(work.shown_total),
        history: work.history_terminal,
        coverage_closed: work.coverage_closed,
        unresolved_count: work.unresolved_count,
        ownership_skipped: &work.ownership_skipped,
        acquisition_skipped: &work.acquisition_skipped,
        finished: &work.finished,
    })
    .await?;
    pipe.trace("discovery","end","info",json!({}),json!({"phase":"response","scope_total":work.scope_total,"history_terminal":work.history_terminal,"reached_end":work.reached_end,"coverage_closed":work.coverage_closed,"unresolved_count":work.unresolved_count,"outcome":if work.coverage_closed {"accepted"} else {"incomplete"}}),None);
    Ok(())
}
/// The list after this run skipped posts. A post whose page `failed` in it may be skipped as well: the
/// server gives one up that failed too often, and says so only here.
pub async fn reread_after_skips(
    discovery: &mut Discovery,
    (skipped, acquisition_skipped): (&BTreeSet<String>, &BTreeSet<String>),
    failed: &BTreeSet<String>,
    api: &ApiClient,
    job: &ClaimResponse,
    lease: &Lease,
    pipe: &NativePipe,
) -> Result<()> {
    let mut current = read_worklist(
        api,
        job,
        lease,
        discovery.reached_end,
        discovery.coverage_closed,
        Vec::new(),
    )
    .await?;
    if current.scope_total != discovery.scope_total
        || current.history_terminal != discovery.history_terminal
        || current.ownership_skipped.iter().collect::<BTreeSet<_>>()
            != discovery
                .ownership_skipped
                .iter()
                .chain(skipped.iter())
                .collect()
        || current
            .acquisition_skipped
            .iter()
            .map(|skip| &skip.shortcode)
            .filter(|code| !failed.contains(*code))
            .collect::<BTreeSet<_>>()
            != discovery
                .acquisition_skipped
                .iter()
                .map(|skip| &skip.shortcode)
                .chain(acquisition_skipped.iter())
                .filter(|code| !failed.contains(*code))
                .collect()
        || discovery
            .acquisition_skipped
            .iter()
            .any(|skip| !current.acquisition_skipped.contains(skip))
    {
        return Err(Error::new(Kind::Protocol));
    }
    current.shown_total = discovery.shown_total;
    publish_worklist(&current, pipe).await?;
    current.passes = std::mem::take(&mut discovery.passes);
    *discovery = current;
    Ok(())
}
/// Nothing of the list may have changed since the run began. Only a post whose page `failed` in this
/// run may be skipped now: the server gives one up that failed too often, and says so only here.
pub async fn recheck_finalized_checkpoint(
    discovery: &mut Discovery,
    failed: &BTreeSet<String>,
    api: &ApiClient,
    job: &ClaimResponse,
    lease: &Lease,
    pipe: &NativePipe,
) -> Result<()> {
    let checkpoint = job
        .resume_discovery
        .as_ref()
        .filter(|checkpoint| checkpoint.state == ResumeDiscoveryMode::Finalize)
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let current = read_worklist(api, job, lease, checkpoint.reached_end, true, Vec::new()).await?;
    let given_up: Vec<_> = current
        .acquisition_skipped
        .iter()
        .filter(|skip| {
            failed.contains(&skip.shortcode) && !discovery.acquisition_skipped.contains(skip)
        })
        .cloned()
        .collect();
    for skip in &given_up {
        discovery.shortcodes.retain(|code| *code != skip.shortcode);
    }
    if !given_up.is_empty() {
        // In the order of the list, as it says the others.
        let known = std::mem::take(&mut discovery.acquisition_skipped);
        discovery.acquisition_skipped = current
            .acquisition_skipped
            .iter()
            .filter(|skip| known.contains(skip) || given_up.contains(skip))
            .cloned()
            .collect();
        if known.len() + given_up.len() != discovery.acquisition_skipped.len() {
            return Err(Error::new(Kind::Protocol));
        }
    }
    if !discovery.coverage_closed
        || current.scope_total != discovery.scope_total
        || current.history_terminal != discovery.history_terminal
        || current.unresolved_count != discovery.unresolved_count
        || current.shortcodes != discovery.shortcodes
        || current.ownership_skipped != discovery.ownership_skipped
        || current.acquisition_skipped != discovery.acquisition_skipped
    {
        return Err(Error::new(Kind::Protocol));
    }
    publish_worklist(&current, pipe).await
}
