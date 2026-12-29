//! Profiles: adding, changing, archiving and deleting them.
use super::*;

pub(super) async fn profiles(State(s): State<WebState>, request: Request) -> HttpResult<Response> {
    let a = admin(&s, request.headers()).await?;
    render(
        &s,
        "profiles.html",
        json!({"title":"Profiles","profiles":s.profiles.list_profiles().await?}),
        Some(&a),
        StatusCode::OK,
    )
}
pub(super) async fn profile_create(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &[
            "csrf_token",
            "username",
            "folder",
            "enabled",
            "selection_weight",
        ],
    )
    .await?;
    csrf(&s, &a, &h, &f)?;
    s.profiles
        .create_profile(
            NewProfile {
                username: f.required("username", 64)?,
                folder: f.required("folder", 255)?,
                enabled: f.boolean("enabled")?,
                selection_weight: f.number("selection_weight", 1, 1000, Some(1))?,
            },
            &a.username,
        )
        .await?;
    Ok(Redirect::to("/profiles").into_response())
}
pub(super) async fn profile_settings(
    State(s): State<WebState>,
    Path(id): Path<i64>,
    request: Request,
) -> HttpResult<Response> {
    if id < 1 {
        return Err(invalid());
    }
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &[
            "csrf_token",
            "username",
            "folder",
            "enabled",
            "display_order",
            "selection_weight",
            "row_version",
            "overrides_json",
        ],
    )
    .await?;
    csrf(&s, &a, &h, &f)?;
    let overrides = f.json("overrides_json", Some("{}"))?;
    s.profiles
        .update_profile_settings(
            id,
            ProfileSettings {
                username: f.required("username", 64)?,
                folder: f.required("folder", 255)?,
                enabled: f.boolean("enabled")?,
                display_order: f.number("display_order", 1, i64::MAX, None)?,
                selection_weight: f.number("selection_weight", 1, 1000, None)?,
                overrides: &overrides,
                row_version: f.number("row_version", 1, i64::MAX, None)?,
            },
            &a.username,
        )
        .await?;
    Ok(Redirect::to("/profiles").into_response())
}
pub(super) async fn profile_archive(
    State(s): State<WebState>,
    Path(id): Path<i64>,
    request: Request,
) -> HttpResult<Response> {
    if id < 1 {
        return Err(invalid());
    }
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(request, s.max_json_bytes, &["csrf_token"]).await?;
    csrf(&s, &a, &h, &f)?;
    s.profiles.archive_profile(id, &a.username).await?;
    Ok(Redirect::to("/profiles").into_response())
}
fn profile_deletion_selection(f: &Form) -> HttpResult<Vec<ProfileSelection>> {
    // Typed struct decoding rejects duplicate/unknown keys and noninteger IDs;
    // retain the original bounded text until that strict decoding has completed.
    let selection: Vec<ProfileSelection> =
        serde_json::from_str(f.required("selection_json", 65_536)?).map_err(|_| invalid())?;
    validate_profile_selection(&selection)?;
    Ok(selection)
}
fn validate_deletion_plan(
    selection: &[ProfileSelection],
    plan: &ProfileDeletionPlan,
) -> HttpResult<()> {
    // The repository supplies names and blockers; submitted IDs/versions alone
    // are not evidence that a target is managed or safe to remove.
    let mut expected: Vec<_> = selection.iter().map(|p| (p.id, p.row_version)).collect();
    let mut actual: Vec<_> = plan
        .profiles
        .iter()
        .map(|p| (p.id, p.row_version))
        .collect();
    expected.sort_unstable();
    actual.sort_unstable();
    if actual != expected {
        return Err(Error::internal("The profile deletion plan is inconsistent.").into());
    }
    Ok(())
}
fn deletion_page(
    s: &WebState,
    a: &Admin,
    selection: &[ProfileSelection],
    plan: &ProfileDeletionPlan,
    completed: bool,
) -> HttpResult<Response> {
    validate_deletion_plan(selection, plan)?;
    let allowed = plan.can_delete();
    render(
        s,
        "profile_delete.html",
        json!({"title":if completed {"Profiles removed"} else if allowed {"Confirm profile deletion"} else {"Profile deletion blocked"},
            "profiles":plan.profiles,"count":selection.len(),"can_delete":allowed,"completed":completed,
            "selection_json":serde_json::to_string(selection).map_err(|_|invalid())?}),
        Some(a),
        if completed || allowed {
            StatusCode::OK
        } else {
            StatusCode::CONFLICT
        },
    )
}
pub(super) async fn profile_delete_confirmation(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(request, s.max_json_bytes, &["csrf_token", "selection_json"]).await?;
    origin_bound_csrf(&s, &a, &h, &f)?;
    let selection = profile_deletion_selection(&f)?;
    let plan = s.profiles.plan_profile_deletion(&selection).await?;
    deletion_page(&s, &a, &selection, &plan, false)
}
pub(super) async fn profile_delete(
    State(s): State<WebState>,
    request: Request,
) -> HttpResult<Response> {
    let h = request.headers().clone();
    let a = admin(&s, &h).await?;
    let f = form(
        request,
        s.max_json_bytes,
        &["csrf_token", "selection_json", "confirm"],
    )
    .await?;
    origin_bound_csrf(&s, &a, &h, &f)?;
    if f.required("confirm", 32)? != "delete_profiles" {
        return Err(invalid());
    }
    let selection = profile_deletion_selection(&f)?;
    let plan = s.profiles.plan_profile_deletion(&selection).await?;
    validate_deletion_plan(&selection, &plan)?;
    if !plan.can_delete() {
        return deletion_page(&s, &a, &selection, &plan, false);
    }
    let removed = s.profiles.delete_profiles(&selection, &a.username).await?;
    if removed != selection.len() as u64 {
        return Err(Error::internal("The profile deletion result is inconsistent.").into());
    }
    deletion_page(&s, &a, &selection, &plan, true)
}
