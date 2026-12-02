use crate::{AppError, AppState, auth::Owner};
use axum::{
    Extension,
    extract::State,
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
};
use futures_util::Stream;
use sqlx::postgres::PgListener;
use std::{convert::Infallible, pin::Pin, time::Duration};
type EventStream = Pin<Box<dyn Stream<Item = Result<Event, Infallible>> + Send>>;

pub async fn events(
    State(state): State<AppState>,
    Extension(owner): Extension<Owner>,
    headers: axum::http::HeaderMap,
) -> Result<Response, AppError> {
    if owner.0.starts_with("demo:") {
        crate::demo::assert_active(&owner.0).await?;
        let stream = async_stream::stream! {
            let mut last=None;
            loop {
                let revision=crate::demo::revision(&owner.0).await;
                if revision.is_none() {yield Ok(Event::default().event("expired").data("{}"));break;}
                if revision!=last {yield Ok(Event::default().event("changed").data("{}"));last=revision;}
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        };
        return Ok(response(Box::pin(stream)));
    }
    // Separate connection: a long-lived browser must not exhaust the query pool.
    let mut listener = PgListener::connect(&state.config.database_url).await?;
    listener.listen("data_changed").await?;
    let stream = async_stream::stream! {
        // Subscribe before the first reload so commits cannot fall into a gap.
        yield Ok(Event::default().event("changed").data("{}"));
        let mut revalidate=tokio::time::interval(Duration::from_secs(15));
        loop {
            let notification=tokio::select! {
                result=listener.recv()=>Some(result),
                _=revalidate.tick()=>None,
            };
            if crate::auth::identity(&state,&headers).await.is_err() {
                yield Ok(Event::default().event("expired").data("{}"));break;
            }
            match notification {
                Some(Ok(notification)) if notification.payload() == owner.0 => {
                    yield Ok(Event::default().event("changed").data("{}"));
                }
                Some(Ok(_))|None => {},
                Some(Err(_)) => break, // EventSource reconnects and receives a fresh snapshot.
            }
        }
    };
    Ok(response(Box::pin(stream)))
}
fn response(stream: EventStream) -> Response {
    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response();
    response.headers_mut().insert(
        "x-accel-buffering",
        axum::http::HeaderValue::from_static("no"),
    );
    response
}
