use handlebars::{
    Context, Handlebars, Helper, HelperResult, Output, RenderContext, RenderError,
    RenderErrorReason,
};

/// Format a number with thousands separators
pub fn format_number(
    h: &Helper,
    _: &Handlebars,
    _: &Context,
    _: &mut RenderContext,
    out: &mut dyn Output,
) -> HelperResult {
    let param = h.param(0).ok_or_else(|| {
        RenderError::from(RenderErrorReason::ParamNotFoundForName(
            "format_number",
            "first parameter".to_string(),
        ))
    })?;

    let number = param.value().as_f64().ok_or_else(|| {
        RenderError::from(RenderErrorReason::Other(
            "Parameter must be a number".to_string(),
        ))
    })?;

    out.write(&with_commas(number as i64))?;
    Ok(())
}

fn with_commas(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let separated = digits
        .as_bytes()
        .rchunks(3)
        .rev()
        .map(std::str::from_utf8)
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(",");
    if n < 0 {
        format!("-{separated}")
    } else {
        separated
    }
}

/// Calculate and format time spent per visit
pub fn format_time_spent(total_time: f64, visits: f64) -> String {
    if visits <= 0.0 {
        return "0m 0s".to_string();
    }

    let seconds = total_time / visits;
    let minutes = (seconds / 60.0) as i64;
    let remaining_seconds = (seconds % 60.0) as i64;

    if minutes > 0 {
        format!("{minutes}m {remaining_seconds}s")
    } else {
        format!("{remaining_seconds}s")
    }
}

/// Calculate percentage and ensure it's between 0-100
pub fn percentage(
    h: &Helper,
    _: &Handlebars,
    _: &Context,
    _: &mut RenderContext,
    out: &mut dyn Output,
) -> HelperResult {
    let value = h.param(0).and_then(|v| v.value().as_f64()).unwrap_or(0.0);
    let total = h.param(1).and_then(|v| v.value().as_f64()).unwrap_or(1.0);

    let percentage = if total > 0.0 {
        (value / total * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    out.write(&format!("{percentage:.1}"))?;
    Ok(())
}

/// Format a float with specified decimal places
pub fn format_float(
    h: &Helper,
    _: &Handlebars,
    _: &Context,
    _: &mut RenderContext,
    out: &mut dyn Output,
) -> HelperResult {
    let param = h.param(0).ok_or_else(|| {
        RenderError::from(RenderErrorReason::ParamNotFoundForName(
            "format_float",
            "first parameter".to_string(),
        ))
    })?;

    let number = param.value().as_f64().ok_or_else(|| {
        RenderError::from(RenderErrorReason::Other(
            "Parameter must be a number".to_string(),
        ))
    })?;

    let decimals = h.param(1).and_then(|v| v.value().as_u64()).unwrap_or(2) as usize;

    out.write(&format!("{number:.decimals$}"))?;
    Ok(())
}

/// Prevent email clients from auto-hyperlinking URLs/domains by inserting a zero-width space after dots
pub fn no_link(
    h: &Helper,
    _: &Handlebars,
    _: &Context,
    _: &mut RenderContext,
    out: &mut dyn Output,
) -> HelperResult {
    let param = h.param(0).ok_or_else(|| {
        RenderError::from(RenderErrorReason::ParamNotFoundForName(
            "noLink",
            "first parameter".to_string(),
        ))
    })?;

    let text = param.value().as_str().unwrap_or("");
    let safe_text = text.replace('.', ".\u{200B}");
    out.write(&safe_text)?;
    Ok(())
}

/// Format a list of top page metrics for a website.
/// Only prepends the subdomain/host to page paths if multiple distinct subdomains/hosts are detected in pages or site host metrics.
pub fn format_pages_list(
    pages: &mut [crate::api::models::Metric],
    hosts: &[crate::api::models::Metric],
    domain_or_name: &str,
) {
    if pages.is_empty() {
        return;
    }

    let default_host = extract_hostname(domain_or_name);

    let parsed: Vec<(String, String)> = pages
        .iter()
        .map(|p| parse_page_host_and_path(&p.x, default_host))
        .collect();

    let distinct_hosts_in_pages: std::collections::HashSet<&str> =
        parsed.iter().map(|(h, _)| h.as_str()).collect();

    let distinct_hosts_in_site: std::collections::HashSet<&str> = hosts
        .iter()
        .map(|h| extract_hostname(&h.x))
        .filter(|h| !h.is_empty())
        .collect();

    let has_multiple_hosts =
        distinct_hosts_in_pages.len() > 1 || distinct_hosts_in_site.len() > 1;

    if has_multiple_hosts {
        for (i, (host, path)) in parsed.into_iter().enumerate() {
            pages[i].x = format!("{host}{path}");
        }
    } else {
        for (i, (_, path)) in parsed.into_iter().enumerate() {
            pages[i].x = path;
        }
    }
}

fn parse_page_host_and_path(page_str: &str, default_host: &str) -> (String, String) {
    let trimmed = page_str.trim();
    if trimmed.starts_with('/') {
        (default_host.to_string(), trimmed.to_string())
    } else if let Ok(parsed) = url::Url::parse(trimmed) {
        let host = parsed.host_str().unwrap_or(default_host).to_string();
        let path = parsed.path().to_string();
        (host, if path.is_empty() { "/".to_string() } else { path })
    } else if let Some((host_part, path_part)) = trimmed.split_once('/') {
        if host_part.contains('.') {
            (host_part.to_string(), format!("/{path_part}"))
        } else {
            (default_host.to_string(), format!("/{trimmed}"))
        }
    } else if trimmed.contains('.') {
        (trimmed.to_string(), "/".to_string())
    } else {
        (default_host.to_string(), format!("/{trimmed}"))
    }
}

fn extract_hostname(input: &str) -> &str {
    let cleaned = input.trim();
    let no_scheme = cleaned
        .strip_prefix("https://")
        .or_else(|| cleaned.strip_prefix("http://"))
        .unwrap_or(cleaned);
    let host_part = no_scheme.split('/').next().unwrap_or(no_scheme);
    host_part.split(':').next().unwrap_or(host_part)
}

/// Extract root domain from hostname or URL (e.g. app.example.com -> example.com)
pub fn extract_root_domain(input: &str) -> String {
    let cleaned = input.trim();
    if cleaned.is_empty() {
        return "Other".to_string();
    }

    let host = extract_hostname(cleaned);

    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() <= 2 {
        return host.to_string();
    }

    let last_two = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]);
    let second_level_tlds = [
        "co.uk", "org.uk", "gov.uk", "me.uk", "com.au", "net.au", "org.au", "co.jp", "com.br",
    ];
    if second_level_tlds.contains(&last_two.as_str()) && parts.len() >= 3 {
        format!("{}.{}", parts[parts.len() - 3], last_two)
    } else {
        format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_time_spent() {
        assert_eq!(format_time_spent(0.0, 0.0), "0m 0s");
        assert_eq!(format_time_spent(30.0, 1.0), "30s");
        assert_eq!(format_time_spent(90.0, 1.0), "1m 30s");
        assert_eq!(format_time_spent(3600.0, 1.0), "60m 0s");
    }

    #[test]
    fn test_handlebars_helpers() {
        let mut handlebars = Handlebars::new();
        handlebars.register_helper("formatNumber", Box::new(format_number));
        handlebars.register_helper("percentage", Box::new(percentage));
        handlebars.register_helper("formatFloat", Box::new(format_float));

        // Test formatNumber
        let template = "{{formatNumber number}}";
        let mut data = serde_json::json!({"number": 1234.56});
        assert_eq!(
            handlebars.render_template(template, &data).unwrap(),
            "1,234"
        );

        // Test percentage
        let template = "{{percentage value total}}";
        data = serde_json::json!({
            "value": 25.0,
            "total": 100.0
        });
        assert_eq!(handlebars.render_template(template, &data).unwrap(), "25.0");

        // Test formatFloat
        let template = "{{formatFloat number 3}}";
        data = serde_json::json!({"number": 1234.5678});
        assert_eq!(
            handlebars.render_template(template, &data).unwrap(),
            "1234.568"
        );
    }

    #[test]
    fn test_extract_root_domain() {
        assert_eq!(extract_root_domain("app.example.com"), "example.com");
        assert_eq!(extract_root_domain("blog.sub.example.com"), "example.com");
        assert_eq!(extract_root_domain("https://dash.example.com/login"), "example.com");
        assert_eq!(extract_root_domain("sub.example.co.uk"), "example.co.uk");
        assert_eq!(extract_root_domain("example.com"), "example.com");
    }

    #[test]
    fn test_format_pages_list() {
        use crate::api::models::Metric;

        // Single subdomain: keep relative paths clean
        let mut single_subdomain_pages = vec![
            Metric { x: "/".to_string(), y: 10.0 },
            Metric { x: "/dashboard".to_string(), y: 5.0 },
        ];
        let single_hosts = vec![Metric { x: "app.example.com".to_string(), y: 15.0 }];
        format_pages_list(&mut single_subdomain_pages, &single_hosts, "app.example.com");
        assert_eq!(single_subdomain_pages[0].x, "/");
        assert_eq!(single_subdomain_pages[1].x, "/dashboard");

        // Multiple host metrics: prepend subdomains for distinction
        let mut multi_host_site_pages = vec![
            Metric { x: "/".to_string(), y: 10.0 },
            Metric { x: "/dashboard".to_string(), y: 5.0 },
        ];
        let multi_hosts = vec![
            Metric { x: "app.example.com".to_string(), y: 10.0 },
            Metric { x: "blog.example.com".to_string(), y: 5.0 },
        ];
        format_pages_list(&mut multi_host_site_pages, &multi_hosts, "app.example.com");
        assert_eq!(multi_host_site_pages[0].x, "app.example.com/");
        assert_eq!(multi_host_site_pages[1].x, "app.example.com/dashboard");

        // Multiple subdomains in pages: prepend subdomains for distinction
        let mut multi_subdomain_pages = vec![
            Metric { x: "/dashboard".to_string(), y: 10.0 },
            Metric { x: "blog.example.com/posts".to_string(), y: 5.0 },
        ];
        format_pages_list(&mut multi_subdomain_pages, &[], "app.example.com");
        assert_eq!(multi_subdomain_pages[0].x, "app.example.com/dashboard");
        assert_eq!(multi_subdomain_pages[1].x, "blog.example.com/posts");
    }

    #[test]
    fn test_no_link_helper() {
        let mut handlebars = Handlebars::new();
        handlebars.register_helper("noLink", Box::new(no_link));

        let template = "{{noLink text}}";
        let data = serde_json::json!({"text": "app.example.com"});
        assert_eq!(
            handlebars.render_template(template, &data).unwrap(),
            "app.\u{200B}example.\u{200B}com"
        );
    }
}
