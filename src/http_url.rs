use url::Url;

const INVALID_HTTP_URL: &str = "URL must use HTTP(S) without user credentials";

pub(crate) fn parse_http_url(value: &str) -> Result<Url, String> {
    let url = Url::parse(value).map_err(|error| error.to_string())?;
    validate_http_url(&url)?;
    Ok(url)
}

pub(crate) fn normalize_http_url(mut url: Url) -> Option<Url> {
    validate_http_url(&url).ok()?;
    url.set_fragment(None);
    Some(url)
}

fn validate_http_url(url: &Url) -> Result<(), String> {
    if matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
    {
        Ok(())
    } else {
        Err(INVALID_HTTP_URL.to_owned())
    }
}
