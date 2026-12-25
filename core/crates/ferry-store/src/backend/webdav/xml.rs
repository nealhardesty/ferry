//! Reading what a WebDAV server says: the `207 Multi-Status` body of a
//! `PROPFIND` (RFC 4918 §14.16) and HTTP dates (RFC 9110 §5.6.7).
//!
//! Elements are matched by local name. Servers choose their own namespace
//! prefixes (`D:`, `d:`, `lp1:`, none), and every property read here is in
//! the `DAV:` namespace, so the prefix carries nothing Ferry needs.

use quick_xml::Reader;
use quick_xml::escape::unescape;
use quick_xml::events::Event;

use crate::entry::Timestamp;
use crate::error::{Error, Result};

/// The properties asked for. Asking by name, and not for `allprop`, is
/// cheaper on servers that compute properties and is all Ferry uses.
pub(super) const PROPFIND_BODY: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:propfind xmlns:d=\"DAV:\"><d:prop><d:resourcetype/><d:getcontentlength/>\
<d:getlastmodified/><d:getetag/></d:prop></d:propfind>";

/// The quota properties of RFC 4331.
pub(super) const QUOTA_BODY: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:propfind xmlns:d=\"DAV:\"><d:prop><d:quota-available-bytes/>\
<d:quota-used-bytes/></d:prop></d:propfind>";

/// The body that sets a file's modified time the way ownCloud, Nextcloud
/// and rclone accept: the dead property `lastmodified`, in whole seconds.
pub(super) fn proppatch_mtime(seconds: i64) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propertyupdate xmlns:d=\"DAV:\"><d:set>\
         <d:prop><d:lastmodified>{seconds}</d:lastmodified></d:prop></d:set></d:propertyupdate>"
    )
}

/// One `<response>` of a multi-status body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Resource {
    /// The `href`, as sent: an absolute path or a whole address, encoded.
    pub(super) href: String,
    pub(super) is_collection: bool,
    pub(super) size: Option<u64>,
    pub(super) modified: Option<Timestamp>,
    pub(super) etag: Option<String>,
    pub(super) quota_available: Option<u64>,
    pub(super) quota_used: Option<u64>,
}

/// The properties of one `<propstat>`, kept only if its status is 200.
#[derive(Default)]
struct Props {
    is_collection: bool,
    size: Option<u64>,
    modified: Option<Timestamp>,
    etag: Option<String>,
    quota_available: Option<u64>,
    quota_used: Option<u64>,
    ok: Option<bool>,
}

fn malformed() -> Error {
    Error::corrupt("the server's answer is not the WebDAV it should be")
}

/// Parses a `207 Multi-Status` body.
pub(super) fn multistatus(body: &str) -> Result<Vec<Resource>> {
    let mut reader = Reader::from_str(body);
    let mut resources = Vec::new();
    let mut current: Option<Resource> = None;
    let mut props: Option<Props> = None;
    let mut in_resourcetype = false;
    let mut text = String::new();
    let mut saw_root = false;
    loop {
        let event = reader.read_event().map_err(|_| malformed())?;
        match event {
            Event::Start(start) => {
                text.clear();
                match start.local_name().as_ref() {
                    "multistatus" => saw_root = true,
                    "response" => current = Some(Resource::default()),
                    "propstat" => props = Some(Props::default()),
                    "resourcetype" => in_resourcetype = true,
                    "collection" if in_resourcetype => {
                        if let Some(props) = &mut props {
                            props.is_collection = true;
                        }
                    }
                    _ => {}
                }
            }
            Event::Empty(empty) => match empty.local_name().as_ref() {
                "multistatus" => saw_root = true,
                "collection" if in_resourcetype => {
                    if let Some(props) = &mut props {
                        props.is_collection = true;
                    }
                }
                _ => {}
            },
            Event::Text(raw) => text.push_str(raw.as_ref()),
            Event::CData(raw) => {
                // Already literal: escape it so the one unescape below
                // leaves it as it was.
                let literal: &str = raw.as_ref();
                text.push_str(&literal.replace('&', "&amp;").replace('<', "&lt;"));
            }
            Event::GeneralRef(reference) => {
                text.push('&');
                text.push_str(reference.as_ref());
                text.push(';');
            }
            Event::End(end) => {
                let value = unescape(&text).map_err(|_| malformed())?;
                let value = value.trim();
                match end.local_name().as_ref() {
                    "href" => {
                        // Only the response's own href: a propstat may
                        // carry hrefs inside properties.
                        if let Some(resource) = &mut current
                            && props.is_none()
                            && resource.href.is_empty()
                        {
                            resource.href = value.to_owned();
                        }
                    }
                    "resourcetype" => in_resourcetype = false,
                    "getcontentlength" => {
                        if let Some(props) = &mut props {
                            props.size = value.parse().ok();
                        }
                    }
                    "getlastmodified" => {
                        if let Some(props) = &mut props {
                            props.modified = http_date(value);
                        }
                    }
                    "getetag" => {
                        if let Some(props) = &mut props
                            && !value.is_empty()
                        {
                            props.etag = Some(value.to_owned());
                        }
                    }
                    "quota-available-bytes" => {
                        if let Some(props) = &mut props {
                            // Negative means "unlimited" or "unknown" on
                            // ownCloud and Nextcloud.
                            props.quota_available = value.parse().ok();
                        }
                    }
                    "quota-used-bytes" => {
                        if let Some(props) = &mut props {
                            props.quota_used = value.parse().ok();
                        }
                    }
                    "status" => {
                        if let Some(props) = &mut props {
                            // "HTTP/1.1 200 OK"
                            props.ok = Some(value.split_whitespace().nth(1) == Some("200"));
                        }
                    }
                    "propstat" => {
                        if let (Some(found), Some(resource)) = (props.take(), &mut current)
                            && found.ok != Some(false)
                        {
                            resource.is_collection |= found.is_collection;
                            resource.size = found.size.or(resource.size);
                            resource.modified = found.modified.or(resource.modified);
                            resource.etag = found.etag.or(resource.etag.take());
                            resource.quota_available =
                                found.quota_available.or(resource.quota_available);
                            resource.quota_used = found.quota_used.or(resource.quota_used);
                        }
                    }
                    "response" => {
                        if let Some(resource) = current.take()
                            && !resource.href.is_empty()
                        {
                            resources.push(resource);
                        }
                    }
                    _ => {}
                }
                text.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !saw_root {
        return Err(malformed());
    }
    Ok(resources)
}

/// Parses an HTTP date in its one current form, `Tue, 22 Dec 2026 10:11:12
/// GMT`, which RFC 4918 requires of `getlastmodified`. The two obsolete
/// forms are not written by any WebDAV server Ferry has met; a date that
/// cannot be read is no date, and the entry simply has none.
pub(super) fn http_date(text: &str) -> Option<Timestamp> {
    let text = text.trim();
    let rest = text.split_once(',').map_or(text, |(_, rest)| rest).trim();
    let mut parts = rest.split_ascii_whitespace();
    let day: i64 = parts.next()?.parse().ok()?;
    let month = match parts.next()?.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = parts.next()?.parse().ok()?;
    let mut clock = parts.next()?.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: i64 = clock.next()?.parse().ok()?;
    let zone = parts.next().unwrap_or("GMT");
    if !(zone.eq_ignore_ascii_case("GMT") || zone.eq_ignore_ascii_case("UTC") || zone == "+0000") {
        return None;
    }
    if !(1..=31).contains(&day)
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0..=60).contains(&second)
        || !(1..=9999).contains(&year)
    {
        return None;
    }
    // Days since 1970-01-01 in the proleptic Gregorian calendar.
    let (y, m) = if month <= 2 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let era = y.div_euclid(400);
    let year_of_era = y.rem_euclid(400);
    let day_of_year = (153 * m + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(Timestamp::from_secs(
        days * 86_400 + hour * 3_600 + minute * 60 + second,
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn http_dates() {
        let secs = |text: &str| http_date(text).map(|time| time.as_millis() / 1_000);
        assert_eq!(secs("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(secs("Tue, 22 Dec 2026 10:11:12 GMT"), Some(1_797_934_272));
        assert_eq!(secs("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784_111_777));
        assert_eq!(secs("Thu, 29 Feb 2024 23:59:59 GMT"), Some(1_709_251_199));
        assert_eq!(secs("Fri, 01 Mar 2024 00:00:00 GMT"), Some(1_709_251_200));
        assert_eq!(secs("Wed, 31 Dec 1969 23:59:59 GMT"), Some(-1));
        assert_eq!(secs("  mon, 1 jan 2001 00:00:00 gmt "), Some(978_307_200));
        for bad in [
            "",
            "yesterday",
            "Tue, 22 Foo 2026 10:11:12 GMT",
            "Tue, 22 Dec 2026 10:11:12 PST",
            "Tue, 22 Dec 2026 25:11:12 GMT",
            "Tue, 22 Dec 2026",
        ] {
            assert_eq!(http_date(bad), None, "{bad}");
        }
    }

    /// What rclone's WebDAV server sends (trimmed).
    const RCLONE: &str = r#"<?xml version="1.0" encoding="UTF-8"?><D:multistatus xmlns:D="DAV:">
<D:response><D:href>/dir/</D:href><D:propstat><D:prop><D:resourcetype><D:collection xmlns:D="DAV:"/></D:resourcetype><D:getlastmodified>Tue, 22 Dec 2026 10:11:12 GMT</D:getlastmodified></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat><D:propstat><D:prop><D:getcontentlength/><D:getetag/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat></D:response>
<D:response><D:href>/dir/a%20b%20%26%20c.txt</D:href><D:propstat><D:prop><D:resourcetype></D:resourcetype><D:getcontentlength>12</D:getcontentlength><D:getlastmodified>Tue, 22 Dec 2026 10:11:12 GMT</D:getlastmodified><D:getetag>"17a1b2c3d4e5f6a7c"</D:getetag></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
</D:multistatus>"#;

    /// The shape Apache mod_dav and Nextcloud send: other prefixes, a whole
    /// address in `href`, entities in names, a weak ETag, quota.
    const OTHERS: &str = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns" xmlns:lp1="DAV:">
 <d:response>
  <d:href>https://cloud.example.com/remote.php/dav/files/u/Fish%20&amp;%20Chips/</d:href>
  <d:propstat>
   <d:prop>
    <lp1:resourcetype><d:collection/></lp1:resourcetype>
    <d:quota-used-bytes>1024</d:quota-used-bytes>
    <d:quota-available-bytes>-3</d:quota-available-bytes>
    <d:getetag>W/"weak"</d:getetag>
   </d:prop>
   <d:status>HTTP/1.1 200 OK</d:status>
  </d:propstat>
 </d:response>
 <response xmlns="DAV:">
  <href>/remote.php/dav/files/u/x.bin</href>
  <propstat>
   <prop><getcontentlength>5</getcontentlength><resourcetype/><getetag><![CDATA["a&b"]]></getetag></prop>
   <status>HTTP/1.1 200 OK</status>
  </propstat>
 </response>
</d:multistatus>"#;

    #[test]
    fn a_multistatus_body_from_rclone() {
        let found = multistatus(RCLONE).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].href, "/dir/");
        assert!(found[0].is_collection);
        assert_eq!(found[0].size, None);
        assert_eq!(
            found[0].etag, None,
            "a property the server said 404 to is not there"
        );
        assert_eq!(found[1].href, "/dir/a%20b%20%26%20c.txt");
        assert!(!found[1].is_collection);
        assert_eq!(found[1].size, Some(12));
        assert_eq!(found[1].modified, Some(Timestamp::from_secs(1_797_934_272)));
        assert_eq!(found[1].etag.as_deref(), Some("\"17a1b2c3d4e5f6a7c\""));
    }

    #[test]
    fn a_multistatus_body_in_other_dialects() {
        let found = multistatus(OTHERS).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0].href,
            "https://cloud.example.com/remote.php/dav/files/u/Fish%20&%20Chips/"
        );
        assert!(found[0].is_collection);
        assert_eq!(found[0].quota_used, Some(1024));
        assert_eq!(
            found[0].quota_available, None,
            "a negative number is not an amount"
        );
        assert_eq!(found[0].etag.as_deref(), Some("W/\"weak\""));
        assert_eq!(found[1].href, "/remote.php/dav/files/u/x.bin");
        assert_eq!(found[1].size, Some(5));
        assert_eq!(found[1].etag.as_deref(), Some("\"a&b\""));
        assert!(!found[1].is_collection);
    }

    #[test]
    fn what_is_not_webdav_is_refused() {
        for bad in [
            "",
            "<html><body>Sign in</body></html>",
            "{\"error\": true}",
            "<d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>/a</d:propstat></d:multistatus>",
        ] {
            assert_eq!(
                multistatus(bad).unwrap_err().kind(),
                crate::error::ErrorKind::Corrupt,
                "{bad}"
            );
        }
        // An empty multistatus is valid and empty.
        assert!(
            multistatus("<multistatus xmlns=\"DAV:\"/>")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn the_request_bodies_are_well_formed() {
        for body in [
            PROPFIND_BODY.to_owned(),
            QUOTA_BODY.to_owned(),
            proppatch_mtime(1_580_608_922),
        ] {
            let mut reader = Reader::from_str(&body);
            loop {
                if reader.read_event().unwrap() == Event::Eof {
                    break;
                }
            }
        }
        assert!(proppatch_mtime(42).contains("<d:lastmodified>42</d:lastmodified>"));
    }
}
