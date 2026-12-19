use std::sync::Arc;

use axum::extract::Request;
use axum::response::Html;
use axum::routing::{MethodRouter, get};
use maud::html;
use sherwood::{Content, page};

// /echo — reflects the request back (method, path, headers), rendered
// server-side. The static pages ignore the request entirely; this reads it.
pub fn route(content: Arc<Content>) -> MethodRouter {
    get(move |req: Request| {
        let body = html! {
            h1 { "Echo" }
            p { "The server rendered this table from your request:" }
            table {
                tr { th { "Method" } td { (req.method().as_str()) } }
                tr { th { "Path" } td { (req.uri().path()) } }
                @for (name, value) in req.headers() {
                    tr { th { (name.as_str()) } td { (value.to_str().unwrap_or("<binary>")) } }
                }
            }
        };
        let html = page("Echo", &body, &content);
        async move { Html(html) }
    })
}
