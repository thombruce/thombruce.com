use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::response::Html;
use axum::routing::{MethodRouter, get};
use maud::html;
use sherwood::{SiteContent, page};

// /count — a visit counter, rendered per request. Shared mutable runtime state
// (an atomic) that the static pages can't hold; the number climbs on refresh.
// Ephemeral: resets when the process restarts (redeploy / scale-to-zero). The
// counter lives in this closure, so each `route()` call gets its own.
pub fn route() -> MethodRouter {
    let counter = Arc::new(AtomicU64::new(0));
    get(move |content: SiteContent| {
        // fetch_add returns the previous value; +1 (saturating, to satisfy the
        // arithmetic-side-effects lint) is this visit's count.
        let count = counter.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        let body = html! {
            h1 { "Visits" }
            p {
                "This page has been served "
                strong { (count) }
                @if count == 1 { " time" } @else { " times" }
                " since the server last started."
            }
            p { "Refresh — the number goes up. The static pages can’t do that; they’re baked once at startup." }
        };
        let html = page("Count", &body, &content);
        async move { Html(html) }
    })
}
