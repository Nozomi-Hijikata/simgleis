use axum::{
    body::Body,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use flate2::read::GzDecoder;
use std::io::Read;

pub(super) struct Asset {
    mime: &'static str,
    gzip: &'static [u8],
    etag: &'static str,
}

macro_rules! asset {
    ($name:literal, $mime:literal) => {
        Asset {
            mime: concat!($mime, "; charset=utf-8"),
            gzip: include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".gz")),
            etag: include_str!(concat!(env!("OUT_DIR"), "/", $name, ".etag")),
        }
    };
}

pub(super) const ICON: Asset = asset!("favicon.svg", "image/svg+xml");
pub(super) const JS: Asset = asset!("dashboard.js", "text/javascript");
pub(super) const CSS: Asset = asset!("dashboard.css", "text/css");
pub(super) const LICENSES: Asset = asset!("licenses.md", "text/plain");

fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|s| s.split(','))
        .any(|item| {
            let mut parts = item.split(';');
            parts
                .next()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("gzip"))
                && parts.all(|param| {
                    let Some((key, value)) = param.split_once('=') else {
                        return false;
                    };
                    key.trim().eq_ignore_ascii_case("q")
                        && value
                            .trim()
                            .parse::<f32>()
                            .is_ok_and(|q| q > 0.0 && q <= 1.0)
                })
        })
}

impl Asset {
    pub(super) fn serve(&self, headers: &HeaderMap) -> Response {
        let common = [
            (header::CACHE_CONTROL, "no-cache"),
            (header::ETAG, self.etag),
            (header::VARY, "Accept-Encoding"),
        ];
        let matched = headers
            .get_all(header::IF_NONE_MATCH)
            .iter()
            .filter_map(|h| h.to_str().ok())
            .flat_map(|s| s.split(','))
            .map(str::trim)
            .any(|s| s == "*" || s.trim_start_matches("W/") == self.etag.trim_start_matches("W/"));
        if matched {
            return (StatusCode::NOT_MODIFIED, common).into_response();
        }
        let mime = [(header::CONTENT_TYPE, self.mime)];
        if accepts_gzip(headers) {
            return (
                common,
                mime,
                [(header::CONTENT_ENCODING, "gzip")],
                Body::from(self.gzip),
            )
                .into_response();
        }
        // Only clients that do not advertise gzip pay the cost of decoding.
        let mut raw = Vec::new();
        if GzDecoder::new(self.gzip).read_to_end(&mut raw).is_err() {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        (common, mime, Body::from(raw)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn negotiate_encoding_and_revalidate() {
        use axum::body::to_bytes;
        for (encoding, compressed) in [
            ("br, GZip; q=0.5", true),
            ("gzip", true),
            ("gzip;q=0, *", false),
            ("identity", false),
            ("", false),
        ] {
            let mut headers = HeaderMap::new();
            if !encoding.is_empty() {
                headers.insert(header::ACCEPT_ENCODING, encoding.parse().unwrap());
            }
            let response = CSS.serve(&headers);
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[header::VARY], "Accept-Encoding");
            assert_eq!(
                response
                    .headers()
                    .get(header::CONTENT_ENCODING)
                    .map(|h| h.as_bytes()),
                compressed.then_some(b"gzip".as_slice())
            );
            let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
            assert_eq!(
                body,
                if compressed {
                    CSS.gzip
                } else {
                    include_bytes!("dist/dashboard.css").as_slice()
                }
            );
            headers.insert(header::IF_NONE_MATCH, CSS.etag.parse().unwrap());
            let cached = CSS.serve(&headers);
            assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);
            assert_eq!(cached.headers()[header::ETAG], CSS.etag);
            assert!(to_bytes(cached.into_body(), 0).await.unwrap().is_empty());
            assert_eq!(JS.serve(&headers).status(), StatusCode::OK);
        }
    }
    #[test]
    fn bundle_size() {
        let mut total = 0;
        for (name, asset, original) in [
            ("JS", JS, include_str!("dist/dashboard.js")),
            ("CSS", CSS, include_str!("dist/dashboard.css")),
            (
                "Notices",
                LICENSES,
                concat!(
                    include_str!("dist/licenses.md"),
                    "\n\n## Tailwind CSS\n\n",
                    include_str!("tailwind.LICENSE")
                ),
            ),
        ] {
            let mut decoded = String::new();
            GzDecoder::new(asset.gzip)
                .read_to_string(&mut decoded)
                .unwrap();
            assert!(decoded == original, "{name} content mismatch");
            total += asset.gzip.len();
            println!(
                "{name}: {} bytes raw, {} bytes gzip",
                original.len(),
                asset.gzip.len()
            );
        }
        println!("Embedded gzip assets: {total} bytes");
        assert!(
            JS.gzip.len() + CSS.gzip.len() <= 96 * 1024,
            "Review dashboard growth with just web-size"
        );
    }
}
