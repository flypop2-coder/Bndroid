//! Read-only, single-provider IWebViewUpdateService. The image cannot
//! install a replacement, change a preferred package or accept a RELRO.
use super::*;
use bndr_abi::android::installer::webview::NAME;

pub(crate) fn query(Query { pkg, code, p, out }: Query<'_>) -> Result {
    if !matches!(
        code,
        WEBVIEW_WAIT
            | WEBVIEW_NAME
            | WEBVIEW_PACKAGE
            | WEBVIEW_DEFAULT
            | WEBVIEW_ALL
            | WEBVIEW_VALID
    ) {
        return Err(UNKNOWN);
    }
    p.finish()?;
    let provider = pkg.data()?.catalog.webview.as_ref();
    out.success()?;
    match code {
        WEBVIEW_WAIT => {
            out.put_int(1)?;
            if let Some(w) = provider {
                out.copy(&w.package)?;
                println!("APK_WEBVIEW_PROVIDER name={NAME}");
                out.put_int(0)
            } else {
                out.put_int(0)?;
                out.put_int(4) // LIBLOAD_FAILED_LISTING_WEBVIEW_PACKAGES
            }
        }
        WEBVIEW_NAME => out.put_string(provider.map(|_| NAME)),
        WEBVIEW_ALL | WEBVIEW_VALID => {
            out.put_int(i32::from(provider.is_some()))?;
            if let Some(w) = provider {
                out.copy(&w.descriptor)?;
            }
            Ok(())
        }
        _ => {
            if let Some(w) = provider {
                out.copy(if code == WEBVIEW_PACKAGE {
                    &w.package
                } else {
                    &w.descriptor
                })
            } else {
                out.put_int(0)
            }
        }
    }
}
