use nutype::nutype;

/// What every Jira Cloud site's host ends with.
const HOST_SUFFIX: &str = ".atlassian.net";
/// What the address of a site starts with.
const HTTPS: &str = "https://";
/// Most characters a host's first label holds.
const LABEL_MAX_CHARS: usize = 63;

/// The host of a Jira Cloud site, such as `acme.atlassian.net`. No other host
/// passes, so a token is never sent to one that is not Atlassian's.
#[nutype(
    sanitize(with = bare_host),
    validate(predicate = is_site),
    derive(Debug, Clone, PartialEq, Eq, Hash, AsRef, Display)
)]
pub struct JiraSite(String);

impl JiraSite {
    /// The address of the site, with no slash at its end.
    pub fn address(&self) -> String {
        format!("{HTTPS}{self}")
    }
}

/// The host in `site`, which may be written as an address.
fn bare_host(site: String) -> String {
    let site = site.trim().to_ascii_lowercase();
    site.strip_prefix(HTTPS)
        .unwrap_or(&site)
        .trim_end_matches('/')
        .to_string()
}

/// Whether `host` is one label under Atlassian's domain.
fn is_site(host: &str) -> bool {
    host.strip_suffix(HOST_SUFFIX).is_some_and(|label| {
        !label.is_empty()
            && label.len() <= LABEL_MAX_CHARS
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .chars()
                .all(|char| char.is_ascii_alphanumeric() || char == '-')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A site reads as a host or an address, and no other host passes.
    #[test]
    fn a_site_is_a_host_of_atlassians() {
        for written in ["acme.atlassian.net", " https://Acme.atlassian.net/ "] {
            assert_eq!(
                JiraSite::try_new(written).unwrap().as_ref(),
                "acme.atlassian.net"
            );
        }
        for refused in [
            "",
            "acme",
            ".atlassian.net",
            "atlassian.net",
            "acme.atlassian.net.evil.example",
            "evil.example/acme.atlassian.net",
            "a@acme.atlassian.net",
            "a.b.atlassian.net",
            "http://acme.atlassian.net",
            "acme.atlassian.net:8443",
        ] {
            assert!(JiraSite::try_new(refused).is_err(), "{refused}");
        }
    }
}
