use axum::routing::get;
use include_dir::{Dir, include_dir};
use sherwood::Site;

mod handlers;
mod layouts;
mod terminal;

static CONTENT: Dir = include_dir!("$CARGO_MANIFEST_DIR/content");

// The site: its content, the dynamic pages in handlers/, the layouts in
// layouts/, and over SSH the virtual terminal (terminal.rs).
fn site() -> Site {
    Site::new(&CONTENT)
        .route("/count", handlers::count::route())
        .route("/echo", get(handlers::echo::show))
        .layout(layouts::project::LAYOUT)
        .index_layout(layouts::projects::LAYOUT)
        .ssh_layout(|ctx: sherwood::ScreenContext| terminal::Terminal::new(ctx.content))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    site().serve().await?;
    Ok(())
}

// Tests are allowed to panic (asserts); the panic-restriction lints target the
// long-running server, not the test harness.
#[cfg(test)]
#[allow(clippy::panic_in_result_fn)]
mod tests {
    use super::site;
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::response::Response;
    use tower::ServiceExt; // for `oneshot`

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn test_app() -> Result<Router, Box<dyn std::error::Error>> {
        let site = site();
        Ok(site.router(&site.load()?))
    }

    async fn body_string(res: Response) -> Result<String, Box<dyn std::error::Error>> {
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await?;
        Ok(String::from_utf8(bytes.to_vec())?)
    }

    #[test]
    fn real_content_loads() -> TestResult {
        let c = site().load()?;
        assert!(c.home.is_some(), "content/index.md is the home page");
        assert!(c.docs.iter().any(|d| d.path == "/code/inkpot"));
        Ok(())
    }

    #[tokio::test]
    async fn every_doc_and_listing_is_served() -> TestResult {
        let site = site();
        let content = site.load()?;
        let app = site.router(&content);
        let paths = content
            .docs
            .iter()
            .map(|d| &d.path)
            .chain(content.listings.iter().map(|l| &l.path));
        for path in paths {
            let res = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty())?)
                .await?;
            assert_eq!(res.status(), StatusCode::OK, "{path}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn titles_carry_the_site_name() -> TestResult {
        // content/index.md sets `site: Thom Bruce`.
        let req = Request::builder().uri("/about").body(Body::empty())?;
        let body = body_string(test_app()?.oneshot(req).await?).await?;
        assert!(body.contains("<title>About · Thom Bruce</title>"), "{body}");
        Ok(())
    }

    #[tokio::test]
    async fn projects_listing_shows_repo_and_summary() -> TestResult {
        // content/code/index.md sets `default_index_layout: projects`.
        let req = Request::builder().uri("/code").body(Body::empty())?;
        let body = body_string(test_app()?.oneshot(req).await?).await?;
        assert!(
            body.contains(r#"<h2><a href="/code/tonic">Tonic</a></h2><p>Rust · <a href="https://github.com/thombruce/tonic">"#),
            "{body}"
        );
        assert!(body.contains("A git worktree companion"), "summary shown");
        Ok(())
    }

    #[test]
    fn project_terminal_versions_show_language_and_repo() -> TestResult {
        let content = site().load()?;
        let doc = content
            .docs
            .iter()
            .find(|d| d.path == "/code/tonic")
            .ok_or("no /code/tonic")?;
        let text = (crate::layouts::project::LAYOUT.text.ok_or("no text")?)(doc);
        let lines: Vec<String> = text.lines.iter().map(ToString::to_string).collect();
        assert_eq!(
            lines.get(..3),
            Some(
                &[
                    "Tonic".to_owned(),
                    "Rust · thombruce/tonic".to_owned(),
                    String::new()
                ][..]
            )
        );

        // Under the `projects` listing's entry over SSH: details, then summary.
        let code = content
            .listings
            .iter()
            .find(|l| l.path == "/code")
            .ok_or("no /code")?;
        let tonic = code
            .entries
            .iter()
            .find(|e| e.path == "/code/tonic")
            .ok_or("no tonic entry")?;
        let detail = (crate::layouts::projects::LAYOUT.detail.ok_or("no detail")?)(tonic, &content);
        assert_eq!(
            detail.first().map(String::as_str),
            Some("Rust · thombruce/tonic")
        );
        assert!(
            detail
                .get(1)
                .is_some_and(|s| s.contains("git worktree companion"))
        );
        Ok(())
    }

    #[tokio::test]
    async fn count_increments_across_requests() -> TestResult {
        // Router clones share the same atomic counter, so two hits count 1 then 2.
        let app = test_app()?;
        let first = app
            .clone()
            .oneshot(Request::builder().uri("/count").body(Body::empty())?)
            .await?;
        let second = app
            .oneshot(Request::builder().uri("/count").body(Body::empty())?)
            .await?;

        assert!(
            body_string(first)
                .await?
                .contains("served <strong>1</strong> time")
        );
        assert!(
            body_string(second)
                .await?
                .contains("served <strong>2</strong> times")
        );
        Ok(())
    }

    #[tokio::test]
    async fn echo_reflects_the_request() -> TestResult {
        let req = Request::builder()
            .uri("/echo")
            .header("user-agent", "test-agent")
            .body(Body::empty())?;
        let body = body_string(test_app()?.oneshot(req).await?).await?;

        assert!(body.contains("/echo"));
        assert!(body.contains("test-agent"));
        Ok(())
    }
}
