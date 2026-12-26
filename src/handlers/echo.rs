use axum::extract::Request;
use axum::response::Html;
use maud::html;
use sherwood::{SiteContent, page};

// /echo — reflects the request back (method, path, headers), rendered
// server-side. The static pages ignore the request entirely; this reads it.
pub async fn show(content: SiteContent, req: Request) -> Html<String> {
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
    Html(page("Echo", &body, &content))
}
