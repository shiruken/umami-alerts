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

/// Extract root domain from hostname or URL (e.g. app.example.com -> example.com)
pub fn extract_root_domain(input: &str) -> String {
    let cleaned = input.trim();
    if cleaned.is_empty() {
        return "Other".to_string();
    }

    let host = if let Ok(parsed) = url::Url::parse(cleaned) {
        parsed.host_str().unwrap_or(cleaned).to_string()
    } else if let Ok(parsed) = url::Url::parse(&format!("http://{cleaned}")) {
        parsed.host_str().unwrap_or(cleaned).to_string()
    } else {
        cleaned.to_string()
    };

    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() <= 2 {
        return host;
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
}
