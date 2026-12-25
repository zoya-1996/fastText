//! A link to a document of Feishu's, as the user copies it from there:
//! which document it is, if it is one that can be read as Markdown.

/// What a link points to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// A document (`…feishu.cn/docx/…`): what Feishu calls it, and where it
    /// is, without what follows its name in the link.
    Document { token: String, url: String },
    /// A page of a knowledge base (`…feishu.cn/wiki/…`): what Feishu calls
    /// the page, and where it is. Which document it stands for only Feishu
    /// can say (`pull::document_of_wiki`), with a leave of its own.
    Wiki { token: String, url: String },
    /// Something else: not Feishu's, or not a document.
    Other,
}

/// Reads `text` as a link to a document of Feishu's.
pub fn read_link(text: &str) -> Link {
    let text = text.trim();
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
        .unwrap_or(text);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_ascii_lowercase();
    if !(host == "feishu.cn" || host.ends_with(".feishu.cn")) {
        return Link::Other;
    }
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut parts = path.split('/').filter(|part| !part.is_empty());
    let (kind, token) = (parts.next(), parts.next().unwrap_or_default());
    let well_formed = !token.is_empty() && token.chars().all(|c| c.is_ascii_alphanumeric());
    match kind {
        Some("docx") if well_formed => Link::Document {
            token: token.to_string(),
            url: format!("https://{host}/docx/{token}"),
        },
        Some("wiki") if well_formed => Link::Wiki {
            token: token.to_string(),
            url: format!("https://{host}/wiki/{token}"),
        },
        _ => Link::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_to_a_document_is_read_for_its_token() {
        let document = |token: &str, host: &str| Link::Document {
            token: token.into(),
            url: format!("https://{host}/docx/{token}"),
        };
        assert_eq!(
            read_link("https://my.feishu.cn/docx/DoxcnExampleTokenAbc1234567"),
            document("DoxcnExampleTokenAbc1234567", "my.feishu.cn")
        );
        // As it is copied: with what follows, around spaces, without the
        // scheme, the host in capitals.
        assert_eq!(
            read_link("  https://acme.feishu.cn/docx/AbC123?from=from_copylink#share  "),
            document("AbC123", "acme.feishu.cn")
        );
        assert_eq!(
            read_link("Acme.Feishu.cn/docx/AbC123/"),
            document("AbC123", "acme.feishu.cn")
        );
        assert_eq!(
            read_link("https://feishu.cn/docx/AbC123"),
            document("AbC123", "feishu.cn")
        );
    }

    #[test]
    fn what_is_not_a_document_is_told_apart() {
        assert_eq!(
            read_link("https://my.feishu.cn/wiki/WikTok3n?from=from_copylink"),
            Link::Wiki {
                token: "WikTok3n".into(),
                url: "https://my.feishu.cn/wiki/WikTok3n".into(),
            }
        );
        for other in [
            "",
            "不是链接",
            "https://my.feishu.cn/docs/doccnOld",
            "https://my.feishu.cn/sheets/shtcn1",
            "https://my.feishu.cn/docx/",
            "https://my.feishu.cn/docx/a-b",
            "https://my.larksuite.com/docx/AbC123",
            "https://feishu.cn.example.com/docx/AbC123",
            "https://notfeishu.cn/docx/AbC123",
        ] {
            assert_eq!(read_link(other), Link::Other, "{other}");
        }
    }
}
